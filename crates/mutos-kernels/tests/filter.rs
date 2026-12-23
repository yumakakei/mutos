// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running the IIR filters: the property that the fuzz target checks, on bytes at random and on plans and signals made for it;
//! the errors of long runs, of blocks of every length and of several signals side by side, at every level and in every
//! structure, against the exact recursion in double-double; the response that the structures give; the rules for the recursive
//! states; and running and restoring without allocating.

mod common;
mod properties;

use std::path::Path;

use common::{Random, allocations, within};
use mutos_kernels::dd::DoubleDouble;
use mutos_kernels::iir::design::{Kind, cookbook};
use mutos_kernels::iir::{Filter, Flush, Nonfinite, Plan, Section, Structure};
use mutos_kernels::level::Level;
use properties::errors::{ROOM, Reference};
use properties::filter::{BELOW, Responses, filter, form, from_states, reference};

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
        Section {
            b0: 0.25,
            b1: 0.25,
            b2: 0.0,
            a1: -0.5,
            a2: 0.0,
        },
    ]
}

/// Runs the test with the plan of these sections in each structure at each level that this processor has.
fn at_each_level(sections: &[Section], test: impl Fn(&Plan)) {
    for structure in STRUCTURES {
        let mut plan = Plan::new(sections, structure).expect("a plan");
        for level in Level::available() {
            plan = plan.at(level).expect("the plan at a level");
            test(&plan);
        }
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

#[test]
fn long_runs_err_as_independent_roundings_do() {
    // Noise of the usual size, near the subnormal numbers and far above 1, through as many sections as run side by side in
    // vectors of every length, by one signal and by several.
    let mut random = Random::new(43);
    let noise: Vec<Vec<f64>> = (0..4).map(|_| (0..5000).map(|_| random.signed()).collect()).collect();
    let sections = sections().repeat(2);
    let cases: Vec<(Structure, usize, i32)> = STRUCTURES
        .into_iter()
        .flat_map(|structure| [1, 2, 3, 4, 5, 8].map(|count| (structure, count, 0)))
        .chain(
            STRUCTURES
                .into_iter()
                .flat_map(|structure| [(structure, 5, -900), (structure, 5, 300)]),
        )
        .collect();
    common::in_parallel(&cases, |&(structure, count, scale)| {
        let scaled = |signal: &Vec<f64>| signal.iter().map(|x| x * 2.0_f64.powi(scale)).collect();
        let signals: Vec<Vec<f64>> = noise.iter().map(scaled).collect();
        let mut plan = Plan::new(&sections[..count], structure).expect("a plan");
        let references = references(&plan, &signals, NONE);
        for level in Level::available() {
            plan = plan.at(level).expect("the plan at a level");
            for taken in 1..=signals.len() {
                let (outputs, _) = all(&plan, &signals[..taken], &[5000], NONE);
                for (index, (output, reference)) in outputs.iter().zip(&references).enumerate() {
                    let what = format!("signal {index} of {taken}, 2^{scale} in size, {}", form(&plan));
                    reference.holds(&what, 0, output);
                    reference.holds_usually(&what, ROOM, output);
                }
            }
        }
    });
}

#[test]
fn the_structures_give_one_response() {
    // A sinusoid's steady state through each structure is the plan's response at its frequency.
    let sections = sections();
    for t in [0.01, 0.1, 0.27, 0.4] {
        let (re, im) = Plan::new(&sections, Structure::DirectI).expect("a plan").response(t);
        for structure in STRUCTURES {
            let plan = Plan::new(&sections, structure).expect("a plan");
            let mut filter = Filter::new(&plan).expect("a filter");
            let count = 20_000_u32;
            let numbers: Vec<f64> = (0..count)
                .map(|n| (std::f64::consts::TAU * t * f64::from(n)).cos())
                .collect();
            let mut output = vec![0.0; numbers.len()];
            filter.run(&plan, &numbers, &mut output, USUAL);
            // The last samples are Re(H e^(2πitn)).
            for n in (count - 50)..count {
                let phase = std::f64::consts::TAU * t * f64::from(n);
                let want = re.mul_add(phase.cos(), -(im * phase.sin()));
                let got = output[usize::try_from(n).expect("an index")];
                assert!((got - want).abs() < 1e-9, "{structure:?} at {t}: {got} against {want}");
            }
        }
    }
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
        }
    });
}

