// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running the halfband stages: the property that the fuzz target checks, on bytes at random and on plans and signals made for
//! it; the stages' impulse responses; the errors of long runs, of blocks of every length and of several signals at once, at
//! every level, against the exact stages in double-double; the rules for the recursive states; and running and restoring
//! without allocating.

mod common;
mod properties;

use std::path::Path;

use common::{Random, allocations, within};
use mutos_kernels::halfband::{
    ATTESTED, Decimator, Flush, Interpolator, Kind, Nonfinite, Plan, Specification, Stage, kaiser, specifications,
};
use mutos_kernels::level::Level;
use properties::errors::{ROOM, Reference};
use properties::resample::{
    BELOW, Gains, LONGEST, RISE_ABOVE, RISE_BELOW, Way, form, halfband, halfband_input, long, reference,
};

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

fn plan(stages: u32, passband: f64, attenuation: f64, kind: Kind) -> Plan {
    Plan::new(&specifications(stages, passband, attenuation, kind).expect("specifications")).expect("a plan")
}

/// Runs the test with the plan at each level that this processor has.
fn at_each_level(mut plan: Plan, test: impl Fn(&Plan)) {
    for level in Level::available() {
        plan = plan.at(level).expect("the plan at a level");
        test(&plan);
    }
}

/// The exact runs of a plan over signals of one length both ways, and the bounds of their errors at every level.
fn references(plan: &Plan, signals: &[Vec<f64>], flush: Flush) -> [Vec<Reference>; 2] {
    [Way::Down, Way::Up].map(|way| {
        let gains = Gains::new(plan, way, signals[0].len());
        let each = signals.iter().map(|signal| reference(plan, way, &gains, signal, flush));
        each.collect()
    })
}

/// Several signals through decimators at once, in blocks of a length, and through interpolators: the outputs of each.
fn both_ways(plan: &Plan, signals: &[Vec<f64>], block: usize, flush: Flush) -> [Vec<Vec<f64>>; 2] {
    let factor = 1_usize << plan.stages().len();
    let mut decimators: Vec<Decimator> = signals
        .iter()
        .map(|_| Decimator::new(plan).expect("a decimator"))
        .collect();
    let mut interpolators: Vec<Interpolator> = signals
        .iter()
        .map(|_| Interpolator::new(plan).expect("an interpolator"))
        .collect();
    let (mut down, mut up) = (vec![Vec::new(); signals.len()], vec![Vec::new(); signals.len()]);
    for from in (0..signals[0].len()).step_by(block) {
        let taken = block.min(signals[0].len() - from);
        let inputs: Vec<&[f64]> = signals.iter().map(|signal| &signal[from..][..taken]).collect();
        // The outputs of all signals in one piece of memory, with marks around it.
        let count = decimators[0].outputs(taken);
        let made = within(signals.len() * count, |memory| {
            let mut places: Vec<&mut [f64]> = memory.chunks_mut(count.max(1)).collect();
            places.resize_with(signals.len(), Default::default);
            assert_eq!(
                Decimator::run_all(&mut decimators, plan, &inputs, &mut places, flush),
                count
            );
        });
        for (index, down) in down.iter_mut().enumerate() {
            down.extend_from_slice(&made[index * count..][..count]);
        }
        let count = factor * taken;
        let made = within(signals.len() * count, |memory| {
            let mut places: Vec<&mut [f64]> = memory.chunks_mut(count).collect();
            assert_eq!(
                Interpolator::run_all(&mut interpolators, plan, &inputs, &mut places, flush),
                count
            );
        });
        for (up, made) in up.iter_mut().zip(made.chunks(count)) {
            up.extend_from_slice(made);
        }
    }
    [down, up]
}

