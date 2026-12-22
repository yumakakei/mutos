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
//! is one for each number of vectors, are compared with the plain sums for every one of them. The kernels of the
//! transforms give the bits of the portable form.
//!
//! Every kernel that runs here has to give its caller's registers back (`set::run`).

use super::{Cascade, Paths, Rows, Signals, Windowed};
use crate::fft::{ComplexFft, RealFft};
use crate::flush::{Flush, Nonfinite};
use crate::iir::{Section, Structure};
use crate::level::Level;
use crate::scratch::Scratch;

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

/// Checks the kernels for W signals of cascades of every number of sections, at most `most` of them side by side, in a
/// structure at a level that has them.
fn take_several<const W: usize>(level: Level, structure: Structure, most: usize) {
    // All sections of the second order, and some of the first, whose second state stays 0.
    for (count, some) in (1..=17).flat_map(|count| [(count, false), (count, true)]) {
        let sections = (0..count).map(|index| section(if some { index } else { 3 * index }));
        let coefficients: Vec<_> = sections.map(|section| structure.coefficients(&section)).collect();
        let what = format!(
            "{structure:?} of {count} sections, at most {most} side by side, for {W} signals at {}",
            level.name()
        );
        let Some(kernels) = Signals::new(level, structure, W, most, &coefficients).expect("a layout") else {
            assert!(level.set().signals(structure, W, count).is_none(), "{what}: no kernels");
            continue;
        };
        assert!(
            (0..kernels.groups()).all(|group| kernels.sections(group).len() <= most),
            "{what}"
        );
        // One section of two signals takes less time one after another in blocks of so few samples.
        assert!(
            most > 4 || count == 1 || kernels.serves(16),
            "{what}: blocks of 16 samples"
        );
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
                for most in [Signals::SECTIONS, 4] {
                    match signals {
                        _ if !there => {}
                        2 => take_several::<2>(level, structure, most),
                        _ => take_several::<4>(level, structure, most),
                    }
                }
            }
        }
    }
}

