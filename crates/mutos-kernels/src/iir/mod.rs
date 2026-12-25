// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! IIR filters as cascades of second-order sections (docs/ALGORITHMS.md §2.3): a [`Plan`] of
//! sections in one of three structures, direct form I, transposed direct form II or the
//! state-variable filter of trapezoidal integration, run by a [`Filter`] that holds one channel's
//! states, or by several side by side ([`Filter::run_all`]); their frequency response; and the
//! second-order designs of [`design`].
//!
//! A section is H(z) = (b₀ + b₁z⁻¹ + b₂z⁻²)/(1 + a₁z⁻¹ + a₂z⁻²), a first-order one the same with
//! b₂ = a₂ = 0. The designs hold it in double-double, by how far z is from the end of the band that its poles lie nearer to
//! ([`Near`]), so that it keeps its digits at a cutoff frequency however near 0 or the Nyquist frequency. A plan holds its
//! sections as they are given, and the numbers by which it runs them, computed from these in double-double and rounded once.

use std::collections::TryReserveError;
use std::fmt;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::arch::{self, Choice as _};
use crate::level::Level;
use mutos_math::dd::DoubleDouble;
use mutos_math::eft::two_sum;
use mutos_math::elementary::cos_sin_2pi_dd;

mod blocks;
pub mod design;
pub mod prototype;
mod run;
mod signal;
mod space;
pub mod transform;

pub use crate::flush::{Flush, Nonfinite};
use blocks::Blocks;
pub(crate) use blocks::{EIGHT, Eight, NUMBERS};
pub use run::Filter;
pub(crate) use signal::{BEYOND, Both, Samples, Signal, State};

/// u² = 2⁻¹⁰⁶.
const U2: f64 = f64::from_bits((1023 - 106) << 52);

/// Why a plan or a design cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A coefficient is not finite, or a design's or a structure's would not be.
    Coefficient,
    /// The state-variable structure was asked of a section whose poles do not lie inside the unit
    /// circle, which no state-variable filter of trapezoidal integration realizes.
    Unstable,
    /// A design's frequency does not lie in (0, 1/2) cycles per sample.
    Frequency,
    /// A design's Q is not above 0, or is not finite.
    Quality,
    /// A design's gain in decibels is not finite.
    Gain,
    /// A prototype's order is 0, beyond what it takes, or odd for Linkwitz and Riley's; or a
    /// design's sections, rounded to binary64, do not keep their poles inside the unit circle.
    Order,
    /// A prototype's ripple or attenuation in decibels is not finite and above 0, an elliptic one's
    /// attenuation not above its ripple, or its roots or gain lie beyond binary64's range; or a
    /// prototype given to the transform has a gain or a root not finite, a complex root without
    /// its conjugate, or more zeros than poles.
    Specification,
    /// A band's edges do not lie in (0, 1/2) cycles per sample, or a bandpass's or a bandstop's do not
    /// rise.
    Band,
    /// A matched design asks for a square root below 0, beyond what the method matches.
    Unmatched,
    /// The memory of a plan or of a filter's states cannot be had.
    Memory(TryReserveError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Coefficient => f.write_str("a coefficient that is not finite"),
            Self::Unstable => f.write_str("a state-variable section whose poles do not lie inside the unit circle"),
            Self::Frequency => f.write_str("a frequency outside (0, 1/2) cycles per sample"),
            Self::Quality => f.write_str("a Q that is not finite and above 0"),
            Self::Gain => f.write_str("a gain that is not finite"),
            Self::Order => f.write_str("an order that no design takes in binary64"),
            Self::Specification => f.write_str("a prototype's specification or roots beyond what it takes"),
            Self::Band => f.write_str("band edges outside (0, 1/2) cycles per sample or not rising"),
            Self::Unmatched => f.write_str("a matched design beyond what the method matches"),
            Self::Memory(error) => write!(f, "the memory of an IIR filter: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Memory(error) => Some(error),
            _ => None,
        }
    }
}

impl From<TryReserveError> for Error {
    fn from(error: TryReserveError) -> Self {
        Self::Memory(error)
    }
}

