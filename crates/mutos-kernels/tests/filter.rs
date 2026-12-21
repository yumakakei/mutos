// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running the IIR filters: the property that the fuzz target checks, on bytes at random and on
//! plans and signals made for it; long runs within their bounds of double-double in every
//! structure; the three structures giving the same response; the rules for the recursive states;
//! and running and restoring without allocating.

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
    let mut random = Random::new(29);
    for _ in 0..400 {
        let length = random.below(700);
        let bytes: Vec<u8> = (0..length).map(|_| random.next_u64().to_le_bytes()[0]).collect();
        filter(&bytes);
    }
    // Cookbook designs whose poles stay well inside the unit circle, on finite numbers, whose bounds
    // are checked.
    for _ in 0..200 {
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
    for _ in 0..200 {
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
    });
}

#[test]
#[should_panic(expected = "its own plan")]
fn a_filter_runs_with_its_own_plan_alone() {
    let one = Plan::new(&sections(), Structure::DirectI).expect("a plan");
    let other = Plan::new(&sections()[..2], Structure::DirectI).expect("a plan");
    let mut filter = Filter::new(&one).expect("a filter");
    filter.run(&other, &[1.0], &mut [0.0], USUAL);
}
