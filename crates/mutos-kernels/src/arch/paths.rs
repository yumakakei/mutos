// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The two allpass paths of the elliptic halfband stages by the kernels, for one signal or several side by side.

use std::collections::TryReserveError;
use std::mem::{MaybeUninit, offset_of};
use std::ops::Range;

use super::Small;
use super::set::{Kernel, run};
use crate::aligned::Table;
use crate::flush::Flush;
use crate::level::Level;

/// The most levels that a kernel takes a pair of samples through, each a section of each path.
pub const LEVELS: usize = 6;

/// The most signals that a kernel runs side by side, of each of which a row has a pair of numbers, one a path.
const MOST: usize = 4;

/// What a kernel goes by, and where it keeps the states.
#[repr(C, align(64))]
pub struct Call {
    /// The first signal's samples.
    inputs: *const f64,
    outputs: *mut f64,
    /// A row a level.
    coefficients: *const [[f64; 2]; MOST],
    /// Of the steps in which all levels run, how many run alone, and how many rounds come after them, each of as many
    /// as bring every register back to its role.
    ones: usize,
    rounds: usize,
    /// How many bytes the samples of the second signal, the third and the fourth lie from the first's.
    inputs_beside: [isize; 3],
    outputs_beside: [isize; 3],
    /// The registers of its caller that a kernel takes.
    saved: [u64; 5],
    /// [`Small::bias`], in every half, or +∞ for the kernels that take least magnitudes.
    bias: [[u64; 2]; MOST],
    /// What tells of small outputs of any level.
    told: [[u64; 2]; MOST],
    /// The first pair of inputs, where they come as pairs.
    first: [[f64; 2]; MOST],
    /// The first level's last inputs, then each level's last outputs, before the samples and after.
    states: [[[f64; 2]; MOST]; LEVELS + 1],
}

const _: () = assert!(
    offset_of!(Call, inputs_beside) == 40
        && offset_of!(Call, outputs_beside) == 64
        && offset_of!(Call, saved) == 88
        && offset_of!(Call, bias) == 128
        && offset_of!(Call, told) == 192
        && offset_of!(Call, first) == 256
        && offset_of!(Call, states) == 320,
    "the places that the kernels know"
);

/// The kernels for one number of signals: for one level, two and so on, and by the lane of each pair that has no section
/// in the last level.
#[derive(Debug)]
pub struct Kernels {
    /// Those whose inputs come as pairs: of which no lane lacks a section, lane 0 or lane 1.
    pub pairs: [[Kernel<Call>; LEVELS]; 3],
    /// Those that take each input into both lanes: of which none lacks a section, or lane 1. Where there are none, the
    /// pairs are made first.
    pub singles: Option<[[Kernel<Call>; LEVELS]; 2]>,
    /// Whether each level is a pair behind the one before it. Else a pair goes through all of them before the next, in
    /// the place of the outputs.
    pub lags: bool,
    /// Whether they tell of small outputs by the least magnitudes, and not as [`Small`] does.
    pub least: bool,
}

/// What a kernel of the outputs of a decimating stage goes by.
#[repr(C)]
pub struct Halves {
    pairs: *const [f64; 2],
    outputs: *mut f64,
    count: usize,
    half: f64,
}

/// Which way a stage goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Decimating: the inputs are pairs, of a sample for path 1 and one for path 0.
    Down,
    /// Interpolating: both paths take each input, and the pairs of outputs are one of path 0 and one of path 1.
    Up,
}

impl Way {
    /// The path of lane 0.
    const fn first(self) -> usize {
        match self {
            Self::Down => 1,
            Self::Up => 0,
        }
    }
}

/// An elliptic stage's coefficients, laid out for the kernels of one level.
#[derive(Debug)]
pub struct Paths {
    level: Level,
    /// How many there are: path 0 has those of even place and path 1 those of odd place.
    count: usize,
    /// A row for each level, of as many as path 0 has sections, for each [`Way`].
    rows: [Table; 2],
    /// The levels of each pass, as few passes as may be, of as many levels each, but for one: found once, as it takes
    /// divisions, which each block would wait for.
    passes: Vec<Range<usize>>,
}

