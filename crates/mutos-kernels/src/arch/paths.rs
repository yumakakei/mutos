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
use std::{ptr, slice};

use super::Choice;
use super::set::{Kernel, run};
use crate::aligned::Table;
use crate::flush::Flush;
use crate::level::Level;
use crate::scratch::Room;

/// The most levels that a kernel takes a pair of samples through, each a section of each path.
pub const LEVELS: usize = 6;

/// The most signals that a kernel runs side by side, of each of which a row has a pair of numbers, one a path.
const MOST: usize = 4;

/// What a kernel goes by.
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
    /// The first pair of inputs, where they come as pairs.
    first: Pairs,
    /// Where each signal's rows of states lie ([`Rows`]), from that of the first level's last inputs on, and where those
    /// after the samples go.
    now: [*const [f64; 2]; MOST],
    next: [*mut [f64; 2]; MOST],
    /// The registers of its caller that a kernel takes.
    saved: [MaybeUninit<u64>; 8],
    /// A pair that it puts aside where it has no register for it.
    aside: [MaybeUninit<f64>; 2],
}

const _: () = assert!(
    offset_of!(Call, inputs_beside) == 40
        && offset_of!(Call, outputs_beside) == 64
        && offset_of!(Call, first) == 128
        && offset_of!(Call, now) == 192
        && offset_of!(Call, next) == 224
        && offset_of!(Call, saved) == 256
        && offset_of!(Call, aside) == 320,
    "the places that the kernels know"
);

/// A pair of each signal, from the start of a cache line.
#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Pairs([[f64; 2]; MOST]);

/// The kernels for one number of signals: for one level, two and so on, and by the lane of each pair that has no section
/// in the last level.
#[derive(Debug)]
pub struct Kernels {
    /// Those whose inputs come as pairs: of which no lane lacks a section, lane 0 or lane 1.
    pub pairs: [[Kernel<Call>; LEVELS]; 3],
    /// Those that take each input into both lanes: of which none lacks a section, or lane 1.
    pub singles: [[Kernel<Call>; LEVELS]; 2],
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
    /// A row for each level, of as many as path 0 has sections, for each [`Way`].
    rows: [Table; 2],
    /// The passes, as few as may be, of as many levels each, but for one.
    passes: Vec<Pass>,
}

/// A pass of a kernel over all pairs.
#[derive(Debug)]
struct Pass {
    levels: Range<usize>,
    /// What runs each way for one signal, two and four, where there are kernels for so many: found once, as each block
    /// would wait for it.
    runs: [[Option<Run>; 3]; 2],
}

/// A pass's kernel, and how it counts its steps.
#[derive(Clone, Copy, Debug)]
struct Run {
    kernel: Kernel<Call>,
    /// By how many the steps in which all levels run are fewer than the pairs.
    fewer: usize,
    /// How many steps make a round.
    period: usize,
}

impl Run {
    /// Of a pass through these levels of a stage of so many sections.
    fn new(kernels: &Kernels, way: Way, levels: &Range<usize>, sections: usize) -> Self {
        let run = levels.len();
        // Whether path 1 has no section in the last level.
        let lacks = 2 * levels.end > sections;
        let (kernel, fewer) = if levels.start == 0 && way == Way::Up {
            (kernels.singles[usize::from(lacks)][run - 1], run - 1)
        } else {
            // A single level's first step has an output already, but its input lies in the call.
            let lane = if lacks { 1 + (way.first() ^ 1) } else { 0 };
            (kernels.pairs[lane][run - 1], (run - 1).max(1))
        };
        Self {
            kernel,
            fewer,
            period: 2 * run + 1,
        }
    }
}

