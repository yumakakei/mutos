// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The IIR filters' designs and responses against mpmath (`scripts/iir_references.py`): the
//! cookbook's sections, each coefficient within its bound, and the responses of sections, each part
//! within its bound; the cookbook's sections at their defining frequencies; the state-variable
//! coefficients against the sections that they realize; and the refusals.

use mutos_kernels::dd::DoubleDouble;
use mutos_kernels::iir::design::{Kind, cookbook};
use mutos_kernels::iir::{Error, Plan, Section, Structure};

/// u = 2⁻⁵³.
const U: f64 = f64::EPSILON / 2.0;

fn bits(word: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(word, 16).expect("a binary64 in hexadecimal"))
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

#[test]
fn cookbook_coefficients_lie_within_their_bound() {
    let mut count = 0;
    for words in lines("cookbook") {
        let (f0, q, gain) = (bits(words[1]), bits(words[2]), bits(words[3]));
        let section = cookbook(kind(words[0]), f0, q, gain).expect("a section");
        let got = [section.b0, section.b1, section.b2, section.a1, section.a2];
        let amplitude = 10.0_f64.powf(gain / 40.0);
        let scale = 8.0 * amplitude.max(1.0).powi(2);
        for (i, &c) in got.iter().enumerate() {
            let (hi, lo) = (bits(words[4 + 2 * i]), bits(words[5 + 2 * i]));
            let error = ((c - hi) - lo).abs();
            assert!(
                error <= U * hi.abs() + 2.0_f64.powi(-90) * scale,
                "{} ({f0:e}, {q}, {gain}) coefficient {i}: {c:e}, want {hi:e} + {lo:e}",
                words[0]
            );
        }
        count += 1;
    }
    assert!(count > 100, "the designs were read");
}

#[test]
fn responses_lie_within_their_bound() {
    let mut count = 0;
    for words in lines("response") {
        let [b0, b1, b2, a1, a2, t] = [0, 1, 2, 3, 4, 5].map(|i| bits(words[i]));
        let section = Section { b0, b1, b2, a1, a2 };
        let (_, bound, _) = section.response_dd(t);
        if !bound.is_finite() {
            continue;
        }
        let (re, im) = section.response(t);
        for (part, (hi, lo)) in [
            (re, (bits(words[6]), bits(words[7]))),
            (im, (bits(words[8]), bits(words[9]))),
        ] {
            assert!(
                ((part - hi) - lo).abs() <= U * hi.abs() + bound,
                "the response of {section:?} at {t}: {part:e}, want {hi:e}"
            );
        }
        count += 1;
    }
    assert!(count > 1000, "the responses were read");
}

/// |H| of a section at t.
fn size(section: &Section, t: f64) -> f64 {
    let (re, im) = section.response(t);
    re.hypot(im)
}

#[test]
fn cookbook_sections_meet_their_definitions() {
    for (f0, q, gain) in [
        (0.05, std::f64::consts::FRAC_1_SQRT_2, 12.0),
        (0.2, 2.0, -9.0),
        (0.001, 0.5, 3.0),
        (0.4, 8.0, 30.0),
    ] {
        let peak = 10.0_f64.powf(gain / 20.0);
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * b.abs().max(1.0);
        let lowpass = cookbook(Kind::Lowpass, f0, q, 0.0).expect("a lowpass");
        assert!(close(size(&lowpass, 0.0), 1.0) && size(&lowpass, 0.5) < 1e-12);
        let highpass = cookbook(Kind::Highpass, f0, q, 0.0).expect("a highpass");
        assert!(close(size(&highpass, 0.5), 1.0) && size(&highpass, 0.0) < 1e-12);
        let bandpass = cookbook(Kind::Bandpass, f0, q, 0.0).expect("a bandpass");
        assert!(close(size(&bandpass, f0), 1.0));
        let notch = cookbook(Kind::Notch, f0, q, 0.0).expect("a notch");
        assert!(size(&notch, f0) < 1e-9 && close(size(&notch, 0.0), 1.0));
        let allpass = cookbook(Kind::Allpass, f0, q, 0.0).expect("an allpass");
        for t in [0.0, f0 / 3.0, f0, 0.3, 0.5] {
            assert!(close(size(&allpass, t), 1.0));
        }
        let peaking = cookbook(Kind::Peaking, f0, q, gain).expect("a peaking filter");
        assert!(close(size(&peaking, f0), peak) && close(size(&peaking, 0.0), 1.0));
        let low = cookbook(Kind::LowShelf, f0, q, gain).expect("a low shelf");
        assert!(close(size(&low, 0.0), peak) && close(size(&low, 0.5), 1.0));
        let high = cookbook(Kind::HighShelf, f0, q, gain).expect("a high shelf");
        assert!(close(size(&high, 0.5), peak) && close(size(&high, 0.0), 1.0));
    }
}

