// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running the IIR filters: the property that the fuzz target checks, on bytes at random and on plans and signals made for it;
//! the errors of long runs, of blocks of every length and of several signals side by side, at every level and in every
//! structure, against the exact recursion in double-double, and of filters and sinusoids right beside 0 Hz and right beside the
//! Nyquist frequency; the response that the structures give; the states that one plan leaves to another; the rules for the
//! recursive states; and running and restoring without allocating.

mod common;
mod properties;

use std::path::Path;
use std::sync::Mutex;

use common::{ALL, Random, allocations, within};
use mutos_kernels::iir::design::{Kind, cookbook};
use mutos_kernels::iir::{Filter, Flush, Nonfinite, Plan, Section, Structure};
use mutos_kernels::level::Level;
use mutos_math::dd::DoubleDouble;
use mutos_math::elementary::{cos_sin_2pi_dd, cos2pi};
use properties::errors::{Reference, U};
use properties::filter::{BELOW, Responses, filter, form, from_states, left_near, reference, usual};

/// The usual rules: states below 2⁻⁵⁰⁰ and non-finite ones set to 0.
const USUAL: Flush = Flush {
    below: BELOW,
    nonfinite: Nonfinite::Zero,
};

/// No rule at all.
const NONE: Flush = Flush {
    below: 0.0,
    nonfinite: Nonfinite::Keep,
};

const STRUCTURES: [Structure; 3] = [Structure::DirectI, Structure::TransposedII, Structure::StateVariable];

/// A cascade of every kind of section, of the first order among them.
fn sections() -> Vec<Section> {
    vec![
        cookbook(Kind::Lowpass, 0.02, std::f64::consts::FRAC_1_SQRT_2, 0.0).expect("a lowpass"),
        cookbook(Kind::Peaking, 0.1, 4.0, 12.0).expect("a peaking filter"),
        cookbook(Kind::HighShelf, 0.25, 0.7, -6.0).expect("a shelf"),
        cookbook(Kind::Notch, 0.3, 10.0, 0.0).expect("a notch"),
        Section::given([0.25, 0.25, 0.0, -0.5, 0.0]),
    ]
}

/// Runs the test with the plan of these sections in each structure at each level that this processor has.
fn at_each_level(sections: &[Section], test: impl Fn(&Plan)) {
    for structure in STRUCTURES {
        at_each_level_of(sections, structure, &test);
    }
}

/// The same in one structure.
fn at_each_level_of(sections: &[Section], structure: Structure, test: impl Fn(&Plan)) {
    let mut plan = Plan::new(sections, structure).expect("a plan");
    for level in Level::available() {
        plan = plan.at(level).expect("the plan at a level");
        test(&plan);
    }
}

/// The exact runs of a plan over signals of one length, and the bounds of their errors at every level.
fn references(plan: &Plan, signals: &[Vec<f64>], flush: Flush) -> Vec<Reference> {
    let responses = Responses::new(plan, signals[0].len());
    let each = signals.iter().map(|signal| reference(plan, &responses, signal, flush));
    each.collect()
}

/// The bytes of a plan for the property: its flags, then each section as a cookbook design, its
/// kind in bits 2 to 4 of `choice`, whose frequency, Q and gain words are given.
fn input(flags: u8, sections: &[(u8, u64, u64, u64)], seed: u64, numbers: &[f64]) -> Vec<u8> {
    let mut bytes = vec![flags];
    for &(choice, frequency, quality, gain) in sections {
        bytes.push(choice);
        for word in [frequency, quality, gain] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&BELOW.to_le_bytes());
    bytes.extend_from_slice(&seed.to_le_bytes());
    for number in numbers {
        bytes.extend_from_slice(&number.to_le_bytes());
    }
    bytes
}

#[test]
fn the_property_holds_on_bytes_at_random() {
    // Each input from numbers of its own, on all threads.
    let inputs: Vec<(u64, u64)> = [(0, 400), (1, 200), (2, 200)]
        .into_iter()
        .flat_map(|(kind, count)| (0..count).map(move |k| (kind, k)))
        .collect();
    common::in_parallel(&inputs, |&(kind, k)| {
        let mut random = Random::new(29 << 32 | kind << 16 | k);
        match kind {
            0 => {
                let length = random.below(700);
                let bytes: Vec<u8> = (0..length).map(|_| random.next_u64().to_le_bytes()[0]).collect();
                filter(&bytes);
            }
            // Cookbook designs whose poles stay well inside the unit circle, on finite numbers, whose bounds are checked.
            1 => {
                let count = 1 + random.below(4);
                let flags = u8::try_from(random.below(4) | (count << 2)).expect("flags");
                let sections: Vec<(u8, u64, u64, u64)> = (0..count)
                    .map(|_| {
                        let choice = u8::try_from(random.below(8) << 2).expect("a kind");
                        // Frequencies from 1/32 to 15/32 of the rate, Q from 0.3 to 5, any gain.
                        let frequency = ((1 << 49) + random.next_u64() % (14 << 49)) << 11;
                        let quality = (random.next_u64() % (1 << 51) + (1 << 49)) << 11;
                        (choice, frequency, quality, random.next_u64())
                    })
                    .collect();
                let numbers: Vec<f64> = (0..random.below(400)).map(|_| random.wide(-60, 60)).collect();
                filter(&input(flags, &sections, random.next_u64(), &numbers));
            }
            // Designs of any order, their parameters drawn from all their bits' range.
            _ => {
                let flags = u8::try_from(random.below(4) | (1 << 2)).expect("flags");
                let mut bytes = vec![
                    flags,
                    2 | u8::try_from(random.below(32) << 2).expect("a choice"),
                    random.next_u64().to_le_bytes()[0],
                ];
                for _ in 0..3 {
                    bytes.extend_from_slice(&random.next_u64().to_le_bytes());
                }
                bytes.extend_from_slice(&BELOW.to_le_bytes());
                bytes.extend_from_slice(&random.next_u64().to_le_bytes());
                for _ in 0..random.below(300) {
                    bytes.extend_from_slice(&random.wide(-60, 60).to_le_bytes());
                }
                filter(&bytes);
            }
        }
    });
}