impl Paths {
    /// The layout of these coefficients for `level`; none where it has no kernels for them.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(level: Level, coefficients: &[f64]) -> Result<Option<Self>, TryReserveError> {
        let count = coefficients.len();
        let levels = count.div_ceil(2);
        if level.set().paths(1).is_none() || coefficients.is_empty() {
            return Ok(None);
        }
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
        passes.extend((0..turns).map(|pass| {
            let taken = levels * pass / turns..levels * (pass + 1) / turns;
            let runs = [Way::Down, Way::Up].map(|way| {
                [1, 2, 4].map(|signals| {
                    let kernels = level.set().paths(signals)?;
                    Some(Run::new(kernels, way, &taken, count))
                })
            });
            Pass { levels: taken, runs }
        }));
        Ok(Some(Self {
            level,
            rows: [rows(Way::Down)?, rows(Way::Up)?],
            passes,
        }))
    }

    /// The most signals for which there are kernels side by side.
    pub fn most(&self) -> usize {
        let there = |signals: &usize| self.kernels(*signals).is_some();
        [4, 2].into_iter().find(there).unwrap_or(1)
    }

    /// The kernels for this many signals side by side.
    fn kernels(&self, signals: usize) -> Option<&'static Kernels> {
        self.level.set().paths(signals)
    }

    /// Both paths of a decimating stage for W signals, over `count` pairs of inputs of each, a sample for path 1 and the next
    /// one for path 0: `signal` gives them in turn. An output is half the sum of the paths' outputs ([`halves`]).
    ///
    /// The result tells of each signal whether its outputs and its next states are to be used, which they are not where
    /// a state is not finite that the rule for those would have set to 0 on the way. It is `None` where there are no
    /// kernels for so many signals or so few pairs, before any is taken.
    #[inline]
    pub fn down<'a, const W: usize>(
        &self,
        count: usize,
        flush: Flush,
        mut signal: impl FnMut() -> Down<'a>,
    ) -> Option<[bool; W]> {
        let mut made = [const { None }; W];
        let place = |w: usize| {
            let Down {
                states,
                pending,
                inputs,
                pairs,
                outputs,
            } = signal();
            let before = usize::from(pending.is_some());
            assert!(
                inputs.len() + before == 2 * count && outputs.len() == count && pairs.len() >= 2 * count,
                "a signal in whole pairs, and room for its outputs"
            );
            let first = match pending {
                Some(pending) => [pending, inputs[0]],
                None => [inputs[0], inputs[1]],
            };
            let to = pairs.as_mut_ptr().cast();
            made[w] = Some((to, outputs));
            // Where the pairs would begin, of which the first lies in the call.
            let from = inputs.as_ptr().wrapping_sub(before);
            Place {
                states,
                from,
                first,
                to,
            }
        };
        // SAFETY: of each signal there are as many pairs of inputs from there on, but for the first, and room for as many of
        // outputs.
        let stands = unsafe { self.passes::<W>(Way::Down, count, flush, place) }?;
        let kernel = self.level.set().halves();
        for (made, stands) in made.iter_mut().zip(stands) {
            if stands && let Some((pairs, mut outputs)) = made.take() {
                let call = Halves {
                    pairs,
                    outputs: outputs.as_mut_ptr(),
                    count,
                    half: 0.5,
                };
                if let Some(kernel) = kernel {
                    // SAFETY: the kernel is one of a level that this processor has; the kernels of the paths have written every
                    // pair of outputs of a signal that stands; and there is an output for each.
                    unsafe { run(kernel, &raw const call) };
                    // SAFETY: the kernel has written every output.
                    unsafe { outputs.fill() };
                } else {
                    // SAFETY: the kernels of the paths have written every pair of outputs of a signal that stands.
                    let pairs = unsafe { slice::from_raw_parts(pairs, count) };
                    halves(pairs, outputs.numbers());
                }
            }
        }
        Some(stands)
    }

    /// Both paths of an interpolating stage for W signals, each taking every one of `count` inputs, into pairs of outputs.
    /// The rest is as in [`Paths::down`].
    #[inline]
    pub fn up<'a, const W: usize>(
        &self,
        count: usize,
        flush: Flush,
        mut signal: impl FnMut() -> Up<'a>,
    ) -> Option<[bool; W]> {
        let mut made = [const { None }; W];
        let place = |w: usize| {
            let Up {
                states,
                inputs,
                mut outputs,
            } = signal();
            assert!(
                inputs.len() == count && outputs.len() == 2 * count,
                "a pair of outputs for each input of a signal"
            );
            let to = outputs.as_mut_ptr().cast();
            made[w] = Some(outputs);
            Place {
                states,
                from: inputs.as_ptr(),
                first: [0.0; 2],
                to,
            }
        };
        // SAFETY: of each signal there are as many inputs and as many pairs of outputs.
        let stands = unsafe { self.passes::<W>(Way::Up, count, flush, place) }?;
        for (made, stands) in made.iter_mut().zip(stands) {
            if stands && let Some(outputs) = made.take() {
                // SAFETY: the kernels have written every pair of outputs of a signal that stands.
                unsafe { outputs.fill() };
            }
        }
        Some(stands)
    }

    /// The passes of the kernels over `count` pairs of W signals, whose places `place` gives, and whether the outputs and the
    /// next states of each are to be used.
    ///
    /// # Safety
    ///
    /// Of each signal there are the inputs of `count` pairs from its place on, but for those of the first pair of a
    /// decimating stage; and there is room for `count` pairs of outputs.
    #[inline]
    unsafe fn passes<'a, const W: usize>(
        &self,
        way: Way,
        count: usize,
        flush: Flush,
        mut place: impl FnMut(usize) -> Place<'a>,
    ) -> Option<[bool; W]> {
        // The last pass has as many levels as any, each of which begins a pair after the one before it.
        let last = &self.passes.last()?.levels;
        if self.kernels(W).is_none() || count < last.len() {
            return None;
        }
        let mut call = Call {
            inputs: ptr::null(),
            outputs: ptr::null_mut(),
            coefficients: self.rows[usize::from(way == Way::Up)].numbers().as_ptr().cast(),
            ones: 0,
            rounds: 0,
            inputs_beside: [0; 3],
            outputs_beside: [0; 3],
            first: Pairs([[0.0; 2]; MOST]),
            now: [ptr::null(); MOST],
            next: [ptr::null_mut(); MOST],
            saved: [MaybeUninit::uninit(); 8],
            aside: [MaybeUninit::uninit(); 2],
        };
        let rows = last.end + 1;
        let (mut from, mut to) = ([ptr::null(); W], [ptr::null_mut(); W]);
        for w in 0..W {
            let place = place(w);
            (from[w], to[w], call.first.0[w]) = (place.from, place.to, place.first);
            let Rows { now, next } = place.states;
            assert!(
                now.len() == rows && next.len() == rows,
                "a row of states for each level, and for the inputs"
            );
            (call.now[w], call.next[w]) = (now.as_ptr(), next.as_mut_ptr());
        }
        // Every signal's place is exposed, as the kernels make those after the first from the first one's and their
        // distances, of which the compiler could not tell otherwise that they read and write there.
        (call.inputs, call.outputs) = (from[0], to[0].cast());
        call.inputs_beside = beside(from.map(<*const f64>::expose_provenance));
        call.outputs_beside = beside(to.map(<*mut [f64; 2]>::expose_provenance));
        // Each pass after the first in the place of the outputs.
        for Pass { levels, runs } in &self.passes {
            let pass = runs[usize::from(way == Way::Up)][W / 2]?;
            (call.ones, call.rounds) = divided(count - pass.fewer, pass.period);
            // SAFETY: the kernel is one of a level that this processor has, as the layout was made for one. It reads as
            // many inputs and writes as many pairs of outputs of each signal as the caller promises, those of the
            // others as far from the first's as the call says; there are rows of coefficients for each of its
            // levels, and of each signal's states one more, to read and to write; and it writes to the call through a
            // pointer that may.
            unsafe { run(pass.kernel, (&raw mut call).cast_const()) };
            if levels.end < last.end {
                (call.inputs, call.inputs_beside) = (call.outputs.cast_const(), call.outputs_beside);
                call.coefficients = call.coefficients.wrapping_add(levels.len());
                for w in 0..W {
                    // SAFETY: the pass before has written the first pair of outputs.
                    call.first.0[w] = unsafe { to[w].read() };
                    call.now[w] = call.now[w].wrapping_add(levels.len());
                    call.next[w] = call.next[w].wrapping_add(levels.len());
                }
            }
        }
        // Whether every state of a signal is finite after the samples: one that is not stays so, as each output takes a
        // product with the last one, so that the last ones tell of all.
        Some(core::array::from_fn(|w| {
            let next = call.next[w].wrapping_sub(last.start).wrapping_add(1);
            // SAFETY: the rows of its next states but the first, which the kernels have written and no longer do.
            let next = unsafe { slice::from_raw_parts(next.cast_const().cast::<f64>(), 2 * (rows - 1)) };
            !flush.takes_any(next.iter().copied())
        }))
    }
}

