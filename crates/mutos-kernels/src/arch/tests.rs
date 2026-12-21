// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! That the kernels take what they are for: where they leave the samples to the portable form for nothing, the
//! results are the same and the time alone tells, so that the tests of the results do not. And that they
//! leave them where a rule for the states has work to do. The kernels of the windowed halfbands, of which there
//! is one for each number of vectors, are compared with the plain sums for every one of them.

use super::{Cascade, Signals, Windowed, paths};
use crate::flush::{Flush, Nonfinite};
use crate::iir::{Section, Structure};
use crate::level::Level;

const USUAL: Flush = Flush {
    below: f64::from_bits((1023 - 500) << 52),
    nonfinite: Nonfinite::Zero,
};

/// Noise of magnitudes from 1 to 2, whose states do not come near 0 by chance.
fn noise(length: usize) -> Vec<f64> {
    let mut state = 3_u64;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        f64::from_bits(1023 << 52 | state >> 12).copysign(if state >> 11 & 1 == 1 { 1.0 } else { -1.0 })
    };
    (0..length).map(|_| next()).collect()
}

/// A second-order section, or a first-order one, whose poles are well inside the unit circle.
fn section(index: usize) -> Section {
    let first_order = index % 3 == 2;
    Section {
        b0: 0.5,
        b1: 0.25,
        b2: if first_order { 0.0 } else { 0.125 },
        a1: -0.3,
        a2: if first_order { 0.0 } else { 0.4 },
    }
}

/// The outputs of a cascade's groups one after another, and how many of them the kernels took.
fn cascade(kernels: &Cascade, states: &mut [[f64; 4]], inputs: &[f64], flush: Flush) -> (Vec<f64>, usize) {
    let (mut signal, mut taken) = (inputs.to_vec(), 0);
    for group in 0..kernels.groups() {
        let mut out = vec![0.0; signal.len()];
        let states = &mut states[kernels.sections(group)];
        taken += usize::from(kernels.run(group, states, &signal, &mut out, flush));
        signal = out;
    }
    (signal, taken)
}

#[test]
fn the_kernels_of_the_cascades_take_noise_and_silence() {
    for level in Level::available() {
        for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
            for count in 1..=17 {
                let sections: Vec<Section> = (0..count).map(section).collect();
                let coefficients: Vec<_> = sections.iter().map(|section| structure.coefficients(section)).collect();
                let what = format!("{structure:?} of {count} sections at {}", level.name());
                let Some(kernels) = Cascade::new(level, structure, &coefficients).expect("a layout") else {
                    assert!(level == Level::PORTABLE || count == 1, "{what}: no kernels");
                    continue;
                };
                // Only a section alone may have none, or one for more samples than these.
                let mut groups = 0..kernels.groups();
                assert!(
                    groups.all(|group| kernels.kernel(group, 64).is_some() || kernels.sections(group).len() == 1),
                    "{what}: no kernel for 64 samples"
                );
                let wanted = |samples| {
                    (0..kernels.groups())
                        .filter(|&group| kernels.kernel(group, samples).is_some())
                        .count()
                };
                let mut states = vec![[0.0; 4]; count];
                // From rest, on, and into silence, whose first samples find states that are not small.
                for inputs in [noise(64), noise(511), vec![0.0; 64]] {
                    let (_, taken) = cascade(&kernels, &mut states, &inputs, USUAL);
                    assert_eq!(taken, wanted(inputs.len()), "{what} on {} samples", inputs.len());
                }
                // Silence, from rest.
                let mut rest = vec![[0.0; 4]; count];
                let (out, taken) = cascade(&kernels, &mut rest, &[0.0; 100], USUAL);
                assert_eq!(taken, wanted(100), "{what} on silence");
                assert!(
                    out.iter().chain(rest.iter().flatten()).all(|&x| x == 0.0),
                    "{what} on silence"
                );
                // A state that the rules concern: the kernels leave the samples and the states.
                for (index, value) in [(count / 2, f64::NAN), (count - 1, 1e-200)] {
                    let mut states = vec![[1.0; 4]; count];
                    // The one of direct form I's states that the rules concern is the last output.
                    states[index][if structure == Structure::DirectI { 2 } else { 0 }] = value;
                    let before = states.clone();
                    let (_, taken) = cascade(&kernels, &mut states, &noise(64), USUAL);
                    let group = (0..kernels.groups()).find(|&group| kernels.sections(group).contains(&index));
                    let group = group.expect("its group");
                    let others = wanted(64) - usize::from(kernels.kernel(group, 64).is_some());
                    assert_eq!(taken, others, "{what} from a state of {value:e}");
                    for section in kernels.sections(group) {
                        let same = |a: &[f64; 4], b: &[f64; 4]| a.map(f64::to_bits) == b.map(f64::to_bits);
                        assert!(
                            same(&states[section], &before[section]),
                            "{what}: states left as they were"
                        );
                    }
                }
            }
        }
    }
}

