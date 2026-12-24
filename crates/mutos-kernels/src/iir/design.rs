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
use mutos_math::elementary::{cos_sin_2pi_dd, exp2_dd};

use super::{Error, Section};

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
/// take none). With ω₀ = 2πf₀, α = sin ω₀/(2Q) and A = 10^(gain/40), each coefficient is the
/// cookbook's over its a₀, computed in double-double and rounded once: cos ω₀ and sin ω₀ of the
/// exact argument, 1 − cos ω₀ = 2 sin²(ω₀/2) and 1 + cos ω₀ = 2 cos²(ω₀/2) without their
/// cancellation, and A and √A through [`exp2_dd`]. Each value comes from a few tens of operations,
/// each within 11u² of its result, on terms within 71u² of themselves and A within
/// (17 + 3.6|x|)u², x = gain·log₂ 10/40; so each coefficient is within u|c| + 2⁻⁹⁰s of its exact
/// value, s the largest magnitude of the terms that it is formed from over a₀, at most
/// 8 max(1, A)².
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
    let one = DoubleDouble::from_f64(1.0);
    let (cosine, sine) = cos_sin_2pi_dd(DoubleDouble::from_f64(frequency));
    let (half_cosine, half_sine) = cos_sin_2pi_dd(DoubleDouble::from_f64(0.5 * frequency));
    // 1 − cos ω₀ and 1 + cos ω₀.
    let below = (half_sine * half_sine).scaled(1);
    let above = (half_cosine * half_cosine).scaled(1);
    let alpha = sine.div_f64(2.0 * quality);
    let double_cosine = cosine.scaled(1);
    let (amplitude, root) = if gained {
        let exponent = LOG2_10.mul_f64(gain);
        (exp2_dd(exponent.div_f64(40.0)), exp2_dd(exponent.div_f64(80.0)))
    } else {
        (one, one)
    };
    let [b0, b1, b2, a0, a1, a2] = match kind {
        Kind::Lowpass => [
            below.scaled(-1),
            below,
            below.scaled(-1),
            one + alpha,
            -double_cosine,
            one - alpha,
        ],
        Kind::Highpass => [
            above.scaled(-1),
            -above,
            above.scaled(-1),
            one + alpha,
            -double_cosine,
            one - alpha,
        ],
        Kind::Bandpass => [
            alpha,
            DoubleDouble::from_f64(0.0),
            -alpha,
            one + alpha,
            -double_cosine,
            one - alpha,
        ],
        Kind::Notch => [one, -double_cosine, one, one + alpha, -double_cosine, one - alpha],
        Kind::Allpass => [
            one - alpha,
            -double_cosine,
            one + alpha,
            one + alpha,
            -double_cosine,
            one - alpha,
        ],
        Kind::Peaking => {
            let up = alpha * amplitude;
            let down = alpha / amplitude;
            [
                one + up,
                -double_cosine,
                one - up,
                one + down,
                -double_cosine,
                one - down,
            ]
        }
        Kind::LowShelf | Kind::HighShelf => {
            let plus = amplitude + one;
            let minus = amplitude - one;
            let slope = (root * alpha).scaled(1);
            let sign = if kind == Kind::LowShelf { one } else { -one };
            // (A + 1) ∓ (A − 1)cos ω₀, the low shelf's numerator taking −, its denominator +.
            let near = plus - sign * minus * cosine;
            let far = plus + sign * minus * cosine;
            let middle = (minus - sign * plus * cosine).scaled(1);
            let between = (minus + sign * plus * cosine).scaled(1);
            [
                amplitude * (near + slope),
                sign * amplitude * middle,
                amplitude * (near - slope),
                far + slope,
                -(sign * between),
                far - slope,
            ]
        }
    };
    let coefficients = [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0].map(|c| c.to_f64() + 0.0);
    if !coefficients.iter().all(|c| c.is_finite()) {
        return Err(Error::Coefficient);
    }
    let [b0, b1, b2, a1, a2] = coefficients;
    Ok(Section { b0, b1, b2, a1, a2 })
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

/// A matched section and a bound of each coefficient's error beyond its rounding: b₀, b₁, b₂, a₁ and
/// a₂ each within u of itself and its bound of its exact value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounded {
    /// The section.
    pub section: Section,
    /// The bounds of b₀, b₁, b₂, a₁ and a₂.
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
}

/// e^(−x) for a tracked x ≥ 0: [`exp2_dd`] of −x log₂ e, within 17u² of itself and the argument's
/// 5u², and x's error times the result.
fn exp_negative(x: Tracked) -> Tracked {
    let argument = -(x.value * mutos_math::dd::LOG2_E);
    let value = exp2_dd(argument);
    let size = value.hi.abs() * (1.0 + f64::EPSILON);
    let error = size * (x.error * 1.0001 + (17.0 + 5.0 * x.size() * 1.45) * U2);
    Tracked::of(value, error * RAISE)
}

