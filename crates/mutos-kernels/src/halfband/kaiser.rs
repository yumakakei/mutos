// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Kaiser-windowed stages: the taps of an ideal filter under a Kaiser window (Kaiser 1974), of
//! linear phase (docs/ALGORITHMS.md §2.1). A halfband is the filter of a stage between two higher
//! rates, and an edge that of the stage beside the base rate, which stops all from that rate's
//! Nyquist frequency on. Here are their taps in double-double, Kaiser's estimates of the window and
//! the length, the bounds of the stopband and of the passband by Szegő's inequality, the designs for
//! an attenuation, and the response.

use core::f64::consts::{LOG2_10, TAU};

use crate::fft::turns::cos_sin_turns_dd;
use mutos_math::dd::{DoubleDouble, FRAC_1_PI, exact_f64};
use mutos_math::eft::two_sum;
use mutos_math::elementary::{cos_sin_2pi_dd, cos_sin_quarter_pi_dd, cos2pi, exp2, log2, rounded};

use super::Error;

/// u = 2⁻⁵³.
const U: f64 = f64::EPSILON / 2.0;

/// The largest d that [`bound`] takes, 2⁴⁸ − 1: its points' angles, i/(32d) of a turn, are exact,
/// and the analysis of its sum holds, (6d + 8)u ≤ 1/2. The taps alone would take 2⁵¹ bytes there.
pub const LARGEST_HALF: u64 = (1 << 48) - 1;

/// A Kaiser-windowed stage's design.
#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    /// The passband p, in cycles per sample of the stage's higher rate.
    pub passband: f64,
    /// The attenuation A in decibels that was asked of it.
    pub attenuation: f64,
    /// Its taps hₙ, n from 0 to d, d odd: h₋ₙ = hₙ. Those of a halfband are 0 at every even n but 0.
    pub taps: Vec<f64>,
    /// Its design attenuation, the decibels for which Kaiser's estimates gave it.
    pub estimated: f64,
    /// Its window's β, Kaiser's estimate for its design attenuation.
    pub beta: f64,
    /// Its stopband's [`bound`].
    pub bound: f64,
    /// The same of its passband: how far from 1 its response is there at most. That of a halfband is its stopband's, as
    /// the responses at t and at 1/2 − t sum to 1.
    pub ripple: f64,
    /// Its floor: what its bound cannot attest below.
    pub floor: f64,
}

/// What attests a band of a Kaiser-windowed stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bound {
    /// The bound, (M + E)/c, M the largest magnitude at the points: at least the band's largest
    /// magnitude, for the taps as they are.
    pub value: f64,
    /// E, which bounds the rounding of each point's sum.
    pub rounding: f64,
    /// c, the share of the band's largest magnitude that Szegő's inequality guarantees at the
    /// points.
    pub divisor: f64,
}

/// The taps hₙ, n from 0 to d, of the Kaiser-windowed halfband of 2d + 1 taps, d = `half`, of the
/// window's β = `beta`: h₀ = 1/2, 0 at every even n other than 0, and at odd n
///
/// hₙ = sin(πn/2)/(πn) · I₀(β√(1 − (n/d)²))/I₀(β),
///
/// the ideal halfband's (1/2) sinc(n/2) under the window, + where n is 1 more than a multiple of 4
/// and − where it is 3 more.
///
/// All in double-double: I₀(x) is its power series Σ qʲ/(j!)², q = x²/4 (DLMF 10.25.2), each term
/// the one before times q/j², summed from j = 0 to the first term below 2⁻¹¹⁰ of the sum from which
/// on each term is at most half the one before. A tap's q is (β/(2d))²(d − n)(d + n), which never
/// forms 1 − (n/d)², within 16u² of itself, (d − n)(d + n) exact. The jth term is within 24ju² of
/// itself, and the terms' j averages √q I₁(2√q)/I₀(2√q) < √q = x/2 (DLMF 10.37), so that I₀ is
/// within (12x + 3.01J)u² of itself, J its terms, at most 11 000u² at the largest β that binary64
/// holds I₀(β) of, about 713.99. Divided by I₀(β), by π and by n, each tap is rounded once, the
/// window scaled by 2⁶⁰⁰ until then so that a subnormal tap is rounded once too: within
/// u(1 + 2⁻³⁸) of itself, or 2⁻¹⁰⁷⁴ where it is subnormal.
///
/// # Errors
///
/// [`Error::Length`] where d is 0 or 2⁵² or more, or where β is not finite or I₀(β) lies beyond
/// binary64; [`Error::Memory`] where the d + 1 taps' memory cannot be had.
pub fn taps(half: u64, beta: f64) -> Result<Vec<f64>, Error> {
    windowed(half, beta, 0.5, |n| match n % 4 {
        1 => Some(DoubleDouble::from_f64(1.0)),
        3 => Some(DoubleDouble::from_f64(-1.0)),
        _ => None,
    })
}