/// An end of the band, z = 1 or z = −1, where the poles and the zeros of narrow filters crowd.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// 0 Hz, z = 1.
    Zero,
    /// The Nyquist frequency, z = −1.
    Nyquist,
}

impl End {
    /// σ, its z.
    #[must_use]
    pub const fn sigma(self) -> f64 {
        match self {
            Self::Zero => 1.0,
            Self::Nyquist => -1.0,
        }
    }

    /// σx.
    fn times(self, x: DoubleDouble) -> DoubleDouble {
        match self {
            Self::Zero => x,
            Self::Nyquist => -x,
        }
    }
}

/// A section by how far z is from an end of the band: with w = z − σ, σ the [`End`]'s z,
///
/// H = (β₀w² + β₁w + β₂)/(w² + α₁w + α₂), or of the first order (β₀w + β₁)/(w + α₁), β₂ = α₂ = 0 then.
///
/// So b₀ = β₀, b₁ = β₁ − 2σβ₀, b₂ = β₀ − σβ₁ + β₂, a₁ = α₁ − 2σ and a₂ = 1 − σα₁ + α₂, or in the first order b₁ = β₁ − σβ₀ and
/// a₁ = α₁ − σ. α₂ is 1 + σa₁ + a₂, as small as the square of a cutoff frequency's distance from the end, of which
/// hardly a digit would be left where a₁ and a₂ are rounded to binary64.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Near {
    /// The end.
    pub end: End,
    /// Whether the section is of the first order.
    pub first_order: bool,
    /// β₀, β₁ and β₂.
    pub numerator: [DoubleDouble; 3],
    /// α₁ and α₂.
    pub denominator: [DoubleDouble; 2],
}

/// A second-order section, (b₀ + b₁z⁻¹ + b₂z⁻²)/(1 + a₁z⁻¹ + a₂z⁻²); with b₂ = a₂ = 0 a first-order
/// one.
///
/// It is given by five binary64, which it keeps as they are, or by a design, which holds it about the end of the band that its
/// poles lie nearer to ([`Near`]), in double-double: the design's response is then the section's at every frequency, however
/// near 0 or the Nyquist frequency the cutoff lies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section(Held);

/// What a section is held by.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// b₀, b₁, b₂, a₁ and a₂.
    Given([f64; 5]),
    Near(Near),
}

/// a + b + c, within 3u² of itself: an error-free sum of three parts, of which the least is added to the one before it.
fn sum_of_three(a: f64, b: f64, c: f64) -> DoubleDouble {
    let (first, low) = two_sum(a, b);
    let (high, middle) = two_sum(first, c);
    let (middle, least) = two_sum(middle, low);
    let (high, middle) = two_sum(high, middle);
    let (hi, lo) = two_sum(high, middle + least);
    DoubleDouble { hi, lo }
}

impl Section {
    /// The section of these coefficients, b₀, b₁, b₂, a₁ and a₂.
    #[must_use]
    pub const fn given(coefficients: [f64; 5]) -> Self {
        Self(Held::Given(coefficients))
    }

    /// The section that is held so.
    #[must_use]
    pub const fn near(near: Near) -> Self {
        Self(Held::Near(near))
    }

    /// The section about the end of the band that its poles lie nearer to: as it is held, or, of given coefficients, about 0 Hz
    /// where a₁ is not above 0, each sum within 3u² of itself.
    #[must_use]
    pub fn about(&self) -> Near {
        let [b0, b1, b2, a1, a2] = match self.0 {
            Held::Near(near) => return near,
            Held::Given(given) => given,
        };
        let end = if a1 > 0.0 { End::Nyquist } else { End::Zero };
        let sigma = end.sigma();
        let sum = |a: f64, b: f64| {
            let (hi, lo) = two_sum(a, b);
            DoubleDouble { hi, lo }
        };
        let zero = DoubleDouble::from_f64(0.0);
        let first_order = self.is_first_order();
        let (numerator, denominator) = if first_order {
            (
                [DoubleDouble::from_f64(b0), sum(b1, sigma * b0), zero],
                [sum(a1, sigma), zero],
            )
        } else {
            (
                [
                    DoubleDouble::from_f64(b0),
                    sum(b1, 2.0 * sigma * b0),
                    sum_of_three(b0, sigma * b1, b2),
                ],
                [sum(a1, 2.0 * sigma), sum_of_three(1.0, sigma * a1, a2)],
            )
        };
        Near {
            end,
            first_order,
            numerator,
            denominator,
        }
    }