/// The most signals that this level's kernels run side by side.
fn widest(level: Level) -> usize {
    match level.name() {
        "avx512" | "avx512-intel" | "avx512-halves" | "avx512vl" | "avx2" | "avx2-zen3" => 4,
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

/// The outputs of each signal that stand, and its next states.
type Made = Vec<Option<(Vec<f64>, Vec<[f64; 2]>)>>;

/// W signals through both paths of a stage, decimating or interpolating, from these states, of a signal that has any. The
/// first input of each two of a decimating stage is `pending` or not.
fn through<const W: usize>(
    kernels: &Paths,
    down: Option<bool>,
    states: &[Option<Vec<[f64; 2]>>],
    pairs: &[Vec<[f64; 2]>],
) -> Option<Made> {
    let mut nexts: Vec<Vec<[f64; 2]>> = states
        .iter()
        .map(|now| vec![[1.0; 2]; now.as_ref().map_or(0, Vec::len)])
        .collect();
    let mut held = states.iter().zip(&mut nexts);
    let mut rows: [Option<Rows<'_>>; W] = core::array::from_fn(|_| {
        let (now, next) = held.next().expect("the states of a signal");
        now.as_deref().map(|now| Rows { now, next })
    });
    let count = pairs[0].len();
    let mut out = vec![vec![1.0; if down.is_some() { count } else { 2 * count }]; W];
    let mut given = out.iter_mut().map(Vec::as_mut_slice);
    let mut outputs: [&mut [f64]; W] = core::array::from_fn(|_| given.next().expect("the outputs of a signal"));
    let stands = if let Some(pending) = down {
        let from = usize::from(pending);
        let inputs: [&[f64]; W] = core::array::from_fn(|w| &pairs[w].as_flattened()[from..]);
        let pending = pending.then(|| core::array::from_fn(|w| pairs[w][0][0]));
        let mut rooms = [const { Scratch::<600>::new() }; W];
        let rooms = rooms.each_mut().map(Scratch::room);
        kernels.down(&mut rows, pending, &inputs, rooms, &mut outputs, USUAL)?
    } else {
        // Both paths take each input.
        let single = |pairs: &Vec<[f64; 2]>| pairs.iter().map(|pair| pair[0]).collect::<Vec<_>>();
        let singles: Vec<Vec<f64>> = pairs.iter().map(single).collect();
        let inputs: [&[f64]; W] = core::array::from_fn(|w| singles[w].as_slice());
        let mut outputs = outputs.map(|outputs| outputs.as_chunks_mut().0);
        kernels.up(&mut rows, &inputs, &mut outputs, USUAL)?
    };
    let each = out.into_iter().zip(nexts).zip(stands);
    Some(each.map(|(made, stands)| stands.then_some(made)).collect())
}

/// Checks the kernels of the paths for W signals at a level that has them, for as many sections as three passes take.
fn take_paths<const W: usize>(level: Level) {
    let ways = [Some(true), Some(false), None];
    for (count, down) in (1..=26_u32).flat_map(|count| ways.map(|down| (count, down))) {
        let coefficients: Vec<f64> = (1..=count).map(|c| f64::from(c) / f64::from(count + 1)).collect();
        let what = format!("{count} sections of {W} signals, down {down:?}, at {}", level.name());
        let kernels = Paths::new(level, &coefficients).expect("a layout").expect("kernels");
        let first = usize::from(down.is_some());
        let rest = vec![[0.0; 2]; coefficients.len().div_ceil(2) + 1];
        let mut rows = vec![Some(rest.clone()); W];
        let mut states = vec![vec![[0.0; 2]; coefficients.len()]; W];
        // The plain states of the sections in turn, those of path 0 in even places, as rows.
        let as_rows = |states: &[[f64; 2]]| {
            let mut rows = rest.clone();
            for (index, &[x1, y1]) in states.iter().enumerate() {
                let (level, lane) = (index / 2, (index % 2) ^ first);
                (rows[level][lane], rows[level + 1][lane]) = (x1, y1);
            }
            rows
        };
        let input = |length: usize| -> Vec<Vec<[f64; 2]>> {
            let noise = noise(2 * length + 10 * W);
            let signal = |w: usize| {
                let mut pairs = noise[10 * w..][..2 * length].as_chunks::<2>().0.to_vec();
                if down.is_none() {
                    for pair in &mut pairs {
                        pair[1] = pair[0];
                    }
                }
                pairs
            };
            (0..W).map(signal).collect()
        };
        for length in [6, 7, 25, 63, 256] {
            let pairs = input(length);
            let made = through::<W>(&kernels, down, &rows, &pairs).expect("a kernel");
            for (w, (made, mut wanted)) in made.into_iter().zip(pairs).enumerate() {
                plain(&coefficients, first, &mut states[w], &mut wanted);
                let (made, next) = made.expect("outputs");
                let wanted: Vec<f64> = if down.is_some() {
                    wanted.iter().map(|&[a, b]| 0.5_f64.mul_add(b, 0.5 * a)).collect()
                } else {
                    wanted.into_flattened()
                };
                assert!(made == wanted, "{what}: signal {w} over {length} pairs");
                assert!(
                    next == as_rows(&states[w]),
                    "{what}: the states of signal {w} after {length}"
                );
                rows[w] = Some(next);
            }
        }
        // Silence from rest, beside noise.
        let mut pairs = input(100);
        pairs[W - 1].fill([0.0; 2]);
        let made = through::<W>(&kernels, down, &vec![Some(rest.clone()); W], &pairs).expect("a kernel");
        assert!(made.iter().all(Option::is_some), "{what} beside silence");
        let (silence, next) = made[W - 1].as_ref().expect("outputs");
        assert!(
            silence.iter().chain(next.as_flattened()).all(|&x| x == 0.0),
            "{what}: silence"
        );
        // A state below the threshold, one that is no number, and a signal that has no states for the kernels, beside others,
        // which go on.
        let pairs = input(100);
        for value in [Some(1e-200), Some(f64::NAN), None] {
            let mut held = rows.clone();
            if let (Some(value), Some(rows)) = (value, &mut held[W - 1]) {
                rows[1][first] = value;
            } else {
                held[W - 1] = None;
            }
            let made = through::<W>(&kernels, down, &held, &pairs).expect("a kernel");
            let stands = made.iter().map(Option::is_some);
            assert!(
                stands.eq((0..W).map(|w| w != W - 1)),
                "{what} from a state of {value:?}"
            );
        }
        // Fewer pairs than the levels that lie a pair apart, or as many as go one after another.
        let made = through::<W>(&kernels, down, &rows, &input(1));
        assert!(count > 2 || made.is_some(), "{what} over one pair");
    }
}

#[test]
fn the_kernels_of_the_paths_take_noise_and_silence() {
    for level in Level::available() {
        let there = [1, 2, 4].map(|signals| level.set().paths(signals).is_some());
        let wanted = match level.name() {
            "portable" => [false; 3],
            "avx2" | "avx2-zen3" | "avx512vl" | "avx512-halves" => [true, true, false],
            "avx512" | "avx512-intel" => [true; 3],
            _ => [true, false, false],
        };
        assert_eq!(there, wanted, "one signal, two and four at {}", level.name());
        assert_eq!(
            Paths::new(level, &[0.5]).expect("a layout").is_some(),
            there[0],
            "a layout at {}",
            level.name()
        );
        if there[0] {
            take_paths::<1>(level);
        }
        if there[1] {
            take_paths::<2>(level);
        }
        if there[2] {
            take_paths::<4>(level);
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

#[test]
fn the_kernels_of_the_transforms_give_the_portable_bits() {
    // Through every radix that a kernel is for, and few enough butterflies that some run twice, also where a first stage is
    // taken only for 256 butterflies or more.
    for n in [
        16, 24, 32, 40, 48, 64, 72, 88, 96, 120, 128, 160, 240, 256, 480, 512, 1024, 1920, 2048, 2160,
    ] {
        let (mut complex, mut real) = (
            ComplexFft::new(n).expect("a plan"),
            RealFft::new(2 * n).expect("a plan"),
        );
        let input = noise(2 * n);
        let mut first = None;
        for level in Level::available() {
            (complex, real) = (complex.at(level), real.at(level));
            let mut scratch = vec![0.0; complex.scratch_length().max(real.scratch_length())];
            let mut made = input.clone();
            let (re, im) = made.split_at_mut(n);
            complex.forward(re, im, &mut scratch);
            let (mut re, mut im, mut back) = (vec![0.0; n + 1], vec![0.0; n + 1], vec![0.0; 2 * n]);
            real.forward(&input, &mut re, &mut im, &mut scratch);
            real.inverse(&re, &im, &mut back, &mut scratch);
            let made = [made, re, im, back].concat();
            let first = first.get_or_insert_with(|| made.clone());
            assert!(same(&made, first), "length {n} by {}", level.name());
        }
    }
}