/// The groups of a cascade for W signals one after another, over their samples, and for each group which signals
/// stand.
fn several<const W: usize>(kernels: &Signals, states: &mut [Vec<[f64; 4]>], inputs: &[Vec<f64>]) -> Vec<[bool; W]> {
    let steps = inputs[0].len();
    let mut samples = inputs.to_vec();
    let mut stands = Vec::new();
    for group in 0..kernels.groups() {
        let mut out = vec![vec![0.0; steps]; W];
        let sections = kernels.sections(group);
        let mut states: Vec<&mut [[f64; 4]]> = states.iter_mut().map(|states| &mut states[sections.clone()]).collect();
        let from: [&[f64]; W] = core::array::from_fn(|w| samples[w].as_slice());
        let mut out_of = out.iter_mut();
        let mut to: [&mut [f64]; W] = core::array::from_fn(|_| out_of.next().expect("an output").as_mut_slice());
        let taken = kernels.run(group, &mut states, &from, &mut to, USUAL);
        stands.push(taken.expect("a kernel for so many samples"));
        samples = out;
    }
    stands
}

/// Checks the kernels for W signals of cascades of every number of sections, in a structure at a level that has them.
fn take_several<const W: usize>(level: Level, structure: Structure) {
    // All sections of the second order, and some of the first, whose second state stays 0.
    for (count, some) in (1..=17).flat_map(|count| [(count, false), (count, true)]) {
        let sections = (0..count).map(|index| section(if some { index } else { 3 * index }));
        let coefficients: Vec<_> = sections.map(|section| structure.coefficients(&section)).collect();
        let what = format!("{structure:?} of {count} sections for {W} signals at {}", level.name());
        let Some(kernels) = Signals::new(level, structure, W, &coefficients).expect("a layout") else {
            assert!(level.set().signals(structure, W, count).is_none(), "{what}: no kernels");
            continue;
        };
        let all = vec![[true; W]; kernels.groups()];
        let noise: Vec<Vec<f64>> = (0..W).map(|w| noise(600)[w..].to_vec()).collect();
        let first = |length: usize| noise.iter().map(|noise| noise[..length].to_vec()).collect::<Vec<_>>();
        let silence = vec![vec![0.0; 64]; W];
        // From rest, on, and into silence, whose first samples find states that are not small.
        let rest = vec![vec![[0.0; 4]; count]; W];
        let mut states = rest.clone();
        for inputs in [&first(64), &first(511), &silence] {
            let taken = several::<W>(&kernels, &mut states, inputs);
            assert_eq!(taken, all, "{what} on {} samples", inputs[0].len());
        }
        // Silence from rest, of all signals and of one beside others.
        let mut states = rest.clone();
        assert_eq!(several::<W>(&kernels, &mut states, &silence), all, "{what} on silence");
        assert_eq!(states, rest, "{what} at rest");
        let mut beside = first(64);
        beside[1].fill(0.0);
        assert_eq!(
            several::<W>(&kernels, &mut states, &beside),
            all,
            "{what} beside silence"
        );
        // Fewer signals than run side by side.
        let mut alone = rest[..1].to_vec();
        let taken = several::<W>(&kernels, &mut alone, &first(64));
        assert!(
            taken.iter().all(|taken| *taken == core::array::from_fn(|w| w == 0)),
            "{what}, of one alone"
        );
        // A state of one signal that the rules concern: its states stay, and the others go on.
        for (index, value) in [(count / 2, f64::NAN), (count - 1, 1e-200)] {
            let mut states = vec![vec![[1.0; 4]; count]; W];
            states[W - 1][index][if structure == Structure::DirectI { 2 } else { 0 }] = value;
            let before = states[W - 1].clone();
            let taken = several::<W>(&kernels, &mut states, &first(64));
            let group = (0..kernels.groups()).find(|&group| kernels.sections(group).contains(&index));
            let group = group.expect("its group");
            let others = core::array::from_fn(|w| w != W - 1);
            assert_eq!(taken[group], others, "{what} from a state of {value:e}");
            for section in kernels.sections(group) {
                let same = |a: &[f64; 4], b: &[f64; 4]| a.map(f64::to_bits) == b.map(f64::to_bits);
                assert!(
                    same(&states[W - 1][section], &before[section]),
                    "{what}: states left as they were"
                );
            }
        }
    }
}