    /// b₀, b₁, b₂, a₁ and a₂ in double-double, each within some u² of the largest of its terms in [`Near`]; the given ones as they
    /// are.
    #[must_use]
    pub fn coefficients(&self) -> [DoubleDouble; 5] {
        let near = match self.0 {
            Held::Given(given) => return given.map(DoubleDouble::from_f64),
            Held::Near(near) => near,
        };
        let (end, one) = (near.end, DoubleDouble::from_f64(1.0));
        let ([b0, b1, b2], [a1, a2]) = (near.numerator, near.denominator);
        if near.first_order {
            let zero = DoubleDouble::from_f64(0.0);
            return [b0, b1 - end.times(b0), zero, a1 - end.times(one), zero];
        }
        [
            b0,
            b1 - end.times(b0).scaled(1),
            (b0 - end.times(b1)) + b2,
            a1 - end.times(one).scaled(1),
            (one - end.times(a1)) + a2,
        ]
    }

    /// Whether the section is of the first order: b₂ = a₂ = 0.
    #[must_use]
    pub fn is_first_order(&self) -> bool {
        match self.0 {
            Held::Given([_, _, b2, _, a2]) => b2 == 0.0 && a2 == 0.0,
            Held::Near(near) => near.first_order,
        }
    }

    /// Whether the section's poles lie inside the unit circle: |a₁| < 1 for a first-order one, and
    /// |a₂| < 1 and |a₁| < 1 + a₂ for a second-order one, each comparison exact for given coefficients.
    #[must_use]
    pub fn is_stable(&self) -> bool {
        let near = match self.0 {
            Held::Given([_, _, _, a1, a2]) => {
                let size = a1.abs();
                return if self.is_first_order() {
                    size < 1.0
                } else if size >= 0.5 {
                    // Of a₁ up to 2 in size the difference is exact, and of a larger one no less than 1.
                    a2.abs() < 1.0 && size - 1.0 < a2
                } else {
                    // Of a₂ up to −1/2 the sum is exact, and of a larger one no less than 1/2.
                    a2.abs() < 1.0 && size < 1.0 + a2
                };
            }
            Held::Near(near) => near,
        };
        let [a1, a2] = near.denominator;
        let a1 = near.end.times(a1);
        if near.first_order {
            // The pole σ(1 − σα₁).
            return a1.hi > 0.0 && (DoubleDouble::from_f64(2.0) - a1).hi > 0.0;
        }
        // The denominator at this end and at the other, and 1 − a₂.
        let other = (DoubleDouble::from_f64(4.0) - a1.scaled(1)) + a2;
        a2.hi > 0.0 && other.hi > 0.0 && (a1 - a2).hi > 0.0
    }

    /// What the past gives to the output, H less b₀: with `near` the section about an end, ε = β₂ − α₂β₀, and e₁ = b₁ − a₁b₀ and
    /// e₂ = b₂ − a₂b₀, so that H = b₀ + (e₁w + ε)/(w² + α₁w + α₂), or b₀ + e₁/(w + α₁) of the first order, e₂ = 0 then. These are
    /// β₁ − α₁β₀ and ε − σe₁, or of given coefficients so large that β₁ passes binary64's numbers, what they are of these.
    fn less_through(&self, near: &Near) -> (DoubleDouble, [DoubleDouble; 2]) {
        let ([b0, b1, b2], [a1, a2]) = (near.numerator, near.denominator);
        let zero = DoubleDouble::from_f64(0.0);
        if let (Held::Given(given), false) = (self.0, b1.hi.is_finite() && b2.hi.is_finite()) {
            let [b0, b1, b2, a1, a2] = given.map(DoubleDouble::from_f64);
            let (e1, e2) = (b1 - a1 * b0, b2 - a2 * b0);
            return (e2 + near.end.times(e1), [e1, e2]);
        }
        let e1 = b1 - a1 * b0;
        if near.first_order {
            return (zero, [e1, zero]);
        }
        let rest = b2 - a2 * b0;
        (rest, [e1, rest - near.end.times(e1)])
    }

