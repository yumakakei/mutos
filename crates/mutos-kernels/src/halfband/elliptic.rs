// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Elliptic halfbands: two-path polyphase allpass filters (Valenzuela and Constantinides 1983),
//! H(z) = (A₀(z²) + z⁻¹A₁(z²))/2, designed by the formulas of de Soras's HIIR with the nome
//! computed exactly, all in double-double (docs/ALGORITHMS.md §2.1).
//!
//! A stage passes [0, p] cycles per sample of its higher rate and stops [1/2 − p, 1/2], p in
//! (0, 1/4). Its selectivity is k = tan² πp, and its nome q = e^(−πK(k′)/K(k)) (DLMF 22.2.1); the
//! nome of the complementary modulus k′, q′, has ln q · ln q′ = π², and the smaller of the two is
//! at most e^(−π). It comes from Jacobi's λ, from which q = λ(1 + 2q⁴ + 2q¹⁶ + ⋯)/(1 + q⁸ + q²⁴ + ⋯)
//! (DLMF 20.2, 22.2.2) by a few steps of that equation. The order N, odd, is the least for which
//! 4q^(N/2)/(1 + 4q^(N/2)) ≤ 10^(−A/10) for an attenuation of A decibels, and the (N − 1)/2
//! coefficients a = (1 − x)/(1 + x) come from x = dn·cn/(1 + w²) of the theta functions of whichever
//! nome is the smaller (DLMF 20.2, 20.7.30–20.7.33, 22.2): the odd-numbered ones make the path A₀
//! and the even-numbered A₁, each the product of its sections (a + z⁻²)/(1 + az⁻²).

use crate::fft::turns::cos_sin_turns_dd;
use mutos_math::dd::{DoubleDouble, LOG2_E, PI, exact_f64};
use mutos_math::eft::two_sum;
use mutos_math::elementary::{cos_sin_2pi_dd, cos_sin_quarter_pi_dd, exp2_dd, exp2m1_dd, log2_dd, rounded};

use super::Error;

/// 1 − 2⁻⁵³, the largest binary64 below 1, above which no coefficient is taken, so that every
/// section keeps its poles inside the unit circle.
pub const BELOW_ONE: f64 = 1.0 - f64::EPSILON / 2.0;

/// The largest order that a design takes: 2⁴⁰ + 1, far beyond any that an attenuation up to
/// [`super::ATTESTED`] asks of a passband below 1/4 (at most about 600), and small enough that
/// every angle and exponent of the theta functions' terms is exact in binary64.
pub const LARGEST_ORDER: u64 = (1 << 40) + 1;

/// 2⁻¹¹⁰, below which a theta series' terms are left out beside its first.
const TINY: f64 = f64::from_bits((1023 - 110) << 52);

/// 2⁻¹⁰⁰, below which a passband takes the nome's first term, (πp)⁴/16, alone.
const SMALL: f64 = f64::from_bits((1023 - 100) << 52);

/// An elliptic halfband's design.
#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    /// The passband p, in cycles per sample of the stage's higher rate.
    pub passband: f64,
    /// The attenuation A in decibels that the order was chosen for.
    pub attenuation: f64,
    /// The order N, odd.
    pub order: u64,
    /// The coefficients a₁, …, a_((N−1)/2), each in [0, 1 − u].
    pub coefficients: Vec<f64>,
    /// Its stopband's [`bound`].
    pub bound: f64,
}

/// What a design takes of its passband p.
struct Selectivity {
    /// The smaller of the nomes of k and k′, within 790u² of itself relatively where p is at least
    /// 2⁻¹⁰⁰; below, where it underflows towards 0, it takes no part in the coefficients.
    nome: DoubleDouble,
    /// Whether it is k′'s.
    complementary: bool,
    /// The transition Δ = 1/2 − 2p, exactly.
    transition: DoubleDouble,
}