#[test]
fn the_property_holds_on_bytes_at_random() {
    let mut random = Random::new(23);
    for _ in 0..300 {
        let length = random.below(900);
        let bytes: Vec<u8> = (0..length).map(|_| random.next_u64().to_le_bytes()[0]).collect();
        halfband(&bytes);
    }
    // Plans that can be made, on finite numbers, whose bounds are checked.
    for _ in 0..120 {
        let count = random.below(4);
        let flags = u8::try_from(count).expect("a count") | u8::try_from(random.below(8) << 4).expect("kinds");
        // Words whose 53 high bits map to passbands from 1/64 to 15/64 and attenuations from 25 to
        // 200 dB, as the property maps them.
        let stages: Vec<(u8, u64, u64)> = (0..count)
            .map(|_| {
                let passband = ((1 << 49) + random.next_u64() % (14 << 49)) << 11;
                let attenuation = ((1 << 49) + random.next_u64() % (7 << 49)) << 11;
                (0, passband, attenuation)
            })
            .collect();
        let numbers: Vec<f64> = (0..random.below(300)).map(|_| random.wide(-40, 40)).collect();
        halfband(&halfband_input(flags, &stages, BELOW, random.next_u64(), &numbers));
    }
}

#[test]
fn the_seeds_hold_the_property() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/halfband");
    let entries = std::fs::read_dir(&directory).expect("the fuzz target's seeds");
    for entry in entries {
        halfband(&std::fs::read(entry.expect("a directory entry").path()).expect("a seed"));
    }
}

#[test]
fn the_inputs_that_once_failed_hold_the_property() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/regressions/halfband");
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return;
    };
    for entry in entries {
        halfband(&std::fs::read(entry.expect("a directory entry").path()).expect("a regression input"));
    }
}

/// The property leaves out the stage whose design once rose from 3 taps to 557 GB of them, and
/// designs that it takes stop within the rise that it allows, at lengths that it allows.
#[test]
fn designs_stop_within_the_rise_that_the_property_allows() {
    assert!(long(0.249_999_999_999_772_63, 5.858_803_206_221_763));
    let mut random = Random::new(29);
    let mut taken = 0;
    for round in 0..160 {
        let attenuation = if round % 2 == 0 {
            20.0_f64.mul_add(random.uniform(), 5.0)
        } else {
            320.0 * random.uniform()
        };
        let transition = 0.5 * 10.0_f64.powf(-2.5 * random.uniform());
        let passband = (0.5 - transition) / 2.0;
        if !(passband > 0.0 && passband < 0.25) || long(passband, attenuation) {
            continue;
        }
        let design = kaiser::design(passband, attenuation).expect("a design");
        let half = u64::try_from(design.taps.len()).expect("a length") - 1;
        let from = attenuation.min(ATTESTED);
        let rise = if from < 50.0 { RISE_BELOW } else { RISE_ABOVE };
        assert!(
            design.estimated <= from + rise && half <= LONGEST,
            "{attenuation} dB within {transition}: a design attenuation of {} dB, a half length of {half}",
            design.estimated
        );
        taken += 1;
    }
    assert!(taken > 60, "designs taken: {taken}");
}

