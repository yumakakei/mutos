// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Second-order sections designed by the bilinear transform, as the formulas of Bristow-Johnson's
//! Audio EQ Cookbook give them (docs/ALGORITHMS.md §2.3), in double-double.

use mutos_math::dd::{DoubleDouble, LOG2_10};
use mutos_math::elementary::{cos_sin_2pi_dd, exp2_dd, exp2m1_dd};

use super::{End, Error, Near, Section};

/// The kinds of the cookbook's sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A lowpass: (1 − cos ω₀)/2, 1 − cos ω₀, (1 − cos ω₀)/2 over the poles.
    Lowpass,
    /// A highpass: (1 + cos ω₀)/2, −(1 + cos ω₀), (1 + cos ω₀)/2.
    Highpass,
    /// A bandpass of 0 dB at its peak: α, 0, −α.
    Bandpass,
    /// A notch: 1, −2 cos ω₀, 1.
    Notch,
    /// An allpass: 1 − α, −2 cos ω₀, 1 + α.
    Allpass,
    /// A peaking filter of gain A² at ω₀: 1 + αA, −2 cos ω₀, 1 − αA over 1 + α/A, −2 cos ω₀,
    /// 1 − α/A.
    Peaking,
    /// A low shelf of gain A² below ω₀.
    LowShelf,
    /// A high shelf of gain A² above ω₀.
    HighShelf,
}

/// The cookbook's section of `kind` at f₀ = `frequency` cycles per sample, in (0, 1/2), of quality
/// Q = `quality` above 0, and of `gain` decibels for the peaking filter and the shelves (the others
/// take none), with ω₀ = 2πf₀, α = sin ω₀/(2Q) and A = 10^(gain/40).
///
/// It is held about 0 Hz where f₀ is below 1/4, and else about the Nyquist frequency ([`Near`]), and its coefficients come from
/// κ = 1 − σ cos ω₀, 2 sin²(ω₀/2) or 2 cos²(ω₀/2), by sums that cancel nowhere: the cookbook's poles, for one, have
/// a₀ = 1 + α, α₁ = 2σ(κ + α)/a₀ and α₂ = 2κ/a₀. Only the allpass's β₁ = 2σ(κ − α)/a₀ is a difference.
///
/// The sines and the cosines are within 71u² of themselves, and A and √A, through [`exp2_dd`], within (17 + 3.6|x|)u²,
/// x = gain·log₂ 10/40. Each coefficient comes from a few tens of operations, each within 11u² of its result, and is within
/// (420 + 10|x|)u² of itself, at most 2⁻⁹² of it, or that of the allpass's β₁ within as much of 2(κ + α)/a₀. That holds
/// however near f₀ lies to 0 or to 1/2, as far as κ, about half the square of ω₀, holds its digits in binary64's normal numbers,
/// from f₀ = 2⁻⁴⁵⁰ on.
///
/// # Errors
///
/// [`Error::Frequency`] unless f₀ lies in (0, 1/2), [`Error::Quality`] unless Q is finite and above
/// 0, [`Error::Gain`] where the gain is not finite, and [`Error::Coefficient`] where a coefficient
/// would not be finite, as from a gain of thousands of decibels.
pub fn cookbook(kind: Kind, frequency: f64, quality: f64, gain: f64) -> Result<Section, Error> {
    if !(frequency > 0.0 && frequency < 0.5) {
        return Err(Error::Frequency);
    }
    if !(quality > 0.0 && quality.is_finite()) {
        return Err(Error::Quality);
    }
    let gained = matches!(kind, Kind::Peaking | Kind::LowShelf | Kind::HighShelf);
    if gained && !gain.is_finite() {
        return Err(Error::Gain);
    }
    let (zero, one) = (DoubleDouble::from_f64(0.0), DoubleDouble::from_f64(1.0));
    let end = nearer(frequency);
    let sine = cos_sin_2pi_dd(DoubleDouble::from_f64(frequency)).1;
    let (half_cosine, half_sine) = cos_sin_2pi_dd(DoubleDouble::from_f64(0.5 * frequency));
    // 1 − cos ω₀ and 1 + cos ω₀, of which κ is the one that is small near the end, and `other` the other.
    let below = (half_sine * half_sine).scaled(1);
    let above = (half_cosine * half_cosine).scaled(1);
    let (kappa, other) = match end {
        End::Zero => (below, above),
        End::Nyquist => (above, below),
    };
    let alpha = sine.div_f64(2.0 * quality);
    // 2σx.
    let middle = |x: DoubleDouble| end.times(x).scaled(1);
    // β₀, β₁ and β₂ of 1 + x, −2 cos ω₀ and 1 − x.
    let about = |x: DoubleDouble| [one + x, middle(kappa + x), kappa.scaled(1)];
    let (numerator, denominator) = match kind {
        // (1 − cos ω₀)/2 times (z + 1)², and (1 + cos ω₀)/2 times (z − 1)².
        Kind::Lowpass => (square(End::Nyquist, end, below.scaled(-1)), about(alpha)),
        Kind::Highpass => (square(End::Zero, end, above.scaled(-1)), about(alpha)),
        Kind::Bandpass => ([alpha, middle(alpha), zero], about(alpha)),
        Kind::Notch => (about(zero), about(alpha)),
        Kind::Allpass => (about(-alpha), about(alpha)),
        Kind::Peaking | Kind::LowShelf | Kind::HighShelf => {
            let exponent = LOG2_10.mul_f64(gain);
            let amplitude = exp2_dd(exponent.div_f64(40.0));
            if kind == Kind::Peaking {
                (about(alpha * amplitude), about(alpha / amplitude))
            } else {
                // Of the two shelves, the one that raises what is at this end has the first of these over the second one, times
                // A, and the other one the second over the first. The cookbook's (A + 1) ∓ (A − 1) cos ω₀ are A(1 ± σ cos ω₀) +
                // (1 ∓ σ cos ω₀).
                let slope = (exp2_dd(exponent.div_f64(80.0)) * alpha).scaled(1);
                let raised = [
                    other + amplitude * kappa + slope,
                    middle((amplitude * kappa).scaled(1) + slope),
                    (amplitude * kappa).scaled(2),
                ];
                let level = [
                    amplitude * other + kappa + slope,
                    middle(kappa.scaled(1) + slope),
                    kappa.scaled(2),
                ];
                if (kind == Kind::LowShelf) == (end == End::Zero) {
                    (raised.map(|c| c * amplitude), level)
                } else {
                    (level.map(|c| c * amplitude), raised)
                }
            }
        }
    };
    let [a0, a1, a2] = denominator;
    held(end, numerator.map(|c| c / a0), [a1 / a0, a2 / a0]).ok_or(Error::Coefficient)
}

