// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The IIR filters' designs and responses against mpmath (`scripts/iir_references.py`), from right beside 0 to right beside the
//! Nyquist frequency: the cookbook's sections and Vicanek's, each coefficient within its bound, and their responses within a
//! rounding and what these bounds make of them; the responses of given sections; the prototypes of any order and their designs;
//! each kind of design at the frequencies that define it; the structures' coefficients against the sections that they realize;
//! and the refusals.
//!
//! No tolerance here is chosen: each is a bound that the documentation of its part derives, or follows from one.

use mutos_kernels::iir::design::{Kind, cookbook};
use mutos_kernels::iir::{End, Error, Near, Plan, Section, Structure};
use mutos_math::dd::{Complex, DoubleDouble, LOG2_10};
use mutos_math::elementary::{cos_sin_2pi_dd, exp2_dd};

/// u = 2⁻⁵³.
const U: f64 = f64::EPSILON / 2.0;

/// u² = 2⁻¹⁰⁶.
const U2: f64 = f64::from_bits((1023 - 106) << 52);

fn bits(word: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(word, 16).expect("a binary64 in hexadecimal"))
}

/// The double-double of two words.
fn value(words: &[&str]) -> DoubleDouble {
    DoubleDouble {
        hi: bits(words[0]),
        lo: bits(words[1]),
    }
}

fn number(x: f64) -> DoubleDouble {
    DoubleDouble::from_f64(x)
}