#[test]
fn impulse_responses_show_the_stages() {
    at_each_level(plan(1, 0.4, 100.0, Kind::Windowed), |windowed| {
        let Stage::Windowed(design) = &windowed.stages()[0] else {
            panic!("a windowed stage")
        };
        let half = design.taps.len() - 1;
        // Decimating an impulse at input 0 gives the taps at the even indices of the causal filter, the
        // odd distances from the middle; at input 1, the middle's 1/2 at output (d + 1)/2.
        for at in [0, 1] {
            let mut input = vec![0.0; 4 * half + 4];
            input[at] = 1.0;
            let mut decimator = Decimator::new(windowed).expect("a decimator");
            let mut output = vec![0.0; input.len()];
            let count = decimator.run(windowed, &input, &mut output, USUAL);
            for (k, &y) in output[..count].iter().enumerate() {
                let m = 2 * k;
                let want = if m < at || m - at > 2 * half {
                    0.0
                } else {
                    design.taps[(m - at).abs_diff(half)]
                };
                assert_eq!(y, want, "decimation of an impulse at {at}, output {k}");
            }
        }
        // Interpolating an impulse gives twice the taps at the even outputs and the input itself, delayed
        // by d, at the odd ones.
        let mut interpolator = Interpolator::new(windowed).expect("an interpolator");
        let mut input = vec![0.0; half + 3];
        input[0] = 1.0;
        let mut output = vec![0.0; 2 * input.len()];
        interpolator.run(windowed, &input, &mut output, USUAL);
        for (n, &y) in output.iter().enumerate() {
            let want = if n > 2 * half {
                0.0
            } else {
                2.0 * design.taps[n.abs_diff(half)]
            };
            let want = if n == half { 1.0 } else { want };
            assert_eq!(y, want, "interpolation of an impulse, output {n}");
        }
    });
    // An elliptic decimator's impulse at input 0 goes through path 0 alone, halved.
    at_each_level(plan(1, 0.4, 100.0, Kind::Elliptic), |elliptic| {
        let Stage::Elliptic(design) = &elliptic.stages()[0] else {
            panic!("an elliptic stage")
        };
        let mut decimator = Decimator::new(elliptic).expect("a decimator");
        let mut output = [0.0; 2];
        decimator.run(elliptic, &[1.0, 0.0, 0.0], &mut output, NONE);
        let first: f64 = design.coefficients.iter().step_by(2).product();
        assert_eq!(output[0], 0.5 * first, "the product of path 0's coefficients, halved");
    });
}

#[test]
fn long_runs_err_as_independent_roundings_do() {
    // Noise of the usual size, near the subnormal numbers and far above 1, through designs of every kind and of as many
    // sections as the kernels take in one pass and in two, by one signal and by several.
    let mut random = Random::new(41);
    let noise: Vec<Vec<f64>> = (0..4).map(|_| (0..6000).map(|_| random.signed()).collect()).collect();
    let mixed = [(Kind::Windowed, 0.225), (Kind::Elliptic, 0.1125)].map(|(kind, passband)| Specification {
        kind,
        passband,
        attenuation: 150.0,
    });
    let of = |stages, passband, attenuation, kind| {
        specifications(stages, passband, attenuation, kind).expect("specifications")
    };
    let mut cases = Vec::new();
    for specifications in [
        of(1, 19845.0 / 44100.0, 150.0, Kind::Elliptic),
        of(1, 0.45, 150.0, Kind::Windowed),
        of(2, 0.45, 150.0, Kind::Elliptic),
        of(3, 0.45, 120.0, Kind::Elliptic),
        of(1, 0.47, 200.0, Kind::Elliptic),
        of(2, 0.4, 120.0, Kind::Windowed),
        mixed.to_vec(),
    ] {
        for scale in [0, -1000, 400] {
            cases.push((specifications.clone(), scale));
        }
    }
    common::in_parallel(&cases, |(specifications, scale)| {
        let scaled = |signal: &Vec<f64>| signal.iter().map(|x| x * 2.0_f64.powi(*scale)).collect();
        let signals: Vec<Vec<f64>> = noise.iter().map(scaled).collect();
        let mut plan = Plan::new(specifications).expect("a plan");
        // The two sums of a windowed stage meet some taps from the middle in the lanes at the ends of a long vector.
        let windowed = specifications
            .iter()
            .any(|specification| specification.kind == Kind::Windowed);
        let room = if windowed { 1.5 } else { ROOM };
        let references = references(&plan, &signals, NONE);
        for level in Level::available() {
            plan = plan.at(level).expect("the plan at a level");
            for taken in 1..=signals.len() {
                let made = both_ways(&plan, &signals[..taken], 6000, NONE);
                for (way, (made, references)) in ["down", "up"].iter().zip(made.iter().zip(&references)) {
                    for (index, (output, reference)) in made.iter().zip(references).enumerate() {
                        let what = format!("{way}, signal {index} of {taken}, 2^{scale} in size, {}", form(&plan));
                        reference.holds(&what, 0, output);
                        // Subnormal numbers are rounded in units that are no smaller for smaller ones.
                        reference.holds_usually(&what, room, output);
                    }
                }
            }
        }
    });
}