/// The end of the band that a frequency in cycles per sample is nearer to.
fn nearer(frequency: f64) -> End {
    if frequency < 0.25 { End::Zero } else { End::Nyquist }
}

/// β₀, β₁ and β₂ about `end` of c(z − ρ)², ρ the z of `root`.
fn square(root: End, end: End, c: DoubleDouble) -> [DoubleDouble; 3] {
    let zero = DoubleDouble::from_f64(0.0);
    if root == end {
        return [c, zero, zero];
    }
    // c(w + 2σ)².
    [c, end.times(c).scaled(2), c.scaled(2)]
}

/// The second-order section of these coefficients about `end`, where each is finite.
fn held(end: End, numerator: [DoubleDouble; 3], denominator: [DoubleDouble; 2]) -> Option<Section> {
    let section = Section::near(Near {
        end,
        first_order: false,
        numerator,
        denominator,
    });
    section.is_finite().then_some(section)
}

/// The kinds of the matched sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matched {
    /// A lowpass of quality Q: 1 at 0 Hz and Q at f₀, as the analog ω₀²/(s² + sω₀/Q + ω₀²).
    Lowpass,
    /// A highpass: a double zero at 0 Hz and Q at f₀, as the analog s²/(s² + sω₀/Q + ω₀²).
    Highpass,
    /// A bandpass: a zero at 0 Hz and its peak of 1 at f₀, as the analog (sω₀/Q)/(s² + sω₀/Q + ω₀²).
    Bandpass,
    /// A peaking filter: 1 at 0 Hz and its extremum G at f₀, as the analog
    /// (s² + sω₀√G/Q + ω₀²)/(s² + sω₀/(√G Q) + ω₀²).
    Peaking,
}

/// A matched section and a bound of each coefficient's error: β₀, β₁, β₂, α₁ and α₂ ([`Near`]) each within its bound of its
/// exact value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounded {
    /// The section.
    pub section: Section,
    /// The bounds of β₀, β₁, β₂, α₁ and α₂.
    pub bounds: [f64; 5],
}

/// u² = 2⁻¹⁰⁶.
const U2: f64 = f64::from_bits((1023 - 106) << 52);

/// A double-double with a bound of its error, carried through each operation by the operation's
/// own bound and the first and second orders of its operands' (running error analysis, Higham
/// 2002, §3.3), every bound computed in binary64 and raised by 2⁻⁴⁰ of itself at each step.
#[derive(Clone, Copy, Debug)]
struct Tracked {
    value: DoubleDouble,
    error: f64,
}

/// 1 + 2⁻⁴⁰, by which each bound is raised for its own roundings.
const RAISE: f64 = 1.0 + 1.0 / 1_099_511_627_776.0;

impl Tracked {
    fn exact(value: DoubleDouble) -> Self {
        Self { value, error: 0.0 }
    }

    fn of(value: DoubleDouble, error: f64) -> Self {
        Self { value, error }
    }

    fn size(self) -> f64 {
        self.value.hi.abs() * (1.0 + f64::EPSILON)
    }