    /// Whether each coefficient is finite.
    fn is_finite(&self) -> bool {
        match self.0 {
            Held::Given(given) => given.iter().all(|c| c.is_finite()),
            Held::Near(near) => near
                .numerator
                .iter()
                .chain(&near.denominator)
                .all(|c| c.hi.is_finite() && c.lo.is_finite()),
        }
    }

    /// The section's response at t = `turns` cycles per sample, in double-double, with a bound of
    /// its error and a bound of its size.
    ///
    /// With S = sin² πt about 0 Hz, or cos² πt about the Nyquist frequency, the denominator over z is
    ///
    /// σ(α₂ − 2pS) + jq sin 2πt, p = 1 + a₂ = 2 − σα₁ + α₂ and q = 1 − a₂ = σα₁ − α₂,
    ///
    /// and the numerator over z the same of β₂, 2β₀ − σβ₁ + β₂ and σβ₁ − β₂. Of the first order, both over e^(jπt) are
    /// α₁ cos πt + j(2 − α₁) sin πt about 0 Hz and (2 + α₁) cos πt − jα₁ sin πt about the Nyquist frequency, and the same of β₁ and
    /// 2β₀ for 2. So nothing cancels but where the response itself is small or resonates. The sines and the cosines, of
    /// exact arguments, are within 71u² of themselves; a sum is within 3u² of itself and a product within 5u². So a real part
    /// is within 160u² of 2|p|S, 6u²S of the terms of p, and 6u² of α₂, and an imaginary one within 70u² of itself and 4u² of α₂;
    /// those of the first order within 90u² of their terms. With eₙ and e the sums of both parts' bounds, the quotient,
    /// itself within 40u² of its own value, lies within (eₙ + |Ĥ|e)/(|D̂| − e) + 40u²|Ĥ| of H, |Ĥ|
    /// and |D̂| taken from the computed parts. The bound is +∞ where e is not below |D̂|.
    #[must_use]
    pub fn response_dd(&self, turns: f64) -> ((DoubleDouble, DoubleDouble), f64, f64) {
        let near = self.about();
        let (cosine, sine) = cos_sin_2pi_dd(DoubleDouble::from_f64(0.5 * turns));
        let ([b0, b1, b2], [a1, a2]) = (near.numerator, near.denominator);
        let one = DoubleDouble::from_f64(1.0);
        let (above, below) = if near.first_order {
            (near.first(b0, b1, cosine, sine), near.first(one, a1, cosine, sine))
        } else {
            let double = cos_sin_2pi_dd(DoubleDouble::from_f64(turns)).1;
            let square = match near.end {
                End::Zero => sine * sine,
                End::Nyquist => cosine * cosine,
            };
            (
                near.second([b0, b1, b2], square, double),
                near.second([one, a1, a2], square, double),
            )
        };
        // Both over the power of 2 of the denominator's larger part, exactly, as its square may lie below binary64's numbers
        // where the poles are near the end.
        let place = -exponent(below.0.0.hi.abs().max(below.0.1.hi.abs()));
        let over = |((re, im), error): Part| {
            let error = DoubleDouble::from_f64(error).scaled(place).hi;
            ((re.scaled(place), im.scaled(place)), error)
        };
        let ((n_re, n_im), numerator_error) = over(above);
        let ((d_re, d_im), denominator_error) = over(below);
        let square = d_re * d_re + d_im * d_im;
        let re = (n_re * d_re + n_im * d_im) / square;
        let im = (n_im * d_re - n_re * d_im) / square;
        let magnitude = re.hi.abs() + im.hi.abs();
        let least = square.hi.sqrt() * (1.0 - f64::EPSILON);
        let bound = if denominator_error < least {
            (numerator_error + magnitude * denominator_error) / (least - denominator_error) + 40.0 * U2 * magnitude
        } else {
            f64::INFINITY
        };
        ((re, im), bound * 1.01, magnitude + bound)
    }

