// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The FFT (`mutos_kernels::fft`, docs/ALGORITHMS.md §2.8): its twiddles against mpmath's
//! (tests/data/twiddles.txt, `scripts/twiddle_references.py`); the references in double-double
//! against their plain sums; the transforms, complex and real, forward and inverse, within their
//! bounds of the references at every length up to 300 and at longer ones, those that Bluestein's
//! algorithm takes among them, for numbers of every size and near the subnormal ones; the plans'
//! choices and refusals; that running a plan allocates nothing; and the property that the fuzz
//! target checks, on bytes at random and on the inputs that once made the fuzzing fail.

mod common;
mod properties;

use std::path::Path;

use common::Random;
use mutos_kernels::dd::DoubleDouble;
use mutos_kernels::fft::turns::{cos_sin_turns, cos_sin_turns_dd, twiddles};
use mutos_kernels::fft::{Complex, ComplexFft, PlanError, RealFft};
use properties::reference;

/// The references of the twiddles, as tests/data/twiddles.txt holds them.
struct Twiddle {
    k: u64,
    n: u64,
    cosine: DoubleDouble,
    sine: DoubleDouble,
    cosine_near: bool,
    sine_near: bool,
}

/// The references of tests/data/twiddles.txt.
fn twiddle_references() -> Vec<Twiddle> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/twiddles.txt");
    let text = std::fs::read_to_string(path).expect("the twiddles' references");
    let bits = |field: &str| f64::from_bits(u64::from_str_radix(field, 16).expect("hexadecimal bits"));
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            Twiddle {
                k: fields[0].parse().expect("k"),
                n: fields[1].parse().expect("n"),
                cosine: DoubleDouble {
                    hi: bits(fields[2]),
                    lo: bits(fields[3]),
                },
                sine: DoubleDouble {
                    hi: bits(fields[4]),
                    lo: bits(fields[5]),
                },
                cosine_near: fields[6] == "1",
                sine_near: fields[7] == "1",
            }
        })
        .collect()
}

#[test]
fn twiddles_are_mpmaths_rounded_once() {
    let references = twiddle_references();
    assert!(references.len() > 2900, "the references read");
    for t in &references {
        let (cosine, sine) = cos_sin_turns(t.k, t.n);
        if !t.cosine_near {
            assert_eq!(cosine.to_bits(), t.cosine.hi.to_bits(), "cos 2π·{}/{}", t.k, t.n);
        }
        if !t.sine_near {
            assert_eq!(sine.to_bits(), t.sine.hi.to_bits(), "sin 2π·{}/{}", t.k, t.n);
        }
        let (cosine, sine) = cos_sin_turns_dd(t.k, t.n);
        for (name, ours, theirs) in [("cos", cosine, t.cosine), ("sin", sine, t.sine)] {
            let error = (ours - theirs).to_f64().abs();
            let allowed = theirs.hi.abs() * 2.0f64.powi(-100) + 2.0f64.powi(-300);
            assert!(error <= allowed, "{name} 2π·{}/{}: {error:e} from mpmath's", t.k, t.n);
        }
    }
}

#[test]
fn a_table_of_twiddles_is_the_twiddles_one_by_one() {
    for n in (1..=200).chain([1000, 1024, 4093, 65_536, 65_537]) {
        let table = twiddles(n).expect("a table");
        for (k, w) in (0..n).zip(&table) {
            let (cosine, sine) = cos_sin_turns(k, n);
            assert_eq!(
                (w.re.to_bits(), w.im.to_bits()),
                (cosine.to_bits(), (-sine + 0.0).to_bits()),
                "e^(−2πi·{k}/{n})"
            );
        }
    }
}

#[test]
fn the_references_are_their_plain_sums() {
    let mut random = Random::new(10);
    for n in (1..=64).chain([101, 103, 127, 128, 131, 211, 256]) {
        let x: Vec<Complex> = (0..n).map(|_| Complex::new(random.signed(), random.signed())).collect();
        let wide: Vec<reference::Wide> = x.iter().map(|&z| reference::Wide::of(z)).collect();
        let reference = reference::Reference::new(n);
        for inverse in [false, true] {
            let plain = reference::plain(&x, inverse);
            let mut forms = vec![reference.by_recursion(&wide, inverse)];
            if n > reference::PLAIN_PRIME && (2..n).all(|d| n % d != 0) {
                forms.push(reference.by_bluestein(&wide, inverse));
            }
            for form in forms {
                let rounded: Vec<Complex> = form
                    .iter()
                    .map(|w| Complex::new(w.re.to_f64(), w.im.to_f64()))
                    .collect();
                let distance = reference::distance(&rounded, &plain);
                assert!(
                    distance <= properties::norm(&x) * 2.0f64.powi(-48),
                    "length {n}: {distance:e}"
                );
            }
        }
    }
}