    fn add(self, other: Self) -> Self {
        let value = self.value + other.value;
        Self::of(value, (self.error + other.error + 3.1 * U2 * value.hi.abs()) * RAISE)
    }

    fn sub(self, other: Self) -> Self {
        self.add(Self::of(-other.value, other.error))
    }

    fn mul(self, other: Self) -> Self {
        let value = self.value * other.value;
        let error = self.size() * other.error
            + other.size() * self.error
            + self.error * other.error
            + 5.0 * U2 * value.hi.abs();
        Self::of(value, error * RAISE)
    }

    /// self/other, or +∞ in its bound where other's bound reaches its value.
    fn div(self, other: Self) -> Self {
        let value = self.value / other.value;
        let below = other.size() * (1.0 - 2.0 * f64::EPSILON) - other.error;
        let error = if below > 0.0 {
            (self.error + value.hi.abs() * other.error) / below + 11.0 * U2 * value.hi.abs()
        } else {
            f64::INFINITY
        };
        Self::of(value, error * RAISE)
    }

    /// √self, where self lies above its bound; where it may not, the root of its value and bound.
    fn sqrt(self) -> Self {
        let value = self.value.sqrt();
        let lowest = self.size() * (1.0 - 2.0 * f64::EPSILON) - self.error;
        let error = if lowest > 0.0 {
            self.error / (lowest.sqrt() + value.hi) + 6.0 * U2 * value.hi
        } else {
            (self.size() + self.error).sqrt() * (1.0 + f64::EPSILON)
        };
        Self::of(value, error * RAISE)
    }

    fn scaled(self, k: i32) -> Self {
        Self::of(self.value.scaled(k), self.error * mutos_math::dd::power_of_two(k))
    }

    fn neg(self) -> Self {
        Self::of(-self.value, self.error)
    }

    /// self/y for a binary64 y above 0.
    fn over(self, y: f64) -> Self {
        let value = self.value.div_f64(y);
        Self::of(value, (self.error / y + 3.0 * U2 * value.hi.abs()) * RAISE)
    }

    /// The square root of what the exact value has to be no less than 0 for: none where the value lies below 0 by more than its
    /// error, and as of 0 where it lies below by less.
    fn root(self) -> Option<Self> {
        if self.value.hi >= 0.0 {
            return Some(self.sqrt());
        }
        let below = self.size() - self.error;
        (below <= 0.0).then(|| Self::of(DoubleDouble::from_f64(0.0), (self.error * RAISE).sqrt() * RAISE))
    }
}

/// e^(−x) and 1 − e^(−x) for a tracked x ≥ 0: [`exp2_dd`] of −x log₂ e, within 17u² of itself, and [`exp2m1_dd`], within 61u²,
/// with the argument's 5u² and x's error times e^(−x).
fn decay(x: Tracked) -> (Tracked, Tracked) {
    let argument = -(x.value * mutos_math::dd::LOG2_E);
    let (value, rest) = (exp2_dd(argument), -exp2m1_dd(argument));
    let size = value.hi.abs() * (1.0 + f64::EPSILON);
    let moved = size * (x.error * 1.0001 + 5.0 * x.size() * 1.45 * U2);
    (
        Tracked::of(value, (moved + 17.0 * U2 * size) * RAISE),
        Tracked::of(rest, (moved + 61.0 * U2 * rest.hi.abs()) * RAISE),
    )
}

/// 1 − cos √y for a tracked y in [−4, 4], where it is 1 − cosh √(−y) below 0: Σ −(−y)ᵏ/(2k)! from k = 1 on, each term the one
/// before times −y/((2k − 1)(2k)) until it falls below 2⁻¹¹⁰ of the sum. The terms' magnitudes add up to twice the
/// sum's at most, and their 30-odd steps each round within 11u² of their values: the sum is within 700u² of itself. Its slope in y
/// is at most sinh 2/4 < 1 in size.
fn versine(y: Tracked) -> Tracked {
    let mut term = y.value.scaled(-1);
    let mut sum = term;
    for k in 2..40_u32 {
        term = (term * -y.value).div_f64(f64::from((2 * k - 1) * (2 * k)));
        sum = sum + term;
        if term.hi.abs() <= f64::from_bits((1023 - 110) << 52) * sum.hi.abs() {
            break;
        }
    }
    Tracked::of(sum, (y.error + 700.0 * U2 * sum.hi.abs()) * RAISE)
}

/// What a matched section's numerator comes from, about the end of the band that its poles lie nearer to.
struct Poles {
    /// α₁ and α₂.
    denominator: [Tracked; 2],
    /// The denominator at z = 1, 1 + a₁ + a₂.
    at_zero: Tracked,
    /// 1 − a₂.
    less: Tracked,
    /// ρ = r/φ₁ of the real part of the denominator over z at f₀, r = (1 + a₂) cos ω₀ + a₁.
    share: Tracked,
    /// Where ω₀ and qω₀ are 1 at most, F/(φ₁D) of the first one of [`small_rests`].
    rest: Option<Tracked>,
}