    /// [`Section::response_dd`] rounded once a part.
    #[must_use]
    pub fn response(&self, turns: f64) -> (f64, f64) {
        let ((re, im), _, _) = self.response_dd(turns);
        (re.to_f64() + 0.0, im.to_f64() + 0.0)
    }
}

/// The exponent of a binary64 as its bits have it, that of 0 and of the subnormal numbers being −1023.
fn exponent(x: f64) -> i32 {
    i32::try_from((x.to_bits() >> 52) & 0x7FF).expect("an exponent of 11 bits") - 1023
}

/// A part of a response in double-double, and a bound of its error.
type Part = ((DoubleDouble, DoubleDouble), f64);

impl Near {
    /// c₀w² + c₁w + c₂ over z, as [`Section::response_dd`] tells.
    fn second(&self, [c0, c1, c2]: [DoubleDouble; 3], square: DoubleDouble, sine: DoubleDouble) -> Part {
        let c1 = self.end.times(c1);
        let sum = (c0.scaled(1) - c1) + c2;
        let taken = (sum * square).scaled(1);
        let real = c2 - taken;
        let imaginary = (c1 - c2) * sine;
        let terms = (2.0 * c0.hi.abs() + c1.hi.abs()) * square.hi;
        let error = 160.0 * taken.hi.abs() + 6.0 * terms + 10.0 * c2.hi.abs() + 70.0 * imaginary.hi.abs();
        ((self.end.times(real), imaginary), error * U2)
    }

    /// c₀w + c₁ over e^(jπt), likewise.
    fn first(&self, c0: DoubleDouble, c1: DoubleDouble, cosine: DoubleDouble, sine: DoubleDouble) -> Part {
        let twice = c0.scaled(1);
        let (real, imaginary) = match self.end {
            End::Zero => (c1 * cosine, (twice - c1) * sine),
            End::Nyquist => ((twice + c1) * cosine, -(c1 * sine)),
        };
        let terms = (twice.hi.abs() + c1.hi.abs()) * (cosine.hi.abs() + sine.hi.abs());
        ((real, imaginary), 90.0 * U2 * terms)
    }
}

/// The structure in which a plan runs its sections, each written with the coefficients that
/// [`Structure::coefficients`] takes from the section's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Structure {
    /// Direct form I: y = b₀x + b₁x₁ + b₂x₂ − a₁y₁ − a₂y₂, its states the last two inputs and the last
    /// two outputs.
    DirectI,
    /// Transposed direct form II, whose states are what the past samples give to the next output and to
    /// the one after it: y = b₀x + s₁, s₁ ← b₁x − a₁y + s₂, s₂ ← b₂x − a₂y. The output stands here in
    /// the states' sums as b₀x + s₁: s₁ ← e₁x − a₁s₁ + s₂ and s₂ ← e₂x − a₂s₁, with e₁ = b₁ − a₁b₀ and
    /// e₂ = b₂ − a₂b₀, so that no rounding of an output enters the recursion.
    TransposedII,
    /// The state-variable filter of trapezoidal integration (Zavalishin's TPT, after Simper), whose
    /// parameters move without breaking its stability, its integrators' states each moved by what the
    /// sample adds to them: with v = x − s₂, s₁ ← s₁ − ds₁ + hv, s₂ ← s₂ + qs₁ + pv, and
    /// y = b₀x + n₁s₁ + n₂s₂, every s₁ and s₂ on the right the former one. In a first-order section
    /// q = p = n₂ = 0, and s₂ stays 0.
    StateVariable,
}

/// How many coefficients a structure takes of a section at most.
pub const COEFFICIENTS: usize = 7;