/// The selectivity of a passband p in (0, 1/4): k = tan² πp from πp's cosine and sine; and
/// Jacobi's λ = ½(1 − √k′)/(1 + √k′) of k′ = √(sin πΔ)/cos² πp, which is √(1 − k²) free of its
/// cancellation as Δ falls, taken as k²/(2(1 + k′)(1 + √k′)²), free of the cancellation of
/// 1 − √k′; or, where k > 1/√2, the complement's λ′ = ½ tan(πΔ/2), as √k = tan πp and
/// (1 − tan πp)/(1 + tan πp) = tan(πΔ/2). sin πΔ is cos 2πp where p ≤ 1/8 and sin πΔ elsewhere, the
/// angle at most π/4 either way.
fn selectivity(passband: f64) -> Selectivity {
    let one = DoubleDouble::from_f64(1.0);
    let (cosine, sine) = cos_sin_quarter_pi_dd(DoubleDouble::from_f64(4.0 * passband));
    let tangent = sine / cosine;
    let k = tangent * tangent;
    let (hi, lo) = two_sum(0.5, -2.0 * passband);
    let transition = DoubleDouble { hi, lo };
    if k.hi > core::f64::consts::FRAC_1_SQRT_2 {
        let (cosine, sine) = cos_sin_quarter_pi_dd(transition.scaled(1));
        return Selectivity {
            nome: jacobi((sine / cosine).scaled(-1)),
            complementary: true,
            transition,
        };
    }
    let sine_transition = if passband <= 0.125 {
        cos_sin_quarter_pi_dd(DoubleDouble::from_f64(8.0 * passband)).0
    } else {
        cos_sin_quarter_pi_dd(transition.scaled(2)).1
    };
    let complement = sine_transition.sqrt() / (cosine * cosine);
    let sum = one + complement.sqrt();
    let lambda = (k * k).scaled(-1) / ((one + complement) * (sum * sum));
    Selectivity {
        nome: jacobi(lambda),
        complementary: false,
        transition,
    }
}

/// The nome q of Jacobi's λ for moduli up to 1/√2, q ≤ e^(−π): seven steps of
/// q ← λ(1 + 2q⁴ + 2q¹⁶)/(1 + q⁸ + q²⁴) from q = λ. The terms left out, 2q³⁶ and beyond, lie below
/// 2⁻¹⁶² of q; the first step leaves 2q⁴ ≤ 2⁻¹⁷ of it, and each step contracts by at most
/// 8q⁴ ≤ 2⁻¹⁵, so that seven leave 2⁻¹²³. Each step's roundings, some 30u², are contracted alike
/// but the last one's.
pub(crate) fn jacobi(lambda: DoubleDouble) -> DoubleDouble {
    let one = DoubleDouble::from_f64(1.0);
    let mut q = lambda;
    for _ in 0..7 {
        let square = q * q;
        let fourth = square * square;
        let eighth = fourth * fourth;
        let sixteenth = eighth * eighth;
        let numerator = one + fourth.scaled(1) + sixteenth.scaled(1);
        let denominator = one + eighth + sixteenth * eighth;
        q = lambda * numerator / denominator;
    }
    q
}

/// The nome q of the stage that passes [0, p] cycles per sample, p = `passband` in (0, 1/4),
/// rounded once: within μ = u(1 + 2⁻⁴⁰) of itself, or 2⁻¹⁰⁷⁴ where it is subnormal. Where k > 1/√2
/// it comes from the complement's, log₂ q = (π log₂ e)²/log₂ q′, through [`exp2_dd`]; below
/// p = 2⁻¹⁰⁰ it is (πp)⁴/16, which leaves out less than 2⁻¹⁹⁶ of itself, scaled so that its
/// double-double stays normal and rounded once. `None` elsewhere.
#[must_use]
pub fn nome(passband: f64) -> Option<f64> {
    if !(passband > 0.0 && passband < 0.25) {
        return None;
    }
    if passband < SMALL {
        let angle = PI.mul_f64(passband * f64::from_bits((1023 + 200) << 52));
        let square = angle * angle;
        return Some(rounded(square * square, -804));
    }
    let selectivity = selectivity(passband);
    if selectivity.complementary {
        return Some(rounded(exp2_dd(log2_of_nome(&selectivity)), 0));
    }
    Some(selectivity.nome.to_f64())
}

/// log₂ q of a selectivity whose nome is the complement's: (π log₂ e)²/log₂ q′, as ln q · ln q′ = π²;
/// or log₂ q itself.
fn log2_of_nome(selectivity: &Selectivity) -> DoubleDouble {
    let log = log2_dd(selectivity.nome);
    if selectivity.complementary {
        let pi_log2_e = PI * LOG2_E;
        pi_log2_e * pi_log2_e / log
    } else {
        log
    }
}

