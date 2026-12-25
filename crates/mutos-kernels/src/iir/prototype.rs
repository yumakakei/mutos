// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Analog lowpass prototypes of any order as zeros, poles and gain in double-double (docs/ALGORITHMS.md
//! §2.3): Butterworth's, Chebyshev's of types I and II, the elliptic ones, Bessel's and Linkwitz and
//! Riley's, each of
//! H(s) = k·Π(s − zᵢ)/Π(s − pᵢ), its cutoff at 1 radian a second. Each complex root comes with its
//! conjugate, computed as its exact mirror, so that the pairs stay conjugate through every map
//! after.

use crate::fft::turns::cos_sin_turns_dd;
use mutos_math::dd::{Complex, DoubleDouble, LN_2, LOG2_10, LOG2_E, PI};
use mutos_math::elementary::{exp2_dd, exp2m1_dd, log2_dd};

use super::Error;

/// The largest order that a prototype takes: far beyond any that binary64 coefficients hold the
/// response of, and small enough that every angle is exact.
pub const LARGEST_ORDER: u32 = 1 << 20;

/// The largest order of a Bessel prototype: the roots of the reverse Bessel polynomials grow
/// ill-conditioned with the order. Double-double settles them within 2^(2N − 112) of themselves at order N, or 2⁻¹⁰⁰ up to
/// order 6: within 2⁻⁶² at order 25, as every one of these prototypes shows against mpmath's, and no closer than 2⁻⁵⁵ at
/// order 30.
pub const LARGEST_BESSEL_ORDER: u32 = 25;

/// An analog prototype, H(s) = k·Π(s − zᵢ)/Π(s − pᵢ).
#[derive(Clone, Debug, PartialEq)]
pub struct Prototype {
    /// The finite zeros; the others lie at infinity.
    pub zeros: Vec<Complex>,
    /// The poles.
    pub poles: Vec<Complex>,
    /// The gain k.
    pub gain: DoubleDouble,
}

/// How a Bessel prototype is normalized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Normalization {
    /// Its group delay at 0 Hz is 1 second: the reverse Bessel polynomial's roots as they are.
    Delay,
    /// Its magnitude is 1/√2 at 1 radian a second.
    Magnitude,
}

/// The memory of n roots.
fn roots(n: u32) -> Result<Vec<Complex>, Error> {
    let mut out = Vec::new();
    out.try_reserve_exact(usize::try_from(n).map_err(|_| Error::Order)?)?;
    Ok(out)
}

/// A root and its conjugate, or the root alone where it is real.
fn with_conjugate(out: &mut Vec<Complex>, root: Complex) {
    out.push(root);
    if root.im.hi != 0.0 {
        out.push(root.conj());
    }
}

/// Re Π(−pᵢ)/Π(−zᵢ) of poles p and zeros z, whose imaginary part the conjugate pairs cancel: a pole
/// and a zero in turn, so that the products do not overflow where their ratio does not.
fn ratio_of_negatives(poles: &[Complex], zeros: &[Complex]) -> DoubleDouble {
    let mut ratio = Complex::real(DoubleDouble::from_f64(1.0));
    for index in 0..poles.len().max(zeros.len()) {
        if let Some(&pole) = poles.get(index) {
            ratio = ratio * -pole;
        }
        if let Some(&zero) = zeros.get(index) {
            ratio = ratio / -zero;
        }
    }
    ratio.re
}

/// The cosine and sine of θₖ = π(2k − 1)/(2N), k from 1 to ⌈N/2⌉: the angles of the poles of the
/// upper half plane from the imaginary axis, k = (N + 1)/2 the real one where N is odd.
fn angles(order: u32) -> impl Iterator<Item = (DoubleDouble, DoubleDouble)> {
    (1..=order.div_ceil(2)).map(move |k| cos_sin_turns_dd(u64::from(2 * k - 1), 4 * u64::from(order)))
}

/// Checks an order: at least 1, at most [`LARGEST_ORDER`].
fn check(order: u32) -> Result<(), Error> {
    if order == 0 || order > LARGEST_ORDER {
        Err(Error::Order)
    } else {
        Ok(())
    }
}

