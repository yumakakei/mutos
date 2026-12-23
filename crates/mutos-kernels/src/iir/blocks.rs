// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A section by itself, eight samples at a time by the matrix of its states ([`super::space`]), and what is left of a
//! stretch of samples one at a time by the same matrix.
//!
//! The loop is over the four numbers of an array, which are one vector of 256 bits or two of 128, so that the compiler
//! makes vectors of them on every processor; where a level has a kernel for it, that takes its place (`arch::Eights`).
//! A block waits for the states before it alone, and what waits comes last in the sums of the next states: the next
//! block waits for two operations of this one, whatever the block's length.
//!
//! The sum of an output goes from the oldest input to the one before its own, and then come the states and its own
//! input. What an old input gives fades with its age, so that most roundings are of small numbers, and as few as can be
//! of the output's own size; and only the last three operations wait for the states.

#![expect(
    clippy::inline_always,
    reason = "the operations of a vector have to be part of the loop for the compiler to keep them in registers"
)]

use std::collections::TryReserveError;
use std::ops::Range;

use super::signal::{Samples, Signal, State};
use super::space::{Block, Space};
use super::{COEFFICIENTS, Structure};
use crate::arch::{Eights, ROWS};

/// The numbers of a vector, or of two.
type Four = [f64; 4];

/// The samples of a block.
pub(crate) const EIGHT: usize = 8;

/// c·x + `to` in each place, each in one rounding.
#[inline(always)]
fn plus(column: &Four, x: f64, mut to: Four) -> Four {
    for (to, c) in to.iter_mut().zip(column) {
        *to = c.mul_add(x, *to);
    }
    to
}

#[inline(always)]
fn product(column: &Four, x: f64) -> Four {
    let mut products = *column;
    for product in &mut products {
        *product *= x;
    }
    products
}

/// The products of two inputs with two columns of two numbers.
#[inline(always)]
fn beside(columns: &Four, [first, second]: [f64; 2]) -> Four {
    let mut products = *columns;
    for (product, x) in products.iter_mut().zip([first, first, second, second]) {
        *product *= x;
    }
    products
}

/// The same added to what there is, each in one rounding.
#[inline(always)]
fn both(columns: &Four, [first, second]: [f64; 2], mut to: Four) -> Four {
    let numbers = [first, first, second, second];
    for ((to, c), x) in to.iter_mut().zip(columns).zip(numbers) {
        *to = c.mul_add(x, *to);
    }
    to
}

/// The columns of a matrix given by its rows.
fn columns(rows: &[[f64; 2]; 2]) -> [[f64; 2]; 2] {
    [0, 1].map(|column| [rows[0][column], rows[1][column]])
}

/// A section, eight samples at a time: the numbers of each sum in columns, by what they are taken of. The kernels know
/// this order.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(64))]
pub(crate) struct Eight {
    /// What the first four outputs take of either state, and what the last four do.
    first: [Four; 2],
    last: [Four; 2],
    /// What four outputs take of the first three inputs that come with them, each those after it alone; and what they
    /// take of their own, b₀ in every place.
    older: [Four; 3],
    own: Four,
    /// What the last four take of the first four inputs.
    before: [Four; 4],
    /// What the next states take of two inputs, a pair for each: of the first and the third, of the second and the
    /// fourth, and so on.
    inputs: [Four; 4],
    /// What they take of either state, and behind it what the rounding of these numbers leaves out of the states after
    /// them.
    states: [Four; 2],
    /// The latter for the states themselves, in the first block.
    left: [Four; 2],
}

/// How many numbers it has.
pub(crate) const NUMBERS: usize = 80;

const _: () = assert!(size_of::<Eight>() == 8 * NUMBERS, "one column behind another");

impl Eight {
    fn new(block: &Block<EIGHT>) -> Self {
        let beside = |[a, b]: [f64; 2], [c, d]: [f64; 2]| [a, b, c, d];
        let (states, late, left) = (columns(&block.states), columns(&block.late), columns(&block.left));
        let of_states = |from: usize| [0, 1].map(|state| core::array::from_fn(|j| block.outputs[from + j][state]));
        Self {
            first: of_states(0),
            last: of_states(4),
            older: core::array::from_fn(|i| core::array::from_fn(|j| if j > i { block.response[j - i] } else { 0.0 })),
            own: [block.response[0]; 4],
            before: core::array::from_fn(|i| core::array::from_fn(|j| block.response[4 + j - i])),
            inputs: [0, 1, 4, 5].map(|i| beside(block.inputs[i], block.inputs[i + 2])),
            states: [0, 1].map(|state| beside(states[state], late[state])),
            left: [0, 1].map(|state| beside([0.0; 2], left[state])),
        }
    }

    /// The outputs of whole blocks of samples from this state, at least one, and the state after them.
    fn run(&self, State([first, second, ..]): State, samples: Samples<'_>) -> State {
        let mut states = plus(&self.left[1], second, product(&self.left[0], first));
        (states[0], states[1]) = (first, second);
        let Samples { input, output } = samples;
        self.go_on(&mut states, input, output);
        let count = output.len();
        State([states[0], states[1], output[count - 2], output[count - 1]])
    }