/// Numbers of each kind that the transforms are tried on, n complex numbers of them: uniform on
/// [−1, 1), of every size between 2⁻⁴⁰ and 2⁴¹, subnormal, and beyond 4096 numbers those alone;
/// up to it also near the least normal numbers, near 2³⁸⁰, an impulse and a constant.
fn inputs(random: &mut Random, n: usize) -> Vec<Vec<Complex>> {
    let mut kinds = vec![
        (0..n).map(|_| Complex::new(random.signed(), random.signed())).collect(),
        (0..n)
            .map(|_| Complex::new(random.wide(-40, 40), random.wide(-40, 40)))
            .collect(),
        // Subnormal numbers, where the floor of the bound takes over.
        (0..n)
            .map(|_| Complex::new(random.signed() * 1e-310, random.signed() * 1e-310))
            .collect(),
    ];
    if n > 4096 {
        return kinds;
    }
    kinds.push(
        (0..n)
            .map(|_| Complex::new(random.wide(-1022, -1000), random.wide(-1022, -1000)))
            .collect(),
    );
    kinds.push(
        (0..n)
            .map(|_| Complex::new(random.wide(300, 380), random.wide(300, 380)))
            .collect(),
    );
    let mut impulse = vec![Complex::ZERO; n];
    impulse[random.below(n)] = Complex::new(1.0, -0.5);
    kinds.push(impulse);
    kinds.push(vec![Complex::new(0.25, 0.75); n]);
    kinds
}

/// The lengths that the transforms are tried at beyond 300: powers and products of the radices, with
/// each of them before, between and after others in blocks of every width, and primes that
/// Bluestein's algorithm takes, shorter in a build for debugging.
fn longer_lengths() -> Vec<usize> {
    let mut lengths = vec![
        343, 360, 512, 572, 625, 729, 840, 961, 1000, 1009, 1024, 1144, 1331, 2048, 2310, 3125, 4093,
    ];
    if !cfg!(debug_assertions) {
        lengths.extend([4096, 6561, 8191, 15_625, 16_384, 65_536, 65_537]);
    }
    lengths
}

#[test]
fn complex_transforms_are_within_their_bounds() {
    let mut random = Random::new(11);
    for n in (1..=300).chain(longer_lengths()) {
        let plan = ComplexFft::new(n).expect("a plan");
        let reference = reference::Reference::new(n);
        let mut scratch = vec![f64::NAN; plan.scratch_length()];
        for x in inputs(&mut random, n) {
            for inverse in [false, true] {
                let [mut re, mut im] = properties::parts(&x);
                if inverse {
                    plan.inverse(&mut re, &mut im, &mut scratch);
                } else {
                    plan.forward(&mut re, &mut im, &mut scratch);
                }
                let expected = reference.transform(&x, inverse);
                let bound = plan.error_bound();
                within(
                    &properties::numbers(&re, &im),
                    &expected,
                    bound.scale * properties::norm(&x) + bound.floor,
                    n,
                );
            }
        }
    }
}

#[test]
fn real_transforms_are_within_their_bounds() {
    let mut random = Random::new(12);
    for n in (1..=300).chain(longer_lengths()) {
        let plan = RealFft::new(n).expect("a plan");
        let reference = reference::Reference::new(n);
        let mut scratch = vec![f64::NAN; plan.scratch_length()];
        let bins = plan.bins();
        for x in inputs(&mut random, n) {
            // Forward, of the real parts.
            let [real, _] = properties::parts(&x);
            let [mut re, mut im] = [vec![f64::NAN; bins], vec![f64::NAN; bins]];
            plan.forward(&real, &mut re, &mut im, &mut scratch);
            let complex = properties::numbers(&real, &vec![0.0; n]);
            let expected = reference.transform(&complex, false);
            let bound = plan.error_bound();
            within(
                &properties::numbers(&re, &im),
                &expected[..bins],
                bound.scale * properties::norm(&complex) + bound.floor,
                n,
            );

            // Inverse, of the first bins, those of bin 0 and of bin n/2 taken as real.
            let mut taken = x[..bins].to_vec();
            taken[0].im = 0.0;
            if n % 2 == 0 {
                taken[n / 2].im = 0.0;
            }
            let mut spectrum = vec![Complex::ZERO; n];
            for (k, &bin) in taken.iter().enumerate() {
                spectrum[k] = bin;
                if k > 0 && k < n - k {
                    spectrum[n - k] = Complex::new(bin.re, -bin.im);
                }
            }
            let mut back = vec![f64::NAN; n];
            let [re, im] = properties::parts(&x[..bins]);
            plan.inverse(&re, &im, &mut back, &mut scratch);
            let computed = properties::numbers(&back, &vec![0.0; n]);
            let expected: Vec<reference::Wide> = reference
                .transform(&spectrum, true)
                .into_iter()
                .map(|w| reference::Wide {
                    re: w.re,
                    im: DoubleDouble::from_f64(0.0),
                })
                .collect();
            let bound = plan.inverse_error_bound();
            within(
                &computed,
                &expected,
                bound.scale * properties::norm(&taken) + bound.floor,
                n,
            );
        }
    }
}