/// Butterworth's prototype of order N: no zero, the poles −sin θₖ ± i cos θₖ, θₖ = π(2k − 1)/(2N),
/// on the unit circle, and k = 1, as every pole's magnitude is 1 and the product of their negatives
/// is.
///
/// # Errors
///
/// [`Error::Order`] unless N is from 1 to [`LARGEST_ORDER`]; [`Error::Memory`] where its memory
/// cannot be had.
pub fn butterworth(order: u32) -> Result<Prototype, Error> {
    check(order)?;
    let mut poles = roots(order)?;
    for (cosine, sine) in angles(order) {
        with_conjugate(&mut poles, Complex::new(-sine, cosine));
    }
    Ok(Prototype {
        zeros: Vec::new(),
        poles,
        gain: DoubleDouble::from_f64(1.0),
    })
}

/// Linkwitz and Riley's prototype of order N, even: Butterworth's of order N/2 squared, each pole
/// twice, so that its magnitude is 1/2 at the cutoff and a lowpass and a highpass of it sum to an
/// allpass.
///
/// # Errors
///
/// [`Error::Order`] unless N is even, from 2 to [`LARGEST_ORDER`]; [`Error::Memory`] where its
/// memory cannot be had.
pub fn linkwitz_riley(order: u32) -> Result<Prototype, Error> {
    if !order.is_multiple_of(2) {
        return Err(Error::Order);
    }
    check(order)?;
    let half = butterworth(order / 2)?;
    let mut poles = roots(order)?;
    for &pole in &half.poles {
        poles.push(pole);
        poles.push(pole);
    }
    Ok(Prototype {
        zeros: Vec::new(),
        poles,
        gain: DoubleDouble::from_f64(1.0),
    })
}

/// sinh x and cosh x through eˣ − 1 and e⁻ˣ − 1 ([`exp2m1_dd`]), so that neither cancels where x is
/// small.
fn sinh_cosh(x: DoubleDouble) -> (DoubleDouble, DoubleDouble) {
    let up = exp2m1_dd(x * LOG2_E);
    let down = exp2m1_dd(-x * LOG2_E);
    (
        (up - down).scaled(-1),
        DoubleDouble::from_f64(1.0) + (up + down).scaled(-1),
    )
}

/// asinh(v)/N for v = 2ˡ, l = `log2`, over every finite l: ln(v + √(v² + 1)) from l = −8 to 60;
/// above, ln 2v = (l + 1) ln 2, as the rest, 1/(4v²) and smaller, lies below 2⁻¹²²; below, the
/// series v − v³/6 + 3v⁵/40 − …, to its first term below 2⁻¹¹⁰ of the sum, which the logarithm
/// would lose to its argument's nearness to 1.
fn spread(log2: DoubleDouble, order: u32) -> DoubleDouble {
    let one = DoubleDouble::from_f64(1.0);
    let asinh = if log2.hi > 60.0 {
        (log2 + one) * LN_2
    } else if log2.hi < -8.0 {
        let v = exp2_dd(log2);
        let square = -(v * v);
        let (mut power, mut sum) = (v, v);
        for m in 1..16_u32 {
            // (−1)ᵐ((2m − 1)!!/(2m)!!)v^(2m + 1), and its term over 2m + 1.
            power = (power * square).mul_f64(f64::from(2 * m - 1)).div_f64(f64::from(2 * m));
            let term = power.div_f64(f64::from(2 * m + 1));
            sum = sum + term;
            if term.hi.abs() < TINY * sum.hi.abs() {
                break;
            }
        }
        sum
    } else {
        let v = exp2_dd(log2);
        log2_dd(v + (v * v + one).sqrt()) * LN_2
    };
    asinh.div_f64(f64::from(order))
}

/// log₂(10^(x/10) − 1) for x decibels above 0, over every finite x: of 10^(x/10) − 1 itself
/// ([`exp2m1_dd`], without its cancellation near 0 dB) from 2⁻⁶⁰ to 400 dB; above, x·log₂10/10,
/// as log₂(1 − 10^(−x/10)) lies below 2⁻¹³² there; and below, log₂(x·ln 10/10) + x·log₂10/20, the
/// first terms of its series, the rest below 2⁻¹²², with x scaled into binary64's normal range.
fn log2_less_one(decibels: f64) -> DoubleDouble {
    let exponent = LOG2_10.mul_f64(decibels).div_f64(10.0);
    if decibels > 400.0 {
        exponent
    } else if decibels >= f64::from_bits((1023 - 60) << 52) {
        log2_dd(exp2m1_dd(exponent))
    } else {
        let lift = f64::from_bits((1023 + 600) << 52);
        let scaled = (LOG2_10 * LN_2).div_f64(10.0).mul_f64(decibels * lift);
        log2_dd(scaled) - DoubleDouble::from_f64(600.0) + exponent.scaled(-1)
    }
}