impl Structure {
    /// The coefficients by which the structure realizes a section, in double-double, 0 in the places left:
    /// b₀, b₁, b₂, a₁ and a₂ in direct form I; b₀, e₁, e₂, a₁ and a₂ in the
    /// transposed direct form II; and b₀, n₁, n₂, h, q, p and d in the state-variable structure, not
    /// finite where the section's poles lie on or beyond the unit circle.
    ///
    /// With g = tan πf₀ and k = 1/Q, Simper's c₁ = 1/(1 + g(g + k)), c₂ = gc₁ and c₃ = gc₂ are
    /// (1 − a₁ + a₂)/4, √(c₁c₃) and (1 + a₁ + a₂)/4 by the bilinear map, all above 0 inside the triangle
    /// of stability. His v₁ = c₁s₁ + c₂v and v₂ = s₂ + c₂s₁ + c₃v, s₁ ← 2v₁ − s₁ and s₂ ← 2v₂ − s₂ are
    /// the moves above with h = q = 2c₂, p = 2c₃ and d = 2(1 − c₁) = (3 + a₁ − a₂)/2. The response from x
    /// to y less b₀, (e₁z⁻¹ + e₂z⁻²)/(1 + a₁z⁻¹ + a₂z⁻²), gives the output's: at z⁻¹ → 0 its first term,
    /// hn₁ + pn₂ = e₁, and at z = 1, where s₁ rests at 0 and s₂ at x, n₂ = (e₁ + e₂)/(1 + a₁ + a₂), so
    /// that n₂ = (e₁ + e₂)/(2p) and n₁ = (e₁ − e₂)/(2h). A first-order section moves its one state by
    /// (1 + a₁)(x − s₁): d = h = 1 + a₁ and n₁ = e₁/(1 + a₁).
    ///
    /// All of them come from the section about the end of the band that its poles lie nearer to ([`Near`]), in which what is small
    /// there is not the difference of what is not: e₁ = β₁ − α₁β₀, and with ε = β₂ − α₂β₀, e₂ = ε − σe₁; about 0 Hz
    /// 1 + a₁ + a₂ = α₂, 1 − a₁ + a₂ = 4 − 2α₁ + α₂ and d = α₁ − α₂/2, and about the Nyquist frequency these are 4 + 2α₁ + α₂,
    /// α₂ and 2 − α₂/2.
    #[must_use]
    pub fn realize(self, section: &Section) -> [DoubleDouble; COEFFICIENTS] {
        let zero = DoubleDouble::from_f64(0.0);
        let [b0, b1, b2, a1, a2] = section.coefficients();
        if self == Self::DirectI {
            return [b0, b1, b2, a1, a2, zero, zero];
        }
        let near = section.about();
        let (sums, [e1, e2]) = section.less_through(&near);
        if self == Self::TransposedII {
            return [b0, e1, e2, a1, a2, zero, zero];
        }
        let ([d1, d2], two) = (near.denominator, DoubleDouble::from_f64(2.0));
        if near.first_order {
            let move_by = match near.end {
                End::Zero => d1,
                End::Nyquist => two + d1,
            };
            return [b0, e1 / move_by, zero, move_by, zero, zero, move_by];
        }
        // 4c₁ and 4c₃; h = 2√(c₁c₃) is half the root of their product.
        let other = (DoubleDouble::from_f64(4.0) - near.end.times(d1).scaled(1)) + d2;
        let (high, low, d) = match near.end {
            End::Zero => (other, d2, d1 - d2.scaled(-1)),
            End::Nyquist => (d2, other, two - d2.scaled(-1)),
        };
        let h = (high * low).sqrt().scaled(-1);
        // e₁ − e₂ and e₁ + e₂.
        let (less, more) = match near.end {
            End::Zero => (e1.scaled(1) - sums, sums),
            End::Nyquist => (-sums, e1.scaled(1) + sums),
        };
        [b0, less / h.scaled(1), more / low, h, h, low.scaled(-1), d]
    }

    /// The same rounded once each, by which the structure's own recursion runs.
    #[must_use]
    pub fn coefficients(self, section: &Section) -> [f64; COEFFICIENTS] {
        self.realize(section).map(|c| c.to_f64() + 0.0)
    }
}