#[test]
fn the_rules_flush_the_recursive_states() {
    let flushed = |plan: &Plan| {
        let elliptic = matches!(plan.stages()[0], Stage::Elliptic(_));
        let mut out = [0.0; 4 * 64];
        // A tiny impulse fills every recursive state with numbers near the subnormal ones, which
        // then decay in silence; no state below 2⁻⁵⁰⁰ is kept past a sample, and all reach 0: sample by
        // sample, and in blocks that kernels take, the impulse the last sample of the first one, which
        // a decimator holds until the next.
        for block in [1, 64] {
            let mut decimator = Decimator::new(plan).expect("a decimator");
            let mut interpolator = Interpolator::new(plan).expect("an interpolator");
            for n in 0..20_000 / block {
                let mut input = [0.0; 64];
                if n == 0 {
                    input[block - 1] = 2.0_f64.powi(-480);
                }
                decimator.run(plan, &input[..block], &mut out, USUAL);
                interpolator.run(plan, &input[..block], &mut out, USUAL);
                for state in decimator.recursive_states().chain(interpolator.recursive_states()) {
                    assert!(
                        state == 0.0 || state.abs() >= BELOW,
                        "a state of {state:e} kept after block {n} of {block} samples"
                    );
                }
            }
            assert!(
                decimator
                    .recursive_states()
                    .chain(interpolator.recursive_states())
                    .all(|s| s == 0.0)
            );
        }
        // With no threshold the states decay into the subnormal numbers.
        if elliptic {
            let mut decimator = Decimator::new(plan).expect("a decimator");
            let mut subnormal = false;
            for n in 0..20_000 {
                let x = if n == 0 { 2.0_f64.powi(-1000) } else { 0.0 };
                decimator.run(plan, &[x], &mut out, NONE);
                subnormal |= decimator
                    .recursive_states()
                    .any(|s| s != 0.0 && s.abs() < f64::MIN_POSITIVE);
            }
            assert!(subnormal, "without the rule a state turns subnormal");
        }
    };
    for kind in [Kind::Elliptic, Kind::Windowed] {
        at_each_level(plan(2, 0.4, 120.0, kind), flushed);
    }
}

#[test]
fn a_threshold_of_any_size_adds_no_more_than_itself() {
    // The states of noise, which every section of a path gives as it takes it, fall below a threshold near its own size time
    // and again: what the rule takes away stays within the bound that counts it, and no state is small after a block. The
    // designs have every number of sections up to those that a kernel takes at once, and more.
    const BLOCK: usize = 128;
    let mut random = Random::new(67);
    let signals: Vec<Vec<f64>> = (0..4)
        .map(|_| (0..50 * BLOCK).map(|_| random.signed()).collect())
        .collect();
    let designs = [
        (0.1, 20.0, 1),
        (0.2, 60.0, 2),
        (0.3, 60.0, 3),
        (0.3, 80.0, 4),
        (0.4, 80.0, 5),
        (0.4, 100.0, 6),
        (0.4, 120.0, 7),
        (0.42, 120.0, 8),
        (0.4, 150.0, 9),
        (0.45, 120.0, 10),
        (0.47, 120.0, 11),
        (0.45, 150.0, 12),
        (0.47, 150.0, 14),
        (0.46, 200.0, 17),
    ];
    let cases: Vec<_> = designs
        .into_iter()
        .flat_map(|design| [1e-12, 1e-6, 0.002].map(|below| (design, below)))
        .collect();
    common::in_parallel(&cases, |&((passband, attenuation, sections), below)| {
        let flush = Flush {
            below,
            nonfinite: Nonfinite::Zero,
        };
        let mut plan = plan(1, passband, attenuation, Kind::Elliptic);
        let Stage::Elliptic(design) = &plan.stages()[0] else {
            panic!("an elliptic stage")
        };
        assert_eq!(design.coefficients.len(), sections, "sections in the paths");
        let references = references(&plan, &signals, flush);
        for level in Level::available() {
            plan = plan.at(level).expect("the plan at a level");
            for taken in [1, 2, 4] {
                let made = both_ways(&plan, &signals[..taken], BLOCK, flush);
                for (made, references) in made.iter().zip(&references) {
                    for (output, reference) in made.iter().zip(references) {
                        reference.holds(format_args!("a threshold of {below:e}, {}", form(&plan)), 0, output);
                    }
                }
            }
            let mut decimator = Decimator::new(&plan).expect("a decimator");
            let mut interpolator = Interpolator::new(&plan).expect("an interpolator");
            let mut out = [0.0; 2 * BLOCK];
            for input in signals[0].chunks(BLOCK) {
                decimator.run(&plan, input, &mut out, flush);
                interpolator.run(&plan, input, &mut out, flush);
                for state in decimator.recursive_states().chain(interpolator.recursive_states()) {
                    assert!(
                        state == 0.0 || state.abs() >= below,
                        "a state of {state:e} kept under a threshold of {below:e}, {}",
                        form(&plan)
                    );
                }
            }
        }
    });
}