#[test]
fn the_seeds_and_the_inputs_that_once_failed_hold_the_property() {
    for kind in ["seeds", "regressions"] {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/filter"));
        let Ok(entries) = std::fs::read_dir(&directory) else {
            assert_eq!(kind, "regressions", "the fuzz target's seeds");
            continue;
        };
        for entry in entries {
            filter(&std::fs::read(entry.expect("a directory entry").path()).expect("an input"));
        }
    }
}

/// How many times the root mean square that independent roundings add up to the errors of many filters together may be:
/// each one's lies near its own, some above and some below, and all together closer still.
const TOGETHER: f64 = 1.1;

/// The same of one filter alone, whose errors may be few that tell of anything new, where it is narrow.
const ALONE: f64 = 2.0;

/// The kinds of the cookbook's sections.
const KINDS: [Kind; 8] = [
    Kind::Lowpass,
    Kind::Highpass,
    Kind::Bandpass,
    Kind::Notch,
    Kind::Allpass,
    Kind::Peaking,
    Kind::LowShelf,
    Kind::HighShelf,
];

/// Cascades of up to so many sections of any kind, from this frequency to near half the rate, some of them narrow.
fn cascades(random: &mut Random, count: usize, most: usize, least: f64) -> Vec<(Structure, Vec<Section>)> {
    let mut section = || {
        let kind = KINDS[random.below(KINDS.len())];
        let frequency = least * (0.49 / least).powf(random.signed().abs());
        let quality = 0.3 * 70.0_f64.powf(random.signed().abs());
        cookbook(kind, frequency, quality, 12.0 * random.signed()).expect("a design")
    };
    (0..count)
        .map(|k| (STRUCTURES[k / most % 3], (0..=k % most).map(|_| section()).collect()))
        .collect()
}

/// Runs noise through all of these at every level, by so many signals side by side in calls of so many samples: all
/// together have to err no more than the roundings of the forms in which the sections run, and none far from its own.
fn err_as_independent_roundings_do(cascades: &[(Structure, Vec<Section>)], ways: &[(usize, usize)]) {
    const LENGTH: usize = 4096;
    let mut random = Random::new(43);
    let signals: Vec<Vec<f64>> = (0..4).map(|_| (0..LENGTH).map(|_| random.signed()).collect()).collect();
    let levels = Level::available().count();
    // The sum of the squares of what the errors are of their models', for each way at each level.
    let sums = Mutex::new(vec![vec![0.0; ways.len()]; levels]);
    common::in_parallel(cascades, |(structure, sections)| {
        let mut plan = Plan::new(sections, *structure).expect("a plan");
        let responses = Responses::new(&plan, LENGTH);
        // A section by itself takes eight samples at a time, and those that run side by side two.
        let models = signals.iter().map(|signal| {
            let mut reference = reference(&plan, &responses, signal, NONE);
            let [two, eight] = [2, 8].map(|samples| usual(&plan, &responses, signal, samples));
            reference.usual = two.max(eight);
            (reference, eight)
        });
        let mut models: Vec<(Reference, f64)> = models.collect();
        for (index, level) in Level::available().enumerate() {
            plan = plan.at(level).expect("the plan at a level");
            for (way, &(taken, block)) in ways.iter().enumerate() {
                let (outputs, _) = all(&plan, &signals[..taken], &[block], NONE);
                for (output, (reference, eight)) in outputs.iter().zip(&mut models) {
                    let any = reference.usual;
                    // No level has two of them run side by side.
                    if level == Level::PORTABLE || sections.len() * taken <= 2 {
                        reference.usual = *eight;
                    }
                    let what = format!("{taken} signals in blocks of {block}, {}", form(&plan));
                    reference.holds(&what, 0, output);
                    reference.holds_usually(&what, ALONE, output);
                    let count = f64::from(u32::try_from(taken * cascades.len()).expect("a count"));
                    let share = reference.over_usual(output).powi(2) / count;
                    sums.lock().expect("the sums")[index][way] += share;
                    reference.usual = any;
                }
            }
        }
    });
    // Over fewer cascades, their sum tells less.
    let sums = if ALL {
        sums.into_inner().expect("the sums")
    } else {
        Vec::new()
    };
    for (level, sums) in Level::available().zip(sums) {
        for ((taken, block), sum) in ways.iter().zip(sums) {
            let over = sum.sqrt();
            assert!(
                over <= TOGETHER,
                "{taken} signals in blocks of {block} at {}: the errors are {over} times what independent roundings make",
                level.name()
            );
        }
    }
}

