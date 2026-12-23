// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! That the kernels take what they are for: where they leave the samples to the portable form for nothing, the
//! results are as good and the time alone tells, so that the tests of the results do not. And that they
//! leave them where a rule for the states has work to do. The outputs and the states of the kernels, one for each number of
//! levels or of vectors, are held against exact ones in double-double, within what is far above their roundings and far below
//! what one wrong operation makes; the crate's integration tests measure their errors.
//!
//! Every kernel that runs here has to give its caller's registers back (`set::run`).

use super::{Cascade, Down, Paths, Rows, Signal, Signals, Small, Up, Windowed};
use crate::dd::DoubleDouble;
use crate::fft::{ComplexFft, RealFft};
use crate::flush::{Flush, Nonfinite};
use crate::iir::{COEFFICIENTS, Section, Structure};
use crate::level::Level;
use crate::scratch::{Room, Scratch};

const USUAL: Flush = Flush {
    below: f64::from_bits((1023 - 500) << 52),
    nonfinite: Nonfinite::Zero,
};

/// What the kernels gather of a state, whose high half they add the bias to, tells of one that is small, and of one that is
/// not finite where the threshold is at most 1; above that, nothing is taken as clear.
#[test]
fn what_is_gathered_tells_of_small_states_and_of_those_not_finite() {
    let half = |bits: u64| u32::try_from(bits >> 32).expect("a half");
    for threshold in [0.0, 1e-300, USUAL.below, 1e-9, 1.0, 1.0_f64.next_up(), 1.5, 2.0] {
        let small = Small::of(threshold).expect("a threshold that the kernels take");
        let gathered = |state: f64| u64::from(half(state.to_bits()).wrapping_add(half(small.bias())));
        for sign in [1.0, -1.0] {
            for state in [f64::INFINITY, f64::NAN, f64::from_bits(0x7FF0_0000_0000_0001)] {
                let told = gathered(state.copysign(sign));
                assert!(
                    !small.clears(told) && !small.clears(told << 32),
                    "{state} at {threshold:e}"
                );
            }
            for state in [0.0, 5e-324, threshold / 2.0, threshold.next_down()] {
                let told = gathered(state.copysign(sign));
                assert!(threshold == 0.0 || small.tells(told), "{state:e} at {threshold:e}");
                assert!(
                    !small.clears(told) && !small.clears(told << 32),
                    "{state:e} at {threshold:e}"
                );
            }
            for state in [2.0 * threshold.max(1e-150), 1.0 + 2.0 * threshold, 1e12] {
                let told = gathered(state * sign);
                assert!(!small.tells(told), "{state:e} at {threshold:e}");
                assert_eq!(small.clears(told), threshold <= 1.0, "{state:e} at {threshold:e}");
            }
        }
    }
}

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

/// The coefficients of `count` sections, of the second order alone or some of the first, and what scales the inputs, by which
/// the states of section `index` alone are small, where they begin at 0 and those of all others at 1: those of the
/// state-variable structure take what comes to a section as it is, and those of the others what its numerator makes
/// of it.
fn small_in_one(structure: Structure, count: usize, some: bool, index: usize) -> (Vec<[f64; COEFFICIENTS]>, f64) {
    const TINY: f64 = 1e-200;
    let tiny = if structure == Structure::StateVariable {
        index.checked_sub(1)
    } else {
        Some(index)
    };
    let coefficients = (0..count).map(|place| {
        let section = section(if some { place } else { 3 * place });
        let scale = if tiny == Some(place) { TINY } else { 1.0 };
        structure.coefficients(&Section {
            b0: scale * section.b0,
            b1: scale * section.b1,
            b2: scale * section.b2,
            ..section
        })
    });
    (coefficients.collect(), if tiny.is_none() { TINY } else { 1.0 })
}