#[test]
fn the_kernels_of_several_signals_take_noise_and_silence() {
    for level in Level::available() {
        for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
            for signals in [2, 4] {
                let there = level.set().signals(structure, signals, 1).is_some();
                let wanted = level != Level::PORTABLE && signals <= widest(level);
                assert_eq!(there, wanted, "{signals} signals at {}", level.name());
                match signals {
                    _ if !there => {}
                    2 => take_several::<2>(level, structure),
                    _ => take_several::<4>(level, structure),
                }
            }
        }
    }
}

/// The most signals that this level's kernels run side by side.
fn widest(level: Level) -> usize {
    match level.name() {
        "avx512" | "avx512-halves" | "avx512-slowed" | "avx2" => 4,
        _ => 2,
    }
}

/// Both paths over the pairs by one section after another, the first lane's path `first`.
fn plain(coefficients: &[f64], first: usize, states: &mut [[f64; 2]], pairs: &mut [[f64; 2]]) {
    for (index, (&a, [x1, y1])) in coefficients.iter().zip(states).enumerate() {
        for pair in &mut *pairs {
            let x = pair[(index % 2) ^ first];
            let y = (-a).mul_add(*y1, a.mul_add(x, *x1));
            (*x1, *y1, pair[(index % 2) ^ first]) = (x, y, y);
        }
    }
}

#[test]
fn the_kernels_of_the_paths_take_noise_and_silence() {
    for level in Level::available() {
        for count in 1..=17_u32 {
            let coefficients: Vec<f64> = (1..=count).map(|c| f64::from(c) / f64::from(count + 1)).collect();
            for first in 0..2 {
                let what = format!("{count} sections, path {first} first, at {}", level.name());
                let mut sections = vec![[0.0; 4]; coefficients.len()];
                let mut states = vec![[0.0; 2]; coefficients.len()];
                let kernels = level != Level::PORTABLE;
                for length in [2, 63, 256] {
                    let mut pairs = noise(2 * length);
                    let pairs = pairs.as_chunks_mut::<2>().0;
                    let mut wanted = pairs.to_vec();
                    plain(&coefficients, first, &mut states, &mut wanted);
                    let taken = paths(level, &coefficients, first, &mut sections, pairs, USUAL);
                    assert_eq!(taken, kernels, "{what} on {length} pairs");
                    assert!(
                        !taken || pairs == wanted,
                        "{what} on {length} pairs is the plain recursion"
                    );
                    if taken {
                        // The sections are path 0's, those of even place, and then path 1's.
                        let order = (0..sections.len()).step_by(2).chain((1..sections.len()).step_by(2));
                        let held = sections.iter().map(|&[x1, y1, ..]| [x1, y1]);
                        assert!(held.eq(order.map(|index| states[index])), "{what}: the states");
                    }
                }
                let mut silence = [[0.0; 2]; 100];
                sections.fill([0.0; 4]);
                let taken = paths(level, &coefficients, first, &mut sections, &mut silence, USUAL);
                assert_eq!(taken, kernels, "{what} on silence");
                assert!(silence.as_flattened().iter().all(|&x| x == 0.0), "{what} on silence");
                // A state below the threshold.
                sections[0][1] = 1e-200;
                let before = sections.clone();
                let mut pairs = noise(128);
                let taken = paths(
                    level,
                    &coefficients,
                    first,
                    &mut sections,
                    pairs.as_chunks_mut().0,
                    USUAL,
                );
                assert!(!taken && sections == before, "{what} from a small state");
            }
        }
    }
}

