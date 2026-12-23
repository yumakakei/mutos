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
//! target checks, on bytes at random and on the inputs that once made the fuzzing fail. Every form of a transform is
//! measured against the reference, at each level of instruction set that the processor has.

mod common;
mod properties;

use std::path::Path;
use std::sync::OnceLock;

use common::Random;
use mutos_kernels::dd::DoubleDouble;
use mutos_kernels::fft::turns::{cos_sin_turns, cos_sin_turns_dd, twiddles};
use mutos_kernels::fft::{Complex, ComplexFft, PlanError, RealFft};
use mutos_kernels::level::Level;
use properties::{reference, within};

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

/// A length's plans, one for each level of instruction set that the processor has, its reference and the inputs that it takes.
struct Case<P> {
    plans: Vec<P>,
    reference: reference::Reference,
    inputs: Vec<Vec<Complex>>,
}

/// Runs `check` on each input of every length up to 300 and of the longer ones, once forward and once inverse, on all threads,
/// one of these at a time, as one length's inputs take most of the time where its reference goes through Bluestein's
/// algorithm. The first thread that takes an input of a length makes its case, from numbers of its own, with `plan`; the
/// longest come first, so that the threads end at about one time.
fn each_input<P: Send + Sync>(
    seed: u64,
    plan: impl Fn(usize, Level) -> P + Sync,
    check: impl Fn(usize, &Case<P>, &[Complex], bool) + Sync,
) {
    let mut lengths: Vec<usize> = (1..=300).chain(longer_lengths()).collect();
    lengths.sort_unstable_by(|a, b| b.cmp(a));
    let cases: Vec<OnceLock<Case<P>>> = lengths.iter().map(|_| OnceLock::new()).collect();
    // As many inputs as `inputs` makes at most.
    let jobs: Vec<(usize, usize, bool)> = (0..lengths.len())
        .flat_map(|at| (0..7).flat_map(move |kind| [(at, kind, false), (at, kind, true)]))
        .collect();
    common::in_parallel(&jobs, |&(at, kind, inverse)| {
        let n = lengths[at];
        let case = cases[at].get_or_init(|| {
            let mut random = Random::new(seed << 32 | u64::try_from(n).expect("a length"));
            Case {
                plans: Level::available().map(|level| plan(n, level)).collect(),
                reference: reference::Reference::new(n),
                inputs: inputs(&mut random, n),
            }
        });
        if let Some(x) = case.inputs.get(kind) {
            check(n, case, x, inverse);
        }
    });
}

#[test]
fn complex_transforms_are_within_their_bounds() {
    let plan = |n, level| ComplexFft::new(n).expect("a plan").at(level);
    each_input(11, plan, |n, Case { plans, reference, .. }, x, inverse| {
        let expected = reference.transform(x, inverse);
        for plan in plans {
            let mut scratch = vec![f64::NAN; plan.scratch_length()];
            let [mut re, mut im] = properties::parts(x);
            if inverse {
                plan.inverse(&mut re, &mut im, &mut scratch);
            } else {
                plan.forward(&mut re, &mut im, &mut scratch);
            }
            let bound = plan.error_bound();
            within(
                format_args!("length {n} by {}", plan.level().name()),
                &properties::numbers(&re, &im),
                &expected,
                bound.scale * properties::norm(x) + bound.floor,
            );
        }
    });
}