    /// The same from the states and what is left out of the next ones. It is a function of its own, and finds these
    /// four in memory, as the compiler makes a vector of them only where it does not see how they come about.
    #[inline(never)]
    fn go_on(&self, states: &mut Four, input: Option<&[f64]>, output: &mut [f64]) {
        let mut now = *states;
        let outputs = output.as_chunks_mut::<4>().0.as_chunks_mut::<2>().0;
        if let Some(input) = input {
            for (x, y) in input.as_chunks::<4>().0.as_chunks::<2>().0.iter().zip(outputs) {
                (now, *y) = self.block(&now, x);
            }
        } else {
            for y in outputs {
                (now, *y) = self.block(&now, &*y);
            }
        }
        *states = now;
    }

    /// The states after a block, with what is left out of the next ones, and its outputs, by halves. The next states
    /// are two sums, one of them with what was left out, so that they wait for two operations of the block before and
    /// no more.
    #[inline(always)]
    fn block(&self, &[first, second, low, low_second]: &Four, [early, late]: &[Four; 2]) -> (Four, [Four; 2]) {
        // The states and an output's own input, after the others.
        let whole = |mut sums: Four, states: &[Four; 2], own: &Four| {
            sums = plus(&states[0], first, plus(&states[1], second, sums));
            for ((sum, b0), x) in sums.iter_mut().zip(&self.own).zip(own) {
                *sum = b0.mul_add(*x, *sum);
            }
            sums
        };
        let mut start = product(&self.older[0], early[0]);
        start = plus(&self.older[1], early[1], start);
        start = plus(&self.older[2], early[2], start);
        let mut end = product(&self.before[0], early[0]);
        for (column, x) in self.before[1..].iter().zip(&early[1..]) {
            end = plus(column, *x, end);
        }
        for (column, x) in self.older.iter().zip(late) {
            end = plus(column, *x, end);
        }
        let mut pairs = beside(&self.inputs[0], [early[0], early[2]]);
        pairs = both(&self.inputs[1], [early[1], early[3]], pairs);
        pairs = both(&self.inputs[2], [late[0], late[2]], pairs);
        pairs = both(&self.inputs[3], [late[1], late[3]], pairs);
        let of_inputs = [pairs[0] + pairs[2], pairs[1] + pairs[3], 0.0, 0.0];
        let mut next = plus(&self.states[0], first, of_inputs);
        let others = plus(&self.states[1], second, [low, low_second, 0.0, 0.0]);
        for (next, other) in next.iter_mut().zip(others) {
            *next += other;
        }
        (next, [whole(start, &self.first, early), whole(end, &self.last, late)])
    }
}

/// One section, a sample at a time: what an output takes of its input, and what the next states take of the input, of
/// the states, by rows, and of these again for what the rounding of the matrix leaves out.
#[derive(Clone, Copy, Debug)]
struct Single {
    through: f64,
    input: [f64; 2],
    states: [[f64; 2]; 2],
    left: [[f64; 2]; 2],
}

impl Single {
    fn new(block: &Block<1>) -> Self {
        Self {
            through: block.response[0],
            input: block.inputs[0],
            states: block.states,
            left: block.left,
        }
    }

    /// The outputs of these samples from this state, and the state after them.
    fn run(&self, state: State, samples: Samples<'_>) -> State {
        let State([mut first, mut second, mut y2, mut y1]) = state;
        let Samples { input, output } = samples;
        for (at, output) in output.iter_mut().enumerate() {
            let x = input.map_or(*output, |input| input[at]);
            let next = |row: usize| {
                let ([a, b], [low_a, low_b]) = (self.states[row], self.left[row]);
                let low = low_a.mul_add(first, low_b.mul_add(second, self.input[row] * x));
                a.mul_add(first, b.mul_add(second, low))
            };
            let after = [next(0), next(1)];
            *output = self.through.mul_add(x, first);
            (y2, y1) = (y1, *output);
            [first, second] = after;
        }
        State([first, second, y2, y1])
    }
}

/// How the states of a section's structure become those in which it runs, and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ends {
    structure: Structure,
    /// b₁, b₂, a₁ and a₂, for direct form I.
    coefficients: [f64; 4],
    to: [[f64; 2]; 2],
    back: [[f64; 2]; 2],
    /// By how much the states in which the section runs are smaller than what an output takes of them, or would take.
    units: [f64; 2],
}

impl Ends {
    /// Those of no plan.
    pub const NONE: Self = Self {
        structure: Structure::DirectI,
        coefficients: [0.0; 4],
        to: [[0.0; 2]; 2],
        back: [[0.0; 2]; 2],
        units: [1.0; 2],
    };