/// Where a series has fallen below this of its sum, the rest of it no longer reaches the double-double: 2⁻¹¹⁰.
const LEFT: f64 = f64::from_bits((1023 - 110) << 52);

/// Σ yᵏ n!/(2k + n)!, k from 1 on, for a tracked y of a size of 1 at most: each term is the one before times
/// y/((2k + n − 1)(2k + n)), and those after the last one add up to less than a fifth of it.
fn tail(y: Tracked, n: u32) -> Tracked {
    let by = |k: u32| f64::from((2 * k + n - 1) * (2 * k + n));
    let mut term = y.over(by(1));
    let mut sum = term;
    for k in 2..40 {
        term = term.mul(y).over(by(k));
        sum = sum.add(term);
        if term.size() <= LEFT * sum.size() {
            break;
        }
    }
    Tracked::of(sum.value, (sum.error + 0.2 * term.size()) * RAISE)
}

/// What is left of two small differences of the matched poles where their terms of the first order in ω₀² cancel, for
/// x² = (qω₀)² and w = ω₀², each 1 at most; with E = e^(−x) and y² = w − x²,
///
/// - F/(2Ew), about w/48, of F = (1 − a₂) sin(ω₀/2)/q − (1 + a₁ + a₂) = 2E((sinh x/q) sin(ω₀/2) − (cosh x − cos y));
/// - K, about 1/6, of the real part r = −2Ex²wK of the denominator over z at f₀, 2E(cosh x cos ω₀ − cos y).
///
/// With v = x² − w, cos y = Σ vᵏ/(2k)!. So the first is ((1 + A)(1 + B) − 1)/2 − Σ Sₖ/(2k)!, k from 2 on, of A = sinh x/x − 1,
/// B = sin(ω₀/2)/(ω₀/2) − 1 and wSₖ = x²ᵏ − vᵏ: S₂ = x² + v and Sₖ₊₁ = x²Sₖ + vᵏ. The second is (1 + A′)(1 + B′)/4 − Σ Mₖ/(2k)! of
/// A′ = 2(cosh x − 1)/x² − 1, B′ = 2(1 − cos ω₀)/w − 1 and x²(−w)Mₖ = vᵏ − x²ᵏ − (−w)ᵏ: M₂ = 2 and
/// Mₖ₊₁ = vMₖ + x²⁽ᵏ⁻¹⁾ + (−w)ᵏ⁻¹. Neither has terms that cancel but by a few times what is left.
fn small_rests(x2: Tracked, w: Tracked) -> [Tracked; 2] {
    let one = Tracked::exact(DoubleDouble::from_f64(1.0));
    let v = x2.sub(w);
    // A, B, A′ and B′.
    let odd = [tail(x2, 1), tail(w.scaled(-2).neg(), 1)];
    let even = [tail(x2, 2), tail(w.neg(), 2)];
    // Sₖ, vᵏ, Mₖ, x²⁽ᵏ⁻¹⁾ and (−w)ᵏ⁻¹, each over (2k)!, from k = 2 on.
    let mut terms = [x2.add(v), v.mul(v), one.scaled(1), x2, w.neg()].map(|term| term.over(24.0));
    let (mut flat, mut real) = (terms[0], terms[2]);
    for k in 2..40_u32 {
        let [of_flat, power, of_real, first, second] = terms;
        let by = f64::from((2 * k + 1) * (2 * k + 2));
        terms = [
            x2.mul(of_flat).add(power),
            power.mul(v),
            v.mul(of_real).add(first).add(second),
            first.mul(x2),
            second.mul(w.neg()),
        ]
        .map(|term| term.over(by));
        (flat, real) = (flat.add(terms[0]), real.add(terms[2]));
        if terms.iter().map(|term| term.size()).sum::<f64>() <= LEFT * flat.size().min(real.size()) {
            break;
        }
    }
    // The terms after these add up to less than a fifth of them.
    let rest = 0.2 * terms.iter().map(|term| term.size()).sum::<f64>();
    let [flat, real] = [flat, real].map(|sum| Tracked::of(sum.value, (sum.error + rest) * RAISE));
    [
        odd[0].add(odd[1]).add(odd[0].mul(odd[1])).scaled(-1).sub(flat),
        one.add(even[0]).mul(one.add(even[1])).scaled(-2).sub(real),
    ]
}