#[test]
fn long_runs_err_as_independent_roundings_do() {
    // By one signal, two and four side by side, in long calls and in short ones.
    let cascades = cascades(&mut Random::new(43), if ALL { 72 } else { 24 }, 8, 0.002);
    err_as_independent_roundings_do(&cascades, &[(1, 512), (2, 512), (4, 512), (1, 64), (4, 64)]);
}

#[test]
fn sections_by_themselves_err_as_independent_roundings_do() {
    // Filters of one section, which ring for long, also in calls of a block each.
    let filters = cascades(&mut Random::new(59), if ALL { 72 } else { 24 }, 1, 0.0002);
    err_as_independent_roundings_do(&filters, &[(1, 512), (2, 512), (1, 8)]);
}

#[test]
fn samples_one_by_one_err_as_independent_roundings_do() {
    // Calls of a sample each, which no block takes, and those of 23, of which some samples are left.
    const LENGTH: usize = 4096;
    let mut random = Random::new(47);
    let signal: Vec<f64> = (0..LENGTH).map(|_| random.signed()).collect();
    let cascades = cascades(&mut random, if ALL { 48 } else { 24 }, 8, 0.002);
    let sums = Mutex::new([0.0; 2]);
    common::in_parallel(&cascades, |(structure, sections)| {
        let plan = Plan::new(sections, *structure).expect("a plan");
        let responses = Responses::new(&plan, LENGTH);
        let mut reference = reference(&plan, &responses, &signal, NONE);
        let forms = [1, 2, 8].map(|samples| usual(&plan, &responses, &signal, samples));
        for (index, (block, usual)) in [(1, forms[0]), (23, forms.into_iter().fold(0.0, f64::max))]
            .into_iter()
            .enumerate()
        {
            reference.usual = usual;
            let (outputs, _) = all(&plan, std::slice::from_ref(&signal), &[block], NONE);
            let what = format!("in blocks of {block}, {}", form(&plan));
            reference.holds(&what, 0, &outputs[0]);
            reference.holds_usually(&what, ALONE, &outputs[0]);
            let count = f64::from(u32::try_from(cascades.len()).expect("a count"));
            sums.lock().expect("the sums")[index] += reference.over_usual(&outputs[0]).powi(2) / count;
        }
    });
    let over = sums.into_inner().expect("the sums").map(f64::sqrt);
    assert!(
        !ALL || over.iter().all(|over| *over <= TOGETHER),
        "{over:?} times what independent roundings make"
    );
}

#[test]
fn signals_of_any_size_err_alike() {
    // Noise near the subnormal numbers and far above 1, at every level, by one signal and by four.
    let mut random = Random::new(53);
    let length = if ALL { 4096 } else { 1024 };
    let noise: Vec<Vec<f64>> = (0..4).map(|_| (0..length).map(|_| random.signed()).collect()).collect();
    let cases: Vec<(Structure, i32)> = STRUCTURES
        .into_iter()
        .flat_map(|structure| [-900, 300].map(|scale| (structure, scale)))
        .collect();
    common::in_parallel(&cases, |&(structure, scale)| {
        let scaled = |signal: &Vec<f64>| signal.iter().map(|x| x * 2.0_f64.powi(scale)).collect();
        let signals: Vec<Vec<f64>> = noise.iter().map(scaled).collect();
        at_each_level_of(&sections(), structure, |plan| {
            let mut references = references(plan, &signals, NONE);
            let responses = Responses::new(plan, signals[0].len());
            for (reference, signal) in references.iter_mut().zip(&signals) {
                let [two, eight] = [2, 8].map(|samples| usual(plan, &responses, signal, samples));
                reference.usual = two.max(eight);
            }
            for taken in [1, 4] {
                let (outputs, _) = all(plan, &signals[..taken], &[512], NONE);
                for (output, reference) in outputs.iter().zip(&references) {
                    let what = format!("2^{scale} in size, {}", form(plan));
                    reference.holds(&what, 0, output);
                    reference.holds_usually(&what, ALONE, output);
                }
            }
        });
    });
}

/// How much a plan's cascade makes of an input of up to 1 at most, over so many samples: the sum of the magnitudes of its response
/// to an impulse.
fn gain(plan: &Plan, responses: &Responses, length: usize) -> f64 {
    let mut impulse = vec![0.0; length];
    impulse[0] = 1.0;
    let response = reference(plan, responses, &impulse, NONE).outputs;
    response.iter().map(|y| y.hi.abs()).sum()
}