/// A section's states of 1, of which direct form I has four and the other structures two, with zeros after them; but the
/// first of those that the rules concern is `first`.
fn ones(structure: Structure, first: f64) -> [f64; 4] {
    if structure == Structure::DirectI {
        [1.0, 1.0, first, 1.0]
    } else {
        [first, 1.0, 0.0, 0.0]
    }
}

/// Whether these states are those `before`, which nothing has written to, NaNs among them.
fn untouched(states: &[[f64; 4]], before: &[[f64; 4]]) -> bool {
    let bits = |states: &[[f64; 4]]| states.as_flattened().iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    bits(states) == bits(before)
}

/// Whether these numbers, which are made of some of the size of 1, lie within 2⁻⁴⁰ of the exact ones.
fn near<'a>(made: impl IntoIterator<Item = &'a f64>, exact: impl IntoIterator<Item = DoubleDouble>) -> bool {
    let near = |&made: &f64, exact: DoubleDouble| (DoubleDouble::from_f64(made) - exact).hi.abs() <= 2.0_f64.powi(-40);
    let (mut made, mut exact) = (made.into_iter(), exact.into_iter());
    loop {
        match (made.next(), exact.next()) {
            (None, None) => return true,
            (Some(made), Some(exact)) if near(made, exact) => {}
            _ => return false,
        }
    }
}

/// The outputs of a cascade's groups one after another, and which of them the kernels took.
fn cascade(kernels: &Cascade, states: &mut [[f64; 4]], inputs: &[f64], flush: Flush) -> (Vec<f64>, Vec<bool>) {
    let mut signal = inputs.to_vec();
    let run = |group: usize| {
        let mut out = vec![0.0; signal.len()];
        let states = &mut states[kernels.sections(group)];
        let taken = kernels.run(group, states, &signal, Room::over(&mut out), flush);
        signal = out;
        taken
    };
    let taken = (0..kernels.groups()).map(run).collect();
    (signal, taken)
}

/// Checks that the kernels for one signal leave the group of the one section whose states the rules concern as it was, and
/// take the others.
fn leave_one(level: Level, structure: Structure, count: usize, some: bool, index: usize) {
    let what = format!("{structure:?} of {count} sections at {}, section {index}", level.name());
    let (small, scale) = small_in_one(structure, count, some, index);
    let usual: Vec<_> = (0..count)
        .map(|place| structure.coefficients(&section(if some { place } else { 3 * place })))
        .collect();
    let inputs = noise(64);
    let scaled: Vec<f64> = inputs.iter().map(|x| scale * x).collect();
    let keep = Flush {
        nonfinite: Nonfinite::Keep,
        ..USUAL
    };
    // Small states, also before one that is no number and is kept, and states that are not finite.
    let mut late = scaled.clone();
    late[60] = f64::NAN;
    for (coefficients, inputs, state, flush, others) in [
        (&small, &scaled, [0.0; 4], USUAL, true),
        (&small, &late, [0.0; 4], keep, false),
        (&usual, &inputs, ones(structure, f64::NAN), USUAL, true),
        (&usual, &inputs, ones(structure, f64::NEG_INFINITY), USUAL, true),
    ] {
        let kernels = Cascade::new(level, structure, coefficients)
            .expect("a layout")
            .expect("kernels");
        let mut states = vec![ones(structure, 1.0); count];
        states[index] = state;
        let before = states.clone();
        let (_, taken) = cascade(&kernels, &mut states, inputs, flush);
        for (group, taken) in taken.into_iter().enumerate() {
            let sections = kernels.sections(group);
            if sections.contains(&index) {
                assert!(!taken, "{what} from {state:?} under {flush:?}");
                assert!(
                    untouched(&states[sections.clone()], &before[sections]),
                    "{what}: states left as they were"
                );
            } else if others && sections.end <= index {
                assert_eq!(taken, kernels.kernel(group, 64).is_some(), "{what}: group {group}");
            }
        }
    }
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
                // Only a section alone may have none.
                let mut groups = 0..kernels.groups();
                assert!(
                    groups.all(|group| kernels.kernel(group, 64).is_some() || kernels.sections(group).len() == 1),
                    "{what}: no kernel for 64 samples"
                );
                let wanted = |samples| {
                    (0..kernels.groups())
                        .map(|group| kernels.kernel(group, samples).is_some())
                        .collect::<Vec<bool>>()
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
                for index in 0..count {
                    // A small state that gives none: the rules look at those after each sample.
                    let mut states = vec![ones(structure, 1.0); count];
                    states[index] = ones(structure, 1e-200);
                    let (_, taken) = cascade(&kernels, &mut states, &noise(64), USUAL);
                    assert_eq!(taken, wanted(64), "{what} from a small state of section {index}");
                    leave_one(level, structure, count, false, index);
                    leave_one(level, structure, count, true, index);
                }
            }
        }
    }
}

