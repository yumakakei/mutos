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
//! b₂ = a₂ = 0. A plan holds its sections as they are given, and the coefficients by which its
//! structure realizes each, computed from it in double-double and rounded once.

use std::collections::TryReserveError;
use std::fmt;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::arch::{self, Choice as _};
use crate::level::Level;
use mutos_math::dd::DoubleDouble;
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

/// A second-order section, (b₀ + b₁z⁻¹ + b₂z⁻²)/(1 + a₁z⁻¹ + a₂z⁻²); with b₂ = a₂ = 0 a first-order
/// one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// b₀.
    pub b0: f64,
    /// b₁.
    pub b1: f64,
    /// b₂.
    pub b2: f64,
    /// a₁.
    pub a1: f64,
    /// a₂.
    pub a2: f64,
}

impl Section {
    /// Whether the section is of the first order: b₂ = a₂ = 0.
    #[must_use]
    pub fn is_first_order(&self) -> bool {
        self.b2 == 0.0 && self.a2 == 0.0
    }

    /// Whether the section's poles lie inside the unit circle: |a₁| < 1 for a first-order one, and
    /// |a₂| < 1 and |a₁| < 1 + a₂ for a second-order one, each comparison exact.
    #[must_use]
    pub fn is_stable(&self) -> bool {
        if self.is_first_order() {
            self.a1.abs() < 1.0
        } else {
            self.a2.abs() < 1.0 && self.a1.abs() < 1.0 + self.a2 && self.a1.abs() - 1.0 < self.a2
        }
    }

    /// The section's response at t = `turns` cycles per sample, in double-double, with a bound of
    /// its error and a bound of its size. z⁻¹ and z⁻² are the cosine and sine of t and of 2t, exact
    /// arguments, within 71u² and 51u² of themselves; the numerator and the denominator are within
    /// eₙ = 80u²(|b₀| + |b₁| + |b₂|) and e = 80u²(1 + |a₁| + |a₂|) of theirs, so that the quotient,
    /// itself within 40u² of its own value, lies within (eₙ + |Ĥ|e)/(|D̂| − e) + 40u²|Ĥ| of H, |Ĥ|
    /// and |D̂| taken from the computed parts. The bound is +∞ where e is not below |D̂|.
    #[must_use]
    pub fn response_dd(&self, turns: f64) -> ((DoubleDouble, DoubleDouble), f64, f64) {
        let one = DoubleDouble::from_f64(1.0);
        let (c1, s1) = cos_sin_2pi_dd(DoubleDouble::from_f64(turns));
        let (c2, s2) = cos_sin_2pi_dd(DoubleDouble::from_f64(2.0 * turns));
        // z⁻ᵏ = cos 2πkt − i sin 2πkt.
        let numerator = (
            DoubleDouble::from_f64(self.b0) + c1.mul_f64(self.b1) + c2.mul_f64(self.b2),
            -(s1.mul_f64(self.b1) + s2.mul_f64(self.b2)),
        );
        let denominator = (
            one + c1.mul_f64(self.a1) + c2.mul_f64(self.a2),
            -(s1.mul_f64(self.a1) + s2.mul_f64(self.a2)),
        );
        let size = denominator.0 * denominator.0 + denominator.1 * denominator.1;
        let re = (numerator.0 * denominator.0 + numerator.1 * denominator.1) / size;
        let im = (numerator.1 * denominator.0 - numerator.0 * denominator.1) / size;
        let magnitude = re.hi.abs() + im.hi.abs();
        let below = size.hi.sqrt() * (1.0 - f64::EPSILON);
        let numerator_error = 80.0 * U2 * (self.b0.abs() + self.b1.abs() + self.b2.abs());
        let denominator_error = 80.0 * U2 * (1.0 + self.a1.abs() + self.a2.abs());
        let bound = if denominator_error < below {
            (numerator_error + magnitude * denominator_error) / (below - denominator_error) + 40.0 * U2 * magnitude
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
    /// The coefficients by which the structure realizes a section, in double-double and rounded once
    /// each, 0 in the places left: b₀, b₁, b₂, a₁ and a₂ in direct form I; b₀, e₁, e₂, a₁ and a₂ in the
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
    #[must_use]
    pub fn coefficients(self, section: &Section) -> [f64; COEFFICIENTS] {
        let &Section { b0, b1, b2, a1, a2 } = section;
        let one = DoubleDouble::from_f64(1.0);
        let [c1, c2, d1, d2] = [b1, b2, a1, a2].map(DoubleDouble::from_f64);
        let (e1, e2) = (c1 - d1.mul_f64(b0), c2 - d2.mul_f64(b0));
        match self {
            Self::DirectI => [b0, b1, b2, a1, a2, 0.0, 0.0],
            Self::TransposedII => [b0, e1.to_f64(), e2.to_f64(), a1, a2, 0.0, 0.0],
            Self::StateVariable if section.is_first_order() => {
                let move_by = one + d1;
                [
                    b0,
                    (e1 / move_by).to_f64(),
                    0.0,
                    move_by.to_f64(),
                    0.0,
                    0.0,
                    move_by.to_f64(),
                ]
            }
            Self::StateVariable => {
                // 4c₁ and 4c₃; h = 2√(c₁c₃) is half the root of their product.
                let (high, low) = (one - d1 + d2, one + d1 + d2);
                let h = (high * low).sqrt().scaled(-1);
                let n1 = (e1 - e2) / h.scaled(1);
                let d = (DoubleDouble::from_f64(3.0) + d1 - d2).scaled(-1);
                let h = h.to_f64();
                [
                    b0,
                    n1.to_f64(),
                    ((e1 + e2) / low).to_f64(),
                    h,
                    h,
                    low.scaled(-1).to_f64(),
                    d.to_f64(),
                ]
            }
        }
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
            if ![section.b0, section.b1, section.b2, section.a1, section.a2]
                .iter()
                .all(|c| c.is_finite())
            {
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
        let (blocks, pairs) = Blocks::new(structure, &kept, &coefficients)?.unzip();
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
    /// [`Plan::response_bound`] of its value; 1 with no section. The structures but direct form I
    /// realize the sections through coefficients rounded from theirs, which this does not take.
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