#[test]
fn sinusoids_from_one_end_of_the_band_to_the_other_come_out_by_the_response() {
    // The steady state of cos 2πtn through each structure is Re(H(t)e^(2πitn)), at 0 Hz and right beside it, at the Nyquist
    // frequency and right beside it, and between. Each frequency has so few bits that the phases are exact, and each
    // number is rounded once. After half of the samples nothing is left of the beginning: the narrowest of the sections has
    // its poles at 0.965 from the origin, and 0.965²⁰⁰⁰ is below 10⁻³⁰.
    const LENGTH: u32 = 4096;
    let sections = sections();
    let near = 2.0_f64.powi(-30);
    let frequencies = [
        0.0,
        near,
        10.0 / 1024.0,
        102.0 / 1024.0,
        0.25,
        410.0 / 1024.0,
        0.5 - near,
        0.5,
    ];
    for structure in STRUCTURES {
        let mut plan = Plan::new(&sections, structure).expect("a plan");
        let length = usize::try_from(LENGTH).expect("a length");
        let responses = Responses::new(&plan, length);
        let gain = gain(&plan, &responses, length);
        for t in frequencies.into_iter().step_by(if ALL { 1 } else { 3 }) {
            let input: Vec<f64> = (0..LENGTH).map(|n| cos2pi(t * f64::from(n))).collect();
            let reference = reference(&plan, &responses, &input, NONE);
            let (re, im) = plan.response(t);
            let rounding = 2.0 * (U * (re.abs() + im.abs()) + plan.response_bound(t));
            let bound = reference.worst + 1.001 * U * gain + rounding;
            for level in Level::available() {
                plan = plan.at(level).expect("the plan at a level");
                let mut output = vec![0.0; input.len()];
                Filter::new(&plan)
                    .expect("a filter")
                    .run(&plan, &input, &mut output, NONE);
                let what = format!("{t:e} cycles a sample, {}", form(&plan));
                reference.holds(&what, 0, &output);
                for (n, &got) in (0..LENGTH).zip(&output).skip(length / 2) {
                    let (cosine, sine) = cos_sin_2pi_dd(DoubleDouble::from_f64(t * f64::from(n)));
                    let want = cosine.mul_f64(re) - sine.mul_f64(im);
                    let error = (DoubleDouble::from_f64(got) - want).hi.abs();
                    assert!(error <= bound, "{what}: output {n} is {error:e} off, beyond {bound:e}");
                }
            }
        }
    }
}

#[test]
fn filters_right_beside_either_end_of_the_band_lie_within_their_bounds() {
    // Designs whose frequencies lie down to 10⁻¹² of the rate from 0 or from the Nyquist frequency, broad ones and narrow ones,
    // on noise, on a constant, on what alternates and on a sinusoid of their own frequency, by one signal and by all four.
    const LENGTH: u32 = 3000;
    let mut random = Random::new(109);
    let noise: Vec<f64> = (0..LENGTH).map(|_| random.signed()).collect();
    let cases: Vec<(Structure, f64, Vec<Section>)> = (0..96_u8)
        .map(|index| {
            let distance = 0.25 * 4e-12_f64.powf(random.uniform());
            let frequency = if index % 2 == 0 { distance } else { 0.5 - distance };
            let mut section = || {
                let quality = 0.05 * 2000.0_f64.powf(random.uniform());
                let kind = KINDS[random.below(KINDS.len())];
                cookbook(kind, frequency, quality, 30.0 * random.signed()).expect("a design")
            };
            let sections = (0..=index / 3 % 3).map(|_| section()).collect();
            (STRUCTURES[usize::from(index % 3)], frequency, sections)
        })
        .collect();
    common::in_parallel(&cases, |(structure, frequency, sections)| {
        let mut plan = Plan::new(sections, *structure).expect("a plan");
        let own = (0..LENGTH).map(|n| cos2pi(frequency * f64::from(n))).collect();
        let alternating = (0..LENGTH).map(|n| if n % 2 == 0 { 1.0 } else { -1.0 }).collect();
        let signals = [noise.clone(), vec![1.0; noise.len()], alternating, own];
        let responses = Responses::new(&plan, noise.len());
        let references: Vec<Reference> = signals
            .iter()
            .map(|signal| reference(&plan, &responses, signal, NONE))
            .collect();
        for level in Level::available() {
            plan = plan.at(level).expect("the plan at a level");
            for taken in [1, 4] {
                for from in (0..signals.len()).step_by(taken) {
                    let (outputs, _) = all(&plan, &signals[from..][..taken], &[512, 23], NONE);
                    for (output, reference) in outputs.iter().zip(&references[from..]) {
                        assert!(reference.worst.is_finite(), "a bound at {frequency:e}");
                        let what = format!("{frequency:e} cycles a sample, {}", form(&plan));
                        reference.holds(&what, 0, output);
                    }
                }
            }
        }
    });
}

#[test]
fn the_rules_flush_the_recursive_states() {
    at_each_level(&sections(), |plan| {
        // A sample at a time, and in blocks, whose states show at their ends alone.
        for block in [1, 64] {
            let mut filter = Filter::new(plan).expect("a filter");
            let mut out = vec![0.0; block];
            let mut input = vec![0.0; block];
            input[0] = 2.0_f64.powi(-480);
            for n in 0..40_000 / block {
                filter.run(plan, &input, &mut out, USUAL);
                input[0] = 0.0;
                for state in filter.recursive_states(plan) {
                    assert!(
                        state == 0.0 || state.abs() >= BELOW,
                        "{:?} at {:?}: {state:e} kept after block {n}",
                        plan.structure(),
                        plan.level()
                    );
                }
            }
            assert!(
                filter.recursive_states(plan).all(|s| s == 0.0),
                "{:?} at {:?}: every state at 0",
                plan.structure(),
                plan.level()
            );
            // And so are those in which the sections run, which the outputs alone tell of.
            assert!(
                out.iter().all(|y| *y == 0.0),
                "{:?} at {:?}: silence at last",
                plan.structure(),
                plan.level()
            );
        }
    });
}