/// The reference lines of one kind, split into their words after the kind.
fn lines(kind: &str) -> impl Iterator<Item = Vec<&'static str>> + '_ {
    include_str!("data/iir.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(move |words| words.first() == Some(&kind))
        .map(|words| words[1..].to_vec())
}

fn kind(name: &str) -> Kind {
    match name {
        "lowpass" => Kind::Lowpass,
        "highpass" => Kind::Highpass,
        "bandpass" => Kind::Bandpass,
        "notch" => Kind::Notch,
        "allpass" => Kind::Allpass,
        "peaking" => Kind::Peaking,
        "lowshelf" => Kind::LowShelf,
        "highshelf" => Kind::HighShelf,
        other => panic!("an unknown kind {other}"),
    }
}

/// 10^(x/20) of x decibels, within some 20u² + 4|x|u² of itself.
fn amplitude(decibels: f64) -> DoubleDouble {
    exp2_dd(LOG2_10.mul_f64(decibels).div_f64(20.0))
}

/// How far e^(2πit) is from an end of the band, z − σ = 2i sin πt · e^(πit), or 2 cos πt · e^(πit).
fn away(end: End, t: f64) -> Complex {
    let (cosine, sine) = cos_sin_2pi_dd(number(0.5 * t));
    match end {
        End::Zero => Complex::new(-(sine * sine), sine * cosine),
        End::Nyquist => Complex::new(cosine * cosine, sine * cosine),
    }
    .scale(number(2.0))
}

/// What errors of so much, of β₀, β₁, β₂, α₁ and α₂, make of a section's response H = N/D at t at most. Each moves N or D by
/// itself times the power of |w| that goes with it, of w = z − σ, and H by no more than (ΔN + |H|ΔD)/(|D| − ΔD).
fn moved(section: &Section, t: f64, by: [f64; 5]) -> f64 {
    let near = section.about();
    let w = away(near.end, t);
    let size = w.abs().hi;
    let [b0, b1, b2, a1, a2] = by;
    let ((re, im), _, _) = section.response_dd(t);
    let [c1, c2] = near.denominator.map(Complex::real);
    let (above, below, denominator) = if near.first_order {
        (b0 * size + b1, a1, w + c1)
    } else {
        ((b0 * size + b1) * size + b2, a1 * size + a2, w * w + c1 * w + c2)
    };
    // Its square may lie below binary64's numbers.
    let largest = denominator.re.hi.abs().max(denominator.im.hi.abs());
    let place = i32::try_from((largest.to_bits() >> 52) & 0x7FF).expect("an exponent") - 1023;
    let raised = Complex::new(denominator.re.scaled(-place), denominator.im.scaled(-place));
    let left = raised.abs().scaled(place).hi - below;
    if left > 0.0 {
        (above + Complex::new(re, im).abs().hi * below) / left * (1.0 + 2.0_f64.powi(-40))
    } else {
        f64::INFINITY
    }
}

/// |H| of a section at t, and what it errs by at most: √2 times what either part does, and 20u² of itself.
fn magnitude(section: &Section, t: f64) -> (DoubleDouble, f64) {
    let ((re, im), bound, _) = section.response_dd(t);
    let size = Complex::new(re, im).abs();
    (size, 1.5 * bound + 20.0 * U2 * size.hi)
}

/// What the coefficients of a cookbook's section are within, as its documentation has it: (420 + 10|x|)u² of themselves,
/// x = gain·log₂ 10/40, and the allpass's β₁ within as much of its α₁, which has the sum of the two terms of which that is
/// the difference.
fn of_cookbook(kind: Kind, section: &Section, gain: f64) -> [f64; 5] {
    let near = section.about();
    let relative = (gain / 40.0 * LOG2_10.hi).abs().mul_add(10.0, 420.0) * U2;
    let ([b0, b1, b2], [a1, a2]) = (near.numerator, near.denominator);
    let first = if kind == Kind::Allpass { a1 } else { b1 };
    [b0, first, b2, a1, a2].map(|c| relative * c.hi.abs())
}

#[test]
fn cookbook_coefficients_lie_within_their_bound() {
    let mut count = 0;
    for words in lines("cookbook") {
        let (kind, f0, q, gain) = (kind(words[0]), bits(words[1]), bits(words[2]), bits(words[3]));
        let section = cookbook(kind, f0, q, gain).expect("a section");
        let near = section.about();
        assert_eq!(near.end, if f0 < 0.25 { End::Zero } else { End::Nyquist });
        let bounds = of_cookbook(kind, &section, gain);
        let got = near.numerator.iter().chain(&near.denominator);
        for (i, (&got, bound)) in got.zip(bounds).enumerate() {
            let want = value(&words[4 + 2 * i..]);
            let error = (got - want).hi.abs();
            assert!(
                error <= bound,
                "{} ({f0:e}, {q}, {gain}) coefficient {i}: {:e}, {error:e} off, beyond {bound:e}",
                words[0],
                got.hi
            );
        }
        count += 1;
    }
    assert!(count > 160, "the designs were read");
}

/// Panics unless a response in double-double lies within a bound of the one that these words tell, besides what these as
/// double-doubles are off by, and is rounded once a part.
fn responds((re, im): (DoubleDouble, DoubleDouble), rounded: (f64, f64), words: &[&str], bound: f64, what: &str) {
    for (got, once, want) in [(re, rounded.0, value(words)), (im, rounded.1, value(&words[2..]))] {
        let error = (got - want).hi.abs();
        assert!(
            error <= U2.mul_add(want.hi.abs(), bound),
            "{what}: {:e}, {error:e} off {:e}, beyond {bound:e}",
            got.hi,
            want.hi
        );
        assert!(
            (number(once) - got).hi.abs() <= U * got.hi.abs(),
            "{what}: {once:e} is not {:e} rounded once",
            got.hi
        );
    }
}

#[test]
fn designs_respond_as_mpmath_from_one_end_of_the_band_to_the_other() {
    use mutos_kernels::iir::design::matched;
    let mut count = 0;
    for words in lines("respond") {
        let [f0, q, gain, t] = [2, 3, 4, 5].map(|i| bits(words[i]));
        let (section, by) = if words[0] == "cookbook" {
            let kind = kind(words[1]);
            let section = cookbook(kind, f0, q, gain).expect("a section");
            (section, of_cookbook(kind, &section, gain))
        } else {
            let design = matched(matched_sections::kind(words[1]), f0, q, gain).expect("a section");
            (design.section, design.bounds)
        };
        let what = format!("{} {} ({f0:e}, {q}, {gain}) at {t:e}", words[0], words[1]);
        // The response of the coefficients as they are held is the design's but for what their errors make of it, which is
        // less than any rounding of the output does.
        let own = moved(&section, t, by);
        let size = Complex::new(value(&words[6..]), value(&words[8..])).abs().hi;
        assert!(
            own <= 0.25 * U * size.max(1.0),
            "{what}: the design errs by {own:e} at {size:e}"
        );
        let (response, bound, _) = section.response_dd(t);
        responds(response, section.response(t), &words[6..], bound + own, &what);
        count += 1;
    }
    assert!(count > 2000, "the responses were read");
}

#[test]
fn responses_lie_within_their_bound() {
    let mut count = 0;
    for words in lines("response") {
        let section = Section::given([0, 1, 2, 3, 4].map(|i| bits(words[i])));
        let t = bits(words[5]);
        let (response, bound, _) = section.response_dd(t);
        if !bound.is_finite() {
            continue;
        }
        let what = format!("{section:?} at {t}");
        responds(response, section.response(t), &words[6..], bound, &what);
        count += 1;
    }
    assert!(count > 1000, "the responses were read");
}

#[test]
fn cookbook_sections_meet_their_definitions() {
    for f0 in [1e-12, 1e-6, 0.001, 0.05, 0.2, 0.25, 0.4, 0.499, 0.5 - 1e-6, 0.5 - 1e-12] {
        for (q, gain) in [
            (std::f64::consts::FRAC_1_SQRT_2, 12.0),
            (2.0, -9.0),
            (0.5, 3.0),
            (8.0, 30.0),
        ] {
            let raised = amplitude(gain);
            let meets = |kind: Kind, t: f64, want: DoubleDouble| {
                let gained = matches!(kind, Kind::Peaking | Kind::LowShelf | Kind::HighShelf);
                let gain = if gained { gain } else { 0.0 };
                let section = cookbook(kind, f0, q, gain).expect("a design");
                let (size, bound) = magnitude(&section, t);
                let bound = bound + moved(&section, t, of_cookbook(kind, &section, gain)) + 200.0 * U2 * want.hi;
                let error = (size - want).hi.abs();
                assert!(
                    error <= bound,
                    "{kind:?} at {f0:e} with Q {q}: |H({t:e})| = {:e}, {error:e} off {:e}, beyond {bound:e}",
                    size.hi,
                    want.hi
                );
            };
            let (nothing, one) = (number(0.0), number(1.0));
            meets(Kind::Lowpass, 0.0, one);
            meets(Kind::Lowpass, 0.5, nothing);
            meets(Kind::Lowpass, f0, number(q));
            meets(Kind::Highpass, 0.0, nothing);
            meets(Kind::Highpass, 0.5, one);
            meets(Kind::Highpass, f0, number(q));
            meets(Kind::Bandpass, f0, one);
            meets(Kind::Bandpass, 0.0, nothing);
            meets(Kind::Bandpass, 0.5, nothing);
            meets(Kind::Notch, f0, nothing);
            meets(Kind::Notch, 0.0, one);
            meets(Kind::Notch, 0.5, one);
            for t in [0.0, f0 / 3.0, f0, 0.3, 0.5] {
                meets(Kind::Allpass, t, one);
            }
            meets(Kind::Peaking, f0, raised);
            meets(Kind::Peaking, 0.0, one);
            meets(Kind::Peaking, 0.5, one);
            meets(Kind::LowShelf, 0.0, raised);
            meets(Kind::LowShelf, 0.5, one);
            meets(Kind::HighShelf, 0.5, raised);
            meets(Kind::HighShelf, 0.0, one);
        }
    }
}

/// Sections of every kind: designs near both ends of the band and between, given ones, and ones of the first order.
fn every_kind_of_section() -> Vec<Section> {
    let mut sections = vec![
        Section::given([0.3, 0.2, 0.0, -0.5, 0.0]),
        Section::given([1e-4, 1e-4, 0.0, -0.9998, 0.0]),
        Section::given([0.5, -0.4, 0.0, 0.75, 0.0]),
        Section::given([1.0, 0.5, 0.25, -1.0, 0.25]),
        Section::given([0.25, -1.5, 0.75, 1.25, 0.5]),
    ];
    for (kind, f0, q, gain) in [
        (Kind::Lowpass, 0.01, 0.7, 0.0),
        (Kind::Lowpass, 1e-9, 0.7, 0.0),
        (Kind::Highpass, 4e-4, 0.7, 0.0),
        (Kind::Highpass, 0.49, 0.7, 0.0),
        (Kind::Lowpass, 0.5 - 1e-9, 0.7, 0.0),
        (Kind::Notch, 1e-3, 30.0, 0.0),
        (Kind::Peaking, 0.3, 3.0, -6.0),
        (Kind::HighShelf, 0.1, 0.5, 9.0),
    ] {
        sections.push(cookbook(kind, f0, q, gain).expect("a design"));
    }
    let first = mutos_kernels::iir::prototype::butterworth(1).expect("Butterworth's of the first order");
    for edge in [1e-9, 0.1, 0.4, 0.5 - 1e-9] {
        for band in [
            mutos_kernels::iir::transform::Band::Lowpass { edge },
            mutos_kernels::iir::transform::Band::Highpass { edge },
        ] {
            sections.extend(mutos_kernels::iir::transform::sections(&first, band).expect("a section"));
        }
    }
    sections
}

#[test]
fn the_structures_coefficients_realize_their_sections() {
    // The states move by s ← Ms + Nx and give y = Cs + b₀x. With K = σ − M and w = z − σ, zI − M is wI + K, whose determinant is
    // w² + tr(K)w + det(K), and H less b₀ has the numerator C(wI + adj(K))N. So α₁ = tr(K), α₂ = det(K), β₁ − α₁β₀ = CN and
    // β₂ − α₂β₀ = C adj(K) N, and in the first order, of the one state, α₁ = K and β₁ − α₁β₀ = CN. Each side is within a few
    // tens of u² of its terms, of which σ − 1 + d and σ − 1 + p are each the difference of two up to 2 in size.
    for section in every_kind_of_section() {
        let near = section.about();
        let sigma = number(near.end.sigma());
        for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
            let taken = structure.realize(&section);
            assert_eq!(
                structure.coefficients(&section),
                taken.map(DoubleDouble::to_f64),
                "the coefficients of its own recursion are these, rounded once"
            );
            let zero = number(0.0);
            // K by its rows, N and C.
            let ([[k11, k12], [k21, k22]], [n1, n2], [c1, c2]) = if structure == Structure::StateVariable {
                let [_, n1, n2, h, q, p, d] = taken;
                // σ − 1 + d and σ − 1 + p.
                let less = sigma - number(1.0);
                ([[less + d, h], [-q, less + p]], [h, p], [n1, n2])
            } else {
                // Direct form I in the states of the transposed form.
                let [b0, first, second, a1, a2, ..] = taken;
                let moves = if structure == Structure::DirectI {
                    [first - a1 * b0, second - a2 * b0]
                } else {
                    [first, second]
                };
                ([[sigma + a1, number(-1.0)], [a2, sigma]], moves, [number(1.0), zero])
            };
            let sizes = |terms: &[DoubleDouble]| terms.iter().map(|term| term.hi.abs()).sum::<f64>();
            let near_to = |what: &str, got: DoubleDouble, want: DoubleDouble, terms: f64| {
                let (error, bound) = ((got - want).hi.abs(), 100.0 * U2 * (terms + want.hi.abs()));
                assert!(
                    error <= bound,
                    "{what} of {section:?} in {structure:?}: {:e}, {error:e} off, beyond {bound:e}",
                    got.hi
                );
            };
            let ([b0, b1, b2], [a1, a2]) = (near.numerator, near.denominator);
            near_to("b0", taken[0], b0, 0.0);
            // Direct form I takes b₁ and b₂ themselves, which are sums of all three.
            let own = if structure == Structure::DirectI {
                4.0 * sizes(&[b0, b1, b2])
            } else {
                0.0
            };
            let through = [b1, a1 * b0, number(own)];
            if near.first_order {
                near_to("alpha1", k11, a1, 2.0);
                near_to(
                    "beta1",
                    c1 * n1,
                    b1 - a1 * b0,
                    sizes(&through) + 2.0 * sizes(&[c1]) * sizes(&[n1]),
                );
                continue;
            }
            near_to("alpha1", k11 + k22, a1, sizes(&[k11, k22]) + 2.0);
            let determinant = [k11 * k22, k12 * k21];
            near_to(
                "alpha2",
                determinant[0] - determinant[1],
                a2,
                sizes(&determinant) + 2.0 * sizes(&[k11, k22]),
            );
            let first = [c1 * n1, c2 * n2];
            near_to(
                "beta1",
                first[0] + first[1],
                b1 - a1 * b0,
                sizes(&first) + sizes(&through),
            );
            let second = [c1 * k22 * n1, c1 * k12 * n2, c2 * k21 * n1, c2 * k11 * n2];
            near_to(
                "beta2",
                second[0] - second[1] - second[2] + second[3],
                b2 - a2 * b0,
                sizes(&second) + sizes(&[b2, a2 * b0]) + sizes(&through),
            );
        }
    }
}