/// Panics unless `computed` lies within `bound` of `expected`, raised by 2⁻²⁰ of itself for the
/// roundings of the measure.
fn within(computed: &[Complex], expected: &[reference::Wide], bound: f64, n: usize) {
    let error = reference::distance(computed, expected);
    let allowed = bound * (1.0 + 2.0f64.powi(-20));
    assert!(
        error <= allowed,
        "length {n}: an error of {error:e}, beyond its bound {allowed:e}"
    );
}

#[test]
fn plans_choose_by_length_alone() {
    let cases: [(usize, &[usize], Option<usize>); 20] = [
        (1, &[], None),
        (2, &[2], None),
        (4, &[4], None),
        (6, &[3, 2], None),
        (8, &[8], None),
        (16, &[8, 2], None),
        (32, &[8, 4], None),
        (64, &[8, 8], None),
        (128, &[8, 4, 4], None),
        (441, &[7, 3, 3, 7], None),
        (242, &[2, 11, 11], None),
        (1000, &[8, 5, 5, 5], None),
        (1024, &[8, 8, 4, 4], None),
        (22_050, &[7, 2, 3, 3, 5, 5, 7], None),
        (44_100, &[4, 3, 3, 5, 5, 7, 7], None),
        (19, &[19], None),
        (23, &[8, 2, 3], Some(48)),
        (113, &[8, 2, 3, 5], Some(240)),
        (1331, &[11, 11, 11], None),
        (1009, &[8, 8, 8, 4], Some(2048)),
    ];
    for (n, radices, inner) in cases {
        let plan = ComplexFft::new(n).expect("a plan");
        assert_eq!(plan.radices(), (radices, inner), "length {n}");
        let again = ComplexFft::new(n).expect("a plan");
        assert_eq!(plan.error_bound(), again.error_bound(), "length {n}");
    }
}

#[test]
fn lengths_beyond_reach_are_refused() {
    assert_eq!(ComplexFft::new(0).err(), Some(PlanError::ZeroLength));
    assert_eq!(RealFft::new(0).err(), Some(PlanError::ZeroLength));
    assert_eq!(ComplexFft::new((1 << 51) + 1).err(), Some(PlanError::TooLong));
    assert_eq!(RealFft::new(usize::MAX).err(), Some(PlanError::TooLong));
    assert!(matches!(ComplexFft::new(1 << 50), Err(PlanError::Memory(_))));
    assert!(matches!(RealFft::new(1 << 51), Err(PlanError::Memory(_))));
}

#[test]
fn running_a_plan_allocates_nothing() {
    let mut random = Random::new(13);
    for n in [1, 2, 7, 19, 31, 242, 360, 441, 1009, 1024, 1144] {
        let mut noise = |length: usize| -> Vec<f64> { (0..length).map(|_| random.signed()).collect() };
        let plan = ComplexFft::new(n).expect("a plan");
        let mut scratch = vec![0.0; plan.scratch_length()];
        let [mut re, mut im] = [noise(n), noise(n)];
        let real_plan = RealFft::new(n).expect("a plan");
        let mut real_scratch = vec![0.0; real_plan.scratch_length()];
        let input = noise(n);
        let [mut bins_re, mut bins_im] = [vec![0.0; real_plan.bins()], vec![0.0; real_plan.bins()]];
        let mut output = vec![0.0; n];
        let before = common::allocations();
        plan.forward(&mut re, &mut im, &mut scratch);
        plan.inverse(&mut re, &mut im, &mut scratch);
        real_plan.forward(&input, &mut bins_re, &mut bins_im, &mut real_scratch);
        real_plan.inverse(&bins_re, &bins_im, &mut output, &mut real_scratch);
        assert_eq!(common::allocations(), before, "length {n}");
    }
}

#[test]
fn the_property_holds_on_bytes_at_random() {
    let mut random = Random::new(14);
    for _ in 0..400 {
        let length = random.below(1200);
        let bytes: Vec<u8> = (0..length).map(|_| random.next_u64().to_le_bytes()[0]).collect();
        properties::fft(&bytes);
        // The same choice with numbers that are finite, which the bound is checked on.
        let count = random.below(150);
        let numbers: Vec<f64> = (0..count).map(|_| random.wide(-30, 30)).collect();
        let choice = u8::try_from(random.below(8)).expect("a choice");
        properties::fft(&properties::fft_input(choice, &numbers));
    }
}

#[test]
fn the_inputs_that_once_failed_hold_the_property() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/regressions/fft");
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return;
    };
    for entry in entries {
        properties::fft(&std::fs::read(entry.expect("a directory entry").path()).expect("a regression input"));
    }
}