/// A plan of sections in one structure, read-only, which every channel that runs it shares.
#[derive(Debug)]
pub struct Plan {
    /// Another one for each plan that is made, by which a filter tells whether the states in which it runs are of this
    /// one.
    number: u64,
    sections: Vec<Section>,
    structure: Structure,
    coefficients: Vec<[f64; COEFFICIENTS]>,
    /// The sections that leave their second state as it is: those of the first order in the state-variable structure.
    leaving: Vec<usize>,
    /// The sections in blocks of samples; none where one of them does not run so.
    blocks: Option<Blocks>,
    /// Their numbers for the kernels, two samples at a time.
    pairs: Vec<[f64; arch::ROWS]>,
    /// The sections side by side, laid out for the level's kernels where it has them, of one signal, of two and of
    /// four, each for as many samples as serve and for fewer.
    lanes: [[Option<arch::Lanes>; 2]; 3],
    /// The level's kernel of a section by itself, where it has one.
    eights: Option<arch::Eights>,
    level: Level,
}

/// How many plans have been made.
static PLANS: AtomicU64 = AtomicU64::new(0);

/// Two plans are the same where they run the same sections in the same structure at the same level.
impl PartialEq for Plan {
    fn eq(&self, other: &Self) -> bool {
        self.sections == other.sections && self.structure == other.structure && self.level == other.level
    }
}

impl Plan {
    /// The plan of these sections, in their order, in `structure`, for the level that this processor
    /// runs best.
    ///
    /// # Errors
    ///
    /// [`Error::Coefficient`] where a coefficient is not finite, a section's or one that the direct
    /// forms take from it; [`Error::Unstable`] where the state-variable structure is asked of a section
    /// whose poles do not lie inside the unit circle, or whose coefficients for it are not finite;
    /// [`Error::Memory`] where its memory cannot be had.
    pub fn new(sections: &[Section], structure: Structure) -> Result<Self, Error> {
        let mut kept = Vec::new();
        kept.try_reserve_exact(sections.len())?;
        kept.extend_from_slice(sections);
        let mut coefficients = Vec::new();
        coefficients.try_reserve_exact(sections.len())?;
        let leaves = |section: &Section| structure == Structure::StateVariable && section.is_first_order();
        let mut leaving = Vec::new();
        leaving.try_reserve_exact(sections.iter().filter(|section| leaves(section)).count())?;
        for (index, section) in sections.iter().enumerate() {
            if !section.is_finite() {
                return Err(Error::Coefficient);
            }
            if structure == Structure::StateVariable && !section.is_stable() {
                return Err(Error::Unstable);
            }
            let taken = structure.coefficients(section);
            if !taken.iter().all(|c| c.is_finite()) {
                return Err(match structure {
                    Structure::StateVariable => Error::Unstable,
                    _ => Error::Coefficient,
                });
            }
            coefficients.push(taken);
            if leaves(section) {
                leaving.push(index);
            }
        }
        let (blocks, pairs) = Blocks::new(structure, &kept)?.unzip();
        let plan = Self {
            // Two plans may be made at a time, whose numbers need no order.
            number: PLANS.fetch_add(1, Ordering::Relaxed),
            blocks,
            pairs: pairs.unwrap_or_default(),
            sections: kept,
            structure,
            coefficients,
            leaving,
            lanes: [const { [None, None] }; 3],
            eights: None,
            level: Level::PORTABLE,
        };
        plan.at(Level::best())
    }

    /// The plan of the same sections for another level of instruction set, whose filters keep the same bounds of error.
    ///
    /// # Errors
    ///
    /// [`Error::Memory`] where its memory cannot be had.
    pub fn at(mut self, level: Level) -> Result<Self, Error> {
        for (lanes, signals) in self.lanes.iter_mut().zip([1, 2, 4]) {
            *lanes = arch::Lanes::new(level, signals, &self.pairs)?;
        }
        self.eights = level.set().eights();
        self.level = level;
        Ok(self)
    }

    /// The level of instruction set that the plan is for.
    #[must_use]
    pub fn level(&self) -> Level {
        self.level
    }