/// The taps hₙ, n from 0 to d, of the Kaiser-windowed edge of 2d + 1 taps, d = `half`, of the window's
/// β = `beta`, which goes from its passband over to its stopband about t = `cutoff` cycles per sample:
/// h₀ = 2t, and
///
/// hₙ = sin(2πnt)/(πn) · I₀(β√(1 − (n/d)²))/I₀(β),
///
/// as [`taps`] has them: nt is exact as a double-double, and its sine within 71u² of itself.
///
/// # Errors
///
/// [`Error::Passband`] where t is not in (0, 1/2), and the errors of [`taps`].
pub fn edge_taps(half: u64, cutoff: f64, beta: f64) -> Result<Vec<f64>, Error> {
    if !(cutoff > 0.0 && cutoff < 0.5) {
        return Err(Error::Passband);
    }
    windowed(half, beta, 2.0 * cutoff, |n| {
        let (hi, lo) = mutos_math::eft::two_product(exact_f64(n), cutoff);
        Some(cos_sin_2pi_dd(DoubleDouble { hi, lo }).1)
    })
}

/// The taps of 2d + 1, d = `half`, under the window of β = `beta`: `middle`, and at n from 1 on what `ideal` gives, over πn,
/// or 0 where it gives none. [`taps`] tells how.
fn windowed(half: u64, beta: f64, middle: f64, ideal: impl Fn(u64) -> Option<DoubleDouble>) -> Result<Vec<f64>, Error> {
    if half == 0 || half >= 1 << 52 || !beta.is_finite() {
        return Err(Error::Length);
    }
    let beta_dd = DoubleDouble::from_f64(beta);
    let norm = bessel_i0(beta_dd.mul_f64(beta).scaled(-2))
        .ok_or(Error::Length)?
        .scaled(-600);
    let scale = beta_dd.div_f64(exact_f64(2 * half));
    let square = scale * scale;
    let mut out = Vec::new();
    let count = usize::try_from(half)
        .ok()
        .and_then(|half| half.checked_add(1))
        .ok_or(Error::Length)?;
    out.try_reserve_exact(count).map_err(Error::Memory)?;
    out.push(middle);
    for n in 1..=half {
        let Some(ideal) = ideal(n) else {
            out.push(0.0);
            continue;
        };
        let product = DoubleDouble::from_u128(u128::from(half - n) * (u128::from(half) + u128::from(n)));
        let window = bessel_i0(square * product).ok_or(Error::Length)? / norm;
        out.push(rounded((window * FRAC_1_PI * ideal).div_f64(exact_f64(n)), -600));
    }
    Ok(out)
}