/// The matched poles, impulse invariant, of damping q at f₀, with φ₀ and φ₁: a₂ = E² and a₁ = −2EC, E = e^(−qω₀) and
/// C = cos(√(1 − q²)ω₀), a hyperbolic one where q > 1.
///
/// Of small differences, each comes from what makes it small. About 0 Hz, α₁ = 2 + a₁ = 2((1 − E) + E(1 − C)) and
/// α₂ = 1 + a₁ + a₂ = (1 − E)² + 2E(1 − C), 1 − C by its series in (1 − q²)ω₀², an entire function of 1 − q², which the square
/// root's slope at q = 1 does not reach; or where q² is above 9/8, of two real poles e^(−r₁ω₀) and e^(−r₂ω₀),
/// r₁ = q + √(q² − 1) and r₂ = 1/r₁, the sum and the product of 1 less each. About the Nyquist frequency,
/// α₁ = a₁ − 2 = −2((1 − E) + E(1 + C)) and α₂ = 1 − a₁ + a₂ = (1 − E)² + 2E(1 + C), 1 + C = 2 sin²(π(1/2 − f₀ + f₀(1 − √(1 − q²)))),
/// or 2 less the series where q² is above 7/8, or, of real poles, −(2 + p₁ + p₂) and the product of 1 more than each.
///
/// The real part of the denominator over z at f₀ is as small as q² times the fourth power of ω₀. It comes from [`small_rests`]
/// where ω₀ and qω₀ are 1 at most; else, up to q² = 7/8, as (1 − E)² cos ω₀ − 2E(C − cos ω₀), with
/// C − cos ω₀ = 2 sin(πf₀(1 + p)) sin(πf₀(1 − p)), p = √(1 − q²) and 1 − p = q²/(1 + p), and beyond as what the denominator at the
/// end leaves of it.
fn matched_poles(q: Tracked, f0: Tracked, end: End, [phi0, phi1]: [Tracked; 2]) -> Poles {
    let one = Tracked::exact(DoubleDouble::from_f64(1.0));
    // qω₀ = q·2πf₀, π within 2⁻¹⁰⁷.
    let pi = Tracked::of(mutos_math::dd::PI, 3.2e-32);
    let omega = f0.mul(pi).scaled(1);
    let x = q.mul(omega);
    let (kept, lost) = decay(x);
    let less = decay(x.scaled(1)).1;
    let discriminant = one.sub(q.mul(q));
    let real_poles = discriminant.value.hi < -0.125;
    // sin πx.
    let sine_of = |x: Tracked| {
        let sine = cos_sin_2pi_dd(x.value.scaled(-1)).1;
        Tracked::of(sine, (3.2 * x.error + 71.0 * U2 * sine.hi.abs()) * RAISE)
    };
    let denominator = if real_poles {
        let far = q.add(discriminant.neg().sqrt());
        let [first, second] = [far, one.div(far)].map(|r| decay(r.mul(omega)));
        match end {
            End::Zero => [first.1.add(second.1), first.1.mul(second.1)],
            End::Nyquist => {
                let [first, second] = [first.0, second.0].map(|pole| pole.add(one));
                [first.add(second).neg(), first.mul(second)]
            }
        }
    } else {
        let turned = match end {
            End::Zero => versine(discriminant.mul(omega).mul(omega)),
            End::Nyquist if discriminant.value.hi > 0.125 => {
                let root = discriminant.sqrt();
                let half = Tracked::exact(DoubleDouble::from_f64(0.5));
                // 1 − √(1 − q²) = q²/(1 + √(1 − q²)).
                let below = q.mul(q).div(one.add(root)).mul(f0).add(half.sub(f0));
                let sine = sine_of(below);
                sine.mul(sine).scaled(1)
            }
            End::Nyquist => one.scaled(1).sub(versine(discriminant.mul(omega).mul(omega))),
        };
        let sum = lost.add(kept.mul(turned)).scaled(1);
        let product = lost.mul(lost).add(kept.mul(turned).scaled(1));
        match end {
            End::Zero => [sum, product],
            End::Nyquist => [sum.neg(), product],
        }
    };
    let more = one.scaled(1).sub(less);
    let [_, at_end] = denominator;
    let at_zero = match end {
        End::Zero => at_end,
        End::Nyquist => more.scaled(1).sub(at_end),
    };
    let (x2, w) = (x.mul(x), omega.mul(omega));
    let (share, rest) = if x2.value.hi <= 1.0 && w.value.hi <= 1.0 {
        let [flat, real] = small_rests(x2, w);
        let raised = w.div(phi1).mul(kept).scaled(1);
        (raised.mul(real).mul(x2).neg(), Some(raised.mul(flat.div(at_zero))))
    } else {
        let real = if discriminant.value.hi > 0.125 {
            let over = one.add(discriminant.sqrt());
            let apart = sine_of(over.mul(f0)).mul(sine_of(q.mul(q).div(over).mul(f0)));
            let turned = lost.mul(lost).mul(phi0.sub(phi1));
            turned.sub(kept.mul(apart).scaled(2))
        } else {
            // The denominator at this end less 2(1 + a₂) times how far cos ω₀ is from there.
            match end {
                End::Zero => at_end.sub(more.mul(phi1).scaled(1)),
                End::Nyquist => more.mul(phi0).scaled(1).sub(at_end),
            }
        };
        (real.div(phi1), None)
    };
    Poles {
        denominator,
        at_zero,
        less,
        share,
        rest,
    }
}