#[test]
fn a_section_is_the_same_about_an_end_and_by_its_coefficients() {
    // b₀ and the others from the section about an end, and that from these: each a sum of a few terms.
    for section in every_kind_of_section() {
        let near = section.about();
        let sigma = near.end.sigma();
        let [b0, b1, b2, a1, a2] = section.coefficients();
        let one = number(1.0);
        let scale = [b0, b1, b2].iter().map(|c| c.hi.abs()).sum::<f64>();
        let same = |what: &str, got: DoubleDouble, want: DoubleDouble, terms: f64| {
            let error = (got - want).hi.abs();
            assert!(error <= 20.0 * U2 * terms, "{what} of {section:?}: {error:e} off");
        };
        if section.is_first_order() {
            assert_eq!((b2.hi, a2.hi), (0.0, 0.0));
            same("alpha1", a1 + number(sigma), near.denominator[0], 2.0);
            same("beta1", b1 + b0.mul_f64(sigma), near.numerator[1], scale);
        } else {
            same("alpha1", a1 + number(2.0 * sigma), near.denominator[0], 4.0);
            same("alpha2", one + a1.mul_f64(sigma) + a2, near.denominator[1], 4.0);
            same("beta1", b1 + b0.mul_f64(2.0 * sigma), near.numerator[1], 3.0 * scale);
            same("beta2", b0 + b1.mul_f64(sigma) + b2, near.numerator[2], 3.0 * scale);
        }
        same("beta0", b0, near.numerator[0], 0.0);
        // Its response is that of N/D at w = z − σ.
        for t in [0.0, 2.0_f64.powi(-40), 0.1, 0.25, 0.4, 0.5 - 2.0_f64.powi(-40), 0.5] {
            let ((re, im), bound, _) = section.response_dd(t);
            let w = away(near.end, t);
            let real = Complex::real;
            let ([b0, b1, b2], [a1, a2]) = (near.numerator, near.denominator);
            let (above, below) = if near.first_order {
                (w.scale(b0) + real(b1), w + real(a1))
            } else {
                (
                    (w * w).scale(b0) + w.scale(b1) + real(b2),
                    w * w + w.scale(a1) + real(a2),
                )
            };
            let h = above / below;
            // The plain sums err by as much as the terms that cancel in them.
            let size = w.abs().hi;
            let terms = |[c0, c1, c2]: [DoubleDouble; 3]| (c0.hi.abs() * size + c1.hi.abs()) * size + c2.hi.abs();
            let plain = 200.0 * U2 * (terms([b0, b1, b2]) + h.abs().hi * terms([one, a1, a2])) / below.abs().hi;
            let error = (h - Complex::new(re, im)).abs().hi;
            assert!(
                error <= 1.5 * bound + plain,
                "the response of {section:?} at {t}: {error:e} off"
            );
        }
    }
}