#[test]
fn non_finite_states_are_reset_or_kept() {
    let mut input = vec![0.5; 400];
    input[10] = f64::NAN;
    input[20] = f64::INFINITY;
    at_each_level(plan(1, 0.4, 100.0, Kind::Elliptic), |plan| {
        for (flush, recovers) in [(USUAL, true), (NONE, false)] {
            let mut decimator = Decimator::new(plan).expect("a decimator");
            let mut output = vec![0.0; 200];
            decimator.run(plan, &input, &mut output, flush);
            let resets = decimator.take_resets();
            assert_eq!(resets > 0, recovers, "resets counted under {flush:?}");
            assert_eq!(decimator.take_resets(), 0, "the count is taken");
            assert_eq!(output[150].is_finite(), recovers, "the output recovers under {flush:?}");
            let mut interpolator = Interpolator::new(plan).expect("an interpolator");
            let mut output = vec![0.0; 800];
            interpolator.run(plan, &input, &mut output, flush);
            assert_eq!(interpolator.take_resets() > 0, recovers);
            assert_eq!(output[700].is_finite(), recovers);
        }
    });
    // The outputs are not finite where the exact ones are not, and nowhere else.
    for kind in [Kind::Elliptic, Kind::Windowed] {
        at_each_level(plan(2, 0.4, 100.0, kind), |plan| {
            for flush in [USUAL, NONE] {
                let signals = [input.clone()];
                let references = references(plan, &signals, flush);
                for block in [1, 7, 71, 400] {
                    for (made, references) in both_ways(plan, &signals, block, flush).iter().zip(&references) {
                        let what = format_args!("in blocks of {block} under {flush:?}, {}", form(plan));
                        references[0].holds(what, 0, &made[0]);
                    }
                }
            }
        });
    }
    // A windowed stage's delay line is no recursive state: a NaN passes out of it.
    at_each_level(plan(1, 0.4, 100.0, Kind::Windowed), |windowed| {
        let mut decimator = Decimator::new(windowed).expect("a decimator");
        let mut output = vec![0.0; 200];
        decimator.run(windowed, &input, &mut output, USUAL);
        assert!(output[8].is_nan() && output[150].is_finite());
        assert_eq!(decimator.take_resets(), 0);
    });
}