/// Vicanek's matched section of `kind` at f₀ = `frequency` cycles per sample, in (0, 1/2), of
/// quality Q = `quality` above 0, and of `gain` decibels for the peaking filter (the others take
/// none): "Matched Second Order Digital Filters" (2016), §4. Its poles are the analog prototype's
/// by impulse invariance, z = e^(sT): with ω₀ = 2πf₀ and q = 1/(2Q), or 1/(2Q√G) for the peaking
/// filter, G = 10^(gain/20), a₁ = −2e^(−qω₀)cos(√(1 − q²)ω₀) for q ≤ 1 and −2e^(−qω₀)cosh(√(q² − 1)ω₀)
/// beyond, and a₂ = e^(−2qω₀). Its numerator matches the prototype's magnitude at 0 Hz and at f₀, and the bandpass's and the peaking
/// filter's its slope at f₀ too, the zeros inside the unit circle.
///
/// The paper gives b₀, b₁ and b₂ by differences that lose the more digits the lower f₀ is. They come to the following here. With
/// φ₁ = sin²(ω₀/2), φ₀ = 1 − φ₁, D = 1 + a₁ + a₂, d = 1 − a₂, r the real part of the denominator over z at f₀, and the squared
/// magnitude R = r² + 4d²φ₀φ₁ there, N₋ is the numerator at the Nyquist frequency, and s = b₀ − b₂:
///
/// - of the lowpass, N₋² = (Q²R − D²φ₀)/φ₁, b₀ = (D + N₋)/2, b₁ = (D − N₋)/2 and b₂ = 0;
/// - of the highpass, b₀(1 − z⁻¹)², b₀ = Q√R/(4φ₁);
/// - of the bandpass, N₋² = ρ(ρ − 2P), s² = 4(b₀ + b₁/2)² = d² + ρD/2, b₁ = −N₋/2 and b₀ = (s + N₋/2)/2, where b₂ is −b₀ − b₁,
///   with ρ = r/φ₁ and P = φ₀D/φ₁;
/// - of the peaking filter, N₋² = P² + G²ρ(ρ − 2P) and s² = G²(d² + ρD/2 + Dρ(ρ − 2P)/(2(N₋ + P))),
///   b₀ = ((D + N₋)/2 + s)/2, b₁ = (D − N₋)/2 and b₂ = b₀ − s.
///
/// The section is held about the end of the band that f₀ is nearer to. All is computed in double-double, each value with a
/// bound of its error carried by running error analysis, so that the returned bounds hold for these inputs, however near
/// f₀ lies to 0 or to 1/2, as far as D, about the square of ω₀, holds its digits in binary64's normal numbers, from f₀ = 2⁻⁴⁵⁰
/// on. They grow as the design nears the edge of what it can match, where the square roots' arguments
/// nearly vanish.
///
/// # Errors
///
/// [`Error::Frequency`] unless f₀ lies in (0, 1/2), [`Error::Quality`] unless Q is finite and above
/// 0, [`Error::Gain`] where the peaking filter's gain is not finite, and [`Error::Unmatched`] where
/// a square root's argument lies below 0, beyond what the method matches (as for a bandwidth that
/// passes the Nyquist frequency), or a coefficient would not be finite.
pub fn matched(kind: Matched, frequency: f64, quality: f64, gain: f64) -> Result<Bounded, Error> {
    if !(frequency > 0.0 && frequency < 0.5) {
        return Err(Error::Frequency);
    }
    if !(quality > 0.0 && quality.is_finite()) {
        return Err(Error::Quality);
    }
    if kind == Matched::Peaking && !gain.is_finite() {
        return Err(Error::Gain);
    }
    let one = Tracked::exact(DoubleDouble::from_f64(1.0));
    let zero = Tracked::exact(DoubleDouble::from_f64(0.0));
    let f0 = Tracked::exact(DoubleDouble::from_f64(frequency));
    // G² = 10^(gain/10) and √G = 10^(gain/40), each within 17u² + the argument's 5u²·|x|ln 2.
    let power = |divisor: f64| {
        let x = LOG2_10.mul_f64(gain).div_f64(divisor);
        let value = exp2_dd(x);
        Tracked::of(value, value.hi.abs() * (17.0 + 4.0 * x.hi.abs()) * U2 * RAISE)
    };
    let (square_gain, root_gain) = if kind == Matched::Peaking {
        (power(10.0), power(40.0))
    } else {
        (one, one)
    };
    let quality_t = Tracked::exact(DoubleDouble::from_f64(quality));
    let end = nearer(frequency);
    let (cosine, sine) = cos_sin_2pi_dd(DoubleDouble::from_f64(0.5 * frequency));
    let phi1 = Tracked::of(sine * sine, 150.0 * U2 * (sine * sine).hi);
    let phi0 = Tracked::of(cosine * cosine, 150.0 * U2 * (cosine * cosine).hi);
    let q = one.div(quality_t.mul(root_gain).scaled(1));
    let poles = matched_poles(q, f0, end, [phi0, phi1]);
    // ρ = r/φ₁ and P = φ₀D/φ₁, neither as small as r and D; ρ(ρ − 2P), and d² + ρD/2.
    let (at_zero, less, share) = (poles.at_zero, poles.less, poles.share);
    let level = phi0.mul(at_zero).div(phi1);
    let crossed = share.mul(share.sub(level.scaled(1)));
    let slope = less.mul(less).add(share.mul(at_zero).scaled(-1));
    let root = |t: Tracked| t.root().ok_or(Error::Unmatched);
    // N₋, the numerator at the Nyquist frequency, and s = b₀ − b₂.
    let (opposite, spread) = match kind {
        Matched::Lowpass => {
            let squared = quality_t.mul(quality_t);
            let opposite = if let Some(rest) = poles.rest {
                // (N₋/D)² = Q²(r/D)(ρ/D) + φ₀F/(φ₁D) ((1 − a₂) sin(ω₀/2)/(qD) + 1), as Q²4d²φ₀φ₁ − D²φ₀ is φ₀ times the
                // difference of two squares.
                let half_sine = Tracked::of(sine, 71.0 * U2 * sine.hi);
                let beside = less.div(q).mul(half_sine).div(at_zero).add(one);
                let turned = squared.mul(share.mul(phi1).div(at_zero)).mul(share.div(at_zero));
                root(turned.add(phi0.mul(rest).mul(beside)))?.mul(at_zero)
            } else {
                // Q²R/φ₁ − DP.
                let whole = share.mul(share).mul(phi1).add(less.mul(less).mul(phi0).scaled(2));
                root(whole.mul(squared).sub(at_zero.mul(level)))?
            };
            (opposite, at_zero.add(opposite).scaled(-1))
        }
        // N(z) = b₀(z − 1)², from R/φ₁².
        Matched::Highpass => {
            let whole = share.mul(share).add(less.mul(less).div(phi1).mul(phi0).scaled(2));
            (root(whole)?.mul(quality_t), zero)
        }
        Matched::Bandpass => (root(crossed)?, root(slope)?),
        Matched::Peaking => {
            // What G² raises N₋² by from P². The same over N₋ + P is N₋ − P, which cancels where Q is high.
            let raised = square_gain.mul(crossed);
            let opposite = root(level.mul(level).add(raised))?;
            let moved = at_zero.mul(raised.div(opposite.add(level))).scaled(-1);
            (opposite, root(square_gain.mul(slope).add(moved))?)
        }
    };
    // N at 0 Hz, which is 0 but for the lowpass and the peaking filter; b₀ + b₂ is half the sum of N at either end.
    let numerator = if kind == Matched::Highpass {
        let b0 = opposite.scaled(-2);
        match end {
            End::Zero => [b0, zero, zero],
            End::Nyquist => [b0, opposite.neg(), opposite],
        }
    } else {
        let level = if kind == Matched::Bandpass { zero } else { at_zero };
        let b0 = level.add(opposite).scaled(-1).add(spread).scaled(-1);
        match end {
            End::Zero => [b0, level.add(spread), level],
            End::Nyquist => [b0, opposite.add(spread).neg(), opposite],
        }
    };
    let ([b0, b1, b2], [a1, a2]) = (numerator, poles.denominator);
    let all = [b0, b1, b2, a1, a2];
    let bounds = all.map(|t| t.error);
    let section = held(end, numerator.map(|t| t.value), poles.denominator.map(|t| t.value));
    match section {
        Some(section) if bounds.iter().all(|bound| bound.is_finite()) => Ok(Bounded { section, bounds }),
        _ => Err(Error::Unmatched),
    }
}