/// The groups of a cascade for W signals one after another, over their samples, and for each group which signals
/// stand.
fn several<const W: usize>(
    kernels: &Signals,
    states: &mut [Vec<[f64; 4]>],
    inputs: &[Vec<f64>],
    flush: Flush,
) -> Vec<[bool; W]> {
    let steps = inputs[0].len();
    let mut samples = inputs.to_vec();
    let mut stands = Vec::new();
    for group in 0..kernels.groups() {
        let mut out = vec![vec![0.0; steps]; W];
        let sections = kernels.sections(group);
        let mut states = states.iter_mut();
        let mut each = samples.iter().zip(&mut out);
        let taken = kernels.run::<W>(group, steps, flush, || {
            let (inputs, outputs) = each.next().expect("no more signals than there are");
            Signal {
                states: &mut states.next().expect("no more signals than there are")[sections.clone()],
                inputs,
                outputs: Room::over(outputs),
            }
        });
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
        assert!(most > 4 || kernels.fewest() <= 16, "{what}: blocks of 16 samples");
        let all = vec![[true; W]; kernels.groups()];
        let noise: Vec<Vec<f64>> = (0..W).map(|w| noise(600)[w..].to_vec()).collect();
        let first = |length: usize| noise.iter().map(|noise| noise[..length].to_vec()).collect::<Vec<_>>();
        let silence = vec![vec![0.0; 64]; W];
        // From rest, on, and into silence, whose first samples find states that are not small.
        let rest = vec![vec![[0.0; 4]; count]; W];
        let mut states = rest.clone();
        for inputs in [&first(64), &first(511), &silence] {
            let taken = several::<W>(&kernels, &mut states, inputs, USUAL);
            assert_eq!(taken, all, "{what} on {} samples", inputs[0].len());
        }
        // Silence from rest, of all signals and of one beside others.
        let mut states = rest.clone();
        assert_eq!(
            several::<W>(&kernels, &mut states, &silence, USUAL),
            all,
            "{what} on silence"
        );
        assert_eq!(states, rest, "{what} at rest");
        let mut beside = first(64);
        beside[1].fill(0.0);
        assert_eq!(
            several::<W>(&kernels, &mut states, &beside, USUAL),
            all,
            "{what} beside silence"
        );
        for index in 0..count {
            // A small state that gives none: the rules look at those after each sample.
            let mut states = vec![vec![ones(structure, 1.0); count]; W];
            states[W - 1][index] = ones(structure, 1e-200);
            let taken = several::<W>(&kernels, &mut states, &first(64), USUAL);
            assert_eq!(taken, all, "{what} from a small state of section {index}");
            for w in 0..W {
                leave_one_of::<W>((level, structure, most), count, some, (w, index));
            }
        }
    }
}