/// A signal on its way through a decimating stage.
pub struct Down<'a> {
    pub states: Rows<'a>,
    /// The input before the others, of a pair that they do not begin with.
    pub pending: Option<f64>,
    pub inputs: &'a [f64],
    /// Room for the pairs of the paths' outputs.
    pub pairs: &'a mut [MaybeUninit<f64>],
    pub outputs: Room<'a>,
}

/// A signal on its way through an interpolating stage.
pub struct Up<'a> {
    pub states: Rows<'a>,
    pub inputs: &'a [f64],
    pub outputs: Room<'a>,
}

/// Where a signal lies for the kernels.
struct Place<'a> {
    states: Rows<'a>,
    /// Its inputs as the kernels take them, and the first pair of a decimating stage's.
    from: *const f64,
    first: [f64; 2],
    /// Room for the pairs of the paths' outputs.
    to: *mut [f64; 2],
}

/// The states of an elliptic stage of one signal, in rows of a number for each path, that of lane 0 first: the first
/// level's last inputs, then each level's last outputs, which are the next one's last inputs. Where path 1 has no
/// section in the last level, or none at all, its number there tells of no state, and nothing goes by it.
#[derive(Debug)]
pub struct Rows<'a> {
    pub now: &'a [[f64; 2]],
    /// Where those after the samples go.
    pub next: &'a mut [[f64; 2]],
}

/// So many steps in rounds of a period, 32 bits at a time where they fit in as many, which takes some processors a third
/// of the time: those that run alone, and the rounds.
fn divided(steps: usize, period: usize) -> (usize, usize) {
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

/// How many bytes the second, the third and the fourth of these places lie from the first; 0 where there is none.
pub fn beside<const W: usize>(places: [usize; W]) -> [isize; 3] {
    [1, 2, 3].map(|w| {
        places
            .get(w)
            .map_or(0, |place| place.wrapping_sub(places[0]).cast_signed())
    })
}