#[cfg(test)]
mod tests {
    //! That each step of the running error analysis carries what its operands err by: the same step of operands that are off by as
    //! much as they may be, either way, lies within the bound that it gives, and the bound is no more than about twice what
    //! that comes to. What the operands err by here is far more than what a step rounds by.

    use super::{Tracked, U2, decay, small_rests, tail, versine};
    use mutos_math::dd::DoubleDouble;

    fn number(x: f64) -> DoubleDouble {
        DoubleDouble::from_f64(x)
    }

    /// Holds a step of these operands, each a value and what it may err by.
    fn holds<const N: usize>(what: &str, step: impl Fn([Tracked; N]) -> Tracked, operands: [(f64, f64); N]) {
        let given = step(operands.map(|(x, error)| Tracked::of(number(x), error)));
        let mut most = 0.0_f64;
        for signs in 0..1_usize << N {
            let mut index = 0;
            let moved = operands.map(|(x, error)| {
                let error = if signs >> index & 1 == 1 { -error } else { error };
                index += 1;
                Tracked::exact(number(x) + number(error))
            });
            most = most.max((step(moved).value - given.value).hi.abs());
        }
        assert!(
            most <= given.error && given.error <= 2.5 * most,
            "{what} of {operands:?}: {most:e} off, within {:e}",
            given.error
        );
    }