#[test]
fn the_structures_coefficients_realize_their_sections() {
    // The states move by s ← Ms + Nx and give y = Cs + b₀x, whose transfer function has the denominator
    // 1 − tr(M)z⁻¹ + det(M)z⁻² and, less b₀, the numerator CNz⁻¹ + (CMN − tr(M)CN)z⁻². Computed from a
    // structure's coefficients in double-double, a section's are its own but for u of each of the terms
    // that a rounded coefficient enters, taken as often as it does.
    let sections = [
        cookbook(Kind::Lowpass, 0.01, 0.7, 0.0).expect("a lowpass"),
        cookbook(Kind::Lowpass, 1e-5, 0.7, 0.0).expect("a lowpass"),
        cookbook(Kind::Highpass, 4e-4, 0.7, 0.0).expect("a highpass"),
        cookbook(Kind::Highpass, 0.49, 0.7, 0.0).expect("a highpass"),
        cookbook(Kind::Notch, 1e-3, 30.0, 0.0).expect("a notch"),
        cookbook(Kind::Peaking, 0.3, 3.0, -6.0).expect("a peaking filter"),
        cookbook(Kind::HighShelf, 0.1, 0.5, 9.0).expect("a shelf"),
        Section {
            b0: 0.3,
            b1: 0.2,
            b2: 0.0,
            a1: -0.5,
            a2: 0.0,
        },
        Section {
            b0: 1e-4,
            b1: 1e-4,
            b2: 0.0,
            a1: -0.9998,
            a2: 0.0,
        },
    ];
    let exact = DoubleDouble::from_f64;
    for section in &sections {
        for structure in [Structure::TransposedII, Structure::StateVariable] {
            let first_order = section.is_first_order();
            // M by its rows, N and C, and the largest magnitude of the coefficients that each entry sums.
            let ([[m11, m12], [m21, m22]], [n1, n2], [c1, c2], b0) = match (structure, structure.coefficients(section))
            {
                (Structure::TransposedII, [b0, e1, e2, a1, a2, ..]) => {
                    let matrix = [[exact(-a1), exact(1.0)], [exact(-a2), exact(0.0)]];
                    (matrix, [e1, e2], [1.0, 0.0], b0)
                }
                (_, [b0, n1, n2, h, q, p, d]) => {
                    let one = exact(1.0);
                    let matrix = [[one - exact(d), exact(-h)], [exact(q), one - exact(p)]];
                    (matrix, [h, p], [n1, n2], b0)
                }
            };
            let (a1, a2) = if first_order {
                (-m11, exact(0.0))
            } else {
                (-(m11 + m22), m11 * m22 - m12 * m21)
            };
            let [n1, n2, c1, c2] = [n1, n2, c1, c2].map(exact);
            let first = c1 * n1 + c2 * n2;
            let (moved1, moved2) = (m11 * n1 + m12 * n2, m21 * n1 + m22 * n2);
            let second = if first_order {
                exact(0.0)
            } else {
                c1 * moved1 + c2 * moved2 + a1 * first
            };
            let size = |a: DoubleDouble, b: DoubleDouble| (a * b).hi.abs();
            let entries = 1.0 + m11.hi.abs() + m12.hi.abs() + m21.hi.abs() + m22.hi.abs();
            let bound = 8.0 * U * entries * (1.0 + size(c1, n1) + size(c2, n2) + b0.abs());
            let rebuilt = [
                ("b0", exact(b0), section.b0),
                ("b1", first + a1.mul_f64(b0), section.b1),
                ("b2", second + a2.mul_f64(b0), section.b2),
                ("a1", a1, section.a1),
                ("a2", a2, section.a2),
            ];
            for (name, got, want) in rebuilt {
                let error = (got - exact(want)).hi.abs();
                assert!(
                    error <= bound,
                    "{name} of {section:?} in {structure:?}: {:e}, off by {error:e} beyond {bound:e}",
                    got.hi
                );
            }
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
    let bad = Section {
        b0: 1.0,
        b1: f64::NAN,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };
    for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
        assert_eq!(Plan::new(&[bad], structure), Err(Error::Coefficient));
    }
    let unstable = Section {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: -2.0,
        a2: 1.0,
    };
    assert_eq!(Plan::new(&[unstable], Structure::StateVariable), Err(Error::Unstable));
    assert!(
        Plan::new(&[unstable], Structure::DirectI).is_ok(),
        "the direct forms run any finite section"
    );
    assert!(Plan::new(&[], Structure::StateVariable).is_ok());
}

#[test]
fn a_plan_s_response_is_its_sections_product() {
    let sections = [
        cookbook(Kind::Lowpass, 0.05, 0.7, 0.0).expect("a lowpass"),
        cookbook(Kind::Peaking, 0.2, 2.0, 6.0).expect("a peaking filter"),
        cookbook(Kind::HighShelf, 0.3, 0.7, -4.0).expect("a shelf"),
    ];
    let plan = Plan::new(&sections, Structure::TransposedII).expect("a plan");
    for t in [0.0, 0.01, 0.05, 0.2, 0.3, 0.45, 0.5] {
        let (mut re, mut im) = (1.0_f64, 0.0_f64);
        for section in &sections {
            let (a, b) = section.response(t);
            (re, im) = (re.mul_add(a, -(im * b)), re.mul_add(b, im * a));
        }
        let (got_re, got_im) = plan.response(t);
        let bound = plan.response_bound(t) + 1e-14 * re.hypot(im);
        assert!(
            (got_re - re).abs() <= bound && (got_im - im).abs() <= bound,
            "the response at {t}"
        );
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
    //! within its bound, every response within the error that rounding the sections' coefficients
    //! and evaluating them can make, and each family's defining points.

    use mutos_kernels::dd::{Complex, DoubleDouble};
    use mutos_kernels::iir::prototype::{
        Normalization, Prototype, bessel, butterworth, chebyshev_i, chebyshev_ii, elliptic, linkwitz_riley,
    };
    use mutos_kernels::iir::transform::{Band, sections};
    use mutos_kernels::iir::{Error, Plan, Section, Structure};

    use super::{U, bits, lines};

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

    /// The relative bound of a prototype's roots: Bessel's settle within 2⁻⁶⁴ of themselves, the
    /// others' come from closed forms within some hundreds of u².
    fn tolerance(family: &str) -> f64 {
        if family == "bessel" {
            2.0_f64.powi(-60)
        } else {
            2.0_f64.powi(-90)
        }
    }

    #[test]
    fn prototypes_lie_within_their_bounds() {
        let mut count = 0;
        for words in lines("root") {
            let (family, order, parameter) = (words[0], words[1].parse().expect("an order"), bits(words[2]));
            let found = prototype(family, order, parameter, bits(words[3]));
            let roots = if words[4] == "pole" { &found.poles } else { &found.zeros };
            let want = Complex::new(
                DoubleDouble {
                    hi: bits(words[5]),
                    lo: bits(words[6]),
                },
                DoubleDouble {
                    hi: bits(words[7]),
                    lo: bits(words[8]),
                },
            );
            let nearest = roots
                .iter()
                .map(|&root| (root - want).abs().hi)
                .fold(f64::INFINITY, f64::min);
            assert!(
                nearest <= tolerance(family) * want.abs().hi,
                "{family} {order} {parameter}: a {} at {:e} {:e} lies {nearest:e} from the nearest found",
                words[4],
                want.re.hi,
                want.im.hi
            );
            count += 1;
        }
        assert!(count > 400, "the roots were read");
        for words in lines("gain") {
            let (family, order, parameter) = (words[0], words[1].parse().expect("an order"), bits(words[2]));
            let found = prototype(family, order, parameter, bits(words[3]));
            let (hi, lo) = (bits(words[4]), bits(words[5]));
            let error = (found.gain - DoubleDouble { hi, lo }).abs().hi;
            assert!(
                error <= 64.0 * tolerance(family) * hi.abs(),
                "{family} {order} {parameter}: gain {:e} against {hi:e}",
                found.gain.hi
            );
        }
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

    /// N(z) and D(z) of a section at z = e^(2πit), in binary64.
    fn parts(section: &Section, t: f64) -> (f64, f64) {
        let (c1, s1) = ((std::f64::consts::TAU * t).cos(), (std::f64::consts::TAU * t).sin());
        let (c2, s2) = (
            (2.0 * std::f64::consts::TAU * t).cos(),
            (2.0 * std::f64::consts::TAU * t).sin(),
        );
        let n = (section.b0 + section.b1 * c1 + section.b2 * c2).hypot(section.b1 * s1 + section.b2 * s2);
        let d = (1.0 + section.a1 * c1 + section.a2 * c2).hypot(section.a1 * s1 + section.a2 * s2);
        (n, d)
    }

    /// What the rounding of the sections' coefficients can change of the cascade's response at t, to
    /// the first order: ∂H/∂bᵢ = z⁻ⁱ·(Π over j ≠ s of Hⱼ)/Dₛ and ∂H/∂aᵢ = −z⁻ⁱH/Dₛ, each coefficient within
    /// (u + 2⁻⁸⁰) of itself, raised by 1 % for the higher orders and binary64's own roundings here.
    fn sensitivity(sections: &[Section], t: f64) -> f64 {
        let sizes: Vec<f64> = sections
            .iter()
            .map(|s| {
                let (re, im) = s.response(t);
                re.hypot(im)
            })
            .collect();
        let whole: f64 = sizes.iter().product();
        let mut total = 0.0;
        for (index, section) in sections.iter().enumerate() {
            let (_, d) = parts(section, t);
            let others: f64 = sizes
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != index)
                .map(|(_, s)| s)
                .product();
            let b = section.b0.abs() + section.b1.abs() + section.b2.abs();
            let a = section.a1.abs() + section.a2.abs();
            total += (b * others + a * whole) / d;
        }
        total * (U + 2.0_f64.powi(-80)) * 1.01
    }

    #[test]
    fn designs_respond_as_mpmath() {
        let mut count = 0;
        for words in lines("design") {
            let (family, order, parameter) = (words[0], words[1].parse().expect("an order"), bits(words[2]));
            let (low, high, t) = (bits(words[5]), bits(words[6]), bits(words[7]));
            let found = sections(
                &prototype(family, order, parameter, bits(words[3])),
                band(words[4], low, high),
            )
            .expect("sections");
            let plan = Plan::new(&found, Structure::TransposedII).expect("a plan");
            let (re, im) = plan.response(t);
            let (want_re, want_im) = (bits(words[8]), bits(words[10]));
            let size = want_re.hypot(want_im);
            // Bessel's roots, within 2⁻⁶⁰ of themselves, move the response by some 2⁻⁵⁰ of its size.
            let roots = if family == "bessel" {
                2.0_f64.powi(-48) * (size + 1e-3)
            } else {
                0.0
            };
            let bound = plan.response_bound(t) + sensitivity(&found, t) + roots + 2.0_f64.powi(-80) * (1.0 + size);
            assert!(
                (re - want_re).abs() <= U * want_re.abs() + bound && (im - want_im).abs() <= U * want_im.abs() + bound,
                "{family} {order} {parameter} {} ({low}, {high}) at {t}: ({re:e}, {im:e}) against ({want_re:e}, {want_im:e}), bound {bound:e}",
                words[4]
            );
            count += 1;
        }
        assert!(count > 1100, "the designs were read");
    }

    /// |H(t)| of sections.
    fn size(sections: &[Section], t: f64) -> f64 {
        let (re, im) = Plan::new(sections, Structure::DirectI).expect("a plan").response(t);
        re.hypot(im)
    }

    #[test]
    fn designs_meet_their_definitions() {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12;
        for order in [1, 2, 3, 6, 11] {
            let low =
                sections(&butterworth(order).expect("Butterworth"), Band::Lowpass { edge: 0.12 }).expect("sections");
            assert!(close(size(&low, 0.12), std::f64::consts::FRAC_1_SQRT_2) && close(size(&low, 0.0), 1.0));
            let high =
                sections(&butterworth(order).expect("Butterworth"), Band::Highpass { edge: 0.3 }).expect("sections");
            assert!(close(size(&high, 0.3), std::f64::consts::FRAC_1_SQRT_2) && close(size(&high, 0.5), 1.0));
            let pass = sections(
                &butterworth(order).expect("Butterworth"),
                Band::Bandpass { low: 0.1, high: 0.2 },
            )
            .expect("sections");
            assert!(
                close(size(&pass, 0.1), std::f64::consts::FRAC_1_SQRT_2)
                    && close(size(&pass, 0.2), std::f64::consts::FRAC_1_SQRT_2)
            );
            let stop = sections(
                &butterworth(order).expect("Butterworth"),
                Band::Bandstop { low: 0.1, high: 0.2 },
            )
            .expect("sections");
            assert!(
                close(size(&stop, 0.1), std::f64::consts::FRAC_1_SQRT_2)
                    && close(size(&stop, 0.0), 1.0)
                    && close(size(&stop, 0.5), 1.0)
            );
            let bessel = sections(
                &bessel(order, Normalization::Magnitude).expect("Bessel"),
                Band::Lowpass { edge: 0.2 },
            )
            .expect("sections");
            assert!(close(size(&bessel, 0.2), std::f64::consts::FRAC_1_SQRT_2));
        }
        for order in [2, 4, 8] {
            let crossover = sections(
                &linkwitz_riley(order).expect("Linkwitz and Riley"),
                Band::Lowpass { edge: 0.05 },
            )
            .expect("sections");
            assert!(close(size(&crossover, 0.05), 0.5));
        }
        for (order, ripple) in [(3, 1.0), (4, 0.5), (7, 3.0)] {
            let least = 10.0_f64.powf(-ripple / 20.0);
            let low = sections(
                &chebyshev_i(order, ripple).expect("Chebyshev I"),
                Band::Lowpass { edge: 0.2 },
            )
            .expect("sections");
            assert!(close(size(&low, 0.2), least));
            for i in 0..=200 {
                let value = size(&low, 0.2 * f64::from(i) / 200.0);
                assert!(value <= 1.0 + 1e-12 && value >= least - 1e-12, "Chebyshev I's passband");
            }
        }
        for (order, attenuation) in [(3, 40.0), (6, 80.0)] {
            let most = 10.0_f64.powf(-attenuation / 20.0);
            let low = sections(
                &chebyshev_ii(order, attenuation).expect("Chebyshev II"),
                Band::Lowpass { edge: 0.2 },
            )
            .expect("sections");
            assert!(close(size(&low, 0.2), most) && close(size(&low, 0.0), 1.0));
            for i in 0..=200 {
                let value = size(&low, 0.2 + 0.3 * f64::from(i) / 200.0);
                assert!(value <= most + 1e-12, "Chebyshev II's stopband");
            }
        }
    }

    /// The largest magnitude of a section's poles: √a₂ for a complex pair, else the larger root's.
    fn radius(section: &Section) -> f64 {
        let discriminant = section.a1 * section.a1 - 4.0 * section.a2;
        if discriminant < 0.0 {
            section.a2.sqrt()
        } else {
            section.a1.abs().midpoint(discriminant.sqrt())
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
                assert!(
                    radius(&pair[0]) <= radius(&pair[1]) * (1.0 + 1e-12),
                    "{band:?}: the radii rise"
                );
            }
            // The first section takes the gain; the others' numerators begin with 1.
            assert!(found[1..].iter().all(|s| s.b0.to_bits() == 1.0_f64.to_bits()));
        }
    }

    /// |H(iω)| of a prototype, in binary64.
    fn analog(prototype: &Prototype, omega: f64) -> f64 {
        let zeros = prototype
            .zeros
            .iter()
            .fold(prototype.gain.hi.abs(), |size, z| size * z.re.hi.hypot(omega - z.im.hi));
        prototype
            .poles
            .iter()
            .fold(zeros, |size, p| size / p.re.hi.hypot(omega - p.im.hi))
    }

    #[test]
    fn elliptic_prototypes_ripple_equally() {
        for (order, ripple, attenuation) in [
            (2, 1.0, 40.0),
            (3, 0.5, 60.0),
            (4, 3.0, 30.0),
            (5, 0.1, 80.0),
            (8, 0.01, 100.0),
            (12, 1.0, 120.0),
        ] {
            let found = elliptic(order, ripple, attenuation).expect("an elliptic prototype");
            let name = format!("{order} {ripple} {attenuation}");
            // The passband: from 10^(−Aₚ/20) to 1, both reached, the first at its edge.
            let floor = 10.0_f64.powf(-ripple / 20.0);
            let (low, high) = (0..=20_000)
                .map(|i| analog(&found, f64::from(i) / 20_000.0))
                .fold((f64::INFINITY, 0.0_f64), |(low, high), x| (low.min(x), high.max(x)));
            assert!(
                high <= 1.0 + 1e-12 && low >= floor * (1.0 - 1e-12),
                "{name}: {low} to {high}"
            );
            assert!(
                high >= 1.0 - 1e-5 && low <= floor * (1.0 + 1e-5),
                "{name}: {low} to {high}"
            );
            assert!((analog(&found, 1.0) - floor).abs() <= 1e-12 * floor, "{name}");
            // The stopband: from where the magnitude first falls to 10^(−Aₛ/20), it stays below and
            // reaches it again, at its ripple's peaks.
            let stop = 10.0_f64.powf(-attenuation / 20.0);
            let sizes: Vec<f64> = (0..=200_000)
                .map(|i| analog(&found, 1000.0_f64.powf(f64::from(i) / 200_000.0)))
                .collect();
            let first = sizes
                .iter()
                .position(|&x| x <= stop * (1.0 + 1e-9))
                .expect("a stopband");
            let peak = sizes[first..].iter().fold(0.0_f64, |a, &b| a.max(b));
            assert!(
                peak <= stop * (1.0 + 1e-9) && peak >= stop * (1.0 - 1e-3),
                "{name}: {peak:e}"
            );
            // Prewarped, the passband's edge falls on the band's.
            let low_pass = sections(&found, Band::Lowpass { edge: 0.1 }).expect("sections");
            assert!((size(&low_pass, 0.1) - floor).abs() <= 1e-11, "{name}");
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
        // Poles so near z = 1 that binary64 rounds them onto the unit circle are refused, not run.
        match sections(&butterworth(30).expect("Butterworth"), Band::Lowpass { edge: 1e-9 }) {
            Ok(found) => assert!(found.iter().all(Section::is_stable)),
            Err(error) => assert_eq!(error, Error::Order),
        }
    }
}

mod matched {
    //! Vicanek's matched sections against mpmath, each coefficient within u of itself and its
    //! running bound, and at their defining points.

    use mutos_kernels::iir::design::{Matched, matched};
    use mutos_kernels::iir::{Error, Section};

    use super::{U, bits, lines};

    fn kind(name: &str) -> Matched {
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
            let s = design.section;
            for (i, (&c, &bound)) in [s.b0, s.b1, s.b2, s.a1, s.a2].iter().zip(&design.bounds).enumerate() {
                let (hi, lo) = (bits(words[4 + 2 * i]), bits(words[5 + 2 * i]));
                let error = ((c - hi) - lo).abs();
                assert!(
                    error <= U * hi.abs() + bound,
                    "{} ({f0:e}, {q}, {gain}) coefficient {i}: {c:e}, want {hi:e}, bound {bound:e}",
                    words[0]
                );
            }
            count += 1;
        }
        assert!(count > 40, "the matched sections were read");
    }

    /// |H(t)| of a section.
    fn size(section: &Section, t: f64) -> f64 {
        let (re, im) = section.response(t);
        re.hypot(im)
    }

    #[test]
    fn sections_meet_their_definitions() {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-10 * b.abs().max(1.0);
        for (f0, q, gain) in [(0.01, 0.7, 6.0), (0.1, 2.0, -9.0), (0.25, 4.0, 12.0)] {
            let low = matched(Matched::Lowpass, f0, q, 0.0).expect("a lowpass").section;
            assert!(
                close(size(&low, 0.0), 1.0) && close(size(&low, f0), q),
                "the lowpass at {f0}"
            );
            let high = matched(Matched::Highpass, f0, q, 0.0).expect("a highpass").section;
            assert!(
                size(&high, 0.0) < 1e-12 && close(size(&high, f0), q),
                "the highpass at {f0}"
            );
            let pass = matched(Matched::Bandpass, f0, q, 0.0).expect("a bandpass").section;
            assert!(
                size(&pass, 0.0) < 1e-12 && close(size(&pass, f0), 1.0),
                "the bandpass at {f0}"
            );
            let peak = matched(Matched::Peaking, f0, q, gain)
                .expect("a peaking filter")
                .section;
            let target = 10.0_f64.powf(gain / 20.0);
            assert!(
                close(size(&peak, 0.0), 1.0) && close(size(&peak, f0), target),
                "the peaking filter at {f0}"
            );
            // Its extremum lies at f₀: the magnitude on either side is nearer 1.
            let (before, after) = (size(&peak, f0 * (1.0 - 1e-3)), size(&peak, f0 * (1.0 + 1e-3)));
            assert!((before - target).abs() <= (target - 1.0).abs() && (after - target).abs() <= (target - 1.0).abs());
        }
        // A peaking filter of 0 dB is no filter.
        let flat = matched(Matched::Peaking, 0.2, 1.0, 0.0).expect("a flat filter").section;
        for t in [0.0, 0.1, 0.2, 0.4] {
            assert!(close(size(&flat, t), 1.0));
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
        let critical = matched(Matched::Lowpass, 0.2, 0.5, 0.0).expect("a lowpass");
        assert!(
            critical.bounds.iter().all(|&b| b < 2.0_f64.powi(-90)),
            "{:?}",
            critical.bounds
        );
    }
}
