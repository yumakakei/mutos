// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running a plan of sections: a [`Filter`] holds one channel's states, made from a plan off the audio
//! thread and run with it, by itself or with others of the same plan. Running allocates nothing.
//!
//! The sections run in blocks of samples by the matrices of their states: those of one signal or of several side by
//! side in the lanes of vectors, two samples at a time, by the kernels of the plan's level (`arch::Lanes`); and where
//! they are too few for these, or a call has too few samples, each by itself, eight samples at a time (`blocks`). What
//! signals these are, the channels of any layout or sounds of their own, makes no difference. The samples that are left
//! of a stretch run one at a time by the same matrices. A plan with a section whose poles do not lie inside the unit
//! circle runs by its structure, a sample at a time, and so does a stretch in which a state is not finite.
//!
//! A filter keeps the states in which the sections run, and goes on with these as they are while its plan does: no
//! rounding enters where one call ends and the next one begins. Another plan goes on from those of the structure, which
//! the filter finds from the former then. A direct form's states tell of the states in which it runs by the difference
//! of large numbers where its poles lie near 1, so that going over them at each call would err by far more than all
//! else.
//!
//! What a stretch of samples makes of the states lies beside those before it until every section has taken it, and then
//! takes their place. The sections after the first ones take their inputs from the place of the outputs and write
//! theirs there.

use std::array;
use std::collections::TryReserveError;
use std::mem;
use std::ops::Range;

use super::blocks::{Blocks, Ends};
use super::signal::{Both, Signal, State, States};
use super::{COEFFICIENTS, Plan, Structure};
use crate::flush::Flush;
use crate::scratch::CHUNK;

/// The states of one channel of a plan of sections: four a section, as its structure takes them, with
/// the coefficients that [`Structure::coefficients`] gives.
///
/// - Direct form I keeps the section's last two inputs and last two outputs, x₁, x₂, y₁ and y₂:
///   y = b₀x + b₁x₁ + b₂x₂ − a₁y₁ − a₂y₂. The former are the last two outputs of the section before it.
/// - Transposed direct form II keeps s₁ and s₂: y = b₀x + s₁, s₁ ← e₁x − a₁s₁ + s₂ and
///   s₂ ← e₂x − a₂s₁.
/// - The state-variable structure keeps its integrators' states s₁ and s₂: y = b₀x + n₁s₁ + n₂s₂,
///   and with v = x − s₂, s₁ ← s₁ − ds₁ + hv and s₂ ← s₂ + qs₁ + pv.
///
/// The states on the right are the former ones. What is computed is what these say, but not in their operations:
/// several samples are taken at once by the powers of the matrix that they make, which errs less than the structures do
/// and waits less for what is before. What the structure decides is what the states mean where another plan goes on
/// with them.
///
/// The rules of a [`Flush`] apply to the recursive states. That for small states applies to those in which the sections
/// run, after each stretch of samples that is taken together, and that for states that are not finite to those of the
/// structure, /// after each sample: both states of the others, and direct form I's last two outputs, which are the
/// last inputs of the section after it. The first section's x₁ and x₂ only hold past inputs, and stay.
#[derive(Clone, Debug)]
pub struct Filter {
    states: States,
    /// The last input but one and the last one, by which another plan goes on in direct form I.
    past: [f64; 2],
    /// How each section's states become those of the structure, for the plan of this number.
    ends: Vec<Ends>,
    plan: u64,
    /// Whether the states are those of the structure, as before the first run and where a plan runs by it.
    by_structure: bool,
    resets: u64,
}

/// A filter, the inputs and room for the outputs of each of some signals.
type Several<'a, 'b, 'c> = (&'a mut [Filter], &'a [&'b [f64]], &'a mut [&'c mut [f64]]);