#[test]
fn real_transforms_are_within_their_bounds() {
    let plan = |n, level| RealFft::new(n).expect("a plan").at(level);
    each_input(12, plan, |n, Case { plans, reference, .. }, x, inverse| {
        let bins = plans[0].bins();
        if inverse {
            // Of the first bins, those of bin 0 and of bin n/2 taken as real.
            let transform = |spectrum: &[Complex]| reference.transform(spectrum, true);
            let (expected, size) = properties::inverse_of_bins(&x[..bins], n, transform);
            let [re, im] = properties::parts(&x[..bins]);
            for plan in plans {
                let mut scratch = vec![f64::NAN; plan.scratch_length()];
                let mut back = vec![f64::NAN; n];
                plan.inverse(&re, &im, &mut back, &mut scratch);
                let bound = plan.inverse_error_bound();
                within(
                    format_args!("length {n} by {}, inverse", plan.level().name()),
                    &properties::numbers(&back, &vec![0.0; n]),
                    &expected,
                    bound.scale * size + bound.floor,
                );
            }
            return;
        }
        // Of the real parts.
        let [real, _] = properties::parts(x);
        let complex = properties::numbers(&real, &vec![0.0; n]);
        let expected = reference.transform(&complex, false);
        for plan in plans {
            let mut scratch = vec![f64::NAN; plan.scratch_length()];
            let [mut re, mut im] = [vec![f64::NAN; bins], vec![f64::NAN; bins]];
            plan.forward(&real, &mut re, &mut im, &mut scratch);
            let bound = plan.error_bound();
            within(
                format_args!("length {n} by {}", plan.level().name()),
                &properties::numbers(&re, &im),
                &expected[..bins],
                bound.scale * properties::norm(&complex) + bound.floor,
            );
        }
    });
}

/// Numbers with room around them, from the start of a cache line or `beyond` numbers after one, and where they start.
fn with_room(numbers: &[f64], beyond: usize) -> (usize, Vec<f64>) {
    let mut room = vec![7.0; numbers.len() + 24];
    let start = room.as_ptr().align_offset(64) + beyond;
    room[start..start + numbers.len()].copy_from_slice(numbers);
    (start, room)
}

/// The numbers, once nothing has been written around them.
fn out_of_room((start, room): &(usize, Vec<f64>), length: usize) -> &[f64] {
    let around = room[..*start].iter().chain(&room[start + length..]);
    assert!(
        around.into_iter().all(|other| other.to_bits() == 7.0f64.to_bits()),
        "written beyond the {length} numbers"
    );
    &room[*start..*start + length]
}

/// The root mean square of a transform's error over noise, in units of u√(log₂ n) of the transform's own, for the errors and the
/// transforms of some inputs of one length together.
#[derive(Clone, Copy, Default)]
struct Errors {
    error: f64,
    size: f64,
}

impl Errors {
    fn add(&mut self, computed: &[Complex], expected: &[reference::Wide]) {
        let zero = vec![Complex::ZERO; computed.len()];
        self.error = self.error.hypot(reference::distance(computed, expected));
        self.size = self.size.hypot(reference::distance(&zero, expected));
    }

    fn over(self, n: usize) -> f64 {
        let n = f64::from(u32::try_from(n).expect("a length"));
        self.error / self.size / (properties::errors::U * n.log2().sqrt())
    }
}

/// How many times u√(log₂ n) of itself a transform of length n over noise may err by, in the root mean square: less where its
/// radices are those that are written out, whose stages round a number a few times, than where one of 11 to 19 takes a plain
/// sum, and more through the three transforms of Bluestein's algorithm.
fn most(n: usize, (radices, inner): (&[usize], Option<usize>)) -> f64 {
    // The real transform of an even length goes through the complex one of half as many, whose radices are among these.
    match (inner, radices.iter().max()) {
        (Some(_), _) => 1.7,
        (None, Some(&radix)) if radix > 8 => 1.3,
        _ => {
            assert!(n > 1, "a length whose logarithm is not 0");
            0.8
        }
    }
}