#[test]
fn a_threshold_of_any_size_adds_no_more_than_itself() {
    // The states of noise fall below a threshold near its own size time and again, in cascades that run in groups of every
    // size, by one signal and by several: what the rule takes away stays within the bound that counts it, and no state is
    // small after a block.
    const BLOCK: usize = 64;
    const LENGTH: usize = if ALL { 100 * BLOCK } else { 20 * BLOCK };
    let mut random = Random::new(61);
    let signals: Vec<Vec<f64>> = (0..4).map(|_| (0..LENGTH).map(|_| random.signed()).collect()).collect();
    let sections: Vec<Section> = (0..15)
        .map(|index| {
            if index % 5 == 3 {
                return Section::given([0.4, 1.0, 0.0, 0.4, 0.0]);
            }
            cookbook(Kind::Allpass, f64::from(index).mul_add(0.02, 0.12), 0.8, 0.0).expect("an allpass")
        })
        .collect();
    let counts = if ALL { &[1, 2, 4, 5, 8, 15][..] } else { &[1, 4, 8] };
    let cases: Vec<(usize, f64)> = counts
        .iter()
        .flat_map(|&count| [1e-12, 1e-6, 0.002].map(|below| (count, below)))
        .collect();
    common::in_parallel(&cases, |&(count, below)| {
        let flush = Flush {
            below,
            nonfinite: Nonfinite::Zero,
        };
        for structure in STRUCTURES {
            let mut plan = Plan::new(&sections[..count], structure).expect("a plan");
            let references = references(&plan, &signals, flush);
            for level in Level::available() {
                plan = plan.at(level).expect("the plan at a level");
                for taken in [1, 2, 4] {
                    let (outputs, filters) = all(&plan, &signals[..taken], &[BLOCK], flush);
                    for (output, reference) in outputs.iter().zip(&references) {
                        reference.holds(format_args!("a threshold of {below:e}, {}", form(&plan)), 0, output);
                    }
                    for state in filters.iter().flat_map(|filter| filter.recursive_states(&plan)) {
                        assert!(
                            state == 0.0 || state.abs() >= below,
                            "a state of {state:e} kept under a threshold of {below:e}, {}",
                            form(&plan)
                        );
                    }
                }
            }
        }
    });
}

#[test]
fn blocks_of_every_length_lie_within_the_bounds() {
    // Blocks too short for sections side by side, those with a sample for each and those around the
    // chunks that they take, of cascades of every number of sections up to two groups; and silence
    // before, between and after.
    let mut random = Random::new(71);
    let mut numbers: Vec<f64> = (0..2100).map(|_| random.signed()).collect();
    numbers[..700].fill(0.0);
    numbers[1500..1600].fill(0.0);
    numbers[1700..].fill(-0.0);
    let sections = sections().repeat(4);
    let cases: Vec<(Structure, usize)> = STRUCTURES
        .into_iter()
        .flat_map(|structure| (0..=17).map(move |count| (structure, count)))
        .collect();
    common::in_parallel(&cases, |&(structure, count)| {
        let mut plan = Plan::new(&sections[..count], structure).expect("a plan");
        let responses = Responses::new(&plan, numbers.len());
        let reference = reference(&plan, &responses, &numbers, USUAL);
        for level in Level::available() {
            plan = plan.at(level).expect("the plan at a level");
            for block in [1, 2, 3, 7, 16, 21, 22, 23, 28, 29, 40, 64, 511, 513, 2100] {
                let mut filter = Filter::new(&plan).expect("a filter");
                let blocks = numbers.chunks(block);
                let output: Vec<f64> = blocks
                    .flat_map(|input| within(input.len(), |output| filter.run(&plan, input, output, USUAL)))
                    .collect();
                reference.holds(format_args!("in blocks of {block}, {}", form(&plan)), 0, &output);
            }
        }
    });
}

/// Each signal's outputs by filters that run side by side, the inputs in blocks of these lengths in turn.
fn all(plan: &Plan, signals: &[Vec<f64>], blocks: &[usize], flush: Flush) -> (Vec<Vec<f64>>, Vec<Filter>) {
    let mut filters: Vec<Filter> = signals.iter().map(|_| Filter::new(plan).expect("a filter")).collect();
    let mut outputs: Vec<Vec<f64>> = signals.iter().map(|_| Vec::new()).collect();
    let (mut from, mut turn) = (0, 0);
    while from < signals[0].len() {
        let taken = blocks[turn % blocks.len()].min(signals[0].len() - from);
        let inputs: Vec<&[f64]> = signals.iter().map(|signal| &signal[from..from + taken]).collect();
        // The outputs of all signals in one piece of memory, with marks around it and between them.
        let gap = 5;
        let made = within(signals.len() * (taken + gap), |memory| {
            let mut slices: Vec<&mut [f64]> = memory.chunks_mut(taken + gap).collect();
            let between: Vec<u64> = slices
                .iter()
                .flat_map(|slice| &slice[taken..])
                .map(|x| x.to_bits())
                .collect();
            Filter::run_all(&mut filters, plan, &inputs, &mut slices, flush);
            let after = slices.iter().flat_map(|slice| &slice[taken..]).map(|x| x.to_bits());
            assert!(after.eq(between), "nothing written between the outputs");
        });
        for (output, made) in outputs.iter_mut().zip(made.chunks(taken + gap)) {
            output.extend_from_slice(&made[..taken]);
        }
        (from, turn) = (from + taken, turn + 1);
    }
    (outputs, filters)
}