/// 10^(−x/20) for x decibels, 1/√(1 + ε²) of ε = √(10^(x/10) − 1).
fn root_power_less(decibels: f64) -> DoubleDouble {
    exp2_dd(-LOG2_10.mul_f64(decibels).div_f64(20.0))
}

/// The prototype, or [`Error::Specification`] where a root or the gain lies beyond binary64's
/// range: where the specification asks for more than binary64 holds.
fn finished(prototype: Prototype) -> Result<Prototype, Error> {
    let finite = |x: DoubleDouble| x.hi.is_finite();
    let roots = prototype.zeros.iter().chain(&prototype.poles);
    if roots.clone().all(|r| finite(r.re) && finite(r.im)) && finite(prototype.gain) && prototype.gain.hi != 0.0 {
        Ok(prototype)
    } else {
        Err(Error::Specification)
    }
}

/// Chebyshev's prototype of type I and order N, of `ripple` R decibels in its passband [0, 1]: no
/// zero, and the poles −sinh μ sin θₖ ± i cosh μ cos θₖ, μ = asinh(1/ε)/N, ε = √(10^(R/10) − 1),
/// θₖ = π(2k − 1)/(2N); k = Π(−pᵢ), times 10^(−R/20) where N is even, so that the gain at 0 Hz is 1
/// for odd N and the passband's least, 10^(−R/20), for even N. ε is taken through its logarithm, so
/// that every finite R has one.
///
/// # Errors
///
/// [`Error::Order`] unless N is from 1 to [`LARGEST_ORDER`]; [`Error::Specification`] unless R is
/// finite and above 0, or where a pole or the gain lies beyond binary64's range; [`Error::Memory`]
/// where its memory cannot be had.
pub fn chebyshev_i(order: u32, ripple: f64) -> Result<Prototype, Error> {
    check(order)?;
    if !(ripple > 0.0 && ripple.is_finite()) {
        return Err(Error::Specification);
    }
    let (sinh, cosh) = sinh_cosh(spread(-log2_less_one(ripple).scaled(-1), order));
    let mut poles = roots(order)?;
    for (cosine, sine) in angles(order) {
        with_conjugate(&mut poles, Complex::new(-(sinh * sine), cosh * cosine));
    }
    let mut gain = ratio_of_negatives(&poles, &[]);
    if order.is_multiple_of(2) {
        gain = gain * root_power_less(ripple);
    }
    finished(Prototype {
        zeros: Vec::new(),
        poles,
        gain,
    })
}

/// Chebyshev's prototype of type II and order N, of `attenuation` A decibels in its stopband
/// [1, ∞): the zeros ±i/cos θₖ, but at θₖ = π/2 where N is odd; the poles the reciprocals of
/// −sinh μ sin θₖ ± i cosh μ cos θₖ, μ = asinh(√(10^(A/10) − 1))/N; and k = Π(−pᵢ)/Π(−zᵢ), so that
/// the gain at 0 Hz is 1.
///
/// # Errors
///
/// [`Error::Order`] unless N is from 1 to [`LARGEST_ORDER`]; [`Error::Specification`] unless A is
/// finite and above 0, or where a root or the gain lies beyond binary64's range; [`Error::Memory`]
/// where its memory cannot be had.
pub fn chebyshev_ii(order: u32, attenuation: f64) -> Result<Prototype, Error> {
    check(order)?;
    if !(attenuation > 0.0 && attenuation.is_finite()) {
        return Err(Error::Specification);
    }
    let (sinh, cosh) = sinh_cosh(spread(log2_less_one(attenuation).scaled(-1), order));
    let one = Complex::real(DoubleDouble::from_f64(1.0));
    let mut poles = roots(order)?;
    let mut zeros = roots(order)?;
    for (cosine, sine) in angles(order) {
        let pole = one / Complex::new(-(sinh * sine), cosh * cosine);
        // The conjugate of 1/w is 1/w̄, the same operations on the mirrored operand.
        with_conjugate(&mut poles, Complex::new(pole.re, pole.im.abs()));
        if cosine.hi != 0.0 {
            with_conjugate(
                &mut zeros,
                Complex::new(DoubleDouble::from_f64(0.0), DoubleDouble::from_f64(1.0) / cosine),
            );
        }
    }
    let gain = ratio_of_negatives(&poles, &zeros);
    finished(Prototype { zeros, poles, gain })
}