    /// The state from that of the structure: in direct form I, a section's last two inputs and its last two outputs,
    /// the latest of each first.
    pub fn enter(&self, State([s1, s2, s3, s4]): State) -> State {
        let direct = self.structure == Structure::DirectI;
        let [first, second] = if direct {
            // What the past gives to the next output and to the one after it.
            let [b1, b2, a1, a2] = self.coefficients;
            [
                (-a1).mul_add(s3, (-a2).mul_add(s4, b1.mul_add(s1, b2 * s2))),
                (-a2).mul_add(s3, b2 * s1),
            ]
        } else {
            [s1, s2]
        };
        let [z1, z2] = self.to.map(|[a, b]| a.mul_add(first, b * second));
        let [y2, y1] = if direct { [s4, s3] } else { [0.0; 2] };
        State([z1, z2, y2, y1])
    }

    /// The structure's state, with the last input but one and the last one, `past`.
    pub fn leave(&self, State([first, second, y2, y1]): State, [x2, x1]: [f64; 2]) -> State {
        if self.structure == Structure::DirectI {
            return State([x1, x2, y1, y2]);
        }
        let [s1, s2] = self.back.map(|[a, b]| a.mul_add(first, b * second));
        State([s1, s2, 0.0, 0.0])
    }

    /// The section's last two inputs in the structure's state, the last one second, where it has them.
    pub fn past(&self, State([x1, x2, ..]): State) -> [f64; 2] {
        if self.structure == Structure::DirectI {
            [x2, x1]
        } else {
            [0.0; 2]
        }
    }

    /// The states in which the section runs, in what an output takes of them.
    pub fn in_outputs(&self, [first, second]: [f64; 2]) -> [f64; 2] {
        [first / self.units[0], second / self.units[1]]
    }
}

/// The sections of a plan, laid out for the ways to run them.
#[derive(Debug)]
pub(super) struct Blocks {
    pub(super) ends: Vec<Ends>,
    /// By how much the states in which each section runs are smaller than what an output takes of them ([`Ends`]).
    pub(super) units: Vec<[f64; 2]>,
    eights: Vec<Eight>,
    singles: Vec<Single>,
}

/// The sections of a plan in blocks, and their numbers for the kernels.
type Laid = (Blocks, Vec<[f64; ROWS]>);

impl Blocks {
    /// The sections, and those two samples at a time for the kernels ([`Space::pairs`]); `None` where one of them does
    /// not run in blocks.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub(super) fn new(
        structure: Structure,
        sections: &[super::Section],
        coefficients: &[[f64; COEFFICIENTS]],
    ) -> Result<Option<Laid>, TryReserveError> {
        let count = sections.len();
        let mut blocks = Self {
            ends: Vec::new(),
            units: Vec::new(),
            eights: Vec::new(),
            singles: Vec::new(),
        };
        blocks.ends.try_reserve_exact(count)?;
        blocks.units.try_reserve_exact(count)?;
        blocks.eights.try_reserve_exact(count)?;
        blocks.singles.try_reserve_exact(count)?;
        let mut pairs = Vec::new();
        pairs.try_reserve_exact(count)?;
        for (section, coefficients) in sections.iter().zip(coefficients) {
            let Some(space) = Space::new(structure, section, coefficients) else {
                return Ok(None);
            };
            blocks.ends.push(Ends {
                structure,
                coefficients: [section.b1, section.b2, section.a1, section.a2],
                to: space.to,
                back: space.back,
                units: space.units,
            });
            blocks.units.push(space.units);
            blocks.eights.push(Eight::new(&space.block()));
            blocks.singles.push(Single::new(&space.block()));
            pairs.push(space.pairs());
        }
        Ok(Some((blocks, pairs)))
    }

    /// The sections from this one on, each by itself over all samples of a signal, by the kernel where there is one;
    /// and whether the states after them are finite.
    pub(super) fn run(&self, begin: usize, signals: &mut [Signal<'_>], kernel: Option<Eights>, below: f64) -> bool {
        let mut finite = true;
        for signal in signals {
            let samples = signal.len();
            for (at, eight) in self.eights.iter().enumerate().skip(begin) {
                let mut state = signal.now(at);
                let (whole, rest) = signal.samples(0).blocks::<EIGHT>();
                if !whole.output.is_empty() {
                    state = match kernel {
                        Some(kernel) => kernel.run(eight, state, whole),
                        None => eight.run(state, whole),
                    };
                }
                if !rest.output.is_empty() {
                    state = self.singles[at].run(state, rest);
                }
                finite &= self.leave(at, signal, state, below);
                signal.go_on(samples);
            }
        }
        finite
    }

    /// Some sections over the samples from this one on, which lie in the place of the outputs, one after another, each
    /// from the state that it has left.
    pub(super) fn rest(&self, sections: Range<usize>, signals: &mut [Signal<'_>], from: usize, below: f64) -> bool {
        let mut finite = true;
        for signal in signals {
            for at in sections.clone() {
                let state = *signal.next(at);
                let state = self.singles[at].run(state, signal.samples(from));
                finite &= self.leave(at, signal, state, below);
            }
        }
        finite
    }

    /// Section `at` of a signal after the samples, and whether its states are finite.
    #[inline]
    fn leave(&self, at: usize, signal: &mut Signal<'_>, state: State, below: f64) -> bool {
        *signal.next(at) = state.settled(&self.units[at], below);
        state.is_finite()
    }
}