/// cos 2πt for a tracked t of turns, within 71u² of itself and 2π times t's error.
fn cos_turns(t: Tracked) -> Tracked {
    let value = cos_sin_2pi_dd(t.value).0;
    Tracked::of(value, (7.0 * t.error + 71.0 * U2 * value.hi.abs()) * RAISE)
}

/// Σ (−y)ᵏ/(2k)! for a tracked |y| ≤ 4, cos √y or cosh √(−y): each term the one before times
/// −y/((2k − 1)(2k)) until it falls below 2⁻¹¹⁰ of the sum. Its slope in y is at most
/// sinh 2/4 < 1 there, so that y's error reaches it at most once, and its 30-odd steps round
/// within 11u² of their values, at most cosh 2 < 4: within y's error and 1400u².
fn cos_series(y: Tracked) -> Tracked {
    let mut term = DoubleDouble::from_f64(1.0);
    let mut sum = term;
    for k in 1..40_u32 {
        term = (term * -y.value).div_f64(f64::from((2 * k - 1) * (2 * k)));
        sum = sum + term;
        if term.hi.abs() < f64::from_bits((1023 - 110) << 52) * sum.hi.abs() {
            break;
        }
    }
    Tracked::of(sum, (y.error + 1400.0 * U2) * RAISE)
}

/// a₁ and a₂ of the matched poles, impulse invariant, of damping q at f₀: a₂ = e^(−2qω₀) and
/// a₁ = −2e^(−qω₀)cos(√(1 − q²)ω₀), ω₀ = 2πf₀, the cosine a hyperbolic one where q > 1.
fn matched_poles(q: Tracked, f0: Tracked) -> (Tracked, Tracked) {
    let one = Tracked::exact(DoubleDouble::from_f64(1.0));
    // qω₀ = q·2πf₀, π within 2⁻¹⁰⁷.
    let pi = Tracked::of(mutos_math::dd::PI, 3.2e-32);
    let x = q.mul(f0).mul(pi).scaled(1);
    let decay = exp_negative(x);
    let a2 = exp_negative(x.scaled(1));
    let discriminant = one.sub(q.mul(q));
    let omega = f0.mul(pi).scaled(1);
    let spread = discriminant.mul(omega).mul(omega);
    let a1 = if spread.value.hi.abs() <= 4.0 {
        // −2e^(−qω₀)C, C = cos(√D ω₀) = cosh(√(−D) ω₀) = Σ (−Dω₀²)ᵏ/(2k)!, D = 1 − q², an entire
        // function of D, which the square root's sensitivity at D = 0 does not reach.
        decay.mul(cos_series(spread)).scaled(1)
    } else if discriminant.value.hi > 0.0 {
        // −2e^(−qω₀)cos(2π√(1 − q²)f₀), the root well away from 0.
        let angle = discriminant.sqrt().mul(f0);
        decay.mul(cos_turns(angle)).scaled(1)
    } else {
        // −(e^(−qω₀ + y) + e^(−qω₀ − y)), y = √(q² − 1)ω₀ < qω₀.
        let y = Tracked::of(-discriminant.value, discriminant.error).sqrt().mul(omega);
        exp_negative(x.sub(y)).add(exp_negative(x.add(y)))
    };
    (Tracked::of(-a1.value, a1.error), a2)
}