/// θ(z) and θ′(z) of the reverse Bessel polynomial θ of order N by the polynomials' recurrence,
/// θₖ = (2k − 1)θₖ₋₁ + z²θₖ₋₂ and θ′ₖ = (2k − 1)θ′ₖ₋₁ + 2zθₖ₋₂ + z²θ′ₖ₋₂ from θ₀ = 1 and
/// θ₁ = z + 1, in double-double: near a root its terms do not cancel as the sum of the polynomial's
/// monomials, whose coefficients grow as (2N)!/(2ᴺN!), does.
fn evaluate(order: u32, z: Complex) -> (Complex, Complex) {
    let one = Complex::real(DoubleDouble::from_f64(1.0));
    let zero = Complex::real(DoubleDouble::from_f64(0.0));
    let square = z * z;
    let (mut before, mut value) = (one, z + one);
    let (mut slope_before, mut slope) = (zero, one);
    if order == 0 {
        return (one, zero);
    }
    for k in 2..=order {
        let factor = DoubleDouble::from_f64(f64::from(2 * k - 1));
        let next = value.scale(factor) + square * before;
        let next_slope = slope.scale(factor) + (z * before).scale(DoubleDouble::from_f64(2.0)) + square * slope_before;
        (before, value) = (value, next);
        (slope_before, slope) = (slope, next_slope);
    }
    (value, slope)
}

/// Bessel's prototype of order N: no zero, the poles the roots of the reverse Bessel polynomial θ
/// of order N, found by Aberth's iteration in double-double from a circle of their geometric
/// mean's radius, the polynomial taken by its three-term recurrence, and k = θ(0) = a₀, so that
/// H(s) = a₀/θ(s) has a group delay of 1 second at 0 Hz; or, normalized by
/// [`Normalization::Magnitude`], the poles divided by the ω at which |θ(iω)|² = 2a₀², found by
/// Newton's method, so that the magnitude is 1/√2 at 1.
///
/// # Errors
///
/// [`Error::Order`] unless N is from 1 to [`LARGEST_BESSEL_ORDER`], or where the iteration does not
/// settle; [`Error::Memory`] where its memory cannot be had.
pub fn bessel(order: u32, normalization: Normalization) -> Result<Prototype, Error> {
    if order == 0 || order > LARGEST_BESSEL_ORDER {
        return Err(Error::Order);
    }
    let n = usize::try_from(order).map_err(|_| Error::Order)?;
    let constant = evaluate(order, Complex::real(DoubleDouble::from_f64(0.0))).0.re;
    // The roots' geometric mean is a₀^(1/N), a₀ = θ(0).
    let radius = exp2_dd(log2_dd(constant).div_f64(f64::from(order)));
    let mut found = roots(order)?;
    for j in 0..order {
        let (cosine, sine) = cos_sin_turns_dd(u64::from(4 * j + 1), 4 * u64::from(order));
        found.push(Complex::new(radius * cosine, radius * sine));
    }
    let tiny = f64::from_bits((1023 - 100) << 52);
    let mut largest = f64::INFINITY;
    for _ in 0..500 {
        largest = 0.0;
        for j in 0..n {
            let z = found[j];
            let (value, slope) = evaluate(order, z);
            let step = value / slope;
            let mut sum = Complex::real(DoubleDouble::from_f64(0.0));
            for (l, &other) in found.iter().enumerate() {
                if l != j {
                    sum = sum + Complex::real(DoubleDouble::from_f64(1.0)) / (z - other);
                }
            }
            let correction = step / (Complex::real(DoubleDouble::from_f64(1.0)) - step * sum);
            found[j] = z - correction;
            largest = largest.max(correction.abs().hi / found[j].abs().hi);
        }
        if largest < tiny {
            break;
        }
    }
    // The steps settle where the polynomial's rounding leaves them: below 2⁻¹⁰⁰ of the roots at low
    // orders, 2⁻⁶⁴ at order 25.
    if largest.is_nan() || largest >= f64::from_bits((1023 - 64) << 52) {
        return Err(Error::Order);
    }
    // The real root, where N is odd, its imaginary part set to 0, and the roots of the upper half
    // plane with their exact mirrors.
    let separate = |z: &Complex| z.im.hi.abs() > f64::from_bits((1023 - 60) << 52) * z.abs().hi;
    let mut poles = roots(order)?;
    poles.extend(found.iter().filter(|z| !separate(z)).map(|z| Complex::real(z.re)));
    for z in found.iter().filter(|z| separate(z) && z.im.hi > 0.0) {
        with_conjugate(&mut poles, *z);
    }
    if poles.len() != n || poles.iter().filter(|z| z.im.hi == 0.0).count() != n % 2 {
        return Err(Error::Order);
    }
    if normalization == Normalization::Magnitude {
        let target = (constant * constant).scaled(1);
        // f(ω) = |θ(iω)|² − 2a₀², which rises with ω, by Newton's method from ω = 1:
        // f′(ω) = 2 Re(conj θ(iω) · iθ′(iω)).
        let mut omega = DoubleDouble::from_f64(1.0);
        for _ in 0..200 {
            let (value, slope) = evaluate(order, Complex::new(DoubleDouble::from_f64(0.0), omega));
            let turned = Complex::new(-slope.im, slope.re);
            let derivative = (value.conj() * turned).re.scaled(1);
            let next = omega - (value.norm() - target) / derivative;
            let done = (next - omega).abs().hi <= tiny * omega.hi;
            omega = next;
            if done {
                break;
            }
        }
        for pole in &mut poles {
            *pole = Complex::new(pole.re / omega, pole.im / omega);
        }
    }
    let gain = ratio_of_negatives(&poles, &[]);
    Ok(Prototype {
        zeros: Vec::new(),
        poles,
        gain,
    })
}