    /// The states of a section that its structure's recursion takes, but for those that only hold past inputs.
    fn ruled(&self) -> Range<usize> {
        match self.structure {
            Structure::DirectI => 2..4,
            Structure::TransposedII | Structure::StateVariable => 0..2,
        }
    }

    /// The sections, in their order.
    #[must_use]
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// The structure.
    #[must_use]
    pub fn structure(&self) -> Structure {
        self.structure
    }

    /// The coefficients by which the structure realizes each section, as [`Structure::coefficients`]
    /// gives them.
    #[must_use]
    pub fn coefficients(&self) -> &[[f64; COEFFICIENTS]] {
        &self.coefficients
    }

    /// The response of the plan's sections at t = `turns` cycles per sample, their product in
    /// double-double, rounded once a part: each part within u of itself and
    /// [`Plan::response_bound`] of its value; 1 with no section.
    #[must_use]
    pub fn response(&self, turns: f64) -> (f64, f64) {
        let ((re, im), _) = self.response_dd(turns);
        (re.to_f64() + 0.0, im.to_f64() + 0.0)
    }

    /// The bound of [`Plan::response`]'s error beyond the rounding of its parts: with each section's
    /// response within eⱼ of its value and Mⱼ at least its size, the product lies within
    /// Σⱼ eⱼ Π_(i≠j)(Mᵢ + eᵢ) of the exact one, and each of the products of double-doubles rounds
    /// within 20u² of Π(Mᵢ + eᵢ); computed in binary64 and raised by 2⁻⁴⁰ of itself for its own
    /// roundings.
    #[must_use]
    pub fn response_bound(&self, turns: f64) -> f64 {
        self.response_dd(turns).1
    }

    /// The product of the sections' responses in double-double, and its bound.
    fn response_dd(&self, turns: f64) -> ((DoubleDouble, DoubleDouble), f64) {
        let mut product = (DoubleDouble::from_f64(1.0), DoubleDouble::from_f64(0.0));
        let (mut bound, mut size) = (0.0_f64, 1.0_f64);
        for section in &self.sections {
            let ((re, im), error, most) = section.response_dd(turns);
            product = (product.0 * re - product.1 * im, product.0 * im + product.1 * re);
            bound = bound.mul_add(most, error * size);
            size *= most;
        }
        let count = mutos_math::dd::exact_f64(u64::try_from(self.sections.len()).unwrap_or(0));
        let bound = (20.0 * U2 * count).mul_add(size, bound) * (1.0 + f64::from_bits((1023 - 40) << 52));
        (product, bound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arch::fewest_in_lanes;

    #[test]
    fn the_kernels_serve_as_many_sections_and_signals_as_take_less_time_so() {
        for level in Level::available() {
            for count in 1..=20 {
                let sections = vec![design::cookbook(design::Kind::Peaking, 0.1, 1.0, 6.0).expect("a design"); count];
                let plan = Plan::new(&sections, Structure::StateVariable).expect("a plan");
                let plan = plan.at(level).expect("the plan at a level");
                for ([most, fewer], signals) in plan.lanes.iter().zip([1, 2, 4]) {
                    let fewest = fewest_in_lanes(level, signals);
                    let what = format!("{count} sections of {signals} signals at {}", level.name());
                    assert_eq!(most.is_some(), fewest.is_some_and(|fewest| count >= fewest), "{what}");
                    let least = [most, fewer].into_iter().flatten().map(arch::Lanes::fewest).min();
                    assert!(
                        least.is_none_or(|least| least <= 32),
                        "{what}: blocks of {least:?} samples"
                    );
                    for lanes in [most, fewer].into_iter().flatten() {
                        assert!(lanes.fewest() <= 64, "{what}: blocks of {} samples", lanes.fewest());
                        let end = lanes.groups().fold(0, |end, group| {
                            assert_eq!(group.start, end, "{what}: one after another");
                            group.end
                        });
                        assert_eq!(lanes.count(), end, "{what}");
                        // Fewer are left than any kernel takes.
                        let left = count - end;
                        assert!(
                            fewest.is_some_and(|fewest| left < fewest),
                            "{what}: {left} sections without a kernel"
                        );
                    }
                }
            }
        }
    }
}