/// Checks that the kernels for W signals leave the states that a group has of the one signal of which the rules concern
/// those of a section, and take the other signals.
fn leave_one_of<const W: usize>(
    (level, structure, most): (Level, Structure, usize),
    count: usize,
    some: bool,
    (signal, index): (usize, usize),
) {
    let what = format!(
        "{structure:?} of {count} sections, at most {most} side by side, for {W} signals at {}, section {index} of \
         signal {signal}",
        level.name()
    );
    let (small, scale) = small_in_one(structure, count, some, index);
    let usual: Vec<_> = (0..count)
        .map(|place| structure.coefficients(&section(if some { place } else { 3 * place })))
        .collect();
    let noise = noise(64 + W);
    let inputs = |scale: f64| {
        (0..W)
            .map(|w| {
                let scale = if w == signal { scale } else { 1.0 };
                noise[w..][..64].iter().map(|x| scale * x).collect()
            })
            .collect::<Vec<Vec<f64>>>()
    };
    let mut late = inputs(scale);
    late[signal][60] = f64::NAN;
    let keep = Flush {
        nonfinite: Nonfinite::Keep,
        ..USUAL
    };
    for (coefficients, inputs, state, flush) in [
        (&small, &inputs(scale), [0.0; 4], USUAL),
        (&small, &late, [0.0; 4], keep),
        (&usual, &inputs(1.0), ones(structure, f64::NAN), USUAL),
        (&usual, &inputs(1.0), ones(structure, f64::INFINITY), USUAL),
    ] {
        let kernels = Signals::new(level, structure, W, most, coefficients)
            .expect("a layout")
            .expect("kernels");
        let mut states = vec![vec![ones(structure, 1.0); count]; W];
        states[signal][index] = state;
        let before = states[signal].clone();
        let taken = several::<W>(&kernels, &mut states, inputs, flush);
        for (group, taken) in taken.into_iter().enumerate() {
            let sections = kernels.sections(group);
            for (w, taken) in taken.into_iter().enumerate().filter(|&(w, _)| w != signal) {
                assert!(taken, "{what} from {state:?} under {flush:?}: signal {w}");
            }
            if sections.contains(&index) {
                assert!(!taken[signal], "{what} from {state:?} under {flush:?}");
                assert!(
                    untouched(&states[signal][sections.clone()], &before[sections]),
                    "{what}: states left as they were"
                );
            } else if sections.end <= index && flush == USUAL {
                assert!(taken[signal], "{what} from {state:?} under {flush:?}: group {group}");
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

/// Both paths over the pairs by one section after another, the first lane's path `first`, in double-double.
fn exactly(coefficients: &[f64], first: usize, states: &mut [[DoubleDouble; 2]], pairs: &mut [[DoubleDouble; 2]]) {
    for (index, (&a, [x1, y1])) in coefficients.iter().zip(states).enumerate() {
        for pair in &mut *pairs {
            let x = pair[(index % 2) ^ first];
            let y = (x - *y1).mul_f64(a) + *x1;
            (*x1, *y1, pair[(index % 2) ^ first]) = (x, y, y);
        }
    }
}

/// Pairs of numbers in double-double.
fn wide(pairs: &[[f64; 2]]) -> Vec<[DoubleDouble; 2]> {
    pairs.iter().map(|pair| pair.map(DoubleDouble::from_f64)).collect()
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
    flush: Flush,
) -> Option<Made> {
    let mut nexts: Vec<Vec<[f64; 2]>> = states
        .iter()
        .map(|now| vec![[1.0; 2]; now.as_ref().map_or(0, Vec::len)])
        .collect();
    let count = pairs[0].len();
    let mut out = vec![vec![1.0; if down.is_some() { count } else { 2 * count }]; W];
    let mut rooms = [const { Scratch::<600>::new() }; W];
    // Both paths of an interpolating stage take each input.
    let singles: Vec<Vec<f64>> = pairs
        .iter()
        .map(|pairs| pairs.iter().map(|pair| pair[0]).collect())
        .collect();
    let mut each = states
        .iter()
        .zip(&mut nexts)
        .zip(out.iter_mut().zip(&mut rooms))
        .enumerate();
    let mut signal = || {
        let (w, ((now, next), (outputs, room))) = each.next().expect("no more signals than there are");
        let states = now.as_deref().map(|now| Rows { now, next });
        (w, states, Room::over(outputs), room.room())
    };
    let stands = if let Some(pending) = down {
        kernels.down::<W>(count, flush, || {
            let (w, states, outputs, room) = signal();
            Down {
                states,
                pending: pending.then(|| pairs[w][0][0]),
                inputs: &pairs[w].as_flattened()[usize::from(pending)..],
                pairs: room,
                outputs,
            }
        })?
    } else {
        kernels.up::<W>(count, flush, || {
            let (w, states, outputs, _) = signal();
            Up {
                states,
                inputs: &singles[w],
                outputs,
            }
        })?
    };
    let each = out.into_iter().zip(nexts).zip(stands);
    Some(each.map(|(made, stands)| stands.then_some(made)).collect())
}

/// The rows of the states of `count` sections, the first lane's path `first`, with 0 where path 1 has no section, by whose
/// number nothing goes.
fn of_sections(count: usize, first: usize, rows: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut rows = rows.to_vec();
    if count % 2 == 1 {
        rows[count.div_ceil(2)][first ^ 1] = 0.0;
    }
    if count == 1 {
        rows[0][first ^ 1] = 0.0;
    }
    rows
}

/// Whether rows are near the exact states of the sections in turn, those of path 0 in even places, the first lane's path being
/// `first`.
fn rows_are(first: usize, rows: &[[f64; 2]], states: &[[DoubleDouble; 2]]) -> bool {
    let mut wanted = wide(&vec![[0.0; 2]; rows.len()]);
    for (index, &[x1, y1]) in states.iter().enumerate() {
        let (level, lane) = (index / 2, (index % 2) ^ first);
        (wanted[level][lane], wanted[level + 1][lane]) = (x1, y1);
    }
    let own = of_sections(states.len(), first, rows);
    near(own.as_flattened(), wanted.into_iter().flatten())
}

/// Noise of so many signals in pairs, both numbers of one the same or not.
fn in_pairs(signals: usize, length: usize, same: bool) -> Vec<Vec<[f64; 2]>> {
    let noise = noise(2 * length + 10 * signals);
    let signal = |w: usize| {
        let mut pairs = noise[10 * w..][..2 * length].as_chunks::<2>().0.to_vec();
        if same {
            for pair in &mut pairs {
                pair[1] = pair[0];
            }
        }
        pairs
    };
    (0..signals).map(signal).collect()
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
        let mut states = vec![wide(&vec![[0.0; 2]; coefficients.len()]); W];
        let rows_are = |rows: &[[f64; 2]], states: &[[DoubleDouble; 2]]| rows_are(first, rows, states);
        let input = |length: usize| in_pairs(W, length, down.is_none());
        for length in [6, 7, 25, 63, 256] {
            let pairs = input(length);
            let made = through::<W>(&kernels, down, &rows, &pairs, USUAL).expect("a kernel");
            for (w, (made, pairs)) in made.into_iter().zip(pairs).enumerate() {
                let mut wanted = wide(&pairs);
                exactly(&coefficients, first, &mut states[w], &mut wanted);
                let (made, next) = made.expect("outputs");
                let wanted: Vec<DoubleDouble> = if down.is_some() {
                    wanted.iter().map(|&[a, b]| (a + b).scaled(-1)).collect()
                } else {
                    wanted.into_flattened()
                };
                assert!(near(&made, wanted), "{what}: signal {w} over {length} pairs");
                assert!(
                    rows_are(&next, &states[w]),
                    "{what}: the states of signal {w} after {length}"
                );
                rows[w] = Some(next);
            }
        }
        // Silence from rest, beside noise.
        let mut pairs = input(100);
        pairs[W - 1].fill([0.0; 2]);
        let made = through::<W>(&kernels, down, &vec![Some(rest.clone()); W], &pairs, USUAL).expect("a kernel");
        assert!(made.iter().all(Option::is_some), "{what} beside silence");
        let (silence, next) = made[W - 1].as_ref().expect("outputs");
        assert!(
            silence.iter().chain(next.as_flattened()).all(|&x| x == 0.0),
            "{what}: silence"
        );
        // No silence: states that decay below the threshold in it, and a first input alone, before a decimator's block or in it.
        let mut held = vec![Some(rest.clone()); W];
        held[W - 1] = Some(vec![[2.0 * USUAL.below; 2]; rest.len()]);
        let made = through::<W>(&kernels, down, &held, &pairs, USUAL).expect("a kernel");
        assert!(made[W - 1].is_none(), "{what} from states to silence");
        pairs[W - 1][0] = [2.0 * USUAL.below, 0.0];
        let made = through::<W>(&kernels, down, &vec![Some(rest.clone()); W], &pairs, USUAL).expect("a kernel");
        assert!(made[W - 1].is_none(), "{what} from one input to silence");
        // An output below the threshold, states that are not finite, and a signal that has no states for the kernels, beside
        // others, which go on. The first section's output is of the size of its state where its input is 0.
        let mut small = input(100);
        small[W - 1][0] = [0.0; 2];
        let pairs = input(100);
        for (value, pairs) in [
            (Some(1e-200), &small),
            (Some(f64::NAN), &pairs),
            (Some(f64::INFINITY), &pairs),
            (None, &pairs),
        ] {
            let mut held = rows.clone();
            if let (Some(value), Some(rows)) = (value, &mut held[W - 1]) {
                (rows[0], rows[1][first]) = ([0.0; 2], value);
            } else {
                held[W - 1] = None;
            }
            let made = through::<W>(&kernels, down, &held, pairs, USUAL).expect("a kernel");
            let stands = made.iter().map(Option::is_some);
            assert!(
                stands.eq((0..W).map(|w| w != W - 1)),
                "{what} from a state of {value:?}"
            );
        }
        // A small output, and later one that is no number, where such states are kept.
        let mut held = rows.clone();
        let before = held[W - 1].as_mut().expect("states");
        (before[0], before[1][first]) = ([0.0; 2], 1e-200);
        small[W - 1][90] = [f64::NAN; 2];
        let keep = Flush {
            nonfinite: Nonfinite::Keep,
            ..USUAL
        };
        let made = through::<W>(&kernels, down, &held, &small, keep).expect("a kernel");
        assert!(made[W - 1].is_none(), "{what} from a small state to no number");
        // A small state whose outputs are not small: the rules look at outputs alone.
        let mut held = rows.clone();
        let before = held[W - 1].as_mut().expect("states");
        before[1][first] = 1e-200;
        let of = |index: usize| [index / 2, index / 2 + 1].map(|row| before[row][(index % 2) ^ first]);
        let mut after = wide(&(0..coefficients.len()).map(of).collect::<Vec<_>>());
        exactly(&coefficients, first, &mut after, &mut wide(&pairs[W - 1]));
        let made = through::<W>(&kernels, down, &held, &pairs, USUAL).expect("a kernel");
        let (_, next) = made[W - 1].as_ref().expect("outputs");
        assert!(rows_are(next, &after), "{what} from a small state");
        // Fewer pairs than the levels that lie a pair apart, or as many as go one after another.
        let made = through::<W>(&kernels, down, &rows, &input(1), USUAL);
        assert!(count > 2 || made.is_some(), "{what} over one pair");
    }
}

#[test]
fn the_kernels_of_the_paths_take_noise_and_silence() {
    for level in Level::available() {
        let of = |levels: usize| [1, 2, 4].map(|signals| level.set().paths(signals, levels).is_some());
        let there = of(1);
        assert!(
            (2..=20).all(|levels| of(levels) == there),
            "for stages of any levels at {}",
            level.name()
        );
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

/// The exact sums of a windowed stage without its middle input, `taps` being those of the inputs from the oldest on, whose
/// inputs begin `stride` numbers after those of the output before and lie as far apart.
fn sums(taps: &[f64], inputs: &[f64], stride: usize, count: usize) -> Vec<DoubleDouble> {
    (0..count)
        .map(|output| {
            let inputs = inputs[stride * output..].iter().step_by(stride);
            taps.iter()
                .zip(inputs)
                .fold(DoubleDouble::from_f64(0.0), |sum, (&tap, &input)| {
                    sum + DoubleDouble::from_f64(input).mul_f64(tap)
                })
        })
        .collect()
}

/// Whether these outputs lie near the exact ones ([`near`]), and are not finite where those are not.
fn near_or_not_finite(made: &[f64], exact: &[DoubleDouble]) -> bool {
    let holds = |(made, exact): (&f64, &DoubleDouble)| {
        if exact.hi.is_finite() {
            near([made], [*exact])
        } else {
            !made.is_finite()
        }
    };
    made.len() == exact.len() && made.iter().zip(exact).all(holds)
}

#[test]
fn the_kernels_of_the_windowed_stages_give_the_sums_of_their_inputs() {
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
                    count < 6 || level.name() == "portable",
                    "{} and {count} inputs",
                    level.name()
                );
                continue;
            };
            let in_turn: Vec<f64> = (0..count).map(|age| taps[(count - 1).abs_diff(2 * age)]).collect();
            for outputs in 1..=140 {
                let what = format!("{} with {count} inputs, {outputs} outputs", level.name());
                let mut out = vec![0.0; outputs];
                windowed.down(&inputs, &middle, Room::over(&mut out));
                let mut exact = sums(&in_turn, &inputs, STRIDE, outputs);
                for (sum, &middle) in exact.iter_mut().zip(middle.iter().step_by(STRIDE)) {
                    *sum = *sum + DoubleDouble::from_f64(middle).mul_f64(taps[0]);
                }
                assert!(near_or_not_finite(&out, &exact), "down by {what}");
                let mut out = vec![0.0; 2 * outputs];
                windowed.up(&inputs, &middle, Room::over(&mut out));
                let sums = sums(&in_turn, &inputs, 1, outputs);
                let exact: Vec<DoubleDouble> = sums
                    .iter()
                    .zip(&middle)
                    .flat_map(|(&sum, &middle)| [sum.scaled(1), DoubleDouble::from_f64(middle)])
                    .collect();
                assert!(near_or_not_finite(&out, &exact), "up by {what}");
            }
        }
    }
}

#[test]
fn the_inverse_transforms_by_the_kernels_give_the_inputs_back() {
    // Through every radix that a kernel is for, and few enough butterflies that some run twice, also where a first stage is
    // taken only for 256 butterflies or more. The inverse of a forward transform of n numbers is n times the input.
    for n in [
        16, 24, 32, 40, 48, 64, 72, 88, 96, 120, 128, 160, 240, 256, 480, 512, 1024, 1920, 2048, 2160,
    ] {
        let (mut complex, mut real) = (
            ComplexFft::new(n).expect("a plan"),
            RealFft::new(2 * n).expect("a plan"),
        );
        let input = noise(2 * n);
        let size = f64::from(u32::try_from(n).expect("a length"));
        for level in Level::available() {
            (complex, real) = (complex.at(level), real.at(level));
            let mut scratch = vec![0.0; complex.scratch_length().max(real.scratch_length())];
            let mut made = input.clone();
            let (re, im) = made.split_at_mut(n);
            complex.forward(re, im, &mut scratch);
            complex.inverse(re, im, &mut scratch);
            let (mut re, mut im, mut back) = (vec![0.0; n + 1], vec![0.0; n + 1], vec![0.0; 2 * n]);
            real.forward(&input, &mut re, &mut im, &mut scratch);
            real.inverse(&re, &im, &mut back, &mut scratch);
            for (made, times) in [(made, size), (back, 2.0 * size)] {
                let made: Vec<f64> = made.iter().map(|x| x / times).collect();
                let wanted = input.iter().map(|&x| DoubleDouble::from_f64(x));
                assert!(near(&made, wanted), "length {n} by {}", level.name());
            }
        }
    }
}