#[test]
fn transforms_err_as_independent_roundings_do() {
    // Noise through complex transforms and real ones, forward and inverse, at every level, of every length up to 256 numbers
    // and a part of those up to 1100 that the kernels serve, and of longer ones by each kernel; from the start of a cache
    // line, which lets the stages take the numbers' own places in turn with the scratch buffer, and from others.
    let longer = [1152, 1280, 1344, 1536, 1792, 1920, 2048, 3584, 4096, 5120, 6144, 8192];
    let lengths: Vec<usize> = (16..=256)
        .chain((264..=1100).step_by(8))
        .chain((263..=1100).step_by(23))
        .chain(longer)
        .collect();
    common::in_parallel(&lengths, |&n| {
        let mut random = Random::new(15 << 32 | u64::try_from(n).expect("a length"));
        // As many inputs as give some thousand numbers.
        let draws = (1000 / n).clamp(1, 16);
        let inputs: Vec<Vec<Complex>> = (0..draws)
            .map(|_| (0..n).map(|_| Complex::new(random.signed(), random.signed())).collect())
            .collect();
        let whole = reference::Reference::new(n);
        let bins = n / 2 + 1;
        // Each input's transforms: complex and of its real parts, and the inverse of those of its numbers that are bins.
        let expected: Vec<_> = inputs
            .iter()
            .map(|x| {
                let real: Vec<Complex> = x.iter().map(|z| Complex::new(z.re, 0.0)).collect();
                let mut spectrum = whole.transform(&real, false);
                spectrum.truncate(bins);
                let back = properties::inverse_of_bins(&x[..bins], n, |spectrum| whole.transform(spectrum, true));
                (whole.transform(x, false), whole.transform(x, true), spectrum, back.0)
            })
            .collect();
        for level in Level::available() {
            let (complex, real) = (
                ComplexFft::new(n).expect("a plan").at(level),
                RealFft::new(n).expect("a plan").at(level),
            );
            assert_eq!((complex.level(), real.level()), (level, level));
            for beyond in [0, 3] {
                let mut scratch = vec![f64::NAN; beyond + complex.scratch_length().max(real.scratch_length())];
                let scratch = &mut scratch[beyond..];
                let mut errors = [Errors::default(); 4];
                for (x, (forward, inverse, spectrum, back)) in inputs.iter().zip(&expected) {
                    for (way, expected) in [forward, inverse].into_iter().enumerate() {
                        let mut parts = properties::parts(x).map(|part| with_room(&part, beyond));
                        let [re, im] = parts.each_mut().map(|(start, room)| &mut room[*start..*start + n]);
                        if way == 0 {
                            complex.forward(re, im, scratch);
                        } else {
                            complex.inverse(re, im, scratch);
                        }
                        let [re, im] = parts.each_ref().map(|part| out_of_room(part, n));
                        errors[way].add(&properties::numbers(re, im), expected);
                    }
                    let [numbers, _] = properties::parts(x);
                    let (from, numbers) = with_room(&numbers, beyond);
                    let mut parts = [0, 1].map(|_| with_room(&vec![f64::NAN; bins], beyond));
                    let [re, im] = parts.each_mut().map(|(start, room)| &mut room[*start..*start + bins]);
                    real.forward(&numbers[from..from + n], re, im, scratch);
                    let [re, im] = parts.each_ref().map(|part| out_of_room(part, bins));
                    errors[2].add(&properties::numbers(re, im), spectrum);
                    let mut output = with_room(&vec![f64::NAN; n], beyond);
                    let [re, im] = properties::parts(&x[..bins]).map(|part| with_room(&part, beyond));
                    real.inverse(
                        &re.1[re.0..re.0 + bins],
                        &im.1[im.0..im.0 + bins],
                        &mut output.1[output.0..output.0 + n],
                        scratch,
                    );
                    errors[3].add(&properties::numbers(out_of_room(&output, n), &vec![0.0; n]), back);
                }
                for (errors, what) in errors.into_iter().zip(["complex", "inverse", "real", "real inverse"]) {
                    let over = errors.over(n);
                    assert!(
                        over <= most(n, complex.radices()),
                        "a {what} transform of length {n} by {}: the errors' root mean square is {over} times u√(log₂ n)",
                        level.name()
                    );
                }
            }
        }
    });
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
