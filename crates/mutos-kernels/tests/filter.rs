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

use common::{Random, allocations};
use mutos_kernels::iir::design::{Kind, cookbook};
use mutos_kernels::iir::{Filter, Flush, Nonfinite, Plan, Section, Structure};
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
    for structure in STRUCTURES {
        let plan = Plan::new(&sections(), structure).expect("a plan");
        for scale in [1.0, 2.0_f64.powi(-900), 2.0_f64.powi(300)] {
            let numbers: Vec<f64> = (0..5000).map(|_| random.signed() * scale).collect();
            let (mirrored, runs) = mirror(&plan, &numbers, NONE);
            for (index, run) in runs.iter().enumerate() {
                check(&plan, index, run);
            }
            let mut filter = Filter::new(&plan).expect("a filter");
            let mut output = vec![0.0; numbers.len()];
            filter.run(&plan, &numbers, &mut output, NONE);
            assert!(
                output.iter().zip(&mirrored).all(|(&a, &b)| same(a, b)),
                "{structure:?} is its mirror"
            );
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
    for structure in STRUCTURES {
        let plan = Plan::new(&sections(), structure).expect("a plan");
        let mut filter = Filter::new(&plan).expect("a filter");
        let mut out = [0.0];
        for n in 0..40_000 {
            let x = if n == 0 { 2.0_f64.powi(-480) } else { 0.0 };
            filter.run(&plan, &[x], &mut out, USUAL);
            for state in filter.recursive_states(&plan) {
                assert!(
                    state == 0.0 || state.abs() >= BELOW,
                    "{structure:?}: {state:e} kept after sample {n}"
                );
            }
        }
        assert!(
            filter.recursive_states(&plan).all(|s| s == 0.0),
            "{structure:?}: every state at 0"
        );
    }
}

#[test]
fn the_rules_reach_states_that_are_small_for_a_moment() {
    // The states of noise fall below the threshold time and again, between the first and the last of
    // the samples that the sections take together as well as at the last, in cascades that run in
    // groups of every size.
    let flush = Flush {
        below: 0.005,
        nonfinite: Nonfinite::Zero,
    };
    let mut random = Random::new(61);
    let numbers: Vec<f64> = (0..5000).map(|_| random.signed()).collect();
    let sections = sections().repeat(3);
    for structure in STRUCTURES {
        for count in [1, 2, 4, 8, 15] {
            let plan = Plan::new(&sections[..count], structure).expect("a plan");
            let mut filter = Filter::new(&plan).expect("a filter");
            let mut output = vec![0.0; numbers.len()];
            filter.run(&plan, &numbers, &mut output, flush);
            let (mirrored, _) = mirror(&plan, &numbers, flush);
            assert!(
                output.iter().zip(&mirrored).all(|(&a, &b)| same(a, b)),
                "{structure:?} of {count} sections is its mirror"
            );
            let (kept, _) = mirror(&plan, &numbers, NONE);
            assert_ne!(
                output, kept,
                "{structure:?} of {count} sections: the rule sets states to 0"
            );
        }
    }
}

#[test]
fn non_finite_states_are_reset_or_kept() {
    let mut input = vec![0.5; 3000];
    input[10] = f64::NAN;
    input[20] = f64::INFINITY;
    for structure in STRUCTURES {
        let plan = Plan::new(&sections(), structure).expect("a plan");
        for (flush, recovers) in [(USUAL, true), (NONE, false)] {
            let mut filter = Filter::new(&plan).expect("a filter");
            let mut output = vec![0.0; input.len()];
            filter.run(&plan, &input, &mut output, flush);
            assert_eq!(filter.take_resets() > 0, recovers, "{structure:?} under {flush:?}");
            assert_eq!(filter.take_resets(), 0, "the count is taken");
            assert_eq!(
                output[2999].is_finite(),
                recovers,
                "{structure:?} recovers under {flush:?}"
            );
        }
    }
}

#[test]
fn running_and_restoring_allocate_nothing() {
    let mut random = Random::new(7);
    for structure in STRUCTURES {
        let plan = Plan::new(&sections(), structure).expect("a plan");
        let input: Vec<f64> = (0..512).map(|_| random.signed()).collect();
        let mut filter = Filter::new(&plan).expect("a filter");
        let snapshot = filter.try_clone().expect("a snapshot");
        let mut output = vec![0.0; 512];
        let before = allocations();
        filter.run(&plan, &input, &mut output, USUAL);
        filter.copy_from(&snapshot);
        filter.reset();
        assert_eq!(allocations(), before, "running and restoring allocate nothing");
    }
}

#[test]
#[should_panic(expected = "its own plan")]
fn a_filter_runs_with_its_own_plan_alone() {
    let one = Plan::new(&sections(), Structure::DirectI).expect("a plan");
    let other = Plan::new(&sections()[..2], Structure::DirectI).expect("a plan");
    let mut filter = Filter::new(&one).expect("a filter");
    filter.run(&other, &[1.0], &mut [0.0], USUAL);
}