#[test]
fn refusals() {
    for f0 in [0.0, -0.1, 0.5, 0.7, f64::NAN, f64::INFINITY] {
        assert_eq!(
            cookbook(Kind::Lowpass, f0, 1.0, 0.0),
            Err(Error::Frequency),
            "f0 = {f0}"
        );
    }
    for q in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(cookbook(Kind::Peaking, 0.1, q, 3.0), Err(Error::Quality), "Q = {q}");
    }
    for gain in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(cookbook(Kind::LowShelf, 0.1, 1.0, gain), Err(Error::Gain));
    }
    assert!(
        cookbook(Kind::Lowpass, 0.1, 1.0, f64::NAN).is_ok(),
        "a gainless kind takes no gain"
    );
    assert_eq!(cookbook(Kind::HighShelf, 0.1, 1.0, 30_000.0), Err(Error::Coefficient));
    let structures = [Structure::DirectI, Structure::TransposedII, Structure::StateVariable];
    for structure in structures {
        for place in 0..5 {
            let mut bad = [1.0, 0.0, 0.0, 0.0, 0.25];
            bad[place] = f64::NAN;
            assert_eq!(Plan::new(&[Section::given(bad)], structure), Err(Error::Coefficient));
        }
        // The largest numbers there are, of which the sums about an end would pass binary64's.
        let largest = Section::given([1e308, 0.0, 0.0, -0.5, 0.25]);
        assert!(Plan::new(&[largest], structure).is_ok(), "{structure:?}");
    }
    let unstable = Section::given([1.0, 0.0, 0.0, -2.0, 1.0]);
    assert_eq!(Plan::new(&[unstable], Structure::StateVariable), Err(Error::Unstable));
    assert!(
        Plan::new(&[unstable], Structure::DirectI).is_ok(),
        "the direct forms run any finite section"
    );
    assert!(Plan::new(&[], Structure::StateVariable).is_ok());
}

#[test]
fn stability_is_told_exactly() {
    // By the unit of the last place on either side of the unit circle: of second order, a₂ up to 1 and |a₁| up to 1 + a₂, and of
    // first order |a₁| up to 1.
    let stable = |a1: f64, a2: f64| Section::given([1.0, 0.0, 0.0, a1, a2]).is_stable();
    let below = 1.0_f64.next_down();
    assert!(stable(0.0, below) && !stable(0.0, 1.0) && stable(0.0, -below) && !stable(0.0, -1.0));
    for sign in [1.0, -1.0] {
        assert!(stable(sign * below, 0.0) && !stable(sign, 0.0));
        assert!(stable(sign * 1.5_f64.next_down(), 0.5) && !stable(sign * 1.5, 0.5));
        assert!(!stable(sign * 1.5, 0.5_f64.next_down()) && stable(sign * 1.5, 0.5_f64.next_up()));
    }
    // Of sections about either end, right inside and right outside of every side of the triangle in which a₁ and a₂ are stable.
    let e = 2.0_f64.powi(-40);
    let about = |end: End, [a1, a2]: [f64; 2], first_order: bool| {
        let (sigma, zero) = (end.sigma(), number(0.0));
        let denominator = if first_order {
            [number(a1) + number(sigma), zero]
        } else {
            [
                number(a1) + number(2.0 * sigma),
                (number(1.0) + number(sigma * a1)) + number(a2),
            ]
        };
        Section::near(Near {
            end,
            first_order,
            numerator: [number(1.0), zero, zero],
            denominator,
        })
    };
    for end in [End::Zero, End::Nyquist] {
        for a2 in [-1.0 - e, -1.0 + e, -0.5, 0.25, 1.0 - e, 1.0 + e] {
            for a1 in [0.0, 1.0 + a2 - e, 1.0 + a2 + e, f64::midpoint(1.0, a2), 3.0] {
                for a1 in [a1, -a1] {
                    let want = a2.abs() < 1.0 && a1.abs() < 1.0 + a2;
                    let section = about(end, [a1, a2], false);
                    assert_eq!(section.is_stable(), want, "{end:?}, {a1} and {a2}");
                }
            }
        }
        for a1 in [0.0, 1.0 - e, 1.0 + e, e - 1.0, -1.0 - e] {
            let section = about(end, [a1, 0.0], true);
            assert_eq!(section.is_stable(), a1.abs() < 1.0, "{end:?} and {a1}");
        }
    }
    // The designs' poles lie inside however near the ends their frequencies are.
    for f0 in [1e-100, 1e-20, 1e-9, 0.5 - 1e-9, 0.5_f64.next_down()] {
        for kind in [Kind::Lowpass, Kind::Notch, Kind::Peaking, Kind::HighShelf] {
            let section = cookbook(kind, f0, 5.0, 6.0).expect("a design");
            assert!(section.is_stable(), "{kind:?} at {f0:e}");
        }
    }
}

#[test]
fn a_plan_s_response_is_its_sections_product() {
    let sections = [
        cookbook(Kind::Lowpass, 0.05, 0.7, 0.0).expect("a lowpass"),
        cookbook(Kind::Peaking, 1e-7, 2.0, 6.0).expect("a peaking filter"),
        cookbook(Kind::HighShelf, 0.3, 0.7, -4.0).expect("a shelf"),
    ];
    let plan = Plan::new(&sections, Structure::TransposedII).expect("a plan");
    for t in [0.0, 1e-7, 0.01, 0.05, 0.2, 0.3, 0.4999, 0.5] {
        let product = sections.iter().fold(Complex::real(number(1.0)), |product, section| {
            let ((re, im), _, _) = section.response_dd(t);
            product * Complex::new(re, im)
        });
        let (re, im) = plan.response(t);
        for (got, want) in [(re, product.re), (im, product.im)] {
            let error = (number(got) - want).hi.abs();
            assert!(
                error <= U.mul_add(want.hi.abs(), 2.0 * plan.response_bound(t)),
                "the response at {t}"
            );
        }
    }
    assert_eq!(
        Plan::new(&[], Structure::DirectI)
            .expect("a plan of no section")
            .response(0.3),
        (1.0, 0.0)
    );
}

mod orders {
    //! The prototypes of any order and their digital designs against mpmath: every root and gain
    //! within its bound, every response within a rounding and what these bounds make of it, and each family's
    //! defining points.

    use mutos_kernels::iir::prototype::{
        Normalization, Prototype, bessel, butterworth, chebyshev_i, chebyshev_ii, elliptic, linkwitz_riley,
    };
    use mutos_kernels::iir::transform::{Band, sections};
    use mutos_kernels::iir::{Error, Plan, Section, Structure};
    use mutos_math::dd::{Complex, DoubleDouble};
    use mutos_math::elementary::exp2_dd;
    use mutos_math::tanpi;

    use super::{U, U2, amplitude, bits, lines, magnitude, moved, number, responds, value};

    fn prototype(family: &str, order: u32, parameter: f64, second: f64) -> Prototype {
        match family {
            "butterworth" => butterworth(order),
            "linkwitz" => linkwitz_riley(order),
            "chebyshev1" => chebyshev_i(order, parameter),
            "chebyshev2" => chebyshev_ii(order, parameter),
            "elliptic" => elliptic(order, parameter, second),
            "bessel" => bessel(
                order,
                if parameter > 0.5 {
                    Normalization::Magnitude
                } else {
                    Normalization::Delay
                },
            ),
            other => panic!("an unknown family {other}"),
        }
        .expect("a prototype")
    }

    /// The bound of a prototype's roots, of themselves: that of Bessel's by the order, whose prototypes are fifty in all and are
    /// all among the references, and 2⁻⁹⁰ for the others, which come from closed forms.
    fn within(family: &str, order: u32) -> f64 {
        if family == "bessel" {
            2.0_f64.powi((2 * i32::try_from(order).expect("a small order") - 112).max(-100))
        } else {
            2.0_f64.powi(-90)
        }
    }