/// I₀(2√q) by its power series Σ qʲ/(j!)² in double-double, as [`taps`] says; `None` where it is
/// not finite.
fn bessel_i0(q: DoubleDouble) -> Option<DoubleDouble> {
    let tiny = f64::from_bits((1023 - 110) << 52);
    let (mut sum, mut term) = (DoubleDouble::from_f64(1.0), DoubleDouble::from_f64(1.0));
    let mut j = 1.0_f64;
    loop {
        // q/j² first, so that the product is the next term itself and overflows no sooner than it.
        term = term * q.div_f64(j * j);
        sum = sum + term;
        if !sum.hi.is_finite() {
            return None;
        }
        let next = j + 1.0;
        if term.hi <= tiny * sum.hi && 2.0 * q.hi <= next * next {
            return Some(sum);
        }
        j = next;
    }
}

/// Kaiser's estimate of the window's β for an attenuation of A = `attenuation` decibels (Kaiser
/// 1974): 0.1102(A − 8.7) above 50 dB, 0.5842(A − 21)^0.4 + 0.07886(A − 21) from 21 to 50 dB, the
/// power through [`exp2`] and [`log2`], and 0 below 21 dB, as binary64 computes them.
#[must_use]
pub fn beta(attenuation: f64) -> f64 {
    if attenuation > 50.0 {
        0.1102 * (attenuation - 8.7)
    } else if attenuation >= 21.0 {
        let above = attenuation - 21.0;
        0.5842_f64.mul_add(exp2(0.4 * log2(above)), 0.078_86 * above)
    } else {
        0.0
    }
}

/// d of Kaiser's length for an attenuation of A = `attenuation` decibels and a transition of
/// Δ = `transition` cycles per sample (Kaiser 1974): L = 2d + 1 is the least number one less than a
/// multiple of 4, and at least 3, that is at least (A − 7.95)/(2.285 · 2πΔ) + 1 as binary64 computes
/// it, so that the outermost taps are not 0. `None` where that is not a number or L would exceed
/// 2⁶⁴ − 1.
#[must_use]
pub fn half_length(attenuation: f64, transition: f64) -> Option<u64> {
    let length = (attenuation - 7.95) / (2.285 * TAU * transition) + 1.0;
    if length.is_nan() || length > 18_446_744_073_709_549_568.0 {
        return None;
    }
    let least = super::whole_u64(length.max(3.0).ceil());
    Some((least + (7 - least % 4) % 4 - 1) / 2)
}

/// The λ = −4 sin²(θ/2) of the point ψᵢ = iπ/J, i = `index` from 0 to J = `count`, of a band
/// whose sin² πw, taken up as [`bound`] takes it, is `stop`, as two binary64 whose sum it is, the
/// second 0 where the first holds it. Up to ψᵢ = π/2 it is −4 times stop·sin²(ψᵢ/2), the product in
/// double-double of the sine of i/(4J) of a turn, reduced exactly, rounded once; beyond, −4·stop
/// plus 4·stop·sin²(ψ′/2), ψ′ = π − ψᵢ, likewise rounded once, the sum carried exactly by a
/// two-sum. Either places the point within 1.001u·tan(ψᵢ/2) or 1.001u·tan(ψ′/2), at most 1.001u,
/// of iπ/J at every J, the first point and the last exactly.
///
/// # Panics
///
/// If 4J exceeds 2⁵³ − 1.
#[must_use]
pub fn point(index: u64, count: u64, stop: f64) -> (f64, f64) {
    let quarter = 4 * count;
    if 2 * index <= count {
        let sine = cos_sin_turns_dd(index, quarter).1;
        (-4.0 * (sine * sine).mul_f64(stop).to_f64(), 0.0)
    } else {
        let sine = cos_sin_turns_dd(count - index, quarter).1;
        two_sum(-4.0 * stop, 4.0 * (sine * sine).mul_f64(stop).to_f64())
    }
}