/// Below this, 2⁻¹¹⁰ of a sum, a series' terms no longer reach its double-double.
const TINY: f64 = f64::from_bits((1023 - 110) << 52);

/// (π log₂ e)², log₂ q·log₂ q′ of a nome q and its complement's q′, as ln q·ln q′ = π².
fn nome_product() -> DoubleDouble {
    let pi_log2_e = PI * LOG2_E;
    pi_log2_e * pi_log2_e
}

/// The descending Landen sequence of a modulus k, given with its complement k′, k₀ = k first:
/// kₙ = kₙ₋₁²/(1 + k′ₙ₋₁)², which is (1 − k′ₙ₋₁)/(1 + k′ₙ₋₁) without its cancellation, and
/// k′ₙ = 2√k′ₙ₋₁/(1 + k′ₙ₋₁), until kₙ falls below 2⁻⁶⁰, where the functions that the sequence
/// carries are their circular ones within kₙ². From k′ above 0 it takes at most some 15 steps, as
/// log₂ k′ halves in each until k′ nears 1, and kₙ squares after.
fn landen(k: DoubleDouble, complement: DoubleDouble) -> Result<Vec<DoubleDouble>, Error> {
    let one = DoubleDouble::from_f64(1.0);
    let mut out = Vec::new();
    out.try_reserve_exact(64)?;
    out.push(k);
    let (mut modulus, mut other) = (k, complement);
    while modulus.hi >= f64::from_bits((1023 - 60) << 52) && out.len() < 64 {
        let sum = one + other;
        modulus = modulus * modulus / (sum * sum);
        other = other.sqrt().scaled(1) / sum;
        out.push(modulus);
    }
    Ok(out)
}

/// cd(uK, k) or sn(uK, k) for a complex u from w = cos(uπ/2) or sin(uπ/2), by the descending
/// Landen transformation w ← (1 + kₙ)w/(1 + kₙw²) (DLMF 22.7.2) from the last kₙ to k₁, as
/// Orfanidis's lecture notes on elliptic filter design take it.
fn ascend(start: Complex, sequence: &[DoubleDouble]) -> Complex {
    let one = Complex::real(DoubleDouble::from_f64(1.0));
    sequence.iter().skip(1).rev().fold(start, |w, &k| {
        let k = Complex::real(k);
        (one + k) * w / (one + k * w * w)
    })
}