#[test]
fn signals_side_by_side_lie_within_their_bounds() {
    // Every number of signals up to more than run side by side at once, through cascades of every number of
    // sections up to more than one group, in blocks of many lengths.
    let mut random = Random::new(83);
    let signals: Vec<Vec<f64>> = (0..9).map(|_| (0..1100).map(|_| random.signed()).collect()).collect();
    let sections = sections().repeat(3);
    let cases: Vec<(Structure, usize)> = STRUCTURES
        .into_iter()
        .flat_map(|structure| [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 13].map(|count| (structure, count)))
        .collect();
    common::in_parallel(&cases, |&(structure, count)| {
        let mut plan = Plan::new(&sections[..count], structure).expect("a plan");
        let references = references(&plan, &signals, USUAL);
        for level in Level::available() {
            plan = plan.at(level).expect("the plan at a level");
            for taken in 1..=signals.len() {
                for blocks in [&[1100][..], &[1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233]] {
                    let (outputs, _) = all(&plan, &signals[..taken], blocks, USUAL);
                    for (index, (output, reference)) in outputs.iter().zip(&references).enumerate() {
                        let what =
                            format_args!("signal {index} of {taken} in blocks of {}…, {}", blocks[0], form(&plan));
                        reference.holds(what, 0, output);
                    }
                }
            }
        }
    });
}

#[test]
fn a_first_order_section_keeps_no_other_plan_s_state() {
    // The states of a cascade that another plan ran before, whose sections were of the second order.
    let second = cookbook(Kind::Lowpass, 0.05, 0.7, 0.0).expect("a lowpass");
    let first = Section::given([0.3, 0.2, 0.0, -0.5, 0.0]);
    let before = Plan::new(&[second], Structure::StateVariable).expect("a plan");
    at_each_level(&[first], |plan| {
        // It settles at its gain at 0 Hz, 1, but for what the run errs by.
        let bound = reference(plan, &Responses::new(plan, 1000), &[1.0; 1000], USUAL).worst;
        let mut filter = Filter::new(&before).expect("a filter");
        let mut output = vec![0.0; 1000];
        filter.run(&before, &[1.0; 1000], &mut output, USUAL);
        filter.run(plan, &[1.0; 1000], &mut output, USUAL);
        assert!(
            (output[999] - 1.0).abs() <= bound,
            "{:?} at {:?} settles at its gain at 0 Hz: {}, within {bound:e}",
            plan.structure(),
            plan.level(),
            output[999]
        );
    });
}

/// A plan with its responses over runs of some length, and the same of its first section alone, of its first two and so on.
struct Turn {
    plan: Plan,
    responses: Responses,
    first: Vec<(Plan, Responses)>,
}

impl Turn {
    fn new(plan: Plan, length: usize) -> Self {
        let first = (1..=plan.sections().len()).map(|count| {
            let first = Plan::new(&plan.sections()[..count], plan.structure()).expect("a plan of the first sections");
            let responses = Responses::new(&first, length);
            (first, responses)
        });
        Self {
            first: first.collect(),
            responses: Responses::new(&plan, length),
            plan,
        }
    }
}

impl Turn {
    /// The same for another level, by the same responses.
    fn at(self, level: Level) -> Self {
        let plan = self.plan.at(level).expect("the plan at a level");
        Self { plan, ..self }
    }
}

/// How many signals of four go side by side.
fn beside() -> impl Iterator<Item = usize> {
    (1..=4).step_by(if ALL { 1 } else { 3 })
}