impl Paths {
    /// The layout of these coefficients for `level`; none where it has no kernels for them.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(level: Level, coefficients: &[f64]) -> Result<Option<Self>, TryReserveError> {
        if level.set().paths(1).is_none() || coefficients.is_empty() {
            return Ok(None);
        }
        let count = coefficients.len();
        let levels = count.div_ceil(2);
        let rows = |way: Way| {
            let row = move |step: usize| {
                (0..2 * MOST).map(move |lane| {
                    let place = 2 * step + (way.first() ^ (lane % 2));
                    coefficients.get(place).copied().unwrap_or(0.0)
                })
            };
            Table::new(levels * 2 * MOST, (0..levels).flat_map(row))
        };
        let mut passes = Vec::new();
        let turns = levels.div_ceil(LEVELS);
        passes.try_reserve_exact(turns)?;
        passes.extend((0..turns).map(|pass| levels * pass / turns..levels * (pass + 1) / turns));
        Ok(Some(Self {
            level,
            count,
            rows: [rows(Way::Down)?, rows(Way::Up)?],
            passes,
        }))
    }

    /// The most signals for which there are kernels side by side.
    pub fn most(&self) -> usize {
        let there = |signals: &usize| self.level.set().paths(*signals).is_some();
        [4, 2].into_iter().find(there).unwrap_or(1)
    }

    /// Both paths of a decimating stage for W signals, over pairs of inputs, each a sample for path 1 and the next one for
    /// path 0: a signal's samples in turn, which stay as they are, or those after its `pending` one. An output is
    /// half the sum of the paths' outputs ([`halves`]), for which there is room in `rooms`.
    ///
    /// They run without the rules. The result tells of each signal whether its outputs and its next states are to be used,
    /// which they are not where the rules had work to do on its states on the way, or have it at the beginning, or
    /// where it has no states. It is `None` where there are no kernels for so many signals or so few pairs.
    pub fn down<const W: usize>(
        &self,
        states: &mut [Option<Rows<'_>>; W],
        pending: Option<[f64; W]>,
        inputs: &[&[f64]; W],
        rooms: [&mut [MaybeUninit<f64>]; W],
        outputs: &mut [&mut [f64]; W],
        flush: Flush,
    ) -> Option<[bool; W]> {
        let count = outputs[0].len();
        let before = usize::from(pending.is_some());
        if count == 0 {
            return None;
        }
        assert!(
            (0..W).all(|w| {
                inputs[w].len() + before == 2 * count && outputs[w].len() == count && rooms[w].len() >= 2 * count
            }),
            "signals of one length, in whole pairs, and room for their outputs"
        );
        let first = core::array::from_fn(|w| match &pending {
            Some(pending) => [pending[w], inputs[w][0]],
            None => [inputs[w][0], inputs[w][1]],
        });
        // Where the pairs would begin, of which the first lies in the call.
        let from = inputs.map(|input| input.as_ptr().wrapping_sub(before));
        let to = rooms.map(|room| room.as_mut_ptr().cast::<[f64; 2]>());
        let quiet = |w: usize| pending.is_none_or(|pending| pending[w] == 0.0) && zeros(inputs[w]);
        // SAFETY: of each signal there are as many pairs of inputs from there on, but for the first, and room for as many of
        // outputs.
        let stands = unsafe { self.passes(Way::Down, states, from, &first, to, count, flush, quiet) }?;
        for w in 0..W {
            if stands[w] {
                let call = Halves {
                    pairs: to[w].cast_const(),
                    outputs: outputs[w].as_mut_ptr(),
                    count,
                    half: 0.5,
                };
                if let Some(kernel) = self.level.set().halves() {
                    // SAFETY: the kernel is one of a level that this processor has; the kernels of the paths have written every
                    // pair of outputs of the signals that stand; and there is an output for each.
                    unsafe { run(kernel, &raw const call) };
                } else {
                    // SAFETY: the kernels of the paths have written every pair of outputs of the signals that stand.
                    let pairs = unsafe { std::slice::from_raw_parts(to[w].cast_const(), count) };
                    halves(pairs, outputs[w]);
                }
            }
        }
        Some(stands)
    }

    /// Both paths of an interpolating stage for W signals, each taking every input, into pairs of outputs. The rest is as in
    /// [`Paths::down`], but that the result tells of each signal whether its outputs are to be used.
    pub fn up<const W: usize>(
        &self,
        states: &mut [Option<Rows<'_>>; W],
        inputs: &[&[f64]; W],
        outputs: &mut [&mut [[f64; 2]]; W],
        flush: Flush,
    ) -> Option<[bool; W]> {
        let count = inputs[0].len();
        assert!(
            inputs.iter().all(|input| input.len() == count) && outputs.iter().all(|output| output.len() == count),
            "signals of one length, and a pair of outputs for each input"
        );
        if count == 0 {
            return None;
        }
        let from = inputs.map(<[f64]>::as_ptr);
        let to = outputs.each_mut().map(|output| output.as_mut_ptr());
        let first = [[0.0; 2]; W];
        // SAFETY: of each signal there are `count` inputs and as many pairs of outputs.
        unsafe { self.passes(Way::Up, states, from, &first, to, count, flush, |w| zeros(inputs[w])) }
    }

    /// The passes of the kernels over `count` pairs of W signals, `quiet` telling whether the inputs of a signal are all 0.
    ///
    /// # Safety
    ///
    /// Of each signal there are the inputs of `count` pairs from its place in `from` on, but for those of the first pair of a
    /// decimating stage, which are in `first`; and there is room for `count` pairs of outputs from its place in `to` on.
    #[allow(
        clippy::too_many_arguments,
        reason = "the samples are apart from what goes with them"
    )]
    unsafe fn passes<const W: usize>(
        &self,
        way: Way,
        states: &mut [Option<Rows<'_>>; W],
        from: [*const f64; W],
        first: &[[f64; 2]; W],
        to: [*mut [f64; 2]; W],
        count: usize,
        flush: Flush,
        quiet: impl Fn(usize) -> bool,
    ) -> Option<[bool; W]> {
        let kernels = self.level.set().paths(W)?;
        // The last pass has as many levels as any.
        let (last, levels) = (self.passes.last()?, self.passes.last()?.end);
        let small = Small::of(flush.below)?;
        if kernels.lags && count < last.len() {
            return None;
        }
        assert!(
            states
                .iter()
                .flatten()
                .all(|rows| rows.now.len() == levels + 1 && rows.next.len() == levels + 1),
            "a row of states for each level, and for the inputs"
        );
        let mut stands = states.each_ref().map(|rows| {
            rows.as_ref()
                .is_some_and(|rows| !flush.takes_some(rows.now[1..].as_flattened()))
        });
        if !stands.contains(&true) {
            return Some(stands);
        }
        if !kernels.lags {
            for w in 0..W {
                // SAFETY: the inputs of a signal and the room for its outputs are as the caller promises.
                unsafe { lay(way, from[w], first[w], to[w], count) };
            }
        }
        let bias = if kernels.least {
            f64::INFINITY.to_bits()
        } else {
            small.bias()
        };
        // Every signal's place is exposed, as the kernels make those after the first from the first one's and their
        // distances, of which the compiler could not tell otherwise that they read and write there.
        let mut call = Call {
            inputs: from[0],
            outputs: to[0].cast(),
            coefficients: self.rows[usize::from(way == Way::Up)].numbers().as_ptr().cast(),
            ones: 0,
            rounds: 0,
            inputs_beside: beside(from.map(<*const f64>::expose_provenance)),
            outputs_beside: beside(to.map(<*mut [f64; 2]>::expose_provenance)),
            saved: [0; 5],
            bias: [[bias; 2]; MOST],
            told: [[0; 2]; MOST],
            first: [[0.0; 2]; MOST],
            states: [[[0.0; 2]; MOST]; LEVELS + 1],
        };
        call.first[..W].copy_from_slice(first);
        let mut small_ones = [false; W];
        // Each pass after the first in the place of the outputs.
        for (pass, taken) in self.passes.iter().enumerate() {
            for (w, rows) in states.iter().enumerate() {
                if let Some(rows) = rows {
                    for (row, now) in call.states.iter_mut().zip(&rows.now[taken.start..=taken.end]) {
                        row[w] = *now;
                    }
                }
            }
            let (kernel, steps, period) = self.kernel(kernels, way, pass, count);
            (call.ones, call.rounds) = divided(steps, period);
            // SAFETY: the kernel is one of a level that this processor has, as the layout was made for one. It reads as
            // many inputs and writes as many pairs of outputs of each signal as the caller promises, those of the
            // others as far from the first's as the call says; there are rows of coefficients for each of its
            // levels; and it writes to the call through a pointer that may.
            unsafe { run(kernel, (&raw mut call).cast_const()) };
            for (w, (small_ones, rows)) in small_ones.iter_mut().zip(&mut *states).enumerate() {
                *small_ones |= call.told[w].iter().any(|&told| {
                    if kernels.least {
                        f64::from_bits(told) < flush.below
                    } else {
                        small.tells(told) || small.tells(told >> 32)
                    }
                });
                if let Some(rows) = rows {
                    for (row, next) in call.states.iter().zip(&mut rows.next[taken.start..=taken.end]) {
                        *next = row[w];
                    }
                }
            }
            if taken.end < levels {
                (call.inputs, call.inputs_beside) = (call.outputs.cast_const(), call.outputs_beside);
                call.coefficients = call.coefficients.wrapping_add(taken.len());
                for (pair, to) in call.first.iter_mut().zip(to) {
                    // SAFETY: the pass before has written the first pair of outputs.
                    *pair = unsafe { to.read() };
                }
            }
        }
        for (w, (stands, rows)) in stands.iter_mut().zip(states).enumerate() {
            let Some(rows) = rows else {
                continue;
            };
            // Path 1 has no section in the last level where the coefficients are odd in number, and none at all where there is
            // but one of them.
            if self.count % 2 == 1 {
                rows.next[levels][way.first() ^ 1] = 0.0;
            }
            if self.count == 1 {
                rows.next[0][way.first() ^ 1] = 0.0;
            }
            // A state that is not finite stays so, as each output takes a product with the last one, so that the last ones tell of
            // all.
            let concerned = small_ones[w] || flush.takes_some(rows.next[1..].as_flattened());
            *stands &= !concerned || zeros(rows.now.as_flattened()) && quiet(w);
        }
        Some(stands)
    }

    /// The kernel of a pass over `count` pairs, the steps in which all its levels run, but for the first step of a single level
    /// where the inputs come as pairs, and how many steps make a round.
    fn kernel(&self, kernels: &Kernels, way: Way, pass: usize, count: usize) -> (Kernel<Call>, usize, usize) {
        let (levels, ends) = (self.passes[pass].len(), self.passes[pass].end);
        // Whether path 1 has no section in the last level.
        let lacks = 2 * ends > self.count;
        let pairs = kernels.pairs[if lacks { 1 + (way.first() ^ 1) } else { 0 }][levels - 1];
        if !kernels.lags {
            return (pairs, count, levels + 2);
        }
        match &kernels.singles {
            Some(singles) if pass == 0 && way == Way::Up => (
                singles[usize::from(lacks)][levels - 1],
                count - (levels - 1),
                2 * levels + 1,
            ),
            _ => (pairs, count - (levels - 1).max(1), 2 * levels + 1),
        }
    }
}