impl Filter {
    /// A filter of this plan at rest.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(plan: &Plan) -> Result<Self, TryReserveError> {
        let count = plan.sections.len();
        let mut ends = Vec::new();
        ends.try_reserve_exact(count)?;
        ends.resize(count, Ends::NONE);
        Ok(Self {
            states: States::new(count)?,
            past: [0.0; 2],
            ends,
            plan: Self::NO_PLAN,
            by_structure: true,
            resets: 0,
        })
    }

    /// The number of no plan.
    const NO_PLAN: u64 = u64::MAX;

    /// Takes the input and writes as many outputs to the front of `output`. The rules of `flush`
    /// apply to the recursive states. It allocates nothing.
    ///
    /// # Panics
    ///
    /// If the filter is not of this plan's shape, or if `output` is shorter than `input`.
    pub fn run(&mut self, plan: &Plan, input: &[f64], output: &mut [f64], flush: Flush) {
        assert!(output.len() >= input.len(), "room for the outputs");
        let output = &mut output[..input.len()];
        together(array::from_mut(self), plan, [input], [output], flush);
    }

    /// Takes as many signals as there are filters, each through its own by the same plan, and writes the outputs of
    /// each to the front of its place in `outputs`. Up to four signals at a time run side by side, which takes less
    /// time than one after another. Each signal's outputs keep the bounds of error of those of [`Filter::run`], however
    /// the input is divided. The rules of `flush` apply to the recursive states. It allocates nothing.
    ///
    /// # Panics
    ///
    /// If there are not as many inputs and outputs as filters, if a filter is not of this plan's shape, if the
    /// inputs are not of one length, or if an output is shorter than them.
    pub fn run_all(filters: &mut [Self], plan: &Plan, inputs: &[&[f64]], outputs: &mut [&mut [f64]], flush: Flush) {
        assert!(
            inputs.len() == filters.len() && outputs.len() == filters.len(),
            "an input and an output for each filter"
        );
        let length = inputs.first().map_or(0, |input| input.len());
        assert!(
            inputs.iter().all(|input| input.len() == length) && outputs.iter().all(|output| output.len() >= length),
            "inputs of one length, and room for the outputs"
        );
        let left = Self::run_groups::<4>((filters, inputs, outputs), plan, length, flush);
        let left = Self::run_groups::<2>(left, plan, length, flush);
        Self::run_groups::<1>(left, plan, length, flush);
    }

    /// The signals in groups of S, each side by side, over so many samples; and those that are left.
    #[inline]
    fn run_groups<'a, 'b, 'c, const S: usize>(
        (filters, inputs, outputs): Several<'a, 'b, 'c>,
        plan: &Plan,
        length: usize,
        flush: Flush,
    ) -> Several<'a, 'b, 'c> {
        let (filters, filters_left) = filters.as_chunks_mut::<S>();
        let (inputs, inputs_left) = inputs.as_chunks::<S>();
        let (outputs, outputs_left) = outputs.as_chunks_mut::<S>();
        for ((filters, inputs), outputs) in filters.iter_mut().zip(inputs).zip(outputs) {
            let outputs = outputs.each_mut().map(|output| &mut output[..length]);
            together(filters, plan, *inputs, outputs, flush);
        }
        (filters_left, inputs_left, outputs_left)
    }

    /// A stretch of samples by the plan's structure, a sample at a time with the rule for states that are not finite.
    fn plainly(&mut self, plan: &Plan, input: &[f64], output: &mut [f64], flush: Flush) {
        output.copy_from_slice(input);
        let (states, resets) = (self.states.both(), &mut self.resets);
        let taken = &plan.coefficients;
        match plan.structure {
            // y₂ is the y₁ before, to which the rule applied then.
            Structure::DirectI => plain(direct, 2..3, taken, states, output, flush, resets),
            Structure::TransposedII => plain(transposed, 0..2, taken, states, output, flush, resets),
            Structure::StateVariable => plain(variable, 0..2, taken, states, output, flush, resets),
        }
    }

    /// The states after a stretch of samples in the place of those before it.
    #[inline]
    fn go_on(&mut self, input: &[f64]) {
        self.states.go_on();
        let [.., x2, x1] = *input else {
            return self.go_on_by_one(input);
        };
        self.past = [x2, x1];
    }

    /// The last inputs after a stretch of one sample.
    #[cold]
    fn go_on_by_one(&mut self, input: &[f64]) {
        if let [x] = *input {
            self.past = [self.past[1], x];
        }
    }

    /// A stretch of samples again, by the structure from the states before it, where it has made a state that is not
    /// finite.
    #[cold]
    fn again(&mut self, plan: &Plan, blocks: &Blocks, input: &[f64], output: &mut [f64], flush: Flush) {
        self.leave();
        self.plainly(plan, input, output, flush);
        self.enter();
        for (state, units) in self.states.now_mut().zip(&blocks.units) {
            *state = state.settled(units, flush.below);
        }
    }

    /// The states in which the sections run, from those of the structure.
    fn enter(&mut self) {
        self.past = match (self.ends.first(), self.states.now().next()) {
            (Some(ends), Some(state)) => ends.past(*state),
            _ => self.past,
        };
        for (state, ends) in self.states.now_mut().zip(&self.ends) {
            *state = ends.enter(*state);
        }
        self.by_structure = false;
    }

    /// The states of the structure, from those in which the sections run.
    fn leave(&mut self) {
        if self.by_structure {
            return;
        }
        let mut past = self.past;
        for (state, ends) in self.states.now_mut().zip(&self.ends) {
            *state = left(ends, *state, &mut past);
        }
        self.by_structure = true;
    }

    /// The states as the structure of the last plan has them, four a section, from which another plan goes on: each rounded once
    /// more where the sections run in states of their own.
    pub fn states(&self) -> impl Iterator<Item = [f64; 4]> + '_ {
        let mut past = self.past;
        self.states.now().zip(&self.ends).map(move |(state, ends)| {
            let State(states) = if self.by_structure {
                *state
            } else {
                left(ends, *state, &mut past)
            };
            states
        })
    }

    /// The states made ready for a run with this plan, which is to be of the filter's shape.
    #[inline]
    fn begin(&mut self, plan: &Plan) {
        if self.plan != plan.number {
            self.go_over(plan);
        }
    }

    /// The states made this plan's, from those of the one before.
    #[inline(never)]
    fn go_over(&mut self, plan: &Plan) {
        assert_eq!(self.ends.len(), plan.sections.len(), "a filter run with its own plan");
        self.leave();
        self.plan = plan.number;
        // A first-order section leaves its second state as it is, which another plan may have moved. One that is not
        // finite stays, as a run that was not divided here would keep it: 0 times an input that is not finite
        // makes one of the section's own.
        let (states, now) = self.states.both();
        for &section in &plan.leaving {
            let State([_, second, ..]) = &mut states[section][now];
            if second.is_finite() {
                *second = 0.0;
            }
        }
        if let Some(blocks) = &plan.blocks {
            self.ends.copy_from_slice(&blocks.ends);
            self.enter();
        }
    }

    /// Every state set to 0, as a new filter's.
    pub fn reset(&mut self) {
        self.states.now_mut().for_each(|state| *state = State::ZERO);
        self.past = [0.0; 2];
    }

    /// How many recursive states the rules have set to 0 for not being finite, since the filter was
    /// made or this count was last taken; the count is then 0.
    pub fn take_resets(&mut self) -> u64 {
        mem::take(&mut self.resets)
    }

    /// The recursive states as they are now, to which the rule for small states applies: those in which the sections
    /// run, in what an output takes of them, or those of this plan's structure where they run by it.
    pub fn recursive_states<'a>(&'a self, plan: &'a Plan) -> impl Iterator<Item = f64> + 'a {
        let ruled = plan.ruled();
        self.states.now().zip(&self.ends).flat_map(move |(state, ends)| {
            let State([s1, s2, s3, s4]) = *state;
            let [z1, z2] = ends.in_outputs([s1, s2]);
            match (self.by_structure, ruled.start) {
                (false, _) => [z1, z2],
                (true, 0) => [s1, s2],
                (true, _) => [s3, s4],
            }
        })
    }

    /// This filter made the same as another of the same plan's, a snapshot of it taken or restored,
    /// without allocating.
    ///
    /// # Panics
    ///
    /// If the other is not of the same plan's shape.
    pub fn copy_from(&mut self, other: &Self) {
        self.states.copy_from(&other.states);
        if self.plan != other.plan {
            self.ends.copy_from_slice(&other.ends);
        }
        (self.past, self.plan) = (other.past, other.plan);
        (self.by_structure, self.resets) = (other.by_structure, other.resets);
    }

    /// The same filter in memory of its own, for a snapshot.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn try_clone(&self) -> Result<Self, TryReserveError> {
        let mut states = States::new(self.ends.len())?;
        states.copy_from(&self.states);
        let mut ends = Vec::new();
        ends.try_reserve_exact(self.ends.len())?;
        ends.extend_from_slice(&self.ends);
        Ok(Self { states, ends, ..*self })
    }
}