/// The order N of the stage that passes [0, p] cycles per sample, p = `passband`, for an attenuation
/// of A = `attenuation` decibels: the least odd number for which 4q^(N/2)/(1 + 4q^(N/2)) ≤ 10^(−A/10),
/// as the stopband's peak power, k₁/(1 + k₁) for the modulus k₁ of nome q^N (DLMF 22.2.2), lies
/// below that, and k₁ < 4q₁^(1/2) (DLMF 20.2). That is N ≥ 2(log₂ ε − 2 − log₂(1 − ε))/log₂ q,
/// ε = 10^(−A/10), log₂ ε = −A log₂ 10/10, which double-double computes, 1 − ε as −(2^(log₂ ε) − 1)
/// without cancellation, and log₂ q below p = 2⁻¹⁰⁰ as 4 log₂ πp − 4, so that it is finite for every
/// p and A. N is the least odd number at least that bound, unless the bound lies within about 2⁻⁹⁰
/// of itself of an odd number, where it may be either. An attenuation above [`super::ATTESTED`] is
/// taken as that, and one below 2⁻⁹⁰⁰, whose log₂(1 − ε) lies below −900 and makes the bound
/// negative, takes N = 1.
///
/// # Errors
///
/// [`Error::Passband`] unless p lies in (0, 1/4), [`Error::Attenuation`] unless A is above 0.
pub fn order(passband: f64, attenuation: f64) -> Result<u64, Error> {
    if !(passband > 0.0 && passband < 0.25) {
        return Err(Error::Passband);
    }
    if attenuation.is_nan() || attenuation <= 0.0 {
        return Err(Error::Attenuation);
    }
    if attenuation < f64::from_bits((1023 - 900) << 52) {
        return Ok(1);
    }
    Ok(order_of(log2_of_passband(passband), attenuation.min(super::ATTESTED)))
}

/// log₂ q of the nome of a passband p in (0, 1/4), below p = 2⁻¹⁰⁰ as 4 log₂ πp − 4.
fn log2_of_passband(passband: f64) -> DoubleDouble {
    if passband < SMALL {
        let angle = PI.mul_f64(passband * f64::from_bits((1023 + 200) << 52));
        return (log2_dd(angle) - DoubleDouble::from_f64(201.0)).scaled(2);
    }
    log2_of_nome(&selectivity(passband))
}

/// The bound of the stopband of the filter of these coefficients, which [`coefficients`] gives for p = `passband`: of the
/// largest magnitude of its response from 1/2 − p to 1/2 cycles per sample, for the coefficients as they are.
///
/// With the exact ones, n = (N − 1)/2 of them, the stopband's largest power is k₁/(1 + k₁), which lies below
/// 4q^(N/2)/(1 + 4q^(N/2)) as [`order`] says. A coefficient that is e off its exact value turns the phase of its section, whose
/// magnitude stays 1, by at most e times the largest 2/(1 − a²) between the two, as d/da of (a + w)/(1 + aw) has the magnitude
/// |1 − w²|/|1 + aw|², whose largest value over the unit circle that is. The response, the mean of the two paths, moves by
/// at most half of what all sections' phases do: by Σ e/((1 − a − e)(1 + a + e)), e = ua + 2⁻⁹⁰. No response is
/// greater than 1. A power below 2⁻⁹⁰⁰ is taken as that, and the sum is raised by 2⁻⁴⁰ + 2Nu of itself for its own
/// roundings.
#[must_use]
pub fn bound(passband: f64, coefficients: &[f64]) -> Option<f64> {
    if !(passband > 0.0 && passband < 0.25) {
        return None;
    }
    let order = exact_f64(2 * u64::try_from(coefficients.len()).ok()? + 1);
    let power = exp2_dd(log2_of_passband(passband).mul_f64(order).scaled(-1) + DoubleDouble::from_f64(2.0));
    let power = power.to_f64().max(f64::from_bits((1023 - 900) << 52));
    let moved = coefficients.iter().fold(0.0_f64, |sum, &a| {
        let error = a.mul_add(f64::EPSILON / 2.0, f64::from_bits((1023 - 90) << 52));
        let below = 1.0 - a - error;
        if below > 0.0 {
            sum + error / (below * (1.0 + a))
        } else {
            f64::INFINITY
        }
    });
    let raised = order.mul_add(f64::EPSILON, 1.0 + f64::from_bits((1023 - 40) << 52));
    Some((((power / (1.0 + power)).sqrt() + moved) * raised).min(1.0))
}

