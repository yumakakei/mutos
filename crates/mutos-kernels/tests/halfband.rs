// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The halfband stages' designs against mpmath (`scripts/halfband_references.py`): the elliptic
//! stages' nomes, orders, coefficients, delays and responses, and the Kaiser-windowed stages' taps,
//! stopbands, responses and the points of their bound, each within the bound that its
//! documentation states; the designs' conditions; their refusals; and plans of stages.

use mutos_kernels::halfband::{ATTESTED, Error, Kind, Plan, Specification, Stage, elliptic, kaiser, specifications};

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
        let got = elliptic::response(a, t);
        let size = f64::from(u32::try_from(a.len()).expect("a count"));
        let bound = 320.0_f64.mul_add(size, 300.0) * U2;
        for (part, (hi, lo)) in [(got.0, re), (got.1, im)] {
            assert!(
                ((part - hi) - lo).abs() <= U * hi.abs() + bound,
                "response of ({p:e}, {n}) at {t}: {part:e}, want {hi:e}"
            );
        }
        count += 1;
    }
    assert!(count > 100, "the responses were read");
}

#[test]
fn elliptic_stages_are_power_complementary() {
    // |H(t)|² + |H(1/2 − t)|² = 1 for the mean of two allpass paths.
    for (p, attenuation) in [(0.2, 150.0), (0.249, 120.0), (0.05, 40.0)] {
        let design = elliptic::design(p, attenuation).expect("a design");
        for i in 0..=50 {
            let turns = f64::from(i) / 200.0;
            let (re, im) = elliptic::response(&design.coefficients, turns);
            let (mirror_re, mirror_im) = elliptic::response(&design.coefficients, 0.5 - turns);
            let total = re.mul_add(re, im * im) + mirror_re.mul_add(mirror_re, mirror_im * mirror_im);
            assert!(
                (total - 1.0).abs() < 1e-14,
                "|H|² + |H′|² = {total} at {turns} for ({p}, {attenuation})"
            );
        }
    }
}