/// A section's state of its structure from that in which it runs, with the last two inputs, whose place its last two outputs
/// take, as they are the inputs of the section after it.
fn left(ends: &Ends, state: State, past: &mut [f64; 2]) -> State {
    let State([.., y2, y1]) = state;
    let states = ends.leave(state, *past);
    *past = [y2, y1];
    states
}

/// A section's output and its next states, by its structure ([`Filter`]).
type Step = fn(&[f64; COEFFICIENTS], [f64; 4], f64) -> (f64, [f64; 4]);

fn direct(&[b0, b1, b2, a1, a2, ..]: &[f64; COEFFICIENTS], [x1, x2, y1, y2]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
    let inputs = b0.mul_add(x, b1.mul_add(x1, b2 * x2));
    let y = (-a1).mul_add(y1, (-a2).mul_add(y2, inputs));
    (y, [x, x1, y, y1])
}

fn transposed(&[b0, e1, e2, a1, a2, ..]: &[f64; COEFFICIENTS], [s1, s2, ..]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
    let first = (-a1).mul_add(s1, e1.mul_add(x, s2));
    let second = (-a2).mul_add(s1, e2 * x);
    (b0.mul_add(x, s1), [first, second, 0.0, 0.0])
}

#[expect(
    clippy::many_single_char_names,
    reason = "the names of the operations that the documentation of Filter states"
)]
fn variable(&[b0, n1, n2, h, q, p, d]: &[f64; COEFFICIENTS], [s1, s2, ..]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
    let v = x - s2;
    let y = b0.mul_add(x, n1.mul_add(s1, n2 * s2));
    let first = h.mul_add(v, (-d).mul_add(s1, s1));
    let second = p.mul_add(v, q.mul_add(s1, s2));
    (y, [first, second, 0.0, 0.0])
}