/// The states of an elliptic stage of one signal, in rows of a number for each path, that of lane 0 first: the first
/// level's last inputs, then each level's last outputs, which are the next one's last inputs. Where path 1 has no
/// section in the last level, or none at all, its number there is 0.
#[derive(Debug)]
pub struct Rows<'a> {
    pub now: &'a [[f64; 2]],
    /// Where those after the samples go.
    pub next: &'a mut [[f64; 2]],
}

/// The pairs of inputs of a signal in the place of its outputs, for the kernels that take them from there.
///
/// # Safety
///
/// There are the inputs of `count` pairs from `from` on, but for those of the first pair of a decimating stage, which are
/// `first`, and room for `count` pairs from `to` on.
unsafe fn lay(way: Way, from: *const f64, first: [f64; 2], to: *mut [f64; 2], count: usize) {
    for pair in 0..count {
        // SAFETY: one of the inputs that the caller promises.
        let input = |place: usize| unsafe { from.wrapping_add(place).read() };
        let numbers = match way {
            Way::Down if pair == 0 => first,
            Way::Down => [input(2 * pair), input(2 * pair + 1)],
            Way::Up => [input(pair); 2],
        };
        // SAFETY: one of the pairs of outputs for which the caller promises room.
        unsafe { to.wrapping_add(pair).write(numbers) };
    }
}