    #[test]
    fn prototypes_lie_within_their_bounds() {
        let (mut count, mut of_bessel) = (0, 0);
        // The lines of a prototype follow one another.
        let mut last: Option<(Vec<&str>, Prototype)> = None;
        for words in lines("root") {
            let (family, order, parameter) = (words[0], words[1].parse().expect("an order"), bits(words[2]));
            if last.as_ref().is_none_or(|(of, _)| *of != words[..4]) {
                last = Some((words[..4].to_vec(), prototype(family, order, parameter, bits(words[3]))));
            }
            let (_, found) = last.as_ref().expect("the prototype of the line");
            let roots = if words[4] == "pole" { &found.poles } else { &found.zeros };
            let want = Complex::new(value(&words[5..]), value(&words[7..]));
            let nearest = roots
                .iter()
                .map(|&root| (root - want).abs().hi)
                .fold(f64::INFINITY, f64::min);
            assert!(
                nearest <= within(family, order) * want.abs().hi,
                "{family} {order} {parameter}: a {} at {:e} {:e} lies {nearest:e} from the nearest found",
                words[4],
                want.re.hi,
                want.im.hi
            );
            count += 1;
        }
        assert!(count > 700, "the roots were read");
        for words in lines("gain") {
            let (family, order, parameter) = (words[0], words[1].parse().expect("an order"), bits(words[2]));
            let found = prototype(family, order, parameter, bits(words[3]));
            let want = value(&words[4..]);
            // A product of 2N roots at most, each a factor of its own error and one of a complex operation's 40u²; and
            // 10^(−R/20), within some 100u².
            let factors = 2.0 * f64::from(order);
            let bound = (factors * (within(family, order) + 40.0 * U2) + 100.0 * U2) * want.hi.abs() * 1.01;
            let error = (found.gain - want).hi.abs();
            assert!(
                error <= bound,
                "{family} {order} {parameter}: gain {:e}, {error:e} off, beyond {bound:e}",
                found.gain.hi
            );
            of_bessel += usize::from(family == "bessel");
        }
        assert_eq!(of_bessel, 50, "every one of Bessel's prototypes");
    }

    /// The band of a reference line.
    fn band(name: &str, low: f64, high: f64) -> Band {
        match name {
            "lowpass" => Band::Lowpass { edge: low },
            "highpass" => Band::Highpass { edge: low },
            "bandpass" => Band::Bandpass { low, high },
            "bandstop" => Band::Bandstop { low, high },
            other => panic!("an unknown band {other}"),
        }
    }

    /// What a design errs by: its digital roots, of how far each is from the end of the band that its section is held about, and
    /// its gain, of itself.
    ///
    /// An edge Ω = 2 tan πf is within 160u² of itself, the width B of a band within 240u², Ω₀² within 330u², a sum within 3u², and
    /// a product, a quotient and a square root of complex numbers within 40u². With the prototype's root within ε of itself:
    ///
    /// - In a lowpass and a highpass, s = rΩ or Ω/r is within ε + 200u² of itself.
    /// - In a bandpass and a bandstop, h = rB/2 or B/(2r) is within ε + 290u² of itself, and h² − Ω₀² within
    ///   (2ε + 620u²)|h|² + 330u²Ω₀² + 6u² of itself. Where that is no less than a quarter of the larger one of |h|² and Ω₀², its
    ///   root is within (2ε + 620u²)|h| + 330u²Ω₀ + 50u² of itself. The larger one of h ± √(h² − Ω₀²), no less than half of the
    ///   larger one of |h| and Ω₀, is then within 6ρε + 2700u² of itself, ρ = |h| over the larger one of these, and Ω₀² over it
    ///   within 6ρε + 3100u². So a narrow band takes from ε no more than the share ρ that its width has of its frequency. Where
    ///   h² − Ω₀² is less than that quarter, as where two roots nearly fall together, its root errs by as many times as much as
    ///   half of the larger one of |h| and Ω₀ is of that root.
    ///
    /// The bilinear transform's w = 2s/(2 − s) or 4/(2 − s) errs by no more than s does where s lies in the left half plane or on
    /// its border, and by two operations of its own. The gain is a product of the prototype's, which is within
    /// (2N(ε + 40u²) + 100u²) of itself, of N times B or Ω at most, and of the factors 2 − s of all roots, or r, each within what
    /// its root errs by and an operation of its own.
    #[derive(Clone, Copy, Debug)]
    struct Errors {
        roots: f64,
        gain: f64,
    }

    impl Errors {
        fn of(prototype: &Prototype, epsilon: f64, band: Band) -> Self {
            let all = || prototype.poles.iter().chain(&prototype.zeros);
            let edge = |f: f64| 2.0 * tanpi(f);
            let roots = match band {
                Band::Lowpass { .. } | Band::Highpass { .. } => epsilon + 300.0 * U2,
                Band::Bandpass { low, high } | Band::Bandstop { low, high } => {
                    let (centre, width) = (edge(low) * edge(high), edge(high) - edge(low));
                    let stop = matches!(band, Band::Bandstop { .. });
                    let (share, times) = all().fold((0.0_f64, 1.0_f64), |(share, times), r| {
                        let size = r.abs().hi;
                        let h = if stop { width / (2.0 * size) } else { width * size / 2.0 };
                        // h² − Ω₀² of the h of this root, whose angle is the root's or its opposite.
                        let square = h * h / (size * size);
                        let re = square * (r.re.hi * r.re.hi - r.im.hi * r.im.hi) - centre;
                        let im = square * 2.0 * r.re.hi * r.im.hi;
                        let largest = h.max(centre.sqrt());
                        (share.max(h / largest), times.max(0.5 * largest / re.hypot(im).sqrt()))
                    });
                    times * (6.0 * share).mul_add(epsilon, 3200.0 * U2)
                }
            };
            let count = f64::from(u32::try_from(all().count()).expect("a count"));
            let gain = 4.0 * count * (epsilon + roots + 400.0 * U2);
            Self { roots, gain }
        }
    }

    /// The sections of a prototype whose roots are within ε of themselves, in a band, and what they err by.
    struct Design {
        found: Vec<Section>,
        errors: Errors,
    }

    fn design(prototype: &Prototype, epsilon: f64, band: Band) -> Design {
        Design {
            found: sections(prototype, band).expect("sections"),
            errors: Errors::of(prototype, epsilon, band),
        }
    }