/// The least odd N at least 2(log₂ ε − 2 − log₂(1 − ε))/log₂ q, for log₂ q = `log_q` below 0.
fn order_of(log_q: DoubleDouble, attenuation: f64) -> u64 {
    let log_epsilon = mutos_math::dd::LOG2_10.mul_f64(attenuation).div_f64(-10.0);
    let rest = log2_dd(-exp2m1_dd(log_epsilon));
    let bound = (log_epsilon - DoubleDouble::from_f64(2.0) - rest).scaled(1) / log_q;
    let mut whole = bound.hi.ceil();
    // A whole first part, which the ceiling keeps, lies below the bound where the second is above 0.
    if whole <= bound.hi && bound.lo > 0.0 {
        whole += 1.0;
    }
    let whole = super::whole_u64(whole.max(1.0));
    if whole.is_multiple_of(2) { whole + 1 } else { whole }
}

/// The coefficients of the stage that passes [0, p] cycles per sample, p = `passband`, of order N =
/// `order`: a₁, …, a_((N−1)/2), none for N = 1, the halfband (1 + z⁻¹)/2.
///
/// The cth coefficient's x = dn·cn/(1 + w²) of w = √k sn(2cK/N, k) = θ₁(cπ/N)/θ₄(cπ/N) is taken at
/// z′ = π/2 − cπ/N,
/// where θ₂, θ₃ and θ₄ of cπ/N are θ₁, θ₄ and θ₃ of z′, as (k′/√k)θ₁(z′)θ₄(z′)/(θ₃(z′)² + θ₂(z′)²),
/// so that 1 − w²/k = cn² and 1 − kw² = dn², which cancel as sn nears 1, are never formed. In the
/// nome q ≤ e^(−π) the theta functions are their series (DLMF 20.2), and k′/√k = θ₄(0)²/(θ₃(0)θ₂(0))
/// takes 2q^(1/4) out of the quotient: x = G s₁θ₄/(θ₃² + 4√q s₂²), G = θ₄(0)²/(θ₃(0)s₂(0)), s₁ =
/// Σ (−1)ᵐ q^(m(m+1)) sin (2m + 1)z′ and s₂ = Σ q^(m(m+1)) cos (2m + 1)z′. Where q′ is the smaller,
/// Jacobi's imaginary transformation (DLMF 20.7.30–20.7.33) takes them to sums of 2^(−E′X),
/// E′ = −log₂ q′, for exponents X that are whole numbers over 4N, and k′/√k = 2√(sin πΔ)/sin 2πp.
/// Every angle is a whole number over 4N of a turn, which [`cos_sin_turns_dd`] reduces exactly;
/// each series runs from its first term until its terms fall below 2⁻¹¹⁰ of it, within 6 terms,
/// and every sum of terms of both signs falls from its first term to its second by a factor of at
/// most 3e^(−π) < 0.13, so that none cancels. a = (1 − x)/(1 + x), rounded once and taken within
/// [0, 1 − u]: the exact a lies in (0, 1), and a within u/2 of 1, which would round to 1 and put its
/// section's poles on the unit circle, is 1 − u. Each coefficient is within u|a| + 2⁻⁹⁰ of its
/// exact value: x within some 2⁻⁹² of itself relatively from about 300 operations of double-double
/// arithmetic, its powers of the nome within ln 2 · E·X · 270u², and a taking x's error times
/// 2x/(1 + x)² ≤ 1/2.
///
/// # Errors
///
/// [`Error::Passband`] unless p lies in (0, 1/4), [`Error::Length`] where N is even or beyond
/// [`LARGEST_ORDER`], and [`Error::Memory`] where the coefficients' memory cannot be had.
pub fn coefficients(passband: f64, order: u64) -> Result<Vec<f64>, Error> {
    if !(passband > 0.0 && passband < 0.25) {
        return Err(Error::Passband);
    }
    if order.is_multiple_of(2) || order > LARGEST_ORDER {
        return Err(Error::Length);
    }
    let selectivity = selectivity(passband);
    coefficients_of(&selectivity, passband, order)
}

