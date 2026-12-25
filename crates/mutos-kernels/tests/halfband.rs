// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The resampling stages' designs against mpmath (`scripts/halfband_references.py`): the elliptic
//! halfbands' nomes, orders, coefficients, delays, responses and stopbands, and the taps,
//! stopbands, passbands and responses of the Kaiser-windowed halfbands and of the edges and the points of their
//! bounds, each within the bound that its documentation states; the designs' conditions; their refusals; and plans of
//! stages, with all that folds through them, from 0 up to the Nyquist frequency.

mod common;

use mutos_kernels::halfband::{ATTESTED, Error, Kind, Plan, Specification, Stage, elliptic, kaiser, specifications};
use mutos_math::dd::{DoubleDouble, LOG2_10};
use mutos_math::elementary::{cos2pi, exp2_dd};

/// u = 2⁻⁵³.
const U: f64 = f64::EPSILON / 2.0;

/// u² = 2⁻¹⁰⁶.
const U2: f64 = f64::from_bits((1023 - 106) << 52);

fn bits(word: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(word, 16).expect("a binary64 in hexadecimal"))
}

fn integer(word: &str) -> u64 {
    word.parse().expect("an integer in decimal")
}

/// The reference lines of one kind, split into their words after the kind.
fn lines(kind: &str) -> impl Iterator<Item = Vec<&'static str>> + '_ {
    include_str!("data/halfband.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(move |words| words.first() == Some(&kind))
        .map(|words| words[1..].to_vec())
}

/// A double-double's value as the nearest binary64 and the rest, from two words.
fn value(words: &[&str]) -> (f64, f64) {
    (bits(words[0]), bits(words[1]))
}

/// Whether `got` is the nearest binary64 to (hi, lo), or, `near` a midpoint, the other beside it.
fn rounds(got: f64, (hi, lo): (f64, f64), near: bool) -> bool {
    got.to_bits() == hi.to_bits()
        || (near && got.to_bits() == if lo > 0.0 { hi.next_up() } else { hi.next_down() }.to_bits())
}

#[test]
fn nomes_are_rounded_once() {
    let mut count = 0;
    for words in lines("nome") {
        let p = bits(words[0]);
        let want = value(&words[1..3]);
        let got = elliptic::nome(p).expect("a nome of a passband in (0, 1/4)");
        assert!(
            rounds(got, want, words[3] == "1"),
            "nome({p:e}) = {got:e}, want {:e}",
            want.0
        );
        count += 1;
    }
    assert!(count > 100, "the nomes were read");
}

#[test]
fn orders_are_the_least_odd_numbers() {
    let mut count = 0;
    for words in lines("order") {
        let (p, attenuation, want) = (bits(words[0]), bits(words[1]), integer(words[2]));
        if words[3] == "1" {
            continue;
        }
        let got = elliptic::order(p, attenuation).expect("an order");
        assert_eq!(got, want, "order({p:e}, {attenuation:e})");
        count += 1;
    }
    assert!(count > 300, "the orders were read");
}

/// A reference design: p, N and each coefficient's exact value as a double-double's two parts.
type Design = (f64, u64, Vec<(f64, f64)>);

/// The reference designs.
fn designs() -> Vec<Design> {
    let mut out: Vec<Design> = Vec::new();
    for words in lines("coefficient") {
        let (p, n) = (bits(words[0]), integer(words[1]));
        let a = value(&words[3..5]);
        match out.last_mut() {
            Some(last) if last.0.to_bits() == p.to_bits() && last.1 == n => last.2.push(a),
            _ => out.push((p, n, vec![a])),
        }
    }
    out
}

#[test]
fn coefficients_lie_within_their_bound() {
    let designs = designs();
    assert!(designs.len() >= 10, "the designs were read");
    for (p, n, exact) in designs {
        let got = elliptic::coefficients(p, n).expect("coefficients");
        assert_eq!(got.len(), exact.len());
        for (c, (&a, &(hi, lo))) in got.iter().zip(&exact).enumerate() {
            let error = (a - hi) - lo;
            assert!(
                error.abs() <= U * hi.abs() + f64::from_bits((1023 - 90) << 52),
                "a{} of ({p:e}, {n}) = {a:e}, want {hi:e} + {lo:e}",
                c + 1
            );
            assert!((0.0..1.0).contains(&a), "a coefficient in [0, 1 − u]");
        }
    }
}

#[test]
fn designs_take_their_order_and_coefficients() {
    for (p, attenuation) in [(0.2, 150.0), (0.1, 60.0), (0.249, 200.0), (1e-200, 100.0)] {
        let design = elliptic::design(p, attenuation).expect("a design");
        assert_eq!(design.order, elliptic::order(p, attenuation).expect("an order"));
        assert_eq!(
            design.coefficients,
            elliptic::coefficients(p, design.order).expect("coefficients")
        );
    }
    // Above u's attenuation every design is the one for it, and below 2⁻⁹⁰⁰ dB it is of order 1.
    for p in [0.01, 0.2, 0.2499] {
        assert_eq!(elliptic::order(p, 1e300), elliptic::order(p, ATTESTED));
        assert_eq!(elliptic::order(p, f64::INFINITY), elliptic::order(p, ATTESTED));
        assert_eq!(elliptic::order(p, 1e-300), Ok(1));
    }
    // The first coefficient a design takes from a tiny passband is that of the nome 0: x = sin z′.
    assert_eq!(
        elliptic::coefficients(1e-300, 3).expect("coefficients"),
        vec![1.0 / 3.0]
    );
    assert_eq!(
        elliptic::coefficients(0.1, 1).expect("no coefficient"),
        Vec::<f64>::new()
    );
}

/// The coefficients of the reference designs, rounded to binary64 as their references were.
fn rounded_designs() -> Vec<(f64, u64, Vec<f64>)> {
    designs()
        .into_iter()
        .map(|(p, n, exact)| (p, n, exact.iter().map(|&(hi, _)| hi).collect()))
        .collect()
}

#[test]
fn delays_lie_within_their_bound() {
    let designs = rounded_designs();
    for words in lines("delay") {
        let (p, n) = (bits(words[0]), integer(words[1]));
        let (hi, lo) = value(&words[2..4]);
        let (_, _, a) = designs
            .iter()
            .find(|(q, m, _)| q.to_bits() == p.to_bits() && *m == n)
            .expect("the delay's design");
        let got = elliptic::delay(a);
        let count = f64::from(u32::try_from(a.len()).expect("a count"));
        let bound = U * (1.0 + 2.0_f64.powi(-40)) * hi.abs() + (count + 2.0) * 11.0 * U2 * hi.abs();
        assert!(
            ((got - hi) - lo).abs() <= bound,
            "delay of ({p:e}, {n}) = {got:e}, want {hi:e}"
        );
    }
}

/// Panics unless a response in double-double lies within a bound of the reference's, besides what this as a double-double is off
/// by, and `rounded` is it rounded once a part.
fn responds(
    (re, im): (DoubleDouble, DoubleDouble),
    rounded: (f64, f64),
    want: [(f64, f64); 2],
    bound: f64,
    what: &str,
) {
    for ((got, once), (hi, lo)) in [(re, rounded.0), (im, rounded.1)].into_iter().zip(want) {
        let error = (got - DoubleDouble { hi, lo }).hi.abs();
        assert!(
            error <= U2.mul_add(hi.abs(), bound),
            "{what}: {:e}, {error:e} off {hi:e}, beyond {bound:e}",
            got.hi
        );
        assert!(
            (DoubleDouble::from_f64(once) - got).hi.abs() <= U * got.hi.abs(),
            "{what}: {once:e} is not {:e} rounded once",
            got.hi
        );
    }
}

#[test]
fn elliptic_responses_lie_within_their_bound() {
    let designs = rounded_designs();
    let mut count = 0;
    for words in lines("eresponse") {
        let (p, n, t) = (bits(words[0]), integer(words[1]), bits(words[2]));
        let re = value(&words[3..5]);
        let im = value(&words[5..7]);
        let (_, _, a) = designs
            .iter()
            .find(|(q, m, _)| q.to_bits() == p.to_bits() && *m == n)
            .expect("the response's design");
        let size = f64::from(u32::try_from(a.len()).expect("a count"));
        let bound = 320.0_f64.mul_add(size, 300.0) * U2;
        let what = format!("response of ({p:e}, {n}) at {t}");
        let (got, rounded) = (elliptic::response_dd(a, t), elliptic::response(a, t));
        responds(got, rounded, [re, im], bound, &what);
        count += 1;
    }
    assert!(count > 100, "the responses were read");
}

/// The square of the magnitude of a response in double-double.
fn power((re, im): (DoubleDouble, DoubleDouble)) -> DoubleDouble {
    re * re + im * im
}

/// 10^(−A/20) in double-double, within some 100u² of itself.
fn left_by(attenuation: f64) -> DoubleDouble {
    exp2_dd(LOG2_10.mul_f64(attenuation).div_f64(-20.0))
}

#[test]
fn elliptic_stages_are_power_complementary() {
    // |H(t)|² + |H(1/2 − t)|² = 1 for the mean of two allpass paths. Each part of a response is within b = (320n + 300)u² of
    // itself, and is at most 1: the four squares are off by 2b each at most, and by some u² more by their own roundings. The
    // frequencies are such that both are exact.
    for (p, attenuation) in [(0.2, 150.0), (0.249, 120.0), (0.05, 40.0)] {
        let design = elliptic::design(p, attenuation).expect("a design");
        let count = f64::from(u32::try_from(design.coefficients.len()).expect("a count"));
        let bound = 9.0 * 320.0_f64.mul_add(count, 300.0) * U2;
        for turns in (0..=64)
            .map(|i| f64::from(i) / 256.0)
            .chain([2.0_f64.powi(-40), 0.25 - 2.0_f64.powi(-40)])
        {
            let total = power(elliptic::response_dd(&design.coefficients, turns))
                + power(elliptic::response_dd(&design.coefficients, 0.5 - turns));
            let off = (total - DoubleDouble::from_f64(1.0)).hi.abs();
            assert!(
                off <= bound,
                "|H|² + |H′|² is {off:e} off 1 at {turns} for ({p}, {attenuation})"
            );
        }
    }
}

#[test]
fn elliptic_bounds_hold_their_stopbands() {
    let designs = rounded_designs();
    let mut count = 0;
    for words in lines("epeak") {
        let (p, n) = (bits(words[0]), integer(words[1]));
        let (peak, _) = value(&words[2..4]);
        let (_, _, a) = designs
            .iter()
            .find(|(q, m, _)| q.to_bits() == p.to_bits() && *m == n)
            .expect("the design");
        let bound = elliptic::bound(p, a).expect("a bound");
        assert!(
            bound >= peak,
            "the bound {bound:e} holds the peak {peak:e} of ({p:e}, {n})"
        );
        // It lies above by what the coefficients' rounding may make alone, which it counts as if every coefficient erred by as
        // much as it can, and that is twice this at most.
        let moved = moved(a);
        assert!(
            bound <= (peak + 2.0 * moved) * (1.0 + 2.0_f64.powi(-30)),
            "the bound {bound:e} lies within the coefficients' rounding of the peak {peak:e} of ({p:e}, {n})"
        );
        count += 1;
    }
    assert!(count >= 12, "the peaks were read");
    for p in [0.0, 0.25, f64::NAN] {
        assert_eq!(elliptic::bound(p, &[0.5]), None);
    }
    // A coefficient at 1 − u may be a section's that has its poles on the unit circle, of which nothing is attested.
    assert_eq!(elliptic::bound(0.2, &[elliptic::BELOW_ONE]), Some(1.0));
}

/// What the rounding of these coefficients may move a response by at most, Σ e/((1 − a − e)(1 + a)), e = ua + 2⁻⁹⁰.
fn moved(coefficients: &[f64]) -> f64 {
    let of = |a: f64| {
        let error = U.mul_add(a, 2.0_f64.powi(-90));
        error / ((1.0 - a - error) * (1.0 + a))
    };
    coefficients.iter().map(|&a| of(a)).sum::<f64>() * (1.0 + 2.0_f64.powi(-40))
}

#[test]
fn elliptic_designs_meet_their_attenuation() {
    for (p, attenuation) in [
        (0.2, 150.0),
        (0.245, 150.0),
        (0.125, 150.0),
        (0.1, 100.0),
        (0.249, 120.0),
        (0.05, 60.0),
        (0.2, 250.0),
        (0.2, 1000.0),
        (1e-300, 100.0),
        (0.24, 0.01),
    ] {
        let design = elliptic::design(p, attenuation).expect("a design");
        let most = left_by(attenuation.min(ATTESTED)).to_f64() + moved(&design.coefficients);
        assert!(
            design.bound <= most * (1.0 + 2.0_f64.powi(-38)),
            "a stopband of {:e} at most for ({p}, {attenuation}), above {most:e}",
            design.bound
        );
        // Each part of a response is within some 2⁻⁹⁰ of itself.
        let most = DoubleDouble::from_f64(design.bound) + DoubleDouble::from_f64(2.0_f64.powi(-88));
        // The furthest one from 1/2 is taken a unit of its last place closer, so that no rounding leaves the stopband.
        let furthest = (0.5 - p).next_up().min(0.5);
        for t in (0..=400)
            .map(|i| 0.5 - p * f64::from(i) / 400.0)
            .chain([furthest, 0.5_f64.next_down()])
            .filter(|t| (furthest..=0.5).contains(t))
        {
            let size = power(elliptic::response_dd(&design.coefficients, t));
            assert!(
                (size - most * most).hi <= 0.0,
                "|H({t})|² = {:e} for ({p}, {attenuation}), above the square of {:e}",
                size.hi,
                design.bound
            );
        }
    }
}

#[test]
fn taps_are_rounded_once() {
    let mut count = 0;
    for words in lines("tap") {
        let (d, n, beta) = (integer(words[0]), integer(words[1]), bits(words[2]));
        let (hi, lo) = value(&words[3..5]);
        // Every tap of a halfband of a million taps would take long; its first ones suffice.
        let taps = if d > 100_000 {
            continue;
        } else {
            kaiser::taps(d, beta).expect("taps")
        };
        let got = taps[usize::try_from(n).expect("an index")];
        let bound = if hi.abs() < f64::MIN_POSITIVE {
            f64::from_bits(1)
        } else {
            U * (1.0 + 2.0_f64.powi(-38)) * hi.abs()
        };
        assert!(
            ((got - hi) - lo).abs() <= bound,
            "h{n} of ({d}, {beta}) = {got:e}, want {hi:e} + {lo:e}"
        );
        count += 1;
    }
    assert!(count > 100, "the taps were read");
}

#[test]
fn bounds_hold_their_stopbands() {
    let mut count = 0;
    for words in lines("peak") {
        let (d, beta, p) = (integer(words[0]), bits(words[1]), bits(words[2]));
        let (peak, _) = value(&words[3..5]);
        let taps = kaiser::taps(d, beta).expect("taps");
        let mut sum = 0.0;
        for &h in &taps {
            sum += h;
        }
        assert_eq!(
            sum.to_bits(),
            bits(words[5]).to_bits(),
            "the taps of ({d}, {beta}) are the reference's"
        );
        let bound = kaiser::bound(&taps, p).expect("a bound");
        assert!(
            bound.value >= peak,
            "the bound {:e} holds the peak {peak:e} of ({d}, {beta}, {p})",
            bound.value
        );
        assert!(
            bound.value <= highest(peak, &bound, d),
            "the bound {:e} lies within 2 % of the peak {peak:e} and its rounding",
            bound.value
        );
        count += 1;
    }
    assert!(count >= 6, "the peaks were read");
    // Of a stopband far below what binary64 attests, little is found beside what the sums may round by.
    let half = kaiser::half_length(400.0, 0.3).expect("a length");
    let taps = kaiser::taps(half, kaiser::beta(400.0)).expect("taps");
    let bound = kaiser::bound(&taps, 0.1).expect("a bound");
    let rounding = bound.rounding / bound.divisor;
    assert!(bound.value >= rounding && bound.value <= 1.5 * rounding, "{bound:?}");
}

/// What a bound of a peak comes to at most: the largest sum at its points is the peak and its rounding at most, to which the bound
/// adds the rounding again, over the divisor, and some roundings of its own. Its points reach 4u further than the band, over
/// which a cosine polynomial of degree d grows by some 4du of itself.
fn highest(peak: f64, bound: &kaiser::Bound, half: u64) -> f64 {
    let half = f64::from(u32::try_from(half).expect("a half length"));
    2.0_f64.mul_add(bound.rounding, peak) / bound.divisor * 8.0_f64.mul_add(half, 12.0).mul_add(U, 1.0)
}

#[test]
fn edges_taps_are_rounded_once() {
    let mut count = 0;
    let mut last: Option<(u64, f64, f64, Vec<f64>)> = None;
    for words in lines("edgetap") {
        let (d, n, t, beta) = (integer(words[0]), integer(words[1]), bits(words[2]), bits(words[3]));
        let (hi, lo) = value(&words[4..6]);
        // Every tap of an edge of a million taps would take long.
        if d > 100_000 {
            continue;
        }
        let known = last
            .take()
            .filter(|(its, at, by, _)| (*its, at.to_bits(), by.to_bits()) == (d, t.to_bits(), beta.to_bits()));
        let taps = known.map_or_else(|| kaiser::edge_taps(d, t, beta).expect("taps"), |(.., taps)| taps);
        let got = taps[usize::try_from(n).expect("an index")];
        let bound = if hi.abs() < f64::MIN_POSITIVE {
            f64::from_bits(1)
        } else {
            U * (1.0 + 2.0_f64.powi(-38)) * hi.abs()
        };
        assert!(
            ((got - hi) - lo).abs() <= bound,
            "h{n} of ({d}, {t}, {beta}) = {got:e}, want {hi:e} + {lo:e}"
        );
        count += 1;
        last = Some((d, t, beta, taps));
    }
    assert!(count > 150, "the taps were read");
}

/// The taps of the edge that a line of references is of, and the bits of their sum.
fn edge_of(d: u64, beta: f64, p: f64) -> (Vec<f64>, u64) {
    let taps = kaiser::edge_taps(d, f64::midpoint(p, 0.25), beta).expect("taps");
    let mut sum = 0.0;
    for &h in &taps {
        sum += h;
    }
    (taps, sum.to_bits())
}

#[test]
fn bounds_hold_the_bands_of_edges() {
    let mut count = 0;
    for words in lines("edgepeak") {
        let (d, beta, p) = (integer(words[0]), bits(words[1]), bits(words[2]));
        let ((stop, _), (pass, _)) = (value(&words[3..5]), value(&words[5..7]));
        let (taps, sum) = edge_of(d, beta, p);
        assert_eq!(
            sum,
            bits(words[7]).to_bits(),
            "the taps of ({d}, {beta}) are the reference's"
        );
        let stopband = kaiser::bound(&taps, 0.25).expect("a bound");
        let passband = kaiser::ripple(&taps, p).expect("a bound");
        for (what, peak, bound) in [("stopband", stop, stopband), ("passband", pass, passband)] {
            assert!(
                bound.value >= peak && bound.value <= highest(peak, &bound, d),
                "the {what}'s bound {:e} of ({d}, {beta}, {p}) for its peak {peak:e}",
                bound.value
            );
        }
        count += 1;
    }
    assert!(count >= 5, "the peaks were read");
}

#[test]
fn responses_of_edges_lie_within_their_bound() {
    let mut count = 0;
    for words in lines("edgeresponse") {
        let (d, beta, p, t) = (integer(words[0]), bits(words[1]), bits(words[2]), bits(words[3]));
        let (taps, _) = edge_of(d, beta, p);
        let size: f64 = taps[0] + taps[1..].iter().map(|h| 2.0 * h.abs()).sum::<f64>();
        let half = f64::from(u32::try_from(d).expect("a half length"));
        let bound = 3.0_f64.mul_add(half, 160.0) * U2 * size;
        let what = format!("response of ({d}, {beta}, {p}) at {t}");
        let want = [value(&words[4..6]), value(&words[6..8])];
        let (got, rounded) = (kaiser::response_dd(&taps, t), kaiser::response(&taps, t));
        responds(got, rounded, want, bound, &what);
        count += 1;
    }
    assert!(count > 80, "the responses were read");
}

#[test]
fn bounds_between_two_frequencies_half_a_turn_apart() {
    // Of a halfband, whose responses at t and at 1/2 − t sum to 1, of an edge, and of taps the even ones of which give much more
    // than the odd ones, or which give the most at a quarter of the rate, as no design has them.
    let halfband = kaiser::design(0.125, 100.0).expect("a halfband").taps;
    let edge = kaiser::edge(0.2, 60.0).expect("an edge").taps;
    let uneven = vec![0.75, 0.0625, 0.25, 0.03125, 0.125];
    let late = vec![0.75, 0.0625, -0.25, 0.03125, 0.125];
    for (what, taps) in [
        ("a halfband", &halfband),
        ("an edge", &edge),
        ("uneven taps", &uneven),
        ("late ones", &late),
    ] {
        let (largest, paired) = (
            kaiser::largest(taps).expect("a bound"),
            kaiser::paired(taps).expect("a bound"),
        );
        // The largest values at the points of a grid lie below the largest ones, by the cosine of half a step's angle
        // times d at most, and a bound lies above by the cosine of a sixteenth of π, but for its roundings.
        let half = f64::from(u32::try_from(taps.len() - 1).expect("a half length"));
        let above = (1.0 + 2.0_f64.powi(-30)) / (cos2pi(1.0 / 32.0) * cos2pi(half / 16_000.0));
        let (mut most, mut sum) = (0.0_f64, 0.0_f64);
        for i in 0..=2000 {
            let t = f64::from(i) / 8000.0;
            let size = |t: f64| power(kaiser::response_dd(taps, t)).sqrt().to_f64();
            most = most.max(size(t));
            sum = sum.max(size(t) + size(0.5 - t));
        }
        assert!(
            largest >= most && paired >= sum && largest <= above * most && paired <= above * sum,
            "{what}: {most} and {sum} at most, within {largest} and {paired}"
        );
    }
}

#[test]
fn kaiser_responses_lie_within_their_bound() {
    let mut count = 0;
    for words in lines("kresponse") {
        let (d, beta, t) = (integer(words[0]), bits(words[1]), bits(words[2]));
        let re = value(&words[3..5]);
        let im = value(&words[5..7]);
        let taps = kaiser::taps(d, beta).expect("taps");
        let size: f64 = taps[0] + taps[1..].iter().map(|h| 2.0 * h.abs()).sum::<f64>();
        let half = f64::from(u32::try_from(d).expect("a half length"));
        let bound = 3.0_f64.mul_add(half, 160.0) * U2 * size;
        let what = format!("response of ({d}, {beta}) at {t}");
        let (got, rounded) = (kaiser::response_dd(&taps, t), kaiser::response(&taps, t));
        responds(got, rounded, [re, im], bound, &what);
        count += 1;
    }
    assert!(count > 50, "the responses were read");
}

#[test]
fn points_lie_within_their_bound() {
    let mut count = 0;
    for words in lines("point") {
        let (total, i, stop) = (integer(words[0]), integer(words[1]), bits(words[2]));
        let (hi, lo) = value(&words[3..5]);
        let term = bits(words[5]);
        let (high, low) = kaiser::point(i, total, stop);
        let scale = if 2 * i <= total { hi.abs() } else { term };
        let error = ((high - hi) + (low - lo)).abs();
        assert!(
            error <= 1.001 * U * scale + f64::from_bits(4),
            "point {i} of {total} at S = {stop:e}: {high:e} + {low:e}, want {hi:e}"
        );
        count += 1;
    }
    assert!(count > 200, "the points were read");
}

#[test]
fn kaiser_estimates() {
    assert_eq!(kaiser::beta(150.0).to_bits(), (0.1102_f64 * (150.0 - 8.7)).to_bits());
    assert_eq!(kaiser::beta(21.0), 0.0);
    assert_eq!(kaiser::beta(20.0), 0.0);
    let mut last = 0.0;
    for a in 21..=60 {
        let beta = kaiser::beta(f64::from(a));
        assert!(beta >= last, "β rises with the attenuation");
        last = beta;
    }
    // L = 2d + 1 is one less than a multiple of 4, at least 3.
    for (attenuation, transition) in [(150.0, 0.01), (20.0, 0.4), (319.0, 1e-3), (8.0, 0.4)] {
        let d = kaiser::half_length(attenuation, transition).expect("a length");
        assert!(d % 2 == 1 && (2 * d + 1) % 4 == 3, "d = {d}");
    }
    assert_eq!(kaiser::half_length(f64::NAN, 0.1), None);
    assert_eq!(kaiser::half_length(150.0, 0.0), None);
}

#[test]
fn kaiser_designs_meet_their_condition_first_on_their_way() {
    for (p, attenuation) in [
        (0.125, 150.0),
        (0.1, 100.0),
        (0.2, 60.0),
        (0.24, 150.0),
        (0.05, 300.0),
        (0.2, 8.0),
    ] {
        // The exponent of 10^(−A/20), at most 53 in size, is rounded three times on its way, which moves the power by 111u at
        // most, and the power is rounded itself.
        let target = left_by(attenuation).to_f64();
        let (low, high) = (target * 113.0_f64.mul_add(-U, 1.0), target * 113.0_f64.mul_add(U, 1.0));
        for edge in [false, true] {
            let (made, transition) = if edge {
                (kaiser::edge(p, attenuation), 0.25 - p)
            } else {
                (kaiser::design(p, attenuation), 0.5 - 2.0 * p)
            };
            let design = made.expect("a design");
            let taps_of = |d: u64, beta: f64| {
                if edge {
                    edge_of(d, beta, p).0
                } else {
                    kaiser::taps(d, beta).expect("taps")
                }
            };
            // What an edge and a halfband stop, and what they pass, of which a halfband's is the same.
            let bounds_of = |taps: &[f64]| {
                let stopped = kaiser::bound(taps, if edge { 0.25 } else { p }).expect("a bound").value;
                let passed = if edge {
                    kaiser::ripple(taps, p).expect("a bound").value
                } else {
                    stopped
                };
                (stopped, passed)
            };
            let worse = design.bound.max(design.ripple);
            assert!(worse <= high.max(design.floor), "the design meets its condition");
            assert_eq!((design.bound, design.ripple), bounds_of(&design.taps));
            assert_eq!(
                design.taps,
                taps_of(u64::try_from(design.taps.len() - 1).expect("d"), design.beta)
            );
            assert_eq!(design.attenuation, attenuation);
            // One decibel less of design attenuation did not meet it, unless the design is the first.
            let before = design.estimated - 1.0;
            if before >= attenuation.min(ATTESTED) {
                let d = kaiser::half_length(before, transition).expect("a length");
                let (stopped, passed) = bounds_of(&taps_of(d, kaiser::beta(before)));
                assert!(
                    stopped.max(passed) > low,
                    "the design before did not meet the condition"
                );
            }
        }
    }
    // Above u's attenuation every design is the one for it.
    for made in [kaiser::design, kaiser::edge] {
        let high = made(0.2, 1000.0).expect("a design");
        let attested = made(0.2, ATTESTED).expect("a design");
        assert_eq!(high.taps, attested.taps);
    }
}

#[test]
fn a_halfband_passes_as_much_as_it_stops() {
    // The responses at t and at 1/2 − t sum to 1, so that the passband's bound and the stopband's are of one number.
    let design = kaiser::design(0.2, 100.0).expect("a design");
    let (stopped, passed) = (
        kaiser::bound(&design.taps, 0.2).expect("a bound"),
        kaiser::ripple(&design.taps, 0.2).expect("a bound"),
    );
    assert_eq!(design.ripple, design.bound);
    assert!((stopped.value - passed.value).abs() <= 2.0 * (stopped.rounding + passed.rounding) / passed.divisor);
}

#[test]
fn refusals() {
    for p in [0.0, -0.1, 0.25, 0.3, f64::NAN, f64::INFINITY] {
        assert_eq!(elliptic::nome(p), None, "nome({p})");
        assert_eq!(elliptic::order(p, 100.0), Err(Error::Passband), "order({p})");
        assert_eq!(elliptic::coefficients(p, 5), Err(Error::Passband));
        assert_eq!(kaiser::design(p, 100.0), Err(Error::Passband));
        assert_eq!(kaiser::edge(p, 100.0), Err(Error::Passband));
    }
    for t in [0.0, -0.1, 0.5, f64::NAN] {
        assert_eq!(kaiser::edge_taps(5, t, 1.0), Err(Error::Passband), "an edge at {t}");
    }
    for attenuation in [0.0, -1.0, f64::NAN, f64::NEG_INFINITY] {
        assert_eq!(elliptic::order(0.2, attenuation), Err(Error::Attenuation));
        assert_eq!(kaiser::design(0.2, attenuation), Err(Error::Attenuation));
        assert_eq!(kaiser::edge(0.2, attenuation), Err(Error::Attenuation));
        assert_eq!(
            specifications(2, 0.4, attenuation, Kind::Elliptic),
            Err(Error::Attenuation)
        );
    }
    assert_eq!(elliptic::coefficients(0.2, 4), Err(Error::Length));
    assert_eq!(
        elliptic::coefficients(0.2, elliptic::LARGEST_ORDER + 2),
        Err(Error::Length)
    );
    assert_eq!(kaiser::taps(0, 5.0), Err(Error::Length));
    assert_eq!(kaiser::taps(5, f64::NAN), Err(Error::Length));
    assert_eq!(kaiser::taps(5, 800.0), Err(Error::Length), "I₀(800) passes binary64");
    for (taps, width) in [
        (&[][..], 0.2),
        (&[0.5], 0.2),
        (&[0.5, f64::NAN], 0.2),
        (&[0.5, 0.3], 0.26),
        (&[0.5, 0.3], 0.0),
        (&[0.5, 0.3], f64::NAN),
    ] {
        assert!(kaiser::bound(taps, width).is_none() && kaiser::ripple(taps, width).is_none());
    }
    assert!(kaiser::largest(&[0.5]).is_none() && kaiser::paired(&[0.5, f64::INFINITY]).is_none());
    assert!(matches!(kaiser::taps(1 << 50, 5.0), Err(Error::Memory(_))));
    for p in [0.0, 0.5, f64::NAN] {
        assert_eq!(specifications(2, p, 100.0, Kind::Elliptic), Err(Error::Passband));
    }
}

/// A plan's response at t cycles per sample of its highest rate, by its stages' in double-double, stage ℓ at t·2^(m−ℓ).
fn product_at(plan: &Plan, t: f64) -> (DoubleDouble, DoubleDouble) {
    let mut product = (DoubleDouble::from_f64(1.0), DoubleDouble::from_f64(0.0));
    let mut frequency = t;
    for stage in plan.stages().iter().rev() {
        let (a, b) = match stage {
            Stage::Edge(design) | Stage::Windowed(design) => kaiser::response_dd(&design.taps, frequency),
            Stage::Elliptic(design) => elliptic::response_dd(&design.coefficients, frequency),
        };
        product = (product.0 * a - product.1 * b, product.0 * b + product.1 * a);
        frequency *= 2.0;
    }
    product
}

/// Frequencies from 0 up to 1/2 cycle per sample of a base rate: right beside both ends, and evenly over the band, so many
/// 512ths apart. Each is a whole number of 2⁻⁴⁵, so that what lies whole numbers further on and is divided by a power of 2 is
/// exact.
fn over_the_band(apart: usize) -> impl Iterator<Item = f64> {
    let least = 2.0_f64.powi(-45);
    let ends = [0.0, least, 2.0_f64.powi(-30), 0.5 - 2.0_f64.powi(-30), 0.5 - least, 0.5];
    ends.into_iter()
        .chain((1..256_u16).step_by(apart).map(|i| f64::from(i) / 512.0))
}

/// The sum of the magnitudes of a plan's response at the 2ᵐ − 1 frequencies that fold onto f cycles per sample of its base rate.
fn folded(plan: &Plan, f: f64) -> f64 {
    let images = 1_u32 << plan.stages().len();
    let sizes = (1..images).map(|k| power(product_at(plan, (f + f64::from(k)) / f64::from(images))).sqrt());
    sizes.fold(DoubleDouble::from_f64(0.0), |sum, size| sum + size).to_f64()
}

/// Of a reference line of a plan of stages: their specifications, the plan for the band of the line, the largest sum of what
/// folds onto that, and where it is.
fn plan_of(words: &[&str]) -> (Vec<Specification>, Plan, f64, f64) {
    let count = usize::try_from(integer(words[0])).expect("a count of stages");
    let stages = words[2..].chunks(4).take(count);
    let specifications: Vec<Specification> = stages
        .clone()
        .map(|stage| Specification {
            kind: match stage[0] {
                "edge" => Kind::Edge,
                "windowed" => Kind::Windowed,
                _ => Kind::Elliptic,
            },
            passband: bits(stage[1]),
            attenuation: bits(stage[2]),
        })
        .collect();
    let plan = Plan::within(bits(words[1]), &specifications).expect("a plan");
    for (stage, words) in plan.stages().iter().zip(stages) {
        let length = match stage {
            Stage::Edge(design) | Stage::Windowed(design) => u64::try_from(design.taps.len() - 1).expect("d"),
            Stage::Elliptic(design) => design.order,
        };
        assert_eq!(length, integer(words[3]), "the stage that the references are of");
    }
    let rest = &words[2 + 4 * count..];
    (specifications, plan, bits(rest[0]), bits(rest[2]))
}

#[test]
fn all_that_folds_lies_within_its_bound() {
    // Against the largest sum that mpmath finds over the band that each plan is for: the whole one, from 0 up to the Nyquist
    // frequency, or the part that halfbands alone pass.
    let mut count = [0; 2];
    for words in lines("fold") {
        let (specifications, plan, largest, at) = plan_of(&words);
        let (bound, band) = (plan.aliasing(), plan.band());
        assert!(
            bound >= largest,
            "the bound {bound:e} holds {largest:e} at {at}: {words:?}"
        );
        assert!(
            bound <= 4.0 * largest,
            "the bound {bound:e} is no more than four times {largest:e}: {words:?}"
        );
        for f in over_the_band(if common::ALL { 1 } else { 8 })
            .filter(|&f| f <= band)
            .chain([band])
        {
            let sum = folded(&plan, f);
            assert!(
                sum <= bound,
                "{sum:e} folds onto {f}, beyond the bound {bound:e}: {words:?}"
            );
        }
        let whole = band >= 0.5;
        assert_eq!(whole, specifications[0].kind == Kind::Edge, "{words:?}");
        if !whole {
            // A halfband beside the base rate, whose response at the Nyquist frequency is a half or √½, folds what lies there,
            // however much it stops elsewhere, and no plan for the whole band takes it.
            assert!(folded(&plan, 0.5) >= 0.5, "what a halfband folds: {words:?}");
            assert!(matches!(Plan::new(&specifications), Err(Error::Band)), "{words:?}");
        }
        count[usize::from(whole)] += 1;
    }
    assert!(count[0] >= 2 && count[1] >= 4, "the plans were read");
}

#[test]
fn all_that_folds_is_bounded_by_what_every_stage_leaves_and_raises() {
    // The sum over the stages j of δⱼ, of gᵢ of each stage below it and rᵢ of each above, taken from the bounds of each stage
    // alone, at attenuations so low that each of them tells.
    let of = |kind, passband, attenuation| Specification {
        kind,
        passband,
        attenuation,
    };
    for specifications in [
        [
            of(Kind::Edge, 0.2, 3.0),
            of(Kind::Windowed, 0.125, 2.0),
            of(Kind::Elliptic, 0.0625, 3.0),
        ],
        [
            of(Kind::Edge, 0.24, 6.0),
            of(Kind::Elliptic, 0.125, 5.0),
            of(Kind::Windowed, 0.0625, 1.0),
        ],
    ] {
        let plan = Plan::new(&specifications).expect("a plan");
        let mut width = 0.5;
        let factors: Vec<[f64; 3]> = plan
            .stages()
            .iter()
            .map(|stage| {
                width *= 0.5;
                match stage {
                    Stage::Edge(design) | Stage::Windowed(design) => [
                        kaiser::bound(&design.taps, width).expect("a bound").value,
                        kaiser::largest(&design.taps).expect("a bound"),
                        kaiser::paired(&design.taps).expect("a bound"),
                    ],
                    Stage::Elliptic(design) => [design.bound, 1.0, std::f64::consts::SQRT_2],
                }
            })
            .collect();
        let raised = |stages: &[[f64; 3]], by: usize| stages.iter().map(|factors| factors[by]).product::<f64>();
        let all = (0..factors.len()).map(|j| raised(&factors[..j], 1) * factors[j][0] * raised(&factors[j + 1..], 2));
        let (sum, bound) = (all.sum::<f64>(), plan.aliasing());
        assert!(factors[0][1] > 1.05, "a stage that raises what it passes: {factors:?}");
        assert!(
            bound >= sum * (1.0 - 2.0_f64.powi(-48)) && bound <= sum * (1.0 + 2.0_f64.powi(-39)),
            "{bound}, {sum} by its stages: {factors:?}"
        );
    }
}

#[test]
fn plans_take_stages_alone_that_stop_what_folds_onto_their_band() {
    let of = |kind, passband| Specification {
        kind,
        passband,
        attenuation: 60.0,
    };
    let refused = |band: f64, stages: &[Specification]| {
        let plan = Plan::within(band, stages);
        assert!(matches!(plan, Err(Error::Band)), "{stages:?} for {band}: {plan:?}");
    };
    for kind in [Kind::Windowed, Kind::Elliptic] {
        // Beside the base rate no halfband serves for the whole band, and above that rate none that does not pass it.
        for stages in [
            vec![of(kind, 0.2)],
            vec![of(kind, 0.25_f64.next_down())],
            vec![of(kind, 0.24), of(kind, 0.125)],
            vec![of(Kind::Edge, 0.24), of(kind, 0.125_f64.next_down())],
            vec![of(Kind::Edge, 0.24), of(kind, 0.125), of(kind, 0.0625_f64.next_down())],
        ] {
            assert!(matches!(Plan::new(&stages), Err(Error::Band)), "{stages:?}");
            refused(0.5, &stages);
        }
        // For a part of the band, those that pass that part.
        let stages = [of(kind, 0.2), of(kind, 0.1)];
        let plan = Plan::within(0.4, &stages).expect("a plan for a part of the band");
        assert_eq!((plan.band(), plan.passed().0), (0.4, 0.4));
        refused(0.4_f64.next_up(), &stages);
        let plan = Plan::within(0.3, &stages).expect("a plan for less than they pass");
        assert_eq!((plan.band(), plan.passed().0), (0.3, 0.3));
        let plan = Plan::new(&[of(Kind::Edge, 0.2), of(kind, 0.125)]).expect("a plan for the whole band");
        assert_eq!((plan.band(), plan.passed().0), (0.5, 0.4));
    }
    for band in [0.0, -0.1, 0.5_f64.next_up(), f64::NAN, f64::INFINITY] {
        refused(band, &[of(Kind::Edge, 0.2)]);
        refused(band, &[]);
    }
    // A passband that no stage can have is told as such.
    for passband in [0.0, -0.1, 0.25, f64::NAN, f64::INFINITY] {
        for kind in [Kind::Edge, Kind::Windowed, Kind::Elliptic] {
            let plan = Plan::new(&[of(kind, passband)]);
            assert!(matches!(plan, Err(Error::Passband)), "{kind:?} of {passband}: {plan:?}");
        }
    }
}

#[test]
fn plans_stop_all_that_folds_by_the_attenuation_asked() {
    let designs = [
        (0.4, 6.0),
        (0.4, 20.0),
        (0.46, 60.0),
        (0.49, 100.0),
        (0.48, 150.0),
        (0.47, 200.0),
    ];
    let cases: Vec<(f64, f64, Kind, u32)> = designs
        .into_iter()
        .flat_map(|(passband, attenuation)| {
            [Kind::Windowed, Kind::Elliptic]
                .into_iter()
                .flat_map(move |kind| (1..=4).map(move |stages| (passband, attenuation, kind, stages)))
        })
        .collect();
    common::in_parallel(&cases, |&(passband, attenuation, kind, stages)| {
        let specifications = specifications(stages, passband, attenuation, kind).expect("specifications");
        assert_eq!(specifications[0].kind, Kind::Edge, "the stage beside the base rate");
        let plan = Plan::new(&specifications).expect("a plan");
        let what = format!("{stages} stages, {kind:?}, to {passband} at {attenuation} dB");
        let (bound, most) = (plan.aliasing(), left_by(attenuation).to_f64());
        assert!(
            bound <= most,
            "{what}: the bound {bound:e} of what folds, above {most:e}"
        );
        let (passes, ripple) = plan.passed();
        assert_eq!(passes, passband, "{what}: the passband");
        for f in over_the_band(if common::ALL { 4 } else { 64 }) {
            let sum = folded(&plan, f);
            assert!(sum <= bound, "{what}: {sum:e} folds onto {f}, beyond {bound:e}");
            if f <= passband {
                let size = power(product_at(&plan, f / f64::from(1_u32 << stages))).sqrt();
                let off = (size - DoubleDouble::from_f64(1.0)).hi.abs();
                assert!(off <= ripple, "{what}: {off:e} off 1 at {f}, beyond {ripple:e}");
            }
        }
    });
    // With no stage nothing folds.
    let none = Plan::new(&[]).expect("a plan of no stage");
    assert_eq!((none.aliasing(), none.passed()), (0.0, (0.5, 0.0)));
}

#[test]
fn plans_take_their_stages_designs() {
    let elliptic_plan =
        Plan::new(&specifications(3, 0.48, 150.0, Kind::Elliptic).expect("specifications")).expect("a plan");
    let windowed_plan =
        Plan::new(&specifications(2, 0.48, 150.0, Kind::Windowed).expect("specifications")).expect("a plan");
    let mixed = [(Kind::Windowed, 0.23, 150.0), (Kind::Elliptic, 0.115, 120.0)].map(|(kind, passband, attenuation)| {
        Specification {
            kind,
            passband,
            attenuation,
        }
    });
    let mixed_plan = Plan::within(0.46, &mixed).expect("a plan for a part of the band");
    assert_eq!(Plan::new(&[]).expect("a plan of no stage").response(0.3), (1.0, 0.0));
    for plan in [&elliptic_plan, &windowed_plan, &mixed_plan] {
        let mut delay = 0.0;
        let mut scale = 1.0;
        for stage in plan.stages() {
            scale *= 0.5;
            delay += stage.delay() * scale;
        }
        assert_eq!(plan.delay(), delay);
        for t in [
            0.0,
            2.0_f64.powi(-50),
            0.05,
            0.11,
            0.2,
            0.3,
            0.49,
            0.5_f64.next_down(),
            0.5,
        ] {
            let (re, im) = product_at(plan, t);
            let (got_re, got_im) = plan.response(t);
            for (got, want) in [(got_re, re), (got_im, im)] {
                let error = (DoubleDouble::from_f64(got) - want).hi.abs();
                assert!(
                    error <= U.mul_add(want.hi.abs(), 2.0 * plan.response_bound(t)),
                    "the response at {t}"
                );
            }
        }
    }
    // The windowed plan's delay is exact: d₁/2 + d₂/4.
    let [Stage::Edge(first), Stage::Windowed(second)] = windowed_plan.stages() else {
        panic!("an edge and a windowed stage")
    };
    let d1 = f64::from(u32::try_from(first.taps.len() - 1).expect("d"));
    let d2 = f64::from(u32::try_from(second.taps.len() - 1).expect("d"));
    assert_eq!(windowed_plan.delay(), d1 / 2.0 + d2 / 4.0);
    // The first stage, beside the base rate, is the steepest.
    assert!(first.taps.len() > second.taps.len());
}