/// Runs these plans of the same shape so many times in turn over the same filters. Each run goes on from the states that the one
/// before has left, as its plan's structure has them, four in direct form I and two in the others, which leave 0 in the
/// place of the rest. The outputs are held against the exact recursion from the very same states, and then the
/// states that the run leaves against those of the exact one. Before each plan a filter is taken as a
/// snapshot and restored as another one.
fn go_on_in_turn(turns: &[Turn], count: usize, signals: &[Vec<f64>]) {
    let length = signals[0].len();
    let taken = signals.len();
    let new = || Filter::new(&turns[0].plan).expect("a filter");
    let mut filters: Vec<Filter> = (0..taken).map(|_| new()).collect();
    let inputs: Vec<&[f64]> = signals.iter().map(Vec::as_slice).collect();
    let exactly = |states: &[f64; 4]| states.map(DoubleDouble::from_f64);
    for Turn { plan, responses, first } in turns.iter().cycle().take(count) {
        let mut outputs = vec![vec![0.0; length]; taken];
        let mut places: Vec<&mut [f64]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
        for filter in &mut filters {
            let mut restored = new();
            restored.copy_from(&filter.try_clone().expect("a snapshot"));
            *filter = restored;
        }
        // A first-order section of the state-variable structure has no second state.
        let of_plan = |filter: &Filter| -> Vec<[f64; 4]> {
            let sections = plan.sections().iter();
            let alone =
                sections.map(|section| plan.structure() == Structure::StateVariable && section.is_first_order());
            let states = filter.states().zip(alone);
            states
                .map(|([s1, s2, s3, s4], alone)| [s1, if alone { 0.0 } else { s2 }, s3, s4])
                .collect()
        };
        let begin: Vec<Vec<[f64; 4]>> = filters.iter().map(of_plan).collect();
        Filter::run_all(&mut filters, plan, &inputs, &mut places, USUAL);
        for (index, ((filter, begin), (input, output))) in
            filters.iter().zip(&begin).zip(inputs.iter().zip(&outputs)).enumerate()
        {
            let what = format!("signal {index} of {taken} after other plans, {}", form(plan));
            let input = || input.iter().map(|&x| DoubleDouble::from_f64(x)).collect();
            let mut states: Vec<[DoubleDouble; 4]> = begin.iter().map(exactly).collect();
            from_states(plan, responses, &mut states, input(), USUAL, 1.0).holds(&what, 0, output);
            // The inputs of the first section are exact.
            let mut before = 0.0;
            for (section, ((first, its), (got, want))) in first.iter().zip(filter.states().zip(&states)).enumerate() {
                let mut states: Vec<[DoubleDouble; 4]> = begin[..=section].iter().map(exactly).collect();
                let own = from_states(first, its, &mut states, input(), USUAL, 1.0).worst;
                left_near(&what, (plan, responses), section, (&got, want), [before, own]);
                before = own;
            }
        }
    }
}

/// Noise of so many samples in four signals.
fn four_signals(random: &mut Random, length: usize) -> Vec<Vec<f64>> {
    let mut noise = || (0..length).map(|_| random.signed()).collect();
    (0..4).map(|_| noise()).collect()
}

#[test]
fn a_filter_goes_on_under_a_plan_of_another_structure() {
    // Plans of every structure in turn, as where another one is chosen, by one signal and by several side by side. Of a
    // hundred samples some are left behind the blocks, and of 96 none.
    let mut random = Random::new(97);
    let sections = sections().repeat(2);
    for signals in [100, 96].map(|length| four_signals(&mut random, length)) {
        for &count in if ALL { &[1, 2, 5, 9][..] } else { &[1, 5] } {
            let of = |structure| Plan::new(&sections[..count], structure).expect("a plan");
            let mut turns = STRUCTURES.map(|structure| Turn::new(of(structure), signals[0].len()));
            for level in Level::available() {
                turns = turns.map(|turn| turn.at(level));
                for taken in beside() {
                    go_on_in_turn(&turns, 6, &signals[..taken]);
                }
            }
        }
    }
}

#[test]
fn a_filter_goes_on_under_a_plan_of_other_sections() {
    // As where a parameter moves, also after each sample, where an input and an output from before the last plan are
    // left.
    let mut random = Random::new(103);
    let sections = sections().repeat(2);
    for signals in [1, 2, 7, 96].map(|length| four_signals(&mut random, length)) {
        for structure in STRUCTURES {
            for &count in if ALL { &[1, 2, 5][..] } else { &[1, 2] } {
                let of = |first: usize| Plan::new(&sections[first..][..count], structure).expect("a plan");
                let mut turns = [0, 1, 2].map(|first| Turn::new(of(first), signals[0].len()));
                for level in Level::available() {
                    turns = turns.map(|turn| turn.at(level));
                    for taken in beside() {
                        go_on_in_turn(&turns, 9, &signals[..taken]);
                    }
                }
            }
        }
    }
}

#[test]
fn a_section_whose_output_takes_nothing_of_its_states_keeps_them() {
    // Peaking filters whose gain moves from 0 dB to 6 and back: at 0 dB the output is the input, but the states go on,
    // however small they are held, and the next plan's outputs take them.
    let mut random = Random::new(101);
    let signals: Vec<Vec<f64>> = (0..4).map(|_| (0..100).map(|_| random.signed()).collect()).collect();
    for structure in STRUCTURES {
        for count in [1, 4] {
            let mut turns = [0.0, 6.0].map(|gain| {
                let sections = vec![cookbook(Kind::Peaking, 0.01, 2.0, gain).expect("a design"); count];
                Turn::new(Plan::new(&sections, structure).expect("a plan"), signals[0].len())
            });
            for level in Level::available() {
                turns = turns.map(|turn| turn.at(level));
                for taken in beside() {
                    go_on_in_turn(&turns, 4, &signals[..taken]);
                }
            }
        }
    }
}

