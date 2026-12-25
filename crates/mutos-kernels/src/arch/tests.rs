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

use super::{Choice, Down, Paths, Rows, Up, Windowed};
use crate::fft::{ComplexFft, RealFft};
use crate::flush::{Flush, Nonfinite};
use crate::level::Level;
use crate::scratch::{Room, Scratch};
use mutos_math::dd::DoubleDouble;

const USUAL: Flush = Flush {
    below: f64::from_bits((1023 - 500) << 52),
    nonfinite: Nonfinite::Zero,
};

/// Noise of magnitudes from 1 to 2.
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
    states: &[Vec<[f64; 2]>],
    pairs: &[Vec<[f64; 2]>],
    flush: Flush,
) -> Option<Made> {
    let mut nexts: Vec<Vec<[f64; 2]>> = states.iter().map(|now| vec![[1.0; 2]; now.len()]).collect();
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
        (w, Rows { now, next }, Room::over(outputs), room.room())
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
        let mut rows = vec![rest.clone(); W];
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
                rows[w] = next;
            }
        }
        // Silence from rest, beside noise.
        let mut pairs = input(100);
        pairs[W - 1].fill([0.0; 2]);
        let made = through::<W>(&kernels, down, &vec![rest.clone(); W], &pairs, USUAL).expect("a kernel");
        assert!(made.iter().all(Option::is_some), "{what} beside silence");
        let (silence, next) = made[W - 1].as_ref().expect("outputs");
        assert!(
            silence.iter().chain(next.as_flattened()).all(|&x| x == 0.0),
            "{what}: silence"
        );
        // States that are not finite, beside others, which go on.
        let pairs = input(100);
        for value in [f64::NAN, f64::INFINITY] {
            let mut held = rows.clone();
            (held[W - 1][0], held[W - 1][1][first]) = ([0.0; 2], value);
            let made = through::<W>(&kernels, down, &held, &pairs, USUAL).expect("a kernel");
            let stands = made.iter().map(Option::is_some);
            assert!(
                stands.eq((0..W).map(|w| w != W - 1)),
                "{what} from a state of {value:?}"
            );
        }
        // An input that is no number late in the samples, where such states are set to 0, and where they are kept.
        let mut late = input(100);
        late[W - 1][90] = [f64::NAN; 2];
        let made = through::<W>(&kernels, down, &rows, &late, USUAL).expect("a kernel");
        assert!(made[W - 1].is_none(), "{what} with an input that is no number");
        let keep = Flush {
            nonfinite: Nonfinite::Keep,
            ..USUAL
        };
        let made = through::<W>(&kernels, down, &rows, &late, keep).expect("a kernel");
        let (kept, _) = made[W - 1].as_ref().expect("outputs");
        // A path without a section is a delay, and holds nothing back.
        let from = kept.len() * 9 / 10;
        assert!(
            kept[..from].iter().all(|y| y.is_finite()) && (count == 1 || kept[from..].iter().all(|y| y.is_nan())),
            "{what} with an input that is no number, which its states keep"
        );
        // Fewer pairs than the levels that lie a pair apart, or as many as go one after another.
        let made = through::<W>(&kernels, down, &rows, &input(1), USUAL);
        assert!(count > 2 || made.is_some(), "{what} over one pair");
    }
}

#[test]
fn the_kernels_of_the_paths_take_noise_and_silence() {
    for level in Level::available() {
        let there = [1, 2, 4].map(|signals| level.set().paths(signals).is_some());
        let wanted = match level.name() {
            "portable" => [false; 3],
            "avx512" | "avx512-intel" => [true; 3],
            _ => [true, true, false],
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
        // From the fewest inputs, fewer than a vector has lanes, to more than the groups of vectors run ahead of each other: even
        // numbers of them, as a halfband has, and odd ones, as the even taps of an edge.
        for count in (1..=20).chain([30, 31, 32, 33, 34, 48, 49, 80, 81]) {
            let taps = noise(count);
            let windowed = Windowed::new(level, &taps).expect("its memory");
            let Some(windowed) = windowed else {
                let without = match level.name() {
                    "portable" => true,
                    "neon" => count < 4,
                    _ => count < 6,
                };
                assert!(without, "{} and {count} inputs", level.name());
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