    /// What the errors of a design make of its response at t at most.
    fn design_moved(design: &Design, t: f64) -> f64 {
        let Design { found, errors } = design;
        let relative = errors.roots;
        let sizes: Vec<f64> = found.iter().map(|section| magnitude(section, t).0.hi).collect();
        let mut total = 0.0;
        for (index, section) in found.iter().enumerate() {
            let near = section.about();
            let ([b0, b1, b2], [a1, a2]) = (near.numerator.map(|c| c.hi.abs()), near.denominator.map(|c| c.hi.abs()));
            // −Σwᵢ errs by as much of Σ|wᵢ|, which is |α₁| of real roots and 2√α₂ of a pair, and Πwᵢ by twice as much of itself; and
            // the first section by the gain.
            let gain = if index == 0 { errors.gain } else { 0.0 };
            let by = [
                gain * b0,
                (relative + gain) * b1.max(2.0 * (b0 * b2).sqrt()),
                (2.0 * relative + gain) * b2,
                relative * a1.max(2.0 * a2.sqrt()),
                2.0 * relative * a2,
            ];
            let others: f64 = sizes
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != index)
                .map(|(_, size)| size * 1.001)
                .product();
            total += moved(section, t, by) * others;
        }
        total * 1.001
    }

    #[test]
    fn designs_respond_as_mpmath() {
        let mut count = 0;
        // The lines of a design follow one another.
        let mut last: Option<(Vec<&str>, Design, Plan)> = None;
        for words in lines("design") {
            let (family, order, parameter) = (words[0], words[1].parse().expect("an order"), bits(words[2]));
            let (low, high, t) = (bits(words[5]), bits(words[6]), bits(words[7]));
            if last.as_ref().is_none_or(|(of, ..)| *of != words[..7]) {
                let of = prototype(family, order, parameter, bits(words[3]));
                let made = design(&of, within(family, order), band(words[4], low, high));
                let plan = Plan::new(&made.found, Structure::TransposedII).expect("a plan");
                last = Some((words[..7].to_vec(), made, plan));
            }
            let (_, made, plan) = last.as_ref().expect("the design of the line");
            let one = Complex::real(number(1.0));
            let product = made.found.iter().fold(one, |product, section| {
                let ((re, im), _, _) = section.response_dd(t);
                product * Complex::new(re, im)
            });
            let own = design_moved(made, t);
            let what = format!("{family} {order} {parameter} {} ({low:e}, {high:e}) at {t:e}", words[4]);
            assert!(own <= 0.25 * U, "{what}: the design errs by {own:e}");
            let bound = plan.response_bound(t) + own;
            responds((product.re, product.im), plan.response(t), &words[8..], bound, &what);
            count += 1;
        }
        assert!(count > 1400, "the designs were read");
    }

    /// |H(t)| of a design in double-double, and what it errs by at most.
    fn size(design: &Design, t: f64) -> (DoubleDouble, f64) {
        let (mut product, mut error) = (number(1.0), 0.0_f64);
        for section in &design.found {
            let (size, its) = magnitude(section, t);
            product = product * size;
            // Of a product of factors within their errors.
            error = error.mul_add(size.hi + its, its * product.hi / size.hi.max(f64::MIN_POSITIVE)) * 1.001;
        }
        let count = f64::from(u32::try_from(design.found.len()).expect("a count"));
        let bound = error + design_moved(design, t) + 40.0 * count * U2 * product.hi;
        (product, bound)
    }

    #[test]
    fn designs_meet_their_definitions() {
        let closed = within("butterworth", 1);
        let meets = |what: &str, design: &Design, t: f64, want: DoubleDouble| {
            let (got, bound) = size(design, t);
            let (error, bound) = ((got - want).hi.abs(), 100.0_f64.mul_add(U2, bound));
            assert!(
                error <= bound,
                "{what} at {t}: {:e}, {error:e} off {:e}, beyond {bound:e}",
                got.hi,
                want.hi
            );
        };
        let (one, half_power) = (number(1.0), number(0.5).sqrt());
        for order in [1, 2, 3, 6, 11] {
            let butterworth = butterworth(order).expect("Butterworth");
            for edge in [1e-9, 0.12, 0.3, 0.5 - 1e-9] {
                let low = design(&butterworth, closed, Band::Lowpass { edge });
                meets("a lowpass", &low, edge, half_power);
                meets("a lowpass", &low, 0.0, one);
                meets("a lowpass", &low, 0.5, number(0.0));
                let high = design(&butterworth, closed, Band::Highpass { edge });
                meets("a highpass", &high, edge, half_power);
                meets("a highpass", &high, 0.5, one);
                meets("a highpass", &high, 0.0, number(0.0));
            }
            for (low, high) in [(0.1, 0.2), (1e-6, 0.499), (0.2, 0.2 + 1e-9), (1e-9, 2e-9)] {
                let pass = design(&butterworth, closed, Band::Bandpass { low, high });
                meets("a bandpass", &pass, low, half_power);
                meets("a bandpass", &pass, high, half_power);
                let stop = design(&butterworth, closed, Band::Bandstop { low, high });
                meets("a bandstop", &stop, low, half_power);
                meets("a bandstop", &stop, high, half_power);
                meets("a bandstop", &stop, 0.0, one);
                meets("a bandstop", &stop, 0.5, one);
            }
            let bessel = bessel(order, Normalization::Magnitude).expect("Bessel");
            let low = design(&bessel, within("bessel", order), Band::Lowpass { edge: 0.2 });
            meets("Bessel's", &low, 0.2, half_power);
        }
        for order in [2, 4, 8] {
            let crossover = linkwitz_riley(order).expect("Linkwitz and Riley");
            let low = design(&crossover, closed, Band::Lowpass { edge: 0.05 });
            meets("a crossover", &low, 0.05, number(0.5));
        }
        // The least of Chebyshev's passband and the most of the stopband of type II, at the edge and nowhere beyond.
        for (order, ripple) in [(3, 1.0), (4, 0.5), (7, 3.0)] {
            let least = amplitude(-ripple);
            let found = design(
                &chebyshev_i(order, ripple).expect("Chebyshev I"),
                closed,
                Band::Lowpass { edge: 0.2 },
            );
            meets("Chebyshev I", &found, 0.2, least);
            for i in 0..=200 {
                let (got, bound) = size(&found, 0.2 * f64::from(i) / 200.0);
                let bound = 100.0_f64.mul_add(U2, bound);
                assert!(
                    (got - one).hi <= bound && (least - got).hi <= bound,
                    "Chebyshev I's passband"
                );
            }
        }
        for (order, attenuation) in [(3, 40.0), (6, 80.0)] {
            let most = amplitude(-attenuation);
            let found = design(
                &chebyshev_ii(order, attenuation).expect("Chebyshev II"),
                closed,
                Band::Lowpass { edge: 0.2 },
            );
            meets("Chebyshev II", &found, 0.2, most);
            meets("Chebyshev II", &found, 0.0, one);
            for i in 1..=200 {
                let (got, bound) = size(&found, 0.2 + 0.3 * f64::from(i) / 200.0);
                assert!(
                    (got - most).hi <= 100.0_f64.mul_add(U2, bound),
                    "Chebyshev II's stopband"
                );
            }
        }
    }

    /// The largest magnitude of a section's poles: √a₂ for a complex pair, else the larger root's.
    fn radius(section: &Section) -> DoubleDouble {
        let [_, _, _, a1, a2] = section.coefficients();
        let discriminant = a1 * a1 - a2.scaled(2);
        if section.is_first_order() {
            a1.abs()
        } else if discriminant.hi < 0.0 {
            a2.sqrt()
        } else {
            (a1.abs() + discriminant.sqrt()).scaled(-1)
        }
    }

    #[test]
    fn sections_run_from_the_poles_farthest_from_the_unit_circle() {
        for (prototype, band) in [
            (
                chebyshev_i(9, 0.5).expect("Chebyshev I"),
                Band::Bandpass { low: 0.05, high: 0.3 },
            ),
            (
                chebyshev_ii(7, 60.0).expect("Chebyshev II"),
                Band::Highpass { edge: 0.1 },
            ),
            (
                bessel(10, Normalization::Delay).expect("Bessel"),
                Band::Lowpass { edge: 0.02 },
            ),
        ] {
            let found = sections(&prototype, band).expect("sections");
            for pair in found.windows(2) {
                // The radii are compared as they round to binary64.
                let over = radius(&pair[0]).hi / radius(&pair[1]).hi;
                assert!(over <= 1.0 + 4.0 * U, "{band:?}: the radii rise");
            }
            // The first section takes the gain; the others' numerators begin with 1.
            let first = |section: &Section| section.coefficients()[0];
            assert!(found[1..].iter().all(|section| first(section) == number(1.0)));
        }
    }

    /// |H(iω)| of a prototype in double-double, and what it errs by at most: each factor iω − r by the error of its root and some
    /// u² of its terms.
    fn analog(prototype: &Prototype, omega: DoubleDouble) -> (DoubleDouble, f64) {
        let at = Complex::new(number(0.0), omega);
        let (mut size, mut relative) = (prototype.gain.abs(), 2.0_f64.powi(-80));
        let mut factor = |root: &Complex| {
            let away = (at - *root).abs();
            relative += (2.0_f64.powi(-90) * root.abs().hi + 40.0 * U2 * (omega.hi.abs() + root.abs().hi)) / away.hi;
            away
        };
        let mut poles = prototype.poles.iter();
        for zero in &prototype.zeros {
            size = size * factor(zero);
            size = size / factor(poles.next().expect("as many poles"));
        }
        for pole in poles {
            size = size / factor(pole);
        }
        (size, relative * size.hi * 1.01)
    }

    #[test]
    fn elliptic_prototypes_ripple_equally() {
        // At every extremum of its magnitude, the frequency of which mpmath has, an elliptic prototype has exactly the
        // size that its specification gives it: 1 and 10^(−Aₚ/20) in the passband, and 10^(−Aₛ/20) in the stopband.
        let mut count = 0;
        for words in lines("ripple") {
            let (order, ripple, attenuation) = (words[0].parse().expect("an order"), bits(words[1]), bits(words[2]));
            let found = elliptic(order, ripple, attenuation).expect("an elliptic prototype");
            let (omega, want) = (value(&words[3..]), value(&words[5..]));
            let (got, bound) = analog(&found, omega);
            let error = (got - want).hi.abs();
            assert!(
                error <= bound && bound <= U * want.hi,
                "{order} {ripple} {attenuation} at {:e}: {:e}, {error:e} off {:e}, beyond {bound:e}",
                omega.hi,
                got.hi,
                want.hi
            );
            count += 1;
        }
        assert!(count > 150, "the extrema were read");
        // And nowhere is it larger or, in the passband, smaller.
        for (order, ripple, attenuation) in [(2, 1.0, 40.0), (5, 0.1, 80.0), (8, 0.01, 100.0), (12, 1.0, 120.0)] {
            let found = elliptic(order, ripple, attenuation).expect("an elliptic prototype");
            let (least, stopped, one) = (amplitude(-ripple), amplitude(-attenuation), number(1.0));
            let mut stops = false;
            for i in 0..=4000 {
                let omega = number(f64::from(i) / 4000.0);
                let (got, bound) = analog(&found, omega);
                assert!(
                    (got - one).hi <= bound && (least - got).hi <= bound,
                    "{order}: the passband at {}",
                    omega.hi
                );
                // From where it first falls to the stopband's size on, it stays below that.
                let omega = exp2_dd(number(f64::from(i) / 400.0));
                let (got, bound) = analog(&found, omega);
                stops |= (got - stopped).hi <= 0.0;
                assert!(
                    !stops || (got - stopped).hi <= bound,
                    "{order}: the stopband at {}",
                    omega.hi
                );
            }
            assert!(stops, "{order}: a stopband");
            // Prewarped, the passband's edge falls on the band's.
            let low_pass = design(&found, within("elliptic", order), Band::Lowpass { edge: 0.1 });
            let (got, bound) = size(&low_pass, 0.1);
            assert!(
                (got - least).hi.abs() <= 100.0_f64.mul_add(U2, bound),
                "{order}: the edge"
            );
        }
    }

    #[test]
    fn refusals() {
        assert_eq!(butterworth(0), Err(Error::Order));
        assert_eq!(
            butterworth(mutos_kernels::iir::prototype::LARGEST_ORDER + 1),
            Err(Error::Order)
        );
        assert_eq!(linkwitz_riley(3), Err(Error::Order));
        assert_eq!(bessel(26, Normalization::Delay), Err(Error::Order));
        for value in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(chebyshev_i(4, value), Err(Error::Specification));
            assert_eq!(chebyshev_ii(4, value), Err(Error::Specification));
            assert_eq!(elliptic(4, value, 40.0), Err(Error::Specification));
            assert_eq!(elliptic(4, 1.0, value), Err(Error::Specification));
        }
        assert_eq!(elliptic(4, 1.0, 1.0), Err(Error::Specification));
        assert_eq!(elliptic(4, 40.0, 1.0), Err(Error::Specification));
        assert_eq!(elliptic(0, 1.0, 40.0), Err(Error::Order));
        // Beyond binary64's range: a gain of 10^(−R/20) below it.
        assert_eq!(chebyshev_i(4, 1e300), Err(Error::Specification));
        assert_eq!(elliptic(4, 1e300, 1e301), Err(Error::Specification));
        // An order so high for its specification that the selectivity rounds to 1.
        assert_eq!(elliptic(1 << 20, 1.0, 60.0), Err(Error::Order));
        // Every specification whose roots binary64 holds has them: the logarithms keep ε, εₛ and
        // the nomes from overflowing and from underflowing.
        let flat = chebyshev_i(4, 1e-300).expect("a ripple of 10⁻³⁰⁰ dB");
        assert!(flat.poles.iter().all(|p| p.re.hi.is_finite() && p.re.hi < 0.0));
        let deep = elliptic(4, 0.1, 5000.0).expect("an attenuation of 5000 dB");
        assert!(sections(&deep, Band::Lowpass { edge: 0.1 }).is_ok());
        assert!(chebyshev_ii(100, 5000.0).is_ok());
        // The transform takes only finite prototypes, each complex root with its conjugate, and no
        // more zeros than poles.
        let edge = Band::Lowpass { edge: 0.1 };
        let mut unpaired = butterworth(4).expect("Butterworth");
        unpaired.poles.pop();
        assert_eq!(sections(&unpaired, edge), Err(Error::Specification));
        let mut mismatched = butterworth(2).expect("Butterworth");
        mismatched.poles[1].im = mismatched.poles[1].im.scaled(1);
        assert_eq!(sections(&mismatched, edge), Err(Error::Specification));
        let mut improper = butterworth(2).expect("Butterworth");
        improper.zeros = vec![Complex::real(DoubleDouble::from_f64(-1.0)); 3];
        assert_eq!(sections(&improper, edge), Err(Error::Specification));
        let mut infinite = butterworth(2).expect("Butterworth");
        infinite.gain = DoubleDouble::from_f64(f64::INFINITY);
        assert_eq!(sections(&infinite, edge), Err(Error::Specification));
        let mut undefined = butterworth(3).expect("Butterworth");
        undefined.poles[2] = Complex::real(DoubleDouble::from_f64(f64::NAN));
        assert_eq!(sections(&undefined, edge), Err(Error::Specification));
        let prototype = butterworth(4).expect("Butterworth");
        for band in [
            Band::Lowpass { edge: 0.0 },
            Band::Lowpass { edge: 0.5 },
            Band::Highpass { edge: f64::NAN },
            Band::Bandpass { low: 0.2, high: 0.1 },
            Band::Bandpass { low: 0.2, high: 0.2 },
            Band::Bandstop { low: 0.1, high: 0.6 },
        ] {
            assert_eq!(sections(&prototype, band), Err(Error::Band), "{band:?}");
        }
        // Poles however near z = 1 make a design, until the square of what they are away from there leaves binary64's numbers.
        for edge in [1e-9, 1e-30, 1e-100] {
            let found = sections(&butterworth(30).expect("Butterworth"), Band::Lowpass { edge }).expect("sections");
            assert!(found.iter().all(Section::is_stable), "{edge:e}");
        }
        let beyond = sections(&butterworth(4).expect("Butterworth"), Band::Lowpass { edge: 1e-200 });
        assert_eq!(beyond, Err(Error::Order));
    }
}