/// Sections over the samples in place, every sample through all of them before the next, with the rule for states that
/// are not finite, for the `ruled` ones of each section after each sample. In direct form I a section's last output,
/// which the rule may have set to 0, is the next one's last input.
fn plain(
    step: Step,
    ruled: Range<usize>,
    coefficients: &[[f64; COEFFICIENTS]],
    (states, now): (&mut [Both], usize),
    samples: &mut [f64],
    flush: Flush,
    resets: &mut u64,
) {
    let direct = ruled.start == 2;
    for sample in samples {
        let mut last = *sample;
        for (coefficients, states) in coefficients.iter().zip(&mut *states) {
            let State(states) = &mut states[now];
            (*sample, *states) = step(coefficients, *states, *sample);
            for state in &mut states[ruled.clone()] {
                flush.reset(state, resets);
            }
            if direct {
                states[0] = last;
                last = states[2];
            }
        }
    }
}

/// S signals of one length, 1, 2 or 4, through a plan's sections, a chunk of samples at a time: by the kernels where a
/// chunk is long enough for them, and those that none runs by the blocks.
fn together<const S: usize>(
    filters: &mut [Filter; S],
    plan: &Plan,
    inputs: [&[f64]; S],
    mut outputs: [&mut [f64]; S],
    flush: Flush,
) {
    for filter in &mut *filters {
        filter.begin(plan);
    }
    let Some(blocks) = plan.blocks.as_ref().filter(|blocks| !blocks.ends.is_empty()) else {
        for ((filter, input), output) in filters.iter_mut().zip(inputs).zip(outputs) {
            by_structure(filter, plan, input, output, flush);
        }
        return;
    };
    let (length, mut from) = (inputs[0].len(), 0);
    while from < length {
        let chunk = from..length.min(from + CHUNK);
        from = chunk.end;
        let inputs = inputs.map(|input| &input[chunk.clone()]);
        let mut each = filters.iter_mut().zip(inputs).zip(&mut outputs);
        let mut signals = array::from_fn(|_| {
            let ((filter, input), output) = each.next().expect("a signal for each filter");
            Signal::new(&mut filter.states, input, &mut output[chunk.clone()])
        });
        if !through::<S>(plan, blocks, &mut signals, flush.below) {
            let outputs = outputs.each_mut().map(|output| &mut output[chunk.clone()]);
            some_again(filters, plan, blocks, inputs, outputs, flush);
            continue;
        }
        for (filter, input) in filters.iter_mut().zip(inputs) {
            filter.go_on(input);
        }
    }
}

/// The signals of which a state after a stretch of samples is not finite over it again, and the others on.
#[cold]
fn some_again<const S: usize>(
    filters: &mut [Filter; S],
    plan: &Plan,
    blocks: &Blocks,
    inputs: [&[f64]; S],
    outputs: [&mut [f64]; S],
    flush: Flush,
) {
    for ((filter, input), output) in filters.iter_mut().zip(inputs).zip(outputs) {
        let count = blocks.ends.len();
        if filter.states.next().take(count).all(|state| state.is_finite()) {
            filter.go_on(input);
        } else {
            filter.again(plan, blocks, input, output, flush);
        }
    }
}

/// A signal through a plan that runs by its structure, a chunk of samples at a time.
#[inline(never)]
fn by_structure(filter: &mut Filter, plan: &Plan, input: &[f64], output: &mut [f64], flush: Flush) {
    for (input, output) in input.chunks(CHUNK).zip(output.chunks_mut(CHUNK)) {
        filter.plainly(plan, input, output, flush);
        for State(states) in filter.states.now_mut() {
            for state in &mut states[plan.ruled()] {
                flush.settle(state);
            }
        }
    }
}

/// All sections over a stretch of samples of S signals, and whether every state after it is finite.
#[inline]
fn through<const S: usize>(plan: &Plan, blocks: &Blocks, signals: &mut [Signal<'_>; S], below: f64) -> bool {
    let (length, mut begin, mut finite) = (signals[0].len(), 0, true);
    let mut layouts = plan.lanes[S / 2].iter().flatten();
    if let Some(lanes) = layouts.find(|lanes| length >= lanes.fewest()) {
        begin = lanes.count();
        finite = lanes.run(signals, &blocks.units, below);
        if length % 2 == 1 {
            finite &= blocks.rest(0..begin, signals, length - 1, below);
        }
    }
    if begin < blocks.ends.len() {
        finite &= blocks.run(begin, signals, plan.eights, below);
    }
    finite
}