#[test]
fn blocks_of_every_length_lie_within_the_bounds() {
    // Blocks of every length up to a few vectors, and around the chunks that the stages take, with silence
    // before, between and after; and nothing is written but the outputs.
    let mut random = Random::new(83);
    let mut numbers: Vec<f64> = (0..1600).map(|_| random.signed()).collect();
    numbers[..300].fill(0.0);
    numbers[900..1000].fill(0.0);
    numbers[1400..].fill(-0.0);
    let signals: Vec<Vec<f64>> = (0..5)
        .map(|index| {
            let mut signal = numbers.clone();
            signal.rotate_left(311 * index);
            signal
        })
        .collect();
    // From the shortest stages to long ones.
    let cases: Vec<(Kind, u32, f64, f64)> = [Kind::Windowed, Kind::Elliptic]
        .into_iter()
        .flat_map(|kind| {
            [(3, 0.3, 40.0), (2, 0.45, 120.0), (1, 0.47, 180.0)]
                .map(|(stages, passband, attenuation)| (kind, stages, passband, attenuation))
        })
        .collect();
    common::in_parallel(&cases, |&(kind, stages, passband, attenuation)| {
        let mut plan = plan(stages, passband, attenuation, kind);
        let references = references(&plan, &signals, USUAL);
        for level in Level::available() {
            plan = plan.at(level).expect("the plan at a level");
            for block in [1, 2, 3, 5, 8, 13, 31, 64, 511, 513, 1600] {
                for taken in [1, 2, 3, 5] {
                    let made = both_ways(&plan, &signals[..taken], block, USUAL);
                    for (way, (made, references)) in ["down", "up"].iter().zip(made.iter().zip(&references)) {
                        for (index, (output, reference)) in made.iter().zip(references).enumerate() {
                            assert_eq!(
                                output.len(),
                                reference.outputs.len(),
                                "{way}, as many outputs in blocks of {block}"
                            );
                            let what =
                                format_args!("{way}, signal {index} of {taken} in blocks of {block}, {}", form(&plan));
                            reference.holds(what, 0, output);
                        }
                    }
                }
            }
        }
    });
}

#[test]
fn a_plan_of_no_stage_copies_its_input() {
    let plan = Plan::new(&[]).expect("a plan of no stage");
    let input = [1.0, f64::NAN, -0.0, 5e-324];
    let mut output = [0.0; 4];
    let mut decimator = Decimator::new(&plan).expect("a decimator");
    assert_eq!(decimator.run(&plan, &input, &mut output, USUAL), 4);
    assert!(
        input
            .iter()
            .zip(&output)
            .all(|(&a, &b)| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()))
    );
    let mut interpolator = Interpolator::new(&plan).expect("an interpolator");
    assert_eq!(interpolator.run(&plan, &input, &mut output, USUAL), 4);
    assert_eq!(plan.delay(), 0.0);
}

#[test]
fn running_and_restoring_allocate_nothing() {
    let mut random = Random::new(5);
    let input: Vec<f64> = (0..512).map(|_| random.signed()).collect();
    for plan in [
        plan(3, 0.45, 150.0, Kind::Elliptic),
        plan(2, 0.45, 150.0, Kind::Windowed),
    ] {
        at_each_level(plan, |plan| {
            let mut decimator = Decimator::new(plan).expect("a decimator");
            let mut interpolator = Interpolator::new(plan).expect("an interpolator");
            let snapshot = decimator.try_clone().expect("a snapshot");
            let other = interpolator.try_clone().expect("a snapshot");
            let mut down = vec![0.0; 512];
            let mut up = vec![0.0; 512 * 8];
            let before = allocations();
            decimator.run(plan, &input, &mut down, USUAL);
            interpolator.run(plan, &input, &mut up, USUAL);
            decimator.copy_from(&snapshot);
            interpolator.copy_from(&other);
            decimator.reset();
            interpolator.reset();
            assert_eq!(allocations(), before, "running and restoring allocate nothing");
        });
    }
}

#[test]
#[should_panic(expected = "its own plan")]
fn a_decimator_runs_with_its_own_plan_alone() {
    let one = plan(1, 0.4, 100.0, Kind::Elliptic);
    let other = plan(1, 0.4, 100.0, Kind::Windowed);
    let mut decimator = Decimator::new(&one).expect("a decimator");
    decimator.run(&other, &[1.0], &mut [0.0], USUAL);
}