/// The bound of the stopband of the filter of these taps hₙ, n from 0 to d: of the largest magnitude of
/// its response over the w = `width` cycles per sample below half its higher rate. A halfband's w is its
/// passband p, and an edge's 1/4, which is all from the base rate's Nyquist frequency on.
///
/// With θ = π − ω the stopband is θ in [0, 2πw], where the
/// response is Σ cₖ cos kθ, c₀ = h₀ and cₖ = 2(−1)ᵏhₖ, and sin(θ/2) = sin(ψ/2) sin πw makes it a
/// cosine polynomial H̃(ψ) of degree d on [0, π], whose largest magnitude is the stopband's; by
/// Szegő's inequality that magnitude times cos(dρ) is reached at a point within ρ < π/(2d) of
/// every ψ.
///
/// The points are ψᵢ = iπ/J, i from 0 to J = 8d, each placed by [`point`] within 1.001u of iπ/J.
/// sin² πw, from double-double rounded once, is taken up by 4u, so that the points' interval of θ
/// holds the stopband. Each H̃(ψᵢ) is summed by Reinsch's modification of Clenshaw's recurrence from
/// λ: δₖ = λbₖ₊₁ + cₖ + δₖ₊₁ and bₖ = δₖ + bₖ₊₁ from k = d down to 1, b and δ 0 above d, and
/// H̃ = (λ/2)b₁ + (c₀ + δ₁), λ's second binary64, where it has one, entering each step by a fused
/// product of its own. With A = Σ k|cₖ| and B = Σ|cₖ|, the steps' roundings reach the sum through
/// the recurrence's solutions, cos kθ and its differences, of sizes at most 1 and 2 sin(θ/2), θ at
/// most π/2: by at most u((2 + 2√2)A + (3 + √2)B) as the exact bₖ and δₖ bound them; the errors
/// that the computed ones carry into later steps grow that by 1/(1 − (2 + 2√2)(d + 1)u) at most,
/// and A and B as binary64 sums them lie within 1/(1 − (d + 2)u) of themselves, so that
/// E = (u(4.9A + 4.5B) + (d + 1)2⁻¹⁰⁷³)(1 + 2w), w = (6d + 8)u, bounds the sum's error, the steps
/// that underflow among it. So the bound (M + E)/c, M the largest magnitude at the points and
/// c = cos(π/16 + 1.01ud) taken down by 4u, is at least the stopband's largest magnitude for the
/// taps as they are, and at most 2 % (0.17 dB) above it but for E; it is rounded up by its own
/// operations' errors. Its work grows as 8d².
///
/// `None` where there is no tap but h₀, where a tap is not finite, where w is not in (0, 1/4], or
/// where d is above [`LARGEST_HALF`]. It allocates nothing.
#[must_use]
pub fn bound(taps: &[f64], width: f64) -> Option<Bound> {
    extreme(
        taps,
        *taps.first()?,
        width,
        |k, h| if k % 2 == 1 { -2.0 * h } else { 2.0 * h },
    )
}

/// The bound of the passband of the filter of these taps: of the largest magnitude of its response less 1 over the first
/// `passband` cycles per sample, by the same way as [`bound`], with θ = ω, c₀ = h₀ − 1 and cₖ = 2hₖ.
///
/// `None` as there.
#[must_use]
pub fn ripple(taps: &[f64], passband: f64) -> Option<Bound> {
    // What binary64 leaves of h₀ − 1 moves the whole response by as much.
    let (constant, rest) = two_sum(*taps.first()?, -1.0);
    let bound = extreme(taps, constant, passband, |_, h| 2.0 * h)?;
    let value = (bound.value + rest.abs()) * 2.0_f64.mul_add(U, 1.0);
    Some(Bound { value, ..bound })
}

/// The bound of the largest magnitude of the response of the filter of these taps from 0 to 1/4 cycles per sample, by the same
/// way as [`bound`], with θ = ω and cₖ = 2hₖ.
///
/// `None` as there.
#[must_use]
pub fn largest(taps: &[f64]) -> Option<f64> {
    Some(extreme(taps, *taps.first()?, 0.25, |_, h| 2.0 * h)?.value)
}