mod matched_sections {
    //! Vicanek's matched sections against mpmath, each coefficient within its
    //! running bound, and at their defining points.

    use mutos_kernels::iir::Error;
    use mutos_kernels::iir::design::{Matched, matched};
    use mutos_math::dd::DoubleDouble;

    use super::{U, U2, amplitude, bits, lines, magnitude, moved, number, value};

    pub fn kind(name: &str) -> Matched {
        match name {
            "lowpass" => Matched::Lowpass,
            "highpass" => Matched::Highpass,
            "bandpass" => Matched::Bandpass,
            "peaking" => Matched::Peaking,
            other => panic!("an unknown kind {other}"),
        }
    }

    #[test]
    fn coefficients_lie_within_their_running_bounds() {
        let mut count = 0;
        for words in lines("matched") {
            let (f0, q, gain) = (bits(words[1]), bits(words[2]), bits(words[3]));
            let design = matched(kind(words[0]), f0, q, gain).expect("a matched section");
            let near = design.section.about();
            let got = near.numerator.iter().chain(&near.denominator);
            for (i, (&got, &bound)) in got.zip(&design.bounds).enumerate() {
                let want = value(&words[4 + 2 * i..]);
                let error = (got - want).hi.abs();
                assert!(
                    error <= bound,
                    "{} ({f0:e}, {q}, {gain}) coefficient {i}: {:e}, {error:e} off {:e}, bound {bound:e}",
                    words[0],
                    got.hi,
                    want.hi
                );
            }
            count += 1;
        }
        assert!(count > 60, "the matched sections were read");
    }