/// So many steps in rounds of a period, 32 bits at a time where they fit in as many, which takes some processors a third
/// of the time: those that run alone, and the rounds.
pub fn divided(steps: usize, period: usize) -> (usize, usize) {
    if let (Ok(steps), Ok(period)) = (u32::try_from(steps), u32::try_from(period))
        && let (Ok(rest), Ok(rounds)) = (usize::try_from(steps % period), usize::try_from(steps / period))
    {
        (rest, rounds)
    } else {
        (steps % period, steps / period)
    }
}

/// Half the sum of each pair, the half of the first added to that of the second in one fused step.
pub fn halves(pairs: &[[f64; 2]], outputs: &mut [f64]) {
    for (y, [first, second]) in outputs.iter_mut().zip(pairs) {
        *y = 0.5_f64.mul_add(*second, 0.5 * first);
    }
}

/// Whether these numbers are all 0, of either sign: from states and inputs of 0 the sections give nothing but zeros and
/// their states stay 0, which the rules leave as they are.
fn zeros(numbers: &[f64]) -> bool {
    numbers.iter().fold(0, |bits, number| bits | number.to_bits()) << 1 == 0
}

/// How many bytes the second, the third and the fourth of these places lie from the first; 0 where there is none.
pub fn beside<const W: usize>(places: [usize; W]) -> [isize; 3] {
    [1, 2, 3].map(|w| {
        places
            .get(w)
            .map_or(0, |place| place.wrapping_sub(places[0]).cast_signed())
    })
}