/// The bound of the sum of the magnitudes of the response of the filter of these taps at any two frequencies half a turn apart,
/// t and t + 1/2, which one stage folds together. That is the larger one of the magnitudes of the sum and of the difference
/// of the two, which are twice what the even taps and what the odd ones give of the response: each of these has the same
/// magnitude at t and at 1/2 − t, and is bounded from 0 to 1/4 as in [`largest`]. The even taps of a halfband give 1/2, and
/// its sum is 1 but for its ripples.
///
/// `None` as there.
#[must_use]
pub fn paired(taps: &[f64]) -> Option<f64> {
    let even = extreme(
        taps,
        *taps.first()?,
        0.25,
        |k, h| if k % 2 == 0 { 2.0 * h } else { 0.0 },
    )?;
    let odd = extreme(taps, 0.0, 0.25, |k, h| if k % 2 == 1 { 2.0 * h } else { 0.0 })?;
    Some(2.0 * even.value.max(odd.value))
}

/// The bound of |Σ cₖ cos kθ| over θ in [0, 2πw], w = `width`, c₀ = `constant` and the others what `of` makes of each k and hₖ
/// without rounding, no more than twice as large, as [`bound`] says.
fn extreme(taps: &[f64], constant: f64, width: f64, of: impl Fn(usize, f64) -> f64 + Copy) -> Option<Bound> {
    let half = u64::try_from(taps.len().checked_sub(1)?).ok()?;
    if half == 0 || half > LARGEST_HALF || !(width > 0.0 && width <= 0.25) {
        return None;
    }
    if !taps.iter().all(|h| h.is_finite()) {
        return None;
    }
    let d = exact_f64(half);
    let sine = cos_sin_quarter_pi_dd(DoubleDouble::from_f64(4.0 * width)).1;
    let stop = (sine * sine).to_f64() * 4.0_f64.mul_add(U, 1.0);
    let divisor = cos2pi((1.01 * U * d) / TAU + 1.0 / 32.0) * 4.0_f64.mul_add(-U, 1.0);
    let growth = 6.0_f64.mul_add(d, 8.0) * U;
    if !(divisor > 0.0 && growth <= 0.5) {
        return None;
    }
    let (mut weighted, mut sum) = (0.0_f64, constant.abs());
    for (k, &h) in (1_u64..).zip(&taps[1..]) {
        let magnitude = 2.0 * h.abs();
        weighted += exact_f64(k) * magnitude;
        sum += magnitude;
    }
    let rounding =
        U.mul_add(4.9_f64.mul_add(weighted, 4.5 * sum), (d + 1.0) * f64::from_bits(2)) * 2.0_f64.mul_add(growth, 1.0);
    let points = 8 * half;
    let mut largest = 0.0_f64;
    let (mut high, mut low) = ([0.0; BESIDE], [0.0; BESIDE]);
    for from in (0..=points).step_by(BESIDE) {
        // The last ones may be fewer, whose places keep points that have been taken before.
        for (i, (high, low)) in (from..=points).zip(high.iter_mut().zip(&mut low)) {
            (*high, *low) = point(i, points, stop);
        }
        let values = cosines(taps, constant, of, [&high, &low]);
        largest = values.iter().fold(largest, |largest, value| largest.max(value.abs()));
    }
    let value = (largest + rounding) / divisor * 4.0_f64.mul_add(U, 1.0);
    value.is_finite().then_some(Bound {
        value,
        rounding,
        divisor,
    })
}

/// How many points of a bound are summed side by side, each of whose sums is a chain of steps that wait for one another.
const BESIDE: usize = 16;