    #[test]
    fn sections_meet_their_definitions() {
        let meets = |kind: Matched, (f0, q, gain): (f64, f64, f64), t: f64, want: DoubleDouble| {
            let design = matched(kind, f0, q, gain).expect("a design");
            let (size, bound) = magnitude(&design.section, t);
            let own = moved(&design.section, t, design.bounds);
            let bound = bound + own + 200.0 * U2 * want.hi;
            let error = (size - want).hi.abs();
            assert!(
                error <= bound && own <= 0.25 * U * want.hi.max(1.0),
                "{kind:?} at {f0:e} with Q {q}: |H({t:e})| = {:e}, {error:e} off {:e}, beyond {bound:e}",
                size.hi,
                want.hi
            );
        };
        let (nothing, one) = (number(0.0), number(1.0));
        for design in [
            (1e-9, 0.7, 6.0),
            (1e-6, 5.0, -3.0),
            (0.01, 0.7, 6.0),
            (0.1, 2.0, -9.0),
            (0.25, 4.0, 12.0),
            (0.4999, 1000.0, 3.0),
        ] {
            let (f0, q, gain) = design;
            let plain = (f0, q, 0.0);
            meets(Matched::Lowpass, plain, 0.0, one);
            meets(Matched::Lowpass, plain, f0, number(q));
            meets(Matched::Highpass, plain, 0.0, nothing);
            meets(Matched::Highpass, plain, f0, number(q));
            meets(Matched::Bandpass, plain, 0.0, nothing);
            meets(Matched::Bandpass, plain, f0, one);
            meets(Matched::Peaking, design, 0.0, one);
            meets(Matched::Peaking, design, f0, amplitude(gain));
            // Its extremum lies at f₀: the magnitude on either side is nearer 1.
            let peak = matched(Matched::Peaking, f0, q, gain).expect("a design").section;
            let from_one = |t: f64| (magnitude(&peak, t).0 - one).hi.abs();
            let most = (amplitude(gain) - one).hi.abs() * (1.0 + 2.0_f64.powi(-50));
            let step = (0.5 - f0).min(f0) * 1e-3;
            assert!(from_one(f0 - step) <= most && from_one(f0 + step) <= most, "at {f0}");
        }
        // A peaking filter of 0 dB is no filter.
        for t in [0.0, 0.1, 0.2, 0.4, 0.5] {
            meets(Matched::Peaking, (0.2, 1.0, 0.0), t, one);
            meets(Matched::Peaking, (1e-8, 1.0, 0.0), t, one);
        }
    }

    #[test]
    fn refusals() {
        for f0 in [0.0, 0.5, f64::NAN] {
            assert_eq!(matched(Matched::Lowpass, f0, 1.0, 0.0), Err(Error::Frequency));
        }
        assert_eq!(matched(Matched::Peaking, 0.1, 0.0, 3.0), Err(Error::Quality));
        assert_eq!(matched(Matched::Peaking, 0.1, 1.0, f64::NAN), Err(Error::Gain));
        // Q = 1/2 puts the poles' discriminant at 0, where its square root's slope would not bound it.
        for f0 in [1e-6, 0.2, 0.3] {
            let critical = matched(Matched::Lowpass, f0, 0.5, 0.0).expect("a lowpass");
            assert!(
                critical.bounds.iter().all(|&b| b < 2.0_f64.powi(-90)),
                "{:?}",
                critical.bounds
            );
        }
    }
}