/// [`coefficients`] of a selectivity already found.
fn coefficients_of(selectivity: &Selectivity, passband: f64, order: u64) -> Result<Vec<f64>, Error> {
    let count = usize::try_from((order - 1) / 2).map_err(|_| Error::Length)?;
    let mut out = Vec::new();
    out.try_reserve_exact(count).map_err(Error::Memory)?;
    let one = DoubleDouble::from_f64(1.0);
    if selectivity.complementary {
        let exponent = -log2_dd(selectivity.nome);
        let factor = complement_over_root(selectivity, passband);
        for index in 1..=(order - 1) / 2 {
            let (numerator, denominator) = far(exponent, index, order);
            out.push(coefficient(factor * numerator / denominator, one));
        }
    } else {
        let factor = gain(selectivity.nome);
        for index in 1..=(order - 1) / 2 {
            let (numerator, denominator) = near(selectivity.nome, index, order);
            out.push(coefficient(factor * numerator / denominator, one));
        }
    }
    Ok(out)
}

/// k′/√k = 2√(sin πΔ)/sin 2πp, for p above 1/8, as the complementary nome is taken only there:
/// sin πΔ and sin 2πp = cos πΔ of πΔ ≤ π/4.
fn complement_over_root(selectivity: &Selectivity, passband: f64) -> DoubleDouble {
    let (cosine, sine) = if passband <= 0.125 {
        let (cosine, sine) = cos_sin_quarter_pi_dd(DoubleDouble::from_f64(8.0 * passband));
        (sine, cosine)
    } else {
        cos_sin_quarter_pi_dd(selectivity.transition.scaled(2))
    };
    sine.sqrt().scaled(1) / cosine
}

/// a = (1 − x)/(1 + x) rounded once and taken within [0, 1 − u].
fn coefficient(x: DoubleDouble, one: DoubleDouble) -> f64 {
    ((one - x) / (one + x)).to_f64().clamp(0.0, BELOW_ONE)
}

/// G = θ₄(0)²/(θ₃(0)s₂(0)) = 2q^(1/4)k′/√k in the nome q, its series summed until their terms fall
/// below 2⁻¹¹⁰.
fn gain(q: DoubleDouble) -> DoubleDouble {
    let one = DoubleDouble::from_f64(1.0);
    let zero = DoubleDouble::from_f64(0.0);
    let (mut odd_sum, mut t3, mut t4) = (zero, zero, zero);
    let square_of_q = q * q;
    let (mut odd, mut square) = (one, one);
    let (mut odd_step, mut square_step) = (square_of_q, q);
    for m in 0_u64.. {
        if m > 0 && odd.hi < TINY && square.hi < TINY {
            break;
        }
        odd_sum = odd_sum + odd;
        if m > 0 {
            t3 = t3 + square;
            t4 = if m % 2 == 0 { t4 + square } else { t4 - square };
        }
        odd = odd * odd_step;
        square = square * square_step;
        odd_step = odd_step * square_of_q;
        square_step = square_step * square_of_q;
    }
    let theta3 = one + t3.scaled(1);
    let theta4 = one + t4.scaled(1);
    theta4 * theta4 / (theta3 * odd_sum)
}