/// Σ cₖ cos kθ, c₀ = `constant` and cₖ what `of` makes of k and hₖ, by Reinsch's modification of Clenshaw's recurrence, as
/// [`bound`] says, at each λ = −4 sin²(θ/2) = λ₀ + λ₁ of `high` and `low`, two binary64 with |λ₁| at most u|λ₀| as a
/// two-sum gives them: each step takes λ₁bₖ₊₁ + cₖ fused and λ₀bₖ₊₁ fused onto that, and the last
/// (λ₁/2)b₁ + c₀ fused before δ₁ and (λ₀/2)b₁ are added, so that the sum is taken at λ itself, each
/// cₖ rounded once more, at most u|cₖ| more, and λ₁'s products by u|λ₁bₖ₊₁|, of the second order; where λ₁ is 0, neither is.
fn cosines(
    taps: &[f64],
    constant: f64,
    of: impl Fn(usize, f64) -> f64,
    [high, low]: [&[f64; BESIDE]; 2],
) -> [f64; BESIDE] {
    let (mut b, mut delta) = ([0.0_f64; BESIDE], [0.0_f64; BESIDE]);
    for (k, &h) in taps.iter().enumerate().skip(1).rev() {
        let c = of(k, h);
        for ((b, delta), (high, low)) in b.iter_mut().zip(&mut delta).zip(high.iter().zip(low)) {
            *delta += high.mul_add(*b, low.mul_add(*b, c));
            *b += *delta;
        }
    }
    core::array::from_fn(|at| (0.5 * high[at]).mul_add(b[at], (0.5 * low[at]).mul_add(b[at], constant) + delta[at]))
}

/// The design of the halfband that passes [0, p] cycles per sample, p = `passband`, for an attenuation
/// of A = `attenuation` decibels: the taps of Kaiser's estimates for a design attenuation that
/// starts at A, or, where 10^(−A/20) lies below the floor of the design for A, at that floor's
/// attenuation, and rises by 1 dB at a time until the bound is at most 10^(−A/20), or the floor
/// where that is larger. The floor is four times the sum of the bound's E and what the taps'
/// rounding can change of the response, u(1 + 2⁻³⁸) times the sum of 2|hₙ| over n ≥ 1 and 2⁻¹⁰⁷³
/// a tap, over the bound's divisor: the least that the bound attests of the taps. An attenuation
/// above [`super::ATTESTED`] is taken as that.
///
/// # Errors
///
/// [`Error::Passband`] where p is not in (0, 1/4), [`Error::Attenuation`] where A is not above 0,
/// and [`Error::Length`] or [`Error::Memory`] where a design on the way has no taps or no bound.
pub fn design(passband: f64, attenuation: f64) -> Result<Design, Error> {
    let transition = 0.5 - 2.0 * passband;
    designed(passband, attenuation, transition, |half, beta| {
        let taps = taps(half, beta)?;
        let stopband = bound(&taps, passband).ok_or(Error::Length)?;
        Ok((taps, stopband, stopband))
    })
}

/// The design of the edge that passes [0, p] cycles per sample, p = `passband`, and stops all from 1/4 on, the Nyquist
/// frequency of the lower rate, for an attenuation of A = `attenuation` decibels, as [`design`] finds it: both the
/// stopband's bound and the passband's are at most 10^(−A/20), or the larger floor of both.
///
/// Between p and 1/4 its response falls from 1 to 0. No filter can do without this band: the narrower it is, the longer the
/// filter, whose length in seconds alone decides how many hertz it has.
///
/// # Errors
///
/// As [`design`].
pub fn edge(passband: f64, attenuation: f64) -> Result<Design, Error> {
    designed(passband, attenuation, 0.25 - passband, |half, beta| {
        let taps = edge_taps(half, f64::midpoint(passband, 0.25), beta)?;
        let stopband = bound(&taps, 0.25).ok_or(Error::Length)?;
        let passed = ripple(&taps, passband).ok_or(Error::Length)?;
        Ok((taps, stopband, passed))
    })
}

