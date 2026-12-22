// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running the IIR filters: the property that the fuzz target checks, on bytes at random and on
//! plans and signals made for it; long runs within their bounds of double-double in every
//! structure; the three structures giving the same response; several signals side by side; the
//! rules for the recursive states; and running and restoring without allocating.

mod common;
mod properties;

use std::path::Path;

use common::{Random, allocations, within};
use mutos_kernels::iir::design::{Kind, cookbook};
use mutos_kernels::iir::{Filter, Flush, Nonfinite, Plan, Section, Structure};
use mutos_kernels::level::Level;
use properties::filter::{BELOW, check, filter, mirror};
use properties::same;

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
fn long_runs_lie_within_their_bounds() {
    let mut random = Random::new(43);
    let noise: Vec<f64> = (0..5000).map(|_| random.signed()).collect();
    for structure in STRUCTURES {
        let mut plan = Plan::new(&sections(), structure).expect("a plan");
        for scale in [1.0, 2.0_f64.powi(-900), 2.0_f64.powi(300)] {
            let numbers: Vec<f64> = noise.iter().map(|x| x * scale).collect();
            let (mirrored, runs) = mirror(&plan, &numbers, NONE);
            for (index, run) in runs.iter().enumerate() {
                check(&plan, index, run);
            }
            for level in Level::available() {
                plan = plan.at(level).expect("the plan at a level");
                let mut filter = Filter::new(&plan).expect("a filter");
                let mut output = vec![0.0; numbers.len()];
                filter.run(&plan, &numbers, &mut output, NONE);
                assert!(
                    output.iter().zip(&mirrored).all(|(&a, &b)| same(a, b)),
                    "{structure:?} at {level:?} is its mirror"
                );
            }
        }
    }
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
fn the_rules_reach_states_that_are_small_for_a_moment() {
    // The states of noise fall below the threshold time and again, between the first and the last of
    // the samples that the sections take together as well as at the last, in cascades that run in
    // groups of every size. The sections let all frequencies pass, so that every state is one of
    // noise, and the threshold is one that about one state falls below in a block, whichever it is:
    // each is often the only one that tells of the rule.
    const BLOCK: usize = 64;
    let mut random = Random::new(61);
    let numbers: Vec<f64> = (0..400 * BLOCK).map(|_| random.signed()).collect();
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
    for (count, below) in [(1, 0.008), (2, 0.004), (4, 0.002), (5, 0.002), (8, 0.001), (15, 0.001)] {
        let flush = Flush {
            below,
            nonfinite: Nonfinite::Zero,
        };
        at_each_level(&sections[..count], |plan| {
            let what = format!("{:?} of {count} sections at {:?}", plan.structure(), plan.level());
            let mut filter = Filter::new(plan).expect("a filter");
            let mut output = vec![0.0; numbers.len()];
            for (input, output) in numbers.chunks(BLOCK).zip(output.chunks_mut(BLOCK)) {
                filter.run(plan, input, output, flush);
            }
            let (mirrored, _) = mirror(plan, &numbers, flush);
            assert!(
                output.iter().zip(&mirrored).all(|(&a, &b)| same(a, b)),
                "{what} is its mirror"
            );
            let (kept, _) = mirror(plan, &numbers, NONE);
            assert_ne!(output, kept, "{what}: the rule sets states to 0");
        });
    }
}

#[test]
fn every_length_of_a_block_gives_the_same_bits() {
    // Blocks too short for sections side by side, those with a sample for each and those around the
    // chunks that they take, of cascades of every number of sections up to two groups; and silence
    // before, between and after.
    let mut random = Random::new(71);
    let mut numbers: Vec<f64> = (0..2100).map(|_| random.signed()).collect();
    numbers[..700].fill(0.0);
    numbers[1500..1600].fill(0.0);
    numbers[1700..].fill(-0.0);
    let sections = sections().repeat(4);
    for count in 0..=17 {
        at_each_level(&sections[..count], |plan| {
            let (mirrored, _) = mirror(plan, &numbers, USUAL);
            for block in [1, 2, 3, 7, 16, 21, 22, 23, 28, 29, 40, 64, 511, 513, 2100] {
                let mut filter = Filter::new(plan).expect("a filter");
                let blocks = numbers.chunks(block);
                let output: Vec<f64> = blocks
                    .flat_map(|input| within(input.len(), |output| filter.run(plan, input, output, USUAL)))
                    .collect();
                assert!(
                    output.iter().zip(&mirrored).all(|(a, b)| a.to_bits() == b.to_bits()),
                    "{:?} of {count} sections at {:?} in blocks of {block}",
                    plan.structure(),
                    plan.level()
                );
            }
        });
    }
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
fn signals_side_by_side_are_the_plain_recursion() {
    // Every number of signals up to more than run side by side at once, through cascades of every number of
    // sections up to more than one group, in blocks of many lengths: each signal has the outputs of the plain
    // recursion, whose operations every level takes in the same order, and the filters go on as they are.
    let mut random = Random::new(83);
    let signals: Vec<Vec<f64>> = (0..9).map(|_| (0..1100).map(|_| random.signed()).collect()).collect();
    let sections = sections().repeat(3);
    for count in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 13] {
        at_each_level(&sections[..count], |plan| {
            let mirrored: Vec<Vec<f64>> = signals.iter().map(|signal| mirror(plan, signal, USUAL).0).collect();
            for taken in 1..=signals.len() {
                for blocks in [&[1100][..], &[1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233]] {
                    let (outputs, _) = all(plan, &signals[..taken], blocks, USUAL);
                    for (index, (output, mirrored)) in outputs.iter().zip(&mirrored).enumerate() {
                        assert!(
                            output.iter().zip(mirrored).all(|(a, b)| a.to_bits() == b.to_bits()),
                            "signal {index} of {taken} through {count} sections of {:?} at {:?} in blocks of {}…",
                            plan.structure(),
                            plan.level(),
                            blocks[0]
                        );
                    }
                }
            }
        });
    }
}

#[test]
fn the_rules_reach_each_signal_s_states_that_are_small_for_a_moment() {
    // As for one signal, for several side by side: about one state of all signals falls below the threshold in a
    // block, and the signal that it is of takes the rule, while the others go on without. Cascades of
    // sections of the second order alone, and with some of the first, whose second state is always 0.
    const BLOCK: usize = 64;
    let mut random = Random::new(89);
    let mut noise = || (0..300 * BLOCK).map(|_| random.signed()).collect::<Vec<f64>>();
    let signals: Vec<Vec<f64>> = (0..4).map(|_| noise()).collect();
    let second = |index: u32| cookbook(Kind::Allpass, f64::from(index).mul_add(0.03, 0.12), 0.8, 0.0);
    let first = Section {
        b0: 0.4,
        b1: 1.0,
        b2: 0.0,
        a1: 0.4,
        a2: 0.0,
    };
    let cascades: Vec<(u32, bool)> = (1..=8).flat_map(|count| [(count, false), (count, true)]).collect();
    common::in_parallel(&cascades, |&(count, some)| {
        let sections: Vec<Section> = (0..count)
            .map(|index| {
                if some && index % 3 == 1 {
                    first
                } else {
                    second(index).expect("an allpass")
                }
            })
            .collect();
        at_each_level(&sections, |plan| {
            for taken in [2_u32, 3, 4] {
                let flush = Flush {
                    below: 0.008 / f64::from(count * taken),
                    nonfinite: Nonfinite::Zero,
                };
                let signals = &signals[..usize::try_from(taken).expect("a count")];
                let (outputs, _) = all(plan, signals, &[BLOCK], flush);
                for (index, (signal, output)) in signals.iter().zip(&outputs).enumerate() {
                    let (mirrored, _) = mirror(plan, signal, flush);
                    assert!(
                        output.iter().zip(&mirrored).all(|(&a, &b)| same(a, b)),
                        "signal {index} of {taken} through {count} sections of {:?} at {:?}",
                        plan.structure(),
                        plan.level()
                    );
                }
            }
        });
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
fn filters_hold_the_same_at_every_level() {
    // Plans of every structure in turn over the same filters, as where another one is chosen: a section has four states in
    // direct form I and two in the others, which leave 0 in the place of the rest. The filters are the same as by
    // the portable form after each, one signal by itself and several side by side.
    const LENGTH: usize = 100;
    let mut random = Random::new(97);
    let signals: Vec<Vec<f64>> = (0..4).map(|_| (0..LENGTH).map(|_| random.signed()).collect()).collect();
    let run = |sections: &[Section], level: Level, taken: usize| {
        let of = |structure| Plan::new(sections, structure).expect("a plan").at(level);
        let plans = STRUCTURES.map(|structure| of(structure).expect("its memory"));
        let mut filters: Vec<Filter> = (0..taken).map(|_| Filter::new(&plans[0]).expect("a filter")).collect();
        let inputs: Vec<&[f64]> = signals[..taken].iter().map(Vec::as_slice).collect();
        let mut held = Vec::new();
        for plan in plans.iter().chain(&plans) {
            let mut outputs = vec![[0.0; LENGTH]; taken];
            let mut places: Vec<&mut [f64]> = outputs.iter_mut().map(<[f64; LENGTH]>::as_mut_slice).collect();
            Filter::run_all(&mut filters, plan, &inputs, &mut places, USUAL);
            held.extend(filters.iter().map(|filter| filter.try_clone().expect("its memory")));
        }
        held
    };
    let sections = sections().repeat(2);
    for count in [1, 2, 5, 9] {
        for taken in 1..=signals.len() {
            let portable = run(&sections[..count], Level::PORTABLE, taken);
            for level in Level::available() {
                assert!(
                    run(&sections[..count], level, taken) == portable,
                    "{taken} filters of {count} sections at {}",
                    level.name()
                );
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
fn non_finite_states_do_not_depend_on_how_the_input_is_divided() {
    let mut input = vec![0.5; 200];
    input[70] = f64::INFINITY;
    // Every kind of section, and one of the first order alone, whose own output stays infinite for a while.
    for sections in [sections(), sections()[4..].to_vec()] {
        at_each_level(&sections, |plan| {
            for flush in [USUAL, NONE] {
                let mut whole = vec![0.0; input.len()];
                Filter::new(plan)
                    .expect("a filter")
                    .run(plan, &input, &mut whole, flush);
                for length in [1, 7, 71] {
                    let mut filter = Filter::new(plan).expect("a filter");
                    let mut parts = vec![0.0; input.len()];
                    for (input, output) in input.chunks(length).zip(parts.chunks_mut(length)) {
                        filter.run(plan, input, output, flush);
                    }
                    let differ = (0..input.len()).find(|&index| !same(whole[index], parts[index]));
                    assert_eq!(
                        differ,
                        None,
                        "{:?} at {:?} in blocks of {length} under {flush:?}",
                        plan.structure(),
                        plan.level()
                    );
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
    let mut signals = [noise(), noise(), noise(), noise()];
    signals[2][300] = f64::INFINITY;
    for nonfinite in [Nonfinite::Zero, Nonfinite::Keep] {
        let flush = Flush { nonfinite, ..USUAL };
        at_each_level(&sections(), |plan| {
            let (outputs, mut filters) = all(plan, &signals, &[256], flush);
            for (index, (signal, output)) in signals.iter().zip(&outputs).enumerate() {
                let (mirrored, _) = mirror(plan, signal, flush);
                let agrees = output.iter().zip(&mirrored).all(|(&a, &b)| same(a, b));
                assert!(agrees, "signal {index} of {:?} at {:?}", plan.structure(), plan.level());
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