#[test]
fn non_finite_states_are_reset_or_kept() {
    let mut input = vec![0.5; 3000];
    input[10] = f64::NAN;
    input[20] = f64::INFINITY;
    // An input so large that the third of three sections overflows alone, while the first two go on. The states of the
    // state-variable structure are of the size of its inputs, so that its outputs alone overflow.
    let mut large = vec![0.5; 3000];
    large[10] = 2.0_f64.powi(200);
    let loud = Section::given([2.0_f64.powi(300), 0.0, 0.0, -0.5, 0.0]);
    for (sections, input, by_states) in [(sections(), input, true), (vec![loud; 3], large, false)] {
        at_each_level(&sections, |plan| {
            let structure = plan.structure();
            let resets = by_states || structure != Structure::StateVariable;
            for (flush, zero) in [(USUAL, true), (NONE, false)] {
                let mut filter = Filter::new(plan).expect("a filter");
                let mut output = vec![0.0; input.len()];
                filter.run(plan, &input, &mut output, flush);
                assert_eq!(
                    filter.take_resets() > 0,
                    resets && zero,
                    "{structure:?} under {flush:?}"
                );
                assert_eq!(filter.take_resets(), 0, "the count is taken");
                assert_eq!(
                    output[2999].is_finite(),
                    zero || !resets,
                    "{structure:?} recovers under {flush:?}"
                );
            }
        });
    }
}

#[test]
fn outputs_are_finite_again_as_soon_as_the_rules_have_it() {
    // An output is not finite where the exact recursion has a number that is not, and nowhere else, whatever the blocks.
    let mut input = vec![0.5; 200];
    input[70] = f64::INFINITY;
    // Every kind of section, and one of the first order alone, whose own output stays infinite for a while.
    for sections in [sections(), sections()[4..].to_vec()] {
        at_each_level(&sections, |plan| {
            let responses = Responses::new(plan, input.len());
            for flush in [USUAL, NONE] {
                let reference = reference(plan, &responses, &input, flush);
                for length in [1, 7, 71, 200] {
                    let mut filter = Filter::new(plan).expect("a filter");
                    let mut output = vec![0.0; input.len()];
                    for (input, output) in input.chunks(length).zip(output.chunks_mut(length)) {
                        filter.run(plan, input, output, flush);
                    }
                    let what = format_args!("in blocks of {length} under {flush:?}, {}", form(plan));
                    reference.holds(what, 0, &output);
                }
            }
        });
    }
}

#[test]
fn running_and_restoring_allocate_nothing() {
    let mut random = Random::new(7);
    let input: Vec<f64> = (0..512).map(|_| random.signed()).collect();
    at_each_level(&sections().repeat(3), |plan| {
        let mut filter = Filter::new(plan).expect("a filter");
        let snapshot = filter.try_clone().expect("a snapshot");
        let mut output = vec![0.0; 512];
        let before = allocations();
        filter.run(plan, &input, &mut output, USUAL);
        filter.copy_from(&snapshot);
        filter.reset();
        assert_eq!(allocations(), before, "running and restoring allocate nothing");
        // Three signals side by side, one of them silent and one that the rules take again.
        let mut filters = [&filter; 3].map(|filter| filter.try_clone().expect("a filter"));
        let inputs = [&input[..], &[0.0; 512], &[1e-200; 512]];
        let mut outputs = [[0.0; 512]; 3];
        let before = allocations();
        Filter::run_all(
            &mut filters,
            plan,
            &inputs,
            &mut outputs.each_mut().map(|output| &mut output[..]),
            USUAL,
        );
        assert_eq!(allocations(), before, "running several signals allocates nothing");
    });
}

#[test]
fn non_finite_states_of_one_signal_are_reset_or_kept_beside_others() {
    let mut random = Random::new(97);
    let mut noise = || (0..700).map(|_| random.signed()).collect::<Vec<f64>>();
    let mut signals = vec![noise(), noise(), noise(), noise()];
    signals[2][300] = f64::INFINITY;
    for nonfinite in [Nonfinite::Zero, Nonfinite::Keep] {
        let flush = Flush { nonfinite, ..USUAL };
        for structure in STRUCTURES {
            let mut plan = Plan::new(&sections(), structure).expect("a plan");
            let references = references(&plan, &signals, flush);
            for level in Level::available() {
                plan = plan.at(level).expect("the plan at a level");
                let (outputs, mut filters) = all(&plan, &signals, &[256], flush);
                for (index, (output, reference)) in outputs.iter().zip(&references).enumerate() {
                    let what = format!("signal {index} under {flush:?}, {}", form(&plan));
                    reference.holds(&what, 0, output);
                    assert_eq!(
                        filters[index].take_resets() > 0,
                        index == 2 && nonfinite == Nonfinite::Zero,
                        "the states set to 0 of {what}"
                    );
                }
            }
        }
    }
}

#[test]
#[should_panic(expected = "inputs of one length")]
fn signals_side_by_side_are_of_one_length() {
    let plan = Plan::new(&sections(), Structure::DirectI).expect("a plan");
    let mut filters = [&plan; 2].map(|plan| Filter::new(plan).expect("a filter"));
    let mut outputs = [[0.0; 4]; 2];
    let mut outputs = outputs.each_mut().map(|output| &mut output[..]);
    Filter::run_all(&mut filters, &plan, &[&[0.0; 4], &[0.0; 3]], &mut outputs, USUAL);
}

#[test]
#[should_panic(expected = "its own plan")]
fn a_filter_runs_with_its_own_plan_alone() {
    let one = Plan::new(&sections(), Structure::DirectI).expect("a plan");
    let other = Plan::new(&sections()[..2], Structure::DirectI).expect("a plan");
    let mut filter = Filter::new(&one).expect("a filter");
    filter.run(&other, &[1.0], &mut [0.0], USUAL);
}