#[test]
fn elliptic_designs_meet_their_attenuation() {
    for (p, attenuation) in [
        (0.2, 150.0),
        (0.225, 150.0),
        (0.1, 100.0),
        (0.249, 120.0),
        (0.05, 60.0),
        (0.2, 250.0),
    ] {
        let design = elliptic::design(p, attenuation).expect("a design");
        let most = 10.0_f64.powf(-attenuation / 20.0);
        // The coefficients' rounding moves the stopband by a few u.
        let allowance = 2.0_f64.powi(-48);
        for i in 0..=400 {
            let t = 0.5 - p * f64::from(i) / 400.0;
            let (re, im) = elliptic::response(&design.coefficients, t);
            let size = re.hypot(im);
            assert!(
                size <= most + allowance,
                "|H({t})| = {size:e} above {most:e} for ({p}, {attenuation})"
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
            bound.value <= 1.03 * (peak + bound.rounding),
            "the bound {:e} lies within 3 % of the peak {peak:e} and its rounding",
            bound.value
        );
        count += 1;
    }
    assert!(count >= 6, "the peaks were read");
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
        let got = kaiser::response(&taps, t);
        for (part, (hi, lo)) in [(got.0, re), (got.1, im)] {
            assert!(
                ((part - hi) - lo).abs() <= U * hi.abs() + bound,
                "response of ({d}, {beta}) at {t}: {part:e}, want {hi:e}"
            );
        }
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
    for (attenuation, transition) in [(150.0, 0.0833), (20.0, 0.4), (319.0, 1e-3), (8.0, 0.4)] {
        let d = kaiser::half_length(attenuation, transition).expect("a length");
        assert!(d % 2 == 1 && (2 * d + 1) % 4 == 3, "d = {d}");
    }
    assert_eq!(kaiser::half_length(f64::NAN, 0.1), None);
    assert_eq!(kaiser::half_length(150.0, 0.0), None);
}

#[test]
fn kaiser_designs_meet_their_condition_first_on_their_way() {
    for (p, attenuation) in [
        (0.208_333_333_333_333_3, 150.0),
        (0.1, 100.0),
        (0.2, 60.0),
        (0.225, 150.0),
        (0.05, 300.0),
    ] {
        let design = kaiser::design(p, attenuation).expect("a design");
        let target = 10.0_f64.powf(-attenuation / 20.0);
        assert!(
            design.bound <= target.max(design.floor) * (1.0 + 1e-12),
            "the design meets its condition"
        );
        assert_eq!(
            design.taps,
            kaiser::taps(u64::try_from(design.taps.len() - 1).expect("d"), design.beta).expect("taps")
        );
        assert_eq!(design.attenuation, attenuation);
        // One decibel less of design attenuation did not meet it, unless the design is the first.
        let before = design.estimated - 1.0;
        if before >= attenuation.min(ATTESTED) {
            let d = kaiser::half_length(before, 0.5 - 2.0 * p).expect("a length");
            let taps = kaiser::taps(d, kaiser::beta(before)).expect("taps");
            let bound = kaiser::bound(&taps, p).expect("a bound");
            assert!(bound.value > target, "the design before did not meet the condition");
        }
    }
    // Above u's attenuation every design is the one for it.
    let high = kaiser::design(0.2, 1000.0).expect("a design");
    let attested = kaiser::design(0.2, ATTESTED).expect("a design");
    assert_eq!(high.taps, attested.taps);
}

#[test]
fn refusals() {
    for p in [0.0, -0.1, 0.25, 0.3, f64::NAN, f64::INFINITY] {
        assert_eq!(elliptic::nome(p), None, "nome({p})");
        assert_eq!(elliptic::order(p, 100.0), Err(Error::Passband), "order({p})");
        assert_eq!(elliptic::coefficients(p, 5), Err(Error::Passband));
        assert_eq!(kaiser::design(p, 100.0), Err(Error::Passband));
    }
    for attenuation in [0.0, -1.0, f64::NAN, f64::NEG_INFINITY] {
        assert_eq!(elliptic::order(0.2, attenuation), Err(Error::Attenuation));
        assert_eq!(kaiser::design(0.2, attenuation), Err(Error::Attenuation));
    }
    assert_eq!(elliptic::coefficients(0.2, 4), Err(Error::Length));
    assert_eq!(
        elliptic::coefficients(0.2, elliptic::LARGEST_ORDER + 2),
        Err(Error::Length)
    );
    assert_eq!(kaiser::taps(0, 5.0), Err(Error::Length));
    assert_eq!(kaiser::taps(5, f64::NAN), Err(Error::Length));
    assert_eq!(kaiser::taps(5, 800.0), Err(Error::Length), "I₀(800) passes binary64");
    assert!(kaiser::bound(&[0.5], 0.2).is_none());
    assert!(kaiser::bound(&[0.5, f64::NAN], 0.2).is_none());
    assert!(kaiser::bound(&[0.5, 0.3], 0.25).is_none());
    assert!(matches!(kaiser::taps(1 << 50, 5.0), Err(Error::Memory(_))));
    for p in [0.0, 0.5, f64::NAN] {
        assert_eq!(specifications(2, p, 100.0, Kind::Elliptic), Err(Error::Passband));
    }
}

#[test]
fn plans_take_their_stages_designs() {
    let elliptic_plan =
        Plan::new(&specifications(3, 0.45, 150.0, Kind::Elliptic).expect("specifications")).expect("a plan");
    let windowed_plan =
        Plan::new(&specifications(2, 0.45, 150.0, Kind::Windowed).expect("specifications")).expect("a plan");
    let mixed = [
        Specification {
            kind: Kind::Windowed,
            passband: 0.225,
            attenuation: 150.0,
        },
        Specification {
            kind: Kind::Elliptic,
            passband: 0.1125,
            attenuation: 120.0,
        },
    ];
    let mixed_plan = Plan::new(&mixed).expect("a plan");
    assert_eq!(Plan::new(&[]).expect("a plan of no stage").response(0.3), (1.0, 0.0));
    for plan in [&elliptic_plan, &windowed_plan, &mixed_plan] {
        let stages = plan.stages();
        // Stage ℓ passes p₀/2^ℓ: the first the narrowest transition.
        let mut delay = 0.0;
        let mut scale = 1.0;
        for stage in stages {
            scale *= 0.5;
            delay += stage.delay() * scale;
        }
        assert_eq!(plan.delay(), delay);
        for t in [0.0, 0.05, 0.11, 0.2, 0.3, 0.45, 0.5] {
            // The product of the stages' responses, stage ℓ at t·2^(m−ℓ).
            let (mut re, mut im) = (1.0_f64, 0.0_f64);
            let mut frequency = t;
            for stage in stages.iter().rev() {
                let (a, b) = match stage {
                    Stage::Windowed(design) => kaiser::response(&design.taps, frequency),
                    Stage::Elliptic(design) => elliptic::response(&design.coefficients, frequency),
                };
                (re, im) = (re.mul_add(a, -(im * b)), re.mul_add(b, im * a));
                frequency *= 2.0;
            }
            let (got_re, got_im) = plan.response(t);
            let bound = plan.response_bound(t) + 1e-15 * (1.0 + re.hypot(im));
            assert!(
                (got_re - re).abs() <= bound && (got_im - im).abs() <= bound,
                "the response at {t}"
            );
        }
    }
    // The windowed plan's delay is exact: d₁/2 + d₂/4.
    let [Stage::Windowed(first), Stage::Windowed(second)] = windowed_plan.stages() else {
        panic!("two windowed stages")
    };
    let d1 = f64::from(u32::try_from(first.taps.len() - 1).expect("d"));
    let d2 = f64::from(u32::try_from(second.taps.len() - 1).expect("d"));
    assert_eq!(windowed_plan.delay(), d1 / 2.0 + d2 / 4.0);
    // The first stage, beside the base rate, is the steepest.
    assert!(first.taps.len() > second.taps.len());
}