    #[test]
    fn every_step_rounds() {
        // By as many u² of its result as the double-double's operations are documented to, at least.
        let [x, y] = [3.0, 0.7].map(|x| Tracked::exact(number(x)));
        let steps = [
            (x.add(y), 3.0),
            (x.sub(y), 3.0),
            (x.mul(y), 5.0),
            (x.div(y), 10.0),
            (x.sqrt(), 6.0),
            (x.over(0.7), 3.0),
        ];
        for (step, roundings) in steps {
            assert!(
                step.error >= roundings * U2 * step.value.hi.abs(),
                "{step:?} by {roundings}"
            );
        }
    }

    #[test]
    fn every_step_carries_what_its_operands_err_by() {
        let e = 2.0_f64.powi(-70);
        for (x, y) in [(3.0, 0.7), (-0.4, 5.0), (1.25, -1.5)] {
            // Each operand's error by itself, and both.
            for (ex, ey) in [(e, 0.0), (0.0, e), (e, e)] {
                holds("a sum", |[a, b]| a.add(b), [(x, ex), (y, ey)]);
                holds("a difference", |[a, b]| a.sub(b), [(x, ex), (y, ey)]);
                holds("a product", |[a, b]| a.mul(b), [(x, ex), (y, ey)]);
                holds("a quotient", |[a, b]| a.div(b), [(x, ex), (y, ey)]);
            }
            holds("a negative", |[a]| a.neg(), [(x, e)]);
            holds("an eighth", |[a]| a.scaled(-3), [(x, e)]);
            holds("a twelfth", |[a]| a.over(12.0), [(x, e)]);
        }
        for x in [1e-9, 0.3, 2.0, 900.0] {
            holds("a square root", |[a]| a.sqrt(), [(x, e * x)]);
            holds("a root", |[a]| a.root().expect("a root"), [(x, e * x)]);
        }
        // Where the value may be 0, its root may be as large as that of its error.
        for (x, error) in [(0.0, e), (-0.5 * e, e)] {
            let root = Tracked::of(number(x), error).root().expect("a root");
            assert!(root.value.hi >= 0.0 && root.error >= (x + error).sqrt() && root.error <= 2.5 * e.sqrt());
        }
        assert!(Tracked::of(number(-2.0 * e), e).root().is_none(), "no root below 0");
        assert!(
            Tracked::exact(number(1.0))
                .div(Tracked::of(number(e), 2.0 * e))
                .error
                .is_infinite()
        );
        for x in [1e-6, 0.3, 2.0] {
            holds("e^(-x)", |[a]| decay(a).0, [(x, e)]);
            holds("1 - e^(-x)", |[a]| decay(a).1, [(x, e)]);
        }
        for y in [-3.0, -0.2, 1e-9, 0.5, 3.5] {
            // Its bound takes the slope for 1, which is a half about 0.
            let given = versine(Tracked::of(number(y), e));
            let moved = versine(Tracked::exact(number(y) + number(e)));
            assert!((moved.value - given.value).hi.abs() <= given.error && given.error <= 1.01 * e);
        }
    }

    #[test]
    fn the_series_carry_what_their_arguments_err_by() {
        let e = 2.0_f64.powi(-70);
        for y in [-1.0, -0.3, 1e-9, 0.4, 1.0] {
            holds("a tail of the sine's", |[a]| tail(a, 1), [(y, e)]);
            holds("a tail of the cosine's", |[a]| tail(a, 2), [(y, e)]);
        }
        // Their terms carry the same errors on ways that partly cancel, so that the bounds lie further above.
        for (x2, w) in [(1.0, 1.0), (0.25, 1.0), (1.0, 0.01), (1e-9, 0.5), (1e-9, 1e-9)] {
            for (first, second) in [(e, 0.0), (0.0, e), (e, e)] {
                let given = small_rests(Tracked::of(number(x2), first), Tracked::of(number(w), second));
                for (a, b) in [(first, second), (-first, second), (first, -second), (-first, -second)] {
                    let moved = [number(x2) + number(a), number(w) + number(b)].map(Tracked::exact);
                    let moved = small_rests(moved[0], moved[1]);
                    for (moved, given) in moved.iter().zip(&given) {
                        let off = (moved.value - given.value).hi.abs();
                        assert!(
                            off <= given.error && given.error <= first.max(second),
                            "{x2}, {w}: {off:e}, within {:e}",
                            given.error
                        );
                    }
                }
            }
        }
    }
}