/// log₂ q of the nome q = e^(−πK′/K) of a modulus k ≤ 1/√2, given with k′ and log₂ k: from Jacobi's
/// λ = k²/(2(1 + k′)(1 + √k′)²), as the halfbands take it; below k = 2⁻⁴⁵⁰, 2 log₂ k − 4, as
/// λ = k²/16 within k²/2 of itself and q = λ within 2λ⁴ there.
fn log2_nome(k: DoubleDouble, complement: DoubleDouble, log2_k: DoubleDouble) -> DoubleDouble {
    if log2_k.hi < -450.0 {
        return log2_k.scaled(1) - DoubleDouble::from_f64(4.0);
    }
    let one = DoubleDouble::from_f64(1.0);
    let sum = one + complement.sqrt();
    log2_dd(crate::halfband::elliptic::jacobi(
        (k * k).scaled(-1) / ((one + complement) * (sum * sum)),
    ))
}

/// θ₂(0, q)/(2q^(1/4)), θ₃(0, q) and θ₄(0, q) by their series (DLMF 20.2), q ≤ e^(−π), until their
/// terms fall below 2⁻¹¹⁰.
fn thetas(q: DoubleDouble) -> (DoubleDouble, DoubleDouble, DoubleDouble) {
    let one = DoubleDouble::from_f64(1.0);
    let zero = DoubleDouble::from_f64(0.0);
    let (mut two, mut three, mut four) = (zero, zero, zero);
    let square = q * q;
    let (mut odd, mut squared) = (one, one);
    let (mut odd_step, mut square_step) = (square, q);
    for m in 0_u32..64 {
        if m > 0 && odd.hi < TINY && squared.hi < TINY {
            break;
        }
        two = two + odd;
        if m > 0 {
            three = three + squared;
            four = if m % 2 == 0 { four + squared } else { four - squared };
        }
        odd = odd * odd_step;
        squared = squared * square_step;
        odd_step = odd_step * square;
        square_step = square_step * square;
    }
    (two, one + three.scaled(1), one + four.scaled(1))
}

/// The modulus k and its complement k′ of the nome q = 2ˡ, l = `log2` below 0: (θ₂/θ₃)² and
/// (θ₄/θ₃)² (DLMF 22.2.2) where q ≤ e^(−π), 4√q and 1 below q = 2⁻²²⁰, where the rest lies below
/// 2⁻²¹⁷, and else k′ and k of the complement's nome, log₂ q′ = (π log₂ e)²/log₂ q.
fn moduli(log2: DoubleDouble) -> (DoubleDouble, DoubleDouble) {
    let one = DoubleDouble::from_f64(1.0);
    if (log2 + PI * LOG2_E).hi > 0.0 {
        let (complement, k) = moduli(nome_product() / log2);
        return (k, complement);
    }
    if log2.hi < -220.0 {
        return (exp2_dd(log2.scaled(-1) + DoubleDouble::from_f64(2.0)), one);
    }
    let (two, three, four) = thetas(exp2_dd(log2));
    let ratio = two * exp2_dd(log2.scaled(-2)).scaled(1) / three;
    let other = four / three;
    (ratio * ratio, other * other)
}