/// The sums of a windowed stage without its middle input, `taps` being those of the inputs from the oldest on, whose
/// inputs begin `stride` numbers after those of the output before and lie as far apart.
fn sums(taps: &[f64], inputs: &[f64], stride: usize, count: usize) -> Vec<f64> {
    (0..count)
        .map(|output| {
            let inputs = inputs[stride * output..].iter().step_by(stride);
            taps.iter()
                .zip(inputs)
                .fold(0.0, |sum, (&tap, &input)| tap.mul_add(input, sum))
        })
        .collect()
}

/// Whether two outputs are the same bits, or both of them no number.
fn same(one: &[f64], other: &[f64]) -> bool {
    one.len() == other.len()
        && one
            .iter()
            .zip(other)
            .all(|(a, b)| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan())
}

#[test]
fn the_kernels_of_the_windowed_stages_give_the_plain_sums() {
    const STRIDE: usize = Windowed::STRIDE;
    // An output reaches no further back than its oldest input, and no further on than its newest, whatever else its
    // vector takes: an input that is not finite reaches the outputs that take it alone.
    let mut inputs = noise(2 * STRIDE * 300);
    inputs[STRIDE * 95] = f64::NAN;
    inputs[STRIDE * 211] = f64::INFINITY;
    let middle = noise(STRIDE * 200);
    for level in Level::available() {
        // From fewer inputs than a vector has lanes to more than the groups of vectors run ahead of each other.
        for count in [2, 4, 6, 8, 14, 16, 18, 30, 32, 34, 48, 80] {
            let taps = noise(count);
            let windowed = Windowed::new(level, &taps).expect("its memory");
            let Some(windowed) = windowed else {
                assert!(
                    count < 4 || level.name() == "portable",
                    "{} and {count} inputs",
                    level.name()
                );
                continue;
            };
            let in_turn: Vec<f64> = (0..count).map(|age| taps[(count - 1).abs_diff(2 * age)]).collect();
            for outputs in 1..=140 {
                let what = format!("{} with {count} inputs, {outputs} outputs", level.name());
                let mut out = vec![0.0; outputs];
                windowed.down(&inputs, &middle, &mut out);
                let mut plain = sums(&in_turn, &inputs, STRIDE, outputs);
                for (sum, &middle) in plain.iter_mut().zip(middle.iter().step_by(STRIDE)) {
                    *sum = taps[0].mul_add(middle, *sum);
                }
                assert!(same(&out, &plain), "down by {what}");
                let mut out = vec![0.0; 2 * outputs];
                windowed.up(&inputs, &middle, &mut out);
                let sums = sums(&in_turn, &inputs, 1, outputs);
                let plain: Vec<f64> = sums
                    .iter()
                    .zip(&middle)
                    .flat_map(|(&sum, &middle)| [2.0 * sum, middle])
                    .collect();
                assert!(same(&out, &plain), "up by {what}");
            }
        }
    }
}