#[test]
fn a_threshold_of_any_size_adds_no_more_than_itself() {
    // The states of noise fall below a threshold near its own size time and again, in cascades that run in groups of every
    // size, by one signal and by several: what the rule takes away stays within the bound that counts it, and no state is
    // small after a block.
    const BLOCK: usize = 64;
    let mut random = Random::new(61);
    let signals: Vec<Vec<f64>> = (0..4)
        .map(|_| (0..100 * BLOCK).map(|_| random.signed()).collect())
        .collect();
    let sections: Vec<Section> = (0..15)
        .map(|index| {
            if index % 5 == 3 {
                return Section {
                    b0: 0.4,
                    b1: 1.0,
                    b2: 0.0,
                    a1: 0.4,
                    a2: 0.0,
                };
            }
            cookbook(Kind::Allpass, f64::from(index).mul_add(0.02, 0.12), 0.8, 0.0).expect("an allpass")
        })
        .collect();
    let cases: Vec<(usize, f64)> = [1, 2, 4, 5, 8, 15]
        .into_iter()
        .flat_map(|count| [1e-12, 1e-6, 0.002].map(|below| (count, below)))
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
    let first = Section {
        b0: 0.3,
        b1: 0.2,
        b2: 0.0,
        a1: -0.5,
        a2: 0.0,
    };
    let before = Plan::new(&[second], Structure::StateVariable).expect("a plan");
    at_each_level(&[first], |plan| {
        let mut filter = Filter::new(&before).expect("a filter");
        let mut output = vec![0.0; 1000];
        filter.run(&before, &[1.0; 1000], &mut output, USUAL);
        filter.run(plan, &[1.0; 1000], &mut output, USUAL);
        assert!(
            (output[999] - 1.0).abs() < 1e-14,
            "{:?} at {:?} settles at its gain at 0 Hz: {}",
            plan.structure(),
            plan.level(),
            output[999]
        );
    });
}

#[test]
fn a_filter_goes_on_under_a_plan_of_another_structure() {
    // Plans of every structure in turn over the same filters, as where another one is chosen: a section has four states in
    // direct form I and two in the others, which leave 0 in the place of the rest. The outputs are those of the exact
    // recursions that take the states over so, one signal by itself and several side by side.
    const LENGTH: usize = 100;
    let mut random = Random::new(97);
    let signals: Vec<Vec<f64>> = (0..4).map(|_| (0..LENGTH).map(|_| random.signed()).collect()).collect();
    let sections = sections().repeat(2);
    for count in [1, 2, 5, 9] {
        for level in Level::available() {
            let of = |structure| Plan::new(&sections[..count], structure).expect("a plan").at(level);
            let plans = STRUCTURES.map(|structure| of(structure).expect("its memory"));
            let responses = plans.each_ref().map(|plan| Responses::new(plan, LENGTH));
            for taken in 1..=signals.len() {
                let mut filters: Vec<Filter> = (0..taken).map(|_| Filter::new(&plans[0]).expect("a filter")).collect();
                let mut states = vec![vec![[DoubleDouble::from_f64(0.0); 4]; count]; taken];
                let inputs: Vec<&[f64]> = signals[..taken].iter().map(Vec::as_slice).collect();
                for (plan, responses) in plans.iter().zip(&responses).cycle().take(6) {
                    let mut outputs = vec![[0.0; LENGTH]; taken];
                    let mut places: Vec<&mut [f64]> = outputs.iter_mut().map(<[f64; LENGTH]>::as_mut_slice).collect();
                    Filter::run_all(&mut filters, plan, &inputs, &mut places, USUAL);
                    for ((states, input), output) in states.iter_mut().zip(&inputs).zip(&outputs) {
                        // A first-order section of the state-variable structure has no second state.
                        for (states, section) in states.iter_mut().zip(plan.sections()) {
                            if plan.structure() == Structure::StateVariable && section.is_first_order() {
                                states[1] = DoubleDouble::from_f64(0.0);
                            }
                        }
                        let input = input.iter().map(|&x| DoubleDouble::from_f64(x)).collect();
                        let mut reference = from_states(plan, responses, states, input, USUAL, 1.0);
                        // The states err by what the runs before have made of them, too.
                        reference.worst += 1e-12;
                        reference.holds(
                            format_args!("{taken} signals after other plans, {}", form(plan)),
                            0,
                            output,
                        );
                    }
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
    at_each_level(&sections(), |plan| {
        let structure = plan.structure();
        for (flush, recovers) in [(USUAL, true), (NONE, false)] {
            let mut filter = Filter::new(plan).expect("a filter");
            let mut output = vec![0.0; input.len()];
            filter.run(plan, &input, &mut output, flush);
            assert_eq!(filter.take_resets() > 0, recovers, "{structure:?} under {flush:?}");
            assert_eq!(filter.take_resets(), 0, "the count is taken");
            assert_eq!(
                output[2999].is_finite(),
                recovers,
                "{structure:?} recovers under {flush:?}"
            );
        }
    });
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
        at_each_level(&sections(), |plan| {
            let (outputs, mut filters) = all(plan, &signals, &[256], flush);
            let references = references(plan, &signals, flush);
            for (index, (output, reference)) in outputs.iter().zip(&references).enumerate() {
                reference.holds(
                    format_args!("signal {index} under {flush:?}, {}", form(plan)),
                    0,
                    output,
                );
                assert_eq!(
                    filters[index].take_resets() > 0,
                    index == 2 && nonfinite == Nonfinite::Zero,
                    "the states set to 0 of signal {index}"
                );
            }
        });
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