/// The first design on the way that [`design`] tells, for a transition of so many cycles per sample: `stage` gives the taps for
/// a half length and a β, and the bounds of the stopband and of the passband.
fn designed(
    passband: f64,
    attenuation: f64,
    transition: f64,
    stage: impl Fn(u64, f64) -> Result<(Vec<f64>, Bound, Bound), Error>,
) -> Result<Design, Error> {
    if !(passband > 0.0 && passband < 0.25) {
        return Err(Error::Passband);
    }
    if attenuation.is_nan() || attenuation <= 0.0 {
        return Err(Error::Attenuation);
    }
    let attenuation = attenuation.min(super::ATTESTED);
    // The design of Kaiser's estimates for a design attenuation, with its bounds and its floor.
    let estimate = |estimated: f64| {
        let beta = beta(estimated);
        let half = half_length(estimated, transition).ok_or(Error::Length)?;
        let (taps, stopband, passed) = stage(half, beta)?;
        let weight: f64 = taps.iter().skip(1).map(|h| 2.0 * h.abs()).sum();
        let changed = (1.0 + f64::from_bits((1023 - 38) << 52)) * U * weight + exact_f64(half) * f64::from_bits(2);
        let floor = |bound: Bound| 4.0 * (bound.rounding + changed) / bound.divisor;
        Ok::<_, Error>(Design {
            passband,
            attenuation,
            taps,
            estimated,
            beta,
            bound: stopband.value,
            ripple: passed.value,
            floor: floor(stopband).max(floor(passed)),
        })
    };
    let target = exp2(-(attenuation * LOG2_10) / 20.0);
    let mut current = estimate(attenuation)?;
    if target < current.floor {
        current = estimate(-(20.0 / LOG2_10) * log2(current.floor))?;
    }
    while current.bound.max(current.ripple) > target.max(current.floor) {
        current = estimate(current.estimated + 1.0)?;
    }
    Ok(current)
}

/// The response H(z) = Σ hₙz⁻⁽ⁿ⁺ᵈ⁾ of the filter of these taps hₙ, n from 0 to d, at z = e^(2πit),
/// t = `turns` cycles per sample of the stage's higher rate, as (real, imaginary) parts in
/// double-double: e^(−2πitd) times its zero-phase response Σ cₖ cos 2πkt, c₀ = h₀ and cₖ = 2hₖ,
/// each cosine of kt, exact as a double-double, within 71u² of itself; the phase td likewise. With
/// B = Σ|cₖ|, the sum is within (3d + 80)u²·B of itself, and the rotation adds 80u² of |H| ≤ B.
///
/// # Panics
///
/// If the taps number 2⁵³ or more.
#[must_use]
pub fn response_dd(taps: &[f64], turns: f64) -> (DoubleDouble, DoubleDouble) {
    let Some(last) = taps.len().checked_sub(1) else {
        let zero = DoubleDouble::from_f64(0.0);
        return (zero, zero);
    };
    let mut sum = DoubleDouble::from_f64(taps[0]);
    for (k, &h) in (1_u64..).zip(&taps[1..]) {
        if h != 0.0 {
            let (hi, lo) = mutos_math::eft::two_product(exact_f64(k), turns);
            let cosine = cos_sin_2pi_dd(DoubleDouble { hi, lo }).0;
            sum = sum + cosine.mul_f64(2.0 * h);
        }
    }
    let half = exact_f64(u64::try_from(last).expect("a count of taps below 2^64"));
    let (hi, lo) = mutos_math::eft::two_product(half, turns);
    let (cosine, sine) = cos_sin_2pi_dd(DoubleDouble { hi, lo });
    (sum * cosine, -(sum * sine))
}

/// [`response_dd`] rounded once a part: each within u of itself and (3d + 160)u²·B more.
#[must_use]
pub fn response(taps: &[f64], turns: f64) -> (f64, f64) {
    let (re, im) = response_dd(taps, turns);
    (re.to_f64() + 0.0, im.to_f64() + 0.0)
}