/// The elliptic prototype of order N, of `ripple` Aₚ decibels in its passband [0, 1] and
/// `attenuation` Aₛ decibels in its stopband [1/k, ∞), by Orfanidis's method in double-double.
/// With εₚ = √(10^(Aₚ/10) − 1), εₛ = √(10^(Aₛ/10) − 1) and k₁ = εₚ/εₛ, the degree equation
/// NK′/K = K₁′/K₁ gives the selectivity k through the nomes: log₂ q = (log₂ q₁)/N, q₁ that of k₁
/// from Jacobi's λ, and k of q by the theta functions. With uᵢ = (2i − 1)/N, i from 1 to ⌊N/2⌋, the
/// zeros are ±i/(k cd(uᵢK, k)); with v₀ = asinh(y)·2/(πN), y the image of 1/εₚ under k₁'s Landen
/// steps, the poles are i·cd((uᵢ − iv₀)K, k) and their conjugates, and, for odd N, i·sn(iv₀K, k).
/// cd and sn come from their circular values by the descending Landen recursion. The gain makes the
/// response 1 at 0 Hz for odd N and 10^(−Aₚ/20) for even N. εₚ, εₛ and k₁ are taken through their
/// logarithms, and the nomes too, so that every finite specification has them.
///
/// # Errors
///
/// [`Error::Order`] unless N is from 1 to [`LARGEST_ORDER`], or where the order is so high for the
/// specification that k rounds to 1; [`Error::Specification`] unless Aₚ and Aₛ are finite and above
/// 0 and Aₛ above Aₚ, or where a root or the gain lies beyond binary64's range; [`Error::Memory`]
/// where its memory cannot be had.
pub fn elliptic(order: u32, ripple: f64, attenuation: f64) -> Result<Prototype, Error> {
    check(order)?;
    if !(ripple > 0.0 && ripple.is_finite() && attenuation.is_finite() && attenuation > ripple) {
        return Err(Error::Specification);
    }
    let one = DoubleDouble::from_f64(1.0);
    let log2_p = log2_less_one(ripple);
    let log2_k1 = (log2_p - log2_less_one(attenuation)).scaled(-1);
    if log2_k1.hi >= 0.0 {
        return Err(Error::Specification);
    }
    let k1 = exp2_dd(log2_k1);
    let k1_complement = (-exp2m1_dd(log2_k1.scaled(1))).sqrt();
    let log2_first_nome = if (k1 - k1_complement).hi <= 0.0 {
        log2_nome(k1, k1_complement, log2_k1)
    } else {
        nome_product() / log2_nome(k1_complement, k1, log2_dd(k1_complement))
    };
    let (k, complement) = moduli(log2_first_nome.div_f64(f64::from(order)));
    if complement.hi == 0.0 {
        return Err(Error::Order);
    }
    let sequence = landen(k, complement)?;
    // y: 1/εₚ through k₁'s steps y ← 2y/((1 + kₙ)(1 + √(1 + kₙ₋₁²y²))), the argument staying on the
    // imaginary axis; √(1 + t²) is t within 2⁻¹⁰⁰¹ of itself from t = 2⁵⁰⁰ up.
    let steps = landen(k1, k1_complement)?;
    let mut log2_y = -log2_p.scaled(-1);
    if steps.len() > 1 {
        let mut y = exp2_dd(log2_y);
        for pair in steps.windows(2) {
            let (before, now) = (pair[0], pair[1]);
            let t = before * y;
            let root = if t.hi > f64::from_bits((1023 + 500) << 52) {
                t
            } else {
                (one + t * t).sqrt()
            };
            y = y.scaled(1) / ((one + now) * (one + root));
        }
        log2_y = log2_dd(y);
    }
    // v₀π/2 = asinh(y)/N.
    let (sinh, cosh) = sinh_cosh(spread(log2_y, order));
    let mut zeros = roots(order)?;
    let mut poles = roots(order)?;
    for (cosine, sine) in angles(order) {
        if cosine.hi == 0.0 {
            // The real pole: i·sn(iv₀K, k), sin(iv₀π/2) = i sinh(v₀π/2).
            let w = ascend(Complex::new(DoubleDouble::from_f64(0.0), sinh), &sequence);
            poles.push(Complex::real(-w.im));
            continue;
        }
        let zeta = ascend(Complex::real(cosine), &sequence);
        with_conjugate(
            &mut zeros,
            Complex::new(DoubleDouble::from_f64(0.0), (one / (k * zeta.re)).abs()),
        );
        // cos((u − iv₀)π/2) = cos(uπ/2)cosh(v₀π/2) + i sin(uπ/2)sinh(v₀π/2).
        let w = ascend(Complex::new(cosine * cosh, sine * sinh), &sequence);
        with_conjugate(&mut poles, Complex::new(-w.im, w.re.abs()));
    }
    let mut gain = ratio_of_negatives(&poles, &zeros);
    if order.is_multiple_of(2) {
        gain = gain * root_power_less(ripple);
    }
    finished(Prototype { zeros, poles, gain })
}