/// s₁θ₄ and θ₃² + 4√q s₂² at z′ = π(N − 2c)/(2N) in the nome q, for c = `index` and N = `order`:
/// the powers q^(m(m+1)) and q^(m²) by products from the last, the angles (2m + 1)z′ and 2mz′ as
/// (2m + 1)(N − 2c)/(4N) and m(N − 2c)/(2N) of a turn, reduced exactly.
fn near(q: DoubleDouble, index: u64, order: u64) -> (DoubleDouble, DoubleDouble) {
    let one = DoubleDouble::from_f64(1.0);
    let zero = DoubleDouble::from_f64(0.0);
    let gap = u128::from(order - 2 * index);
    let order = u128::from(order);
    let (mut s1, mut s2, mut t3, mut t4) = (zero, zero, zero, zero);
    let square_of_q = q * q;
    let (mut odd, mut square) = (one, one);
    let (mut odd_step, mut square_step) = (square_of_q, q);
    for m in 0_u64.. {
        let factor = exact_f64(2 * m + 1);
        if m > 0 && odd.hi * factor < TINY && square.hi < TINY {
            break;
        }
        let turns = (u128::from(2 * m + 1) * gap) % (4 * order);
        let (cosine, sine) = cos_sin_turns_dd(narrow(turns), narrow(4 * order));
        let term = odd * sine;
        s1 = if m % 2 == 0 { s1 + term } else { s1 - term };
        s2 = s2 + odd * cosine;
        if m > 0 {
            let turns = (u128::from(m) * gap) % (2 * order);
            let cosine = cos_sin_turns_dd(narrow(turns), narrow(2 * order)).0 * square;
            t3 = t3 + cosine;
            t4 = if m % 2 == 0 { t4 + cosine } else { t4 - cosine };
        }
        odd = odd * odd_step;
        square = square * square_step;
        odd_step = odd_step * square_of_q;
        square_step = square_step * square_of_q;
    }
    let theta3 = one + t3.scaled(1);
    let theta4 = one + t4.scaled(1);
    (s1 * theta4, theta3 * theta3 + (q.sqrt() * s2 * s2).scaled(2))
}

/// S·C and θ₃(iy′)² + θ₄(iy′)² in the nome q′ = 2^(−E′), E′ = `exponent`, for c = `index` and N =
/// `order`: the terms of S and C are 2^(−E′Aₘ) times 1 − 2^(−E′Dₘ) and 1 + 2^(−E′Dₘ), Aₘ =
/// (2m + 1)((2m + 1)N − 2(N − 2c))/(4N) and Dₘ = (2m + 1)(N − 2c)/N, the first factor's difference
/// through [`exp2m1_dd`]; those of θ₃ and θ₄ are 2^(−E′Pₘ) + 2^(−E′Qₘ), Pₘ = m((m − 1)N + 2c)/N and
/// Qₘ = m((m + 1)N − 2c)/N; until 2q′^(m(m−1)) and (2m + 1)q′^(m²), which bound them beside their
/// first, fall below 2⁻¹¹⁰.
fn far(exponent: DoubleDouble, index: u64, order: u64) -> (DoubleDouble, DoubleDouble) {
    let one = DoubleDouble::from_f64(1.0);
    let zero = DoubleDouble::from_f64(0.0);
    let gap = u128::from(order - 2 * index);
    let order = u128::from(order);
    let power = |numerator: u128, denominator: u128| {
        exp2_dd(
            -exponent
                .mul_f64(exact_f64(narrow(numerator)))
                .div_f64(exact_f64(narrow(denominator))),
        )
    };
    let (mut sinh_sum, mut cosh_sum, mut t3, mut t4) = (zero, zero, zero, zero);
    for m in 0_u64.. {
        let wide = u128::from(m);
        if m > 1
            && power(wide * (wide - 1), 1).hi * 2.0 < TINY
            && power(wide * wide, 1).hi * exact_f64(2 * m + 1) < TINY
        {
            break;
        }
        let odd = 2 * wide + 1;
        let double = 2 * gap;
        let rising = if odd * order >= double {
            power(odd * (odd * order - double), 4 * order)
        } else {
            exp2_dd(
                exponent
                    .mul_f64(exact_f64(narrow(odd * (double - odd * order))))
                    .div_f64(exact_f64(narrow(4 * order))),
            )
        };
        let falling = exp2m1_dd(
            -exponent
                .mul_f64(exact_f64(narrow(odd * gap)))
                .div_f64(exact_f64(narrow(order))),
        );
        let term = rising * falling;
        sinh_sum = if m % 2 == 0 { sinh_sum - term } else { sinh_sum + term };
        cosh_sum = cosh_sum + rising * (DoubleDouble::from_f64(2.0) + falling);
        if m > 0 {
            let pair = power(wide * ((wide - 1) * order + 2 * u128::from(index)), order)
                + power(wide * ((wide + 1) * order - 2 * u128::from(index)), order);
            t3 = t3 + pair;
            t4 = if m % 2 == 0 { t4 + pair } else { t4 - pair };
        }
    }
    let theta3 = one + t3;
    let theta4 = one + t4;
    (sinh_sum * cosh_sum, theta3 * theta3 + theta4 * theta4)
}