/// Vicanek's matched section of `kind` at f₀ = `frequency` cycles per sample, in (0, 1/2), of
/// quality Q = `quality` above 0, and of `gain` decibels for the peaking filter (the others take
/// none): "Matched Second Order Digital Filters" (2016), §4. Its poles are the analog prototype's
/// by impulse invariance, z = e^(sT): with ω₀ = 2πf₀ and q = 1/(2Q), or 1/(2Q√G) for the peaking
/// filter, G = 10^(gain/20), a₁ = −2e^(−qω₀)cos(√(1 − q²)ω₀) for q ≤ 1 and −2e^(−qω₀)cosh(√(q² − 1)ω₀)
/// beyond, and a₂ = e^(−2qω₀). Its numerator matches the prototype's magnitude: with
/// φ₁ = sin²(ω₀/2), φ₀ = 1 − φ₁, φ₂ = 4φ₀φ₁, A₀ = (1 + a₁ + a₂)², A₁ = (1 − a₁ + a₂)² and A₂ = −4a₂,
/// |H|² = (B₀φ₀ + B₁φ₁ + B₂φ₂)/(A₀φ₀ + A₁φ₁ + A₂φ₂), and the paper's conditions fix B₀, B₁ and B₂, from
/// which b₀, b₁ and b₂ follow, the zeros inside the unit circle.
///
/// All in double-double, each value with a bound of its error carried by running error analysis,
/// so that the returned bounds hold for these inputs. They grow where the formulas lose what
/// double-double holds: where the square roots' arguments nearly cancel, as the design nears the
/// edge of what it can match, and at frequencies near 0, where the bandpass and the peaking filter
/// divide by sin⁴(ω₀/2), to some 10⁻¹² of the coefficients at f₀ = 10⁻⁴. cos(√(1 − q²)ω₀) is taken
/// by its series in 1 − q² where (1 − q²)ω₀² lies within 4, so that the square root's slope at
/// q = 1 does not reach the bound.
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
    let (a1, a2) = matched_poles(one.div(quality_t.mul(root_gain).scaled(1)), f0);
    let half = Tracked::exact(DoubleDouble::from_f64(0.5 * frequency));
    let (cosine, sine) = cos_sin_2pi_dd(half.value);
    let phi1 = Tracked::of(sine * sine, 110.0 * U2 * (sine * sine).hi);
    let phi0 = Tracked::of(cosine * cosine, 150.0 * U2 * (cosine * cosine).hi);
    let phi2 = phi0.mul(phi1).scaled(2);
    let plus = one.add(a1).add(a2);
    let minus = one.sub(a1).add(a2);
    let a_0 = plus.mul(plus);
    let a_1 = minus.mul(minus);
    let a_2 = Tracked::of(-a2.value, a2.error).scaled(2);
    let denominator = a_0.mul(phi0).add(a_1.mul(phi1)).add(a_2.mul(phi2));
    // R₂ = −A₀ + A₁ + 4(φ₀ − φ₁)A₂, the slope's.
    let slope = a_1.sub(a_0).add(phi0.sub(phi1).mul(a_2).scaled(2));
    let root = |t: Tracked| {
        if t.value.hi < 0.0 {
            Err(Error::Unmatched)
        } else {
            Ok(t.sqrt())
        }
    };
    let [b0, b1, b2] = match kind {
        Matched::Lowpass => {
            let r1 = denominator.mul(quality_t).mul(quality_t);
            let b_1 = r1.sub(a_0.mul(phi0)).div(phi1);
            let sum = plus.add(root(b_1)?).scaled(-1);
            [sum, plus.sub(sum), Tracked::exact(DoubleDouble::from_f64(0.0))]
        }
        Matched::Highpass => {
            let b0 = root(denominator)?.mul(quality_t).div(phi1.scaled(2));
            [b0, Tracked::of(-b0.value, b0.error).scaled(1), b0]
        }
        Matched::Bandpass => {
            let b_2 = denominator.sub(slope.mul(phi1)).div(phi1.mul(phi1).scaled(2));
            let b_1 = slope.add(phi1.sub(phi0).mul(b_2).scaled(2));
            let r = root(b_1)?;
            let b1 = Tracked::of(-r.value, r.error).scaled(-1);
            let b0 = root(b_2.add(b1.mul(b1)))?.sub(b1).scaled(-1);
            let b2 = Tracked::of(
                -(b0.value + b1.value),
                b0.error + b1.error + 3.1 * U2 * (b0.value + b1.value).hi.abs(),
            );
            [b0, b1, b2]
        }
        Matched::Peaking => {
            let r1 = denominator.mul(square_gain);
            let r2 = slope.mul(square_gain);
            let b_2 = r1.sub(r2.mul(phi1)).sub(a_0).div(phi1.mul(phi1).scaled(2));
            let b_1 = r2.add(a_0).add(phi1.sub(phi0).mul(b_2).scaled(2));
            let (first, second) = (plus, root(b_1)?);
            let w = first.add(second).scaled(-1);
            let b0 = w.add(root(w.mul(w).add(b_2))?).scaled(-1);
            let b1 = first.sub(second).scaled(-1);
            let b2 = Tracked::of(-b_2.value, b_2.error).div(b0.scaled(2));
            [b0, b1, b2]
        }
    };
    let all = [b0, b1, b2, a1, a2];
    let coefficients = all.map(|t| t.value.to_f64() + 0.0);
    let bounds = all.map(|t| t.error);
    if !coefficients.iter().chain(&bounds).all(|c| c.is_finite()) {
        return Err(Error::Unmatched);
    }
    let [b0, b1, b2, a1, a2] = coefficients;
    Ok(Bounded {
        section: Section { b0, b1, b2, a1, a2 },
        bounds,
    })
}