/// A whole number below 2⁵³ as u64: every angle's numerator and denominator and every exponent's
/// is, for orders up to [`LARGEST_ORDER`].
fn narrow(value: u128) -> u64 {
    u64::try_from(value).expect("a whole number below 2^53")
}

/// The design of the stage that passes [0, p] cycles per sample, p = `passband`, for an attenuation
/// of A = `attenuation` decibels: its [`order`] and its [`coefficients`].
///
/// # Errors
///
/// As [`order`] and [`coefficients`] give them.
pub fn design(passband: f64, attenuation: f64) -> Result<Design, Error> {
    let order = order(passband, attenuation)?;
    let coefficients = coefficients_of(&selectivity(passband), passband, order)?;
    let bound = bound(passband, &coefficients).ok_or(Error::Passband)?;
    Ok(Design {
        passband,
        attenuation,
        order,
        coefficients,
        bound,
    })
}

/// The group delay at 0 Hz of the stage of these coefficients, in samples of its higher rate: the
/// mean of its paths' delays there, a section delaying by 2(1 − a)/(1 + a) and path 1 by one sample
/// more than its sections, so that the mean is half of all the sections' delays and that sample.
/// Summed in double-double and rounded once, within μ of itself and (n + 2)·11u² more, n the
/// coefficients' count.
#[must_use]
pub fn delay(coefficients: &[f64]) -> f64 {
    let one = DoubleDouble::from_f64(1.0);
    let sections = coefficients.iter().fold(DoubleDouble::from_f64(0.0), |sum, &a| {
        let a = DoubleDouble::from_f64(a);
        sum + ((one - a) / (one + a)).scaled(1)
    });
    (sections + one).scaled(-1).to_f64()
}

/// The response H = (A₀(z²) + z⁻¹A₁(z²))/2 at z = e^(2πit), t = `turns` cycles per sample of the
/// stage's higher rate, as (real, imaginary) parts in double-double, each section
/// (a + z⁻²)/(1 + az⁻²) taken as
///
/// ((2(1 + a²)cos²ω − (1 − a)²) − i sin 2ω (1 − a)(1 + a))/((1 − a)² + 4a cos²ω), ω = 2πt,
///
/// whose terms are at most twice the denominator, so that none cancels where cos 2ω nears −1 and a
/// nears 1: with ω's cosine and sine within 71u² and 51u² of themselves, each section, of size 1,
/// is within 300u² of itself, and each product of a path adds 20u². |H| ≤ 1, so that each part is
/// within (320n + 300)u² of its value, n the coefficients' count.
#[must_use]
pub fn response_dd(coefficients: &[f64], turns: f64) -> (DoubleDouble, DoubleDouble) {
    let one = DoubleDouble::from_f64(1.0);
    let (cosine, sine) = cos_sin_2pi_dd(DoubleDouble::from_f64(turns));
    let double = (sine * cosine).scaled(1);
    let square = cosine * cosine;
    let mut paths = [(one, DoubleDouble::from_f64(0.0)); 2];
    for (c, &a) in coefficients.iter().enumerate() {
        let a = DoubleDouble::from_f64(a);
        let below = one - a;
        let below_square = below * below;
        let real = ((one + a * a) * square).scaled(1) - below_square;
        let imaginary = -(double * (below * (one + a)));
        let denominator = below_square + (a * square).scaled(2);
        let section = (real / denominator, imaginary / denominator);
        let path = &mut paths[c % 2];
        *path = (
            path.0 * section.0 - path.1 * section.1,
            path.0 * section.1 + path.1 * section.0,
        );
    }
    let [first, second] = paths;
    // z⁻¹A₁ with z⁻¹ = cos ω − i sin ω.
    let later = (cosine * second.0 + sine * second.1, cosine * second.1 - sine * second.0);
    ((first.0 + later.0).scaled(-1), (first.1 + later.1).scaled(-1))
}

/// [`response_dd`] rounded once a part: each part within u of itself and (320n + 300)u² more.
#[must_use]
pub fn response(coefficients: &[f64], turns: f64) -> (f64, f64) {
    let (re, im) = response_dd(coefficients, turns);
    (re.to_f64() + 0.0, im.to_f64() + 0.0)
}
