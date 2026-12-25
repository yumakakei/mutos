// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running a plan of halfband stages: a [`Decimator`] and an [`Interpolator`], each the state of one
//! channel, made from a plan off the audio thread and run with it, so that one plan serves every
//! channel and every node that takes it. Running allocates nothing. It takes a chunk of samples
//! through one stage after another, each of whose outputs is a sum over the same samples however the input is divided.

#![expect(
    clippy::inline_always,
    reason = "these have to be part of the loops that call them for the compiler to take those as vectors"
)]

use std::collections::TryReserveError;

use super::kaiser::Design;
use super::sections::Sections;
use super::{Laid, Plan, Stage};
use crate::arch;
use crate::flush::Flush;
use crate::scratch::{CHUNK, Kept, Room, Scratch};

/// The last inputs of a windowed stage of one kind, from the oldest, and room after them for those
/// of a chunk.
#[derive(Clone, Debug)]
struct Line {
    samples: Vec<f64>,
    history: usize,
}

/// Two lines are the same where the inputs that they hold are: what lies after them is a former
/// chunk's.
impl PartialEq for Line {
    fn eq(&self, other: &Self) -> bool {
        self.held() == other.held()
    }
}

impl Line {
    /// A line of `history` inputs, all 0, and none at all where it holds none. After the room for a
    /// chunk's come the places that a kernel may read beyond the last input.
    fn new(history: usize) -> Result<Self, TryReserveError> {
        let length = if history == 0 {
            0
        } else {
            history + CHUNK + arch::Windowed::SLACK
        };
        let mut samples = Vec::new();
        samples.try_reserve_exact(length)?;
        samples.resize(length, 0.0);
        Ok(Self { samples, history })
    }

    fn held(&self) -> &[f64] {
        &self.samples[..self.history]
    }

    /// Takes the inputs, at most [`CHUNK`], after those that it holds, and how many.
    fn append(&mut self, inputs: &[f64]) -> usize {
        self.samples[self.history..][..inputs.len()].copy_from_slice(inputs);
        inputs.len()
    }

    /// The same of every second input from one on.
    fn append_every_second(&mut self, inputs: &[f64], from: usize) -> usize {
        // By pairs, which the compiler takes as vectors, as it does not take the steps of an iterator.
        let (pairs, last) = inputs.get(from..).unwrap_or_default().as_chunks::<2>();
        let count = pairs.len() + last.len();
        let samples = &mut self.samples[self.history..][..count];
        for (sample, &[input, _]) in samples.iter_mut().zip(pairs) {
            *sample = input;
        }
        if let (Some(sample), &[input]) = (samples.last_mut(), last) {
            *sample = input;
        }
        count
    }

    /// Keeps the last inputs once `count` new ones have been used.
    fn advance(&mut self, count: usize) {
        self.samples.copy_within(count..count + self.history, 0);
    }

    fn copy_from(&mut self, other: &Self) {
        self.samples[..self.history].copy_from_slice(other.held());
    }

    fn try_clone(&self) -> Result<Self, TryReserveError> {
        let mut copy = Self::new(self.history)?;
        copy.copy_from(self);
        Ok(copy)
    }
}

/// The state of one stage.
#[derive(Clone, Debug, PartialEq)]
enum State {
    /// A windowed stage's last inputs: of a decimator, those of even index, d of them, which the
    /// taps other than the middle one take, and those of odd index, (d + 1)/2, which the middle one
    /// takes; or, where its kernel takes them as they came, 2d of either kind in one line; of an
    /// interpolator, d inputs, and no line for the others. Of an edge, whose taps are not 0, the line of the odd ones of a
    /// decimator's holds d of them too.
    Windowed { taken: Line, middle: Line },
    /// An elliptic stage's sections; and the odd input before a decimator's next even one, which path 1 takes
    /// with that one.
    Elliptic { sections: Sections, pending: f64 },
}

impl State {
    /// An elliptic stage's sections, and the input that is pending.
    fn elliptic(&mut self) -> (&mut Sections, &mut f64) {
        let Self::Elliptic { sections, pending } = self else {
            unreachable!("a state of its stage");
        };
        (sections, pending)
    }

    /// A stage's state at rest, a decimator's (`decimating`) or an interpolator's, as its kernels take it.
    fn new(stage: &Stage, kernels: &Laid, decimating: bool) -> Result<Self, TryReserveError> {
        match stage {
            Stage::Edge(_) | Stage::Windowed(_) => {
                let [taken, middle] = histories(stage, kernels, decimating);
                Ok(Self::Windowed {
                    taken: Line::new(taken)?,
                    middle: Line::new(middle)?,
                })
            }
            Stage::Elliptic(design) => {
                let sections = Sections::new(design.coefficients.len(), decimating)?;
                Ok(Self::Elliptic { sections, pending: 0.0 })
            }
        }
    }

    /// Whether this state is one of this stage's, as [`State::new`] makes it.
    fn fits(&self, stage: &Stage, kernels: &Laid, decimating: bool) -> bool {
        match (self, stage) {
            (Self::Windowed { taken, middle }, Stage::Edge(_) | Stage::Windowed(_)) => {
                [taken.history, middle.history] == histories(stage, kernels, decimating)
            }
            (Self::Elliptic { sections, .. }, Stage::Elliptic(design)) => sections.count() == design.coefficients.len(),
            _ => false,
        }
    }

    /// Every state set to 0.
    fn zero(&mut self) {
        match self {
            Self::Windowed { taken, middle } => {
                taken.samples.fill(0.0);
                middle.samples.fill(0.0);
            }
            Self::Elliptic { sections, pending } => {
                sections.zero();
                *pending = 0.0;
            }
        }
    }

    /// This state made the same as another of the same stage's, without allocating.
    fn copy_from(&mut self, other: &Self) {
        match (self, other) {
            (
                Self::Windowed { taken, middle },
                Self::Windowed {
                    taken: from,
                    middle: from_middle,
                },
            ) => {
                taken.copy_from(from);
                middle.copy_from(from_middle);
            }
            (
                Self::Elliptic { sections, pending },
                Self::Elliptic {
                    sections: from,
                    pending: at,
                },
            ) => {
                sections.copy_from(from);
                *pending = *at;
            }
            _ => panic!("a state copied from another stage's"),
        }
    }

    /// The same state in memory of its own.
    fn try_clone(&self) -> Result<Self, TryReserveError> {
        Ok(match self {
            Self::Windowed { taken, middle } => Self::Windowed {
                taken: taken.try_clone()?,
                middle: middle.try_clone()?,
            },
            Self::Elliptic { sections, pending } => Self::Elliptic {
                sections: sections.try_clone()?,
                pending: *pending,
            },
        })
    }
}

/// How many inputs the two lines of an edge or a windowed stage hold, d the half of its taps but one, and of any other stage
/// none.
fn histories(stage: &Stage, kernels: &Laid, decimating: bool) -> [usize; 2] {
    let (half, others) = match stage {
        Stage::Edge(design) => (design.taps.len() - 1, design.taps.len() - 1),
        Stage::Windowed(design) => (design.taps.len() - 1, design.taps.len() / 2),
        Stage::Elliptic(_) => return [0; 2],
    };
    match kernels {
        _ if !decimating => [half, 0],
        Laid::Edge(_) | Laid::Windowed(_) if arch::Windowed::STRIDE == 2 => [2 * half, 0],
        _ => [half, others],
    }
}

/// The recursive states of these stages' states: each elliptic stage's sections' last outputs.
fn recursive(states: &[State]) -> impl Iterator<Item = f64> + '_ {
    states
        .iter()
        .filter_map(|state| match state {
            State::Windowed { .. } => None,
            State::Elliptic { sections, .. } => Some(sections),
        })
        .flat_map(Sections::outputs)
}

/// H and R of [`decimate`] for one signal.
const HALF: usize = CHUNK / 2 + 1;
const ROOM: usize = CHUNK + 2;

/// How many outputs of a windowed stage are summed together.
const TILE: usize = 32;

/// How many of a windowed stage's taps are taken between two visits to the sums in memory.
const TAPS: usize = 4;

/// For each output k of a windowed stage, Σⱼ c·hⱼ(xₖ₋₍d₋ⱼ₎/₂ + xₖ₋₍d₊ⱼ₎/₂) over the odd j from d down
/// to 1, c = `scale`, each pair's sum rounded and taken by one fused step: `line` holds x from d
/// samples before the first output's. [`TILE`] outputs are summed at a time, a few taps of each and
/// then the next's, so that vectors of any length serve them.
fn pairs(taps: &[f64], scale: f64, line: &[f64], out: &mut [f64]) {
    let (tiles, rest) = out.as_chunks_mut::<TILE>();
    let mut line = line;
    for tile in tiles {
        sums(taps, scale, line, tile);
        line = &line[TILE..];
    }
    sums(taps, scale, line, rest);
}

/// [`pairs`] for the outputs of one tile, or for what is left, at most a tile.
#[inline(always)]
fn sums(taps: &[f64], scale: f64, line: &[f64], out: &mut [f64]) {
    /// The kth term from the outermost one, of j = d − 2k: its tap, and the two inputs that it takes for the tile's first
    /// output. A function that is always inlined, as the loops below take vectors only where the compiler sees that the
    /// slices are as long as the tile.
    #[inline(always)]
    fn term<'a>(taps: &[f64], scale: f64, line: &'a [f64], count: usize, k: usize) -> (f64, &'a [f64], &'a [f64]) {
        let half = taps.len() - 1;
        (
            scale * taps[half - 2 * k],
            &line[half - k..][..count],
            &line[k..][..count],
        )
    }
    let count = out.len();
    out.fill(0.0);
    // The odd j up to d.
    let terms = taps.len() / 2;
    let term = |k: usize| term(taps, scale, line, count, k);
    let mut k = 0;
    while terms - k >= TAPS {
        let [(c0, new0, old0), (c1, new1, old1), (c2, new2, old2), (c3, new3, old3)] =
            [term(k), term(k + 1), term(k + 2), term(k + 3)];
        for i in 0..count {
            let sum = c0.mul_add(new0[i] + old0[i], out[i]);
            let sum = c1.mul_add(new1[i] + old1[i], sum);
            let sum = c2.mul_add(new2[i] + old2[i], sum);
            out[i] = c3.mul_add(new3[i] + old3[i], sum);
        }
        k += TAPS;
    }
    for k in k..terms {
        let (tap, new, old) = term(k);
        for i in 0..count {
            out[i] = tap.mul_add(new[i] + old[i], out[i]);
        }
    }
}

/// The state of a decimator for one channel: each stage's state, and whether its next input is an
/// odd one.
///
/// Stage ℓ takes its inputs xₙ and gives an output for each even n = 2k, from the inputs up to x₂ₖ,
/// so that the decimator gives its kth output at its input 2ᵐk. A windowed stage of 2d + 1 taps
/// gives Σⱼ hⱼ(x₂ₖ₋d₊ⱼ + x₂ₖ₋d₋ⱼ) over the odd j from d down to 1, each pair's sum rounded and taken by
/// one fused step, and the middle's input last, times h₀ = 1/2; an elliptic stage takes x₂ₖ through A₀
/// and x₂ₖ₋₁ through A₁, at half its input rate, and gives ((A₀e)ₖ + (A₁o)ₖ)/2, the half of the second
/// added to that of the first in one fused step.
#[derive(Clone, Debug, PartialEq)]
pub struct Decimator {
    states: Vec<State>,
    odd: Vec<bool>,
    resets: u64,
}

impl Decimator {
    /// A decimator of this plan at rest.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(plan: &Plan) -> Result<Self, TryReserveError> {
        let mut states = Vec::new();
        states.try_reserve_exact(plan.stages.len())?;
        for (stage, kernels) in plan.stages.iter().zip(&plan.kernels) {
            states.push(State::new(stage, kernels, true)?);
        }
        let mut odd = Vec::new();
        odd.try_reserve_exact(plan.stages.len())?;
        odd.resize(plan.stages.len(), false);
        Ok(Self { states, odd, resets: 0 })
    }

    /// How many outputs the next `inputs` inputs give: ⌈n/2⌉ or ⌊n/2⌋ of a stage's n inputs as its
    /// next input is an even or an odd one, from stage m down.
    #[must_use]
    pub fn outputs(&self, inputs: usize) -> usize {
        self.odd
            .iter()
            .rev()
            .fold(inputs, |n, &odd| if odd { n / 2 } else { n.div_ceil(2) })
    }

    /// Takes the inputs at the plan's highest rate and writes the outputs that they give at its base
    /// rate to the front of `output`, returning their count, [`Decimator::outputs`] of the inputs'.
    /// The rules of `flush` apply to the elliptic stages' states. It allocates nothing.
    ///
    /// # Panics
    ///
    /// If the decimator is not this plan's, or if `output` is shorter than the outputs.
    pub fn run(&mut self, plan: &Plan, input: &[f64], output: &mut [f64], flush: Flush) -> usize {
        decimate::<1, CHUNK, HALF, ROOM>(&mut [self], plan, &[input], &mut [output], flush)
    }

    /// Takes as many signals as there are decimators, each through its own by the same plan, and returns how many outputs
    /// of each it has written to the front of its place in `outputs`. Up to four signals at a time go through an
    /// elliptic stage side by side where the plan's level has kernels for it, which takes less time than one
    /// after another. Each signal's outputs keep the bounds of error of those of [`Decimator::run`]. It
    /// allocates nothing.
    ///
    /// # Panics
    ///
    /// If there are not as many inputs and outputs as decimators, if a decimator is not this plan's, if they have not all
    /// taken as many inputs since they were at rest, up to a multiple of 2ᵐ, if the inputs are not of one length, or if
    /// an output is shorter than the outputs.
    pub fn run_all(
        decimators: &mut [Self],
        plan: &Plan,
        inputs: &[&[f64]],
        outputs: &mut [&mut [f64]],
        flush: Flush,
    ) -> usize {
        assert!(
            inputs.len() == decimators.len() && outputs.len() == decimators.len(),
            "an input and an output for each decimator"
        );
        let mut written = 0;
        let mut from = 0;
        while from < decimators.len() {
            let taken = from..from + plan.side_by_side(decimators.len() - from);
            from = taken.end;
            let (decimators, inputs) = (&mut decimators[taken.clone()], &inputs[taken.clone()]);
            let outputs = &mut outputs[taken];
            written = if let (Some(decimators), Some(inputs), Some(outputs)) = (
                decimators.first_chunk_mut::<4>(),
                inputs.first_chunk(),
                outputs.first_chunk_mut(),
            ) {
                const HALF: usize = CHUNK / 4 + 1;
                const ROOM: usize = CHUNK / 2 + 2;
                decimate::<4, { CHUNK / 2 }, HALF, ROOM>(&mut decimators.each_mut(), plan, inputs, outputs, flush)
            } else if let (Some(decimators), Some(inputs), Some(outputs)) = (
                decimators.first_chunk_mut::<2>(),
                inputs.first_chunk(),
                outputs.first_chunk_mut(),
            ) {
                decimate::<2, CHUNK, HALF, ROOM>(&mut decimators.each_mut(), plan, inputs, outputs, flush)
            } else {
                decimators[0].run(plan, inputs[0], outputs[0], flush)
            };
        }
        written
    }

    /// Every state set to 0 and every stage's next input an even one, as a new decimator's.
    pub fn reset(&mut self) {
        self.states.iter_mut().for_each(State::zero);
        self.odd.fill(false);
    }

    /// The recursive states, those of the elliptic stages, to which the rules apply, as they are now.
    pub fn recursive_states(&self) -> impl Iterator<Item = f64> + '_ {
        recursive(&self.states)
    }

    /// How many recursive states the rules have set to 0 for not being finite, since the decimator
    /// was made or this count was last taken; the count is then 0.
    pub fn take_resets(&mut self) -> u64 {
        core::mem::take(&mut self.resets)
    }

    /// This decimator made the same as another of the same plan's, a snapshot of it taken or
    /// restored, without allocating.
    ///
    /// # Panics
    ///
    /// If the other is not of the same plan's shape.
    pub fn copy_from(&mut self, other: &Self) {
        assert_eq!(
            self.states.len(),
            other.states.len(),
            "a decimator copied from one of its plan"
        );
        for (state, from) in self.states.iter_mut().zip(&other.states) {
            state.copy_from(from);
        }
        self.odd.copy_from_slice(&other.odd);
        self.resets = other.resets;
    }

    /// The same decimator in memory of its own, for a snapshot.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn try_clone(&self) -> Result<Self, TryReserveError> {
        let mut states = Vec::new();
        states.try_reserve_exact(self.states.len())?;
        for state in &self.states {
            states.push(state.try_clone()?);
        }
        let mut odd = Vec::new();
        odd.try_reserve_exact(self.odd.len())?;
        odd.extend_from_slice(&self.odd);
        Ok(Self {
            states,
            odd,
            resets: self.resets,
        })
    }
}

/// A stage, and what of each signal goes through it at a time.
#[derive(Clone, Copy)]
struct At {
    /// The stage's place in the plan.
    place: usize,
    /// How many stages the inputs have gone through before.
    turn: usize,
    /// Whether the stage gives the outputs of the whole, and no other's inputs.
    last: bool,
    /// Where they begin among the inputs of the whole, and the outputs among those of the whole.
    start: usize,
    written: usize,
    /// How many inputs the stage has, and how many outputs.
    count: usize,
    given: usize,
}

/// A signal on its way through the stages: what one gives to the next lies in two places in turn.
struct Through<'a, 'b> {
    states: &'a mut [State],
    resets: &'a mut u64,
    input: &'a [f64],
    output: &'a mut [f64],
    kept: &'a mut [Kept<'b>; 2],
}

impl Through<'_, '_> {
    /// The state of a stage, with the count of what the rules set to 0, its inputs, and the room for its outputs.
    #[inline(always)]
    fn stage(&mut self, at: At) -> (&mut State, &mut u64, &[f64], Room<'_>) {
        let [one, other] = &mut *self.kept;
        let (from, to) = if at.turn.is_multiple_of(2) {
            (other, one)
        } else {
            (one, other)
        };
        let inputs = if at.turn == 0 {
            &self.input[at.start..][..at.count]
        } else {
            &from.numbers()[..at.count]
        };
        let outputs = if at.last {
            Room::over(&mut self.output[at.written..][..at.given])
        } else {
            to.room(at.given)
        };
        (&mut self.states[at.place], self.resets, inputs, outputs)
    }

    /// The last of the stage's inputs.
    fn last(&self, at: At) -> Option<f64> {
        let last = at.count.checked_sub(1)?;
        Some(if at.turn == 0 {
            self.input[at.start + last]
        } else {
            self.kept[(at.turn + 1) % 2].numbers()[last]
        })
    }
}

/// W signals, each through its own decimator of the plan, N inputs at a time, and the count of the outputs of each.
///
/// H is N/2 + 1, the most outputs of a stage, and R is N + 2, the most numbers in whole pairs of its inputs with one before
/// them: the stack holds no more than that, as each page that it takes is touched as a run begins.
fn decimate<const W: usize, const N: usize, const H: usize, const R: usize>(
    decimators: &mut [&mut Decimator; W],
    plan: &Plan,
    inputs: &[&[f64]; W],
    outputs: &mut [&mut [f64]; W],
    flush: Flush,
) -> usize {
    let length = inputs[0].len();
    assert!(
        decimators.iter().all(|decimator| decimator.is_of(plan)),
        "a decimator run with its own plan"
    );
    assert!(
        inputs[1..].iter().all(|input| input.len() == length)
            && decimators[1..]
                .iter()
                .all(|decimator| decimator.odd.iter().eq(&decimators[0].odd)),
        "signals of one length, whose decimators have taken as many inputs before"
    );
    if plan.stages.is_empty() {
        for (input, output) in inputs.iter().zip(outputs) {
            output[..length].copy_from_slice(input);
        }
        return length;
    }
    // The outputs of a stage, which are the next one's inputs, and the pairs of outputs of an elliptic stage's paths.
    let mut held = [const { [const { Scratch::<H>::new() }; 2] }; W];
    let mut kept = held.each_mut().map(|held| held.each_mut().map(Kept::new));
    let mut rooms = [const { Scratch::<R>::new() }; W];
    let mut odd = [const { None }; W];
    let mut each = decimators
        .iter_mut()
        .zip(&mut odd)
        .zip(inputs.iter().zip(outputs).zip(&mut kept));
    let mut signals: [Through<'_, '_>; W] = core::array::from_fn(|_| {
        let ((decimator, odd), ((input, output), kept)) = each.next().expect("a signal for each decimator");
        *odd = Some(&mut decimator.odd[..]);
        Through {
            states: &mut decimator.states,
            resets: &mut decimator.resets,
            input,
            output,
            kept,
        }
    });
    let mut odd = odd.map(|odd| odd.expect("whether each stage's next input is an odd one"));
    let mut written = 0;
    for start in (0..length).step_by(N) {
        let mut count = N.min(length - start);
        for (turn, place) in (0..plan.stages.len()).rev().enumerate() {
            let begins_odd = odd[0][place];
            let at = At {
                place,
                turn,
                last: place == 0,
                start,
                written,
                count,
                given: count.saturating_sub(usize::from(begins_odd)).div_ceil(2),
            };
            let kernels = &plan.kernels[place];
            match &plan.stages[place] {
                Stage::Edge(design) => {
                    for signal in &mut signals {
                        let (state, _, inputs, outputs) = signal.stage(at);
                        decimate_edge(design, kernels.edge(), state, begins_odd, inputs, outputs.numbers());
                    }
                }
                Stage::Windowed(design) => {
                    for signal in &mut signals {
                        let (state, _, inputs, outputs) = signal.stage(at);
                        decimate_windowed(design, kernels.windowed(), state, begins_odd, inputs, outputs);
                    }
                }
                Stage::Elliptic(design) => {
                    let coefficients = &design.coefficients;
                    decimate_elliptic(
                        coefficients,
                        kernels.elliptic(),
                        &mut signals,
                        at,
                        begins_odd,
                        &mut rooms,
                        flush,
                    );
                }
            }
            for odd in &mut odd {
                odd[place] ^= count % 2 == 1;
            }
            count = at.given;
        }
        written += count;
    }
    written
}

/// The inputs through an edge of a decimator, the first of them an odd one or not, into its outputs, one for each even
/// input. The odd taps take the even inputs and the even taps, the middle one among them, the odd inputs, each in a sum of
/// their own, which grow towards their middle as those of the other windowed stages do.
fn decimate_edge(
    design: &Design,
    kernels: Option<&[arch::Windowed; 2]>,
    state: &mut State,
    odd: bool,
    inputs: &[f64],
    outputs: &mut [f64],
) {
    let State::Windowed { taken, middle } = state else {
        unreachable!("a state of its stage");
    };
    let half = design.taps.len() - 1;
    // The first even input's place, and the first odd one's.
    let (even_from, odd_from) = (usize::from(odd), usize::from(!odd));
    let mut memory = Scratch::<HALF>::new();
    let sums = memory.zeros(outputs.len());
    match kernels {
        Some([of_odd, of_even]) if arch::Windowed::STRIDE == 2 => {
            let count = taken.append(inputs);
            let line = &taken.samples[even_from..];
            of_odd.down(line, &line[half..], Room::over(outputs));
            of_even.down(&line[1..], &line[half..], Room::over(sums));
            taken.advance(count);
        }
        kernels => {
            let count = taken.append_every_second(inputs, even_from);
            let others = middle.append_every_second(inputs, odd_from);
            let line = &middle.samples[even_from..];
            if let Some([of_odd, of_even]) = kernels {
                of_odd.down(&taken.samples, &taken.samples[half..], Room::over(outputs));
                of_even.down(line, &line[half - 1..], Room::over(sums));
            } else {
                pairs(&design.taps, 1.0, &taken.samples, outputs);
                every_second(&design.taps, 1.0, line, sums);
            }
            taken.advance(count);
            middle.advance(others);
        }
    }
    for (y, sum) in outputs.iter_mut().zip(&*sums) {
        *y += sum;
    }
}

/// The sums of an edge's even taps, h₀ in the middle among them, over a line that begins with the oldest input that the first
/// of them takes.
fn every_second(taps: &[f64], scale: f64, line: &[f64], out: &mut [f64]) {
    let taps = &taps[..taps.len() - 1];
    pairs(taps, scale, line, out);
    let middle = scale * taps[0];
    for (sum, input) in out.iter_mut().zip(&line[taps.len() / 2..]) {
        *sum = middle.mul_add(*input, *sum);
    }
}

/// The inputs through one windowed stage of a decimator, the first of them an odd one or not, into its outputs, one for
/// each even input.
fn decimate_windowed(
    design: &Design,
    kernel: Option<&arch::Windowed>,
    state: &mut State,
    odd: bool,
    inputs: &[f64],
    outputs: Room<'_>,
) {
    let State::Windowed { taken, middle } = state else {
        unreachable!("a state of its stage");
    };
    // The first even input's place, and the first odd one's.
    let (even_from, odd_from) = (usize::from(odd), usize::from(!odd));
    match kernel {
        // The outputs' inputs lie two apart in the line, and the middle ones between them.
        Some(kernel) if arch::Windowed::STRIDE == 2 => {
            let count = taken.append(inputs);
            let line = &taken.samples[even_from..];
            kernel.down(line, &line[design.taps.len() - 1..], outputs);
            taken.advance(count);
        }
        kernel => {
            let count = taken.append_every_second(inputs, even_from);
            let others = middle.append_every_second(inputs, odd_from);
            // The middle of an output's window is the odd input (d + 1)/2 before the one that
            // follows its even input.
            let between = &middle.samples[even_from..];
            if let Some(kernel) = kernel {
                kernel.down(&taken.samples, between, outputs);
            } else {
                let (outputs, tap) = (outputs.numbers(), design.taps[0]);
                pairs(&design.taps, 1.0, &taken.samples, outputs);
                for (y, middle) in outputs.iter_mut().zip(between) {
                    *y = tap.mul_add(*middle, *y);
                }
            }
            taken.advance(count);
            middle.advance(others);
        }
    }
}

/// The inputs of W signals through one elliptic stage of a decimator, the first of them odd ones or not, into their
/// outputs, one for each even input.
fn decimate_elliptic<const W: usize, const R: usize>(
    coefficients: &[f64],
    kernels: Option<&arch::Paths>,
    signals: &mut [Through<'_, '_>; W],
    at: At,
    odd: bool,
    rooms: &mut [Scratch<R>; W],
    flush: Flush,
) {
    // Each even input goes with the odd one before it, the first with the one held where it opens the chunk.
    let paired = (2 * at.given).saturating_sub(usize::from(!odd));
    // Where the next input is an even one, the last was an odd one, and waits for it.
    let waits = odd == (at.count % 2 == 1);
    let mut each = signals.iter_mut().zip(&mut *rooms);
    let stands = kernels.and_then(|kernels| {
        kernels.down::<W>(at.given, flush, || {
            let (signal, room) = each.next().expect("a signal for each place");
            let (state, _, inputs, outputs) = signal.stage(at);
            let (sections, pending) = state.elliptic();
            arch::Down {
                states: sections.both(),
                pending: (!odd).then_some(*pending),
                inputs: &inputs[..paired],
                pairs: room.room(),
                outputs,
            }
        })
    });
    let (tried, stands) = (stands.is_some(), stands.unwrap_or([false; W]));
    for ((signal, room), stands) in signals.iter_mut().zip(rooms).zip(stands) {
        if stands {
            signal.states[at.place].elliptic().0.turn();
        } else if at.given > 0 {
            let (state, resets, inputs, outputs) = signal.stage(at);
            let (sections, pending) = state.elliptic();
            let pending = (!odd).then_some(*pending);
            let pairs = room.zeros(2 * at.given).as_chunks_mut().0;
            let lay = |pairs: &mut [[f64; 2]]| {
                let mut inputs = pending.into_iter().chain(inputs[..paired].iter().copied());
                for number in pairs.as_flattened_mut() {
                    *number = inputs.next().expect("a pair of inputs for each output");
                }
            };
            sections.take(coefficients, pairs, lay, tried, flush, resets);
            arch::halves(pairs, outputs.numbers());
        }
        let last = signal.last(at).filter(|_| waits);
        let (sections, pending) = signal.states[at.place].elliptic();
        sections.settle(flush);
        if let Some(last) = last {
            *pending = last;
        }
    }
}

impl Decimator {
    /// Whether its states are those of this plan's stages.
    fn is_of(&self, plan: &Plan) -> bool {
        fit(&self.states, plan, true)
    }
}

impl Interpolator {
    /// Whether its states are those of this plan's stages.
    fn is_of(&self, plan: &Plan) -> bool {
        fit(&self.states, plan, false)
    }
}

/// Whether these states are those of this plan's stages, a decimator's or an interpolator's.
fn fit(states: &[State], plan: &Plan, decimating: bool) -> bool {
    let mut each = states.iter().zip(plan.stages.iter().zip(&plan.kernels));
    states.len() == plan.stages.len() && each.all(|(state, (stage, kernels))| state.fits(stage, kernels, decimating))
}

/// The state of an interpolator for one channel: each stage's state.
///
/// Stage ℓ takes its inputs xₖ and gives two outputs for each, y₂ₖ and y₂ₖ₊₁, twice the response of
/// its filter to its input with a 0 inserted after each sample, so that its passband's gain is 1. A
/// windowed stage of 2d + 1 taps gives y₂ₖ = Σⱼ 2hⱼ(xₖ₋₍d₋ⱼ₎/₂ + xₖ₋₍d₊ⱼ₎/₂) over the odd j from d down
/// to 1, each pair's sum rounded and taken by one fused step, and y₂ₖ₊₁ = xₖ₋₍d₋₁₎/₂, the middle's tap
/// 2h₀ = 1; an elliptic stage gives y₂ₖ = (A₀x)ₖ and y₂ₖ₊₁ = (A₁x)ₖ, each path at its input's rate.
#[derive(Clone, Debug, PartialEq)]
pub struct Interpolator {
    states: Vec<State>,
    resets: u64,
}

impl Interpolator {
    /// An interpolator of this plan at rest.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(plan: &Plan) -> Result<Self, TryReserveError> {
        let mut states = Vec::new();
        states.try_reserve_exact(plan.stages.len())?;
        for (stage, kernels) in plan.stages.iter().zip(&plan.kernels) {
            states.push(State::new(stage, kernels, false)?);
        }
        Ok(Self { states, resets: 0 })
    }

    /// Takes the inputs at the plan's base rate and writes the 2ᵐ outputs that each gives at its
    /// highest rate to the front of `output`, returning their count. The rules of `flush` apply to
    /// the elliptic stages' states. It allocates nothing.
    ///
    /// # Panics
    ///
    /// If the interpolator is not this plan's, or if `output` is shorter than 2ᵐ times the inputs.
    pub fn run(&mut self, plan: &Plan, input: &[f64], output: &mut [f64], flush: Flush) -> usize {
        interpolate::<1, CHUNK>(&mut [self], plan, 0, &[input], &mut [output], flush)
    }

    /// Takes as many signals as there are interpolators, each through its own by the same plan, and returns how many
    /// outputs of each it has written to the front of its place in `outputs`. Up to four signals at a time go
    /// through an elliptic stage side by side where the plan's level has kernels for it, which takes less time
    /// than one after another. Each signal's outputs keep the bounds of error of those of
    /// [`Interpolator::run`]. It allocates nothing.
    ///
    /// # Panics
    ///
    /// If there are not as many inputs and outputs as interpolators, if an interpolator is not this plan's, if the inputs
    /// are not of one length, or if an output is shorter than 2ᵐ times the inputs.
    pub fn run_all(
        interpolators: &mut [Self],
        plan: &Plan,
        inputs: &[&[f64]],
        outputs: &mut [&mut [f64]],
        flush: Flush,
    ) -> usize {
        assert!(
            inputs.len() == interpolators.len() && outputs.len() == interpolators.len(),
            "an input and an output for each interpolator"
        );
        let mut written = 0;
        let mut from = 0;
        while from < interpolators.len() {
            let taken = from..from + plan.side_by_side(interpolators.len() - from);
            from = taken.end;
            let (interpolators, inputs) = (&mut interpolators[taken.clone()], &inputs[taken.clone()]);
            let outputs = &mut outputs[taken];
            written = if let (Some(interpolators), Some(inputs), Some(outputs)) = (
                interpolators.first_chunk_mut::<4>(),
                inputs.first_chunk(),
                outputs.first_chunk_mut(),
            ) {
                interpolate::<4, { CHUNK / 2 }>(&mut interpolators.each_mut(), plan, 0, inputs, outputs, flush)
            } else if let (Some(interpolators), Some(inputs), Some(outputs)) = (
                interpolators.first_chunk_mut::<2>(),
                inputs.first_chunk(),
                outputs.first_chunk_mut(),
            ) {
                interpolate::<2, CHUNK>(&mut interpolators.each_mut(), plan, 0, inputs, outputs, flush)
            } else {
                interpolators[0].run(plan, inputs[0], outputs[0], flush)
            };
        }
        written
    }

    /// Every state set to 0, as a new interpolator's.
    pub fn reset(&mut self) {
        self.states.iter_mut().for_each(State::zero);
    }

    /// The recursive states, those of the elliptic stages, to which the rules apply, as they are now.
    pub fn recursive_states(&self) -> impl Iterator<Item = f64> + '_ {
        recursive(&self.states)
    }

    /// How many recursive states the rules have set to 0 for not being finite, since the
    /// interpolator was made or this count was last taken; the count is then 0.
    pub fn take_resets(&mut self) -> u64 {
        core::mem::take(&mut self.resets)
    }

    /// This interpolator made the same as another of the same plan's, a snapshot of it taken or
    /// restored, without allocating.
    ///
    /// # Panics
    ///
    /// If the other is not of the same plan's shape.
    pub fn copy_from(&mut self, other: &Self) {
        assert_eq!(
            self.states.len(),
            other.states.len(),
            "an interpolator copied from one of its plan"
        );
        for (state, from) in self.states.iter_mut().zip(&other.states) {
            state.copy_from(from);
        }
        self.resets = other.resets;
    }

    /// The same interpolator in memory of its own, for a snapshot.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn try_clone(&self) -> Result<Self, TryReserveError> {
        let mut states = Vec::new();
        states.try_reserve_exact(self.states.len())?;
        for state in &self.states {
            states.push(state.try_clone()?);
        }
        Ok(Self {
            states,
            resets: self.resets,
        })
    }
}

/// W signals, each through its own interpolator of the plan from stage `first` on, and the count of the outputs of each. At
/// most N numbers of a signal lie between two stages: as many stages as double one input to that go together, and
/// the others take the outputs of these as their inputs.
fn interpolate<const W: usize, const N: usize>(
    interpolators: &mut [&mut Interpolator; W],
    plan: &Plan,
    first: usize,
    inputs: &[&[f64]; W],
    outputs: &mut [&mut [f64]; W],
    flush: Flush,
) -> usize {
    let length = inputs[0].len();
    assert!(
        interpolators.iter().all(|interpolator| interpolator.is_of(plan)),
        "an interpolator run with its own plan"
    );
    assert!(
        inputs.iter().all(|input| input.len() == length),
        "signals of one length"
    );
    let stages = plan.stages.len() - first;
    if stages == 0 {
        for (input, output) in inputs.iter().zip(&mut *outputs) {
            output[..length].copy_from_slice(input);
        }
        return length;
    }
    let together = usize::try_from(N.ilog2()).map_or(stages, |most| stages.min(most));
    let rest = stages - together;
    let few = N >> together;
    // The outputs of a stage that are the inputs of another one.
    let mut held = [const { [const { Scratch::<N>::new() }; 2] }; W];
    let mut kept = held.each_mut().map(|held| held.each_mut().map(Kept::new));
    let mut written = 0;
    for start in (0..length).step_by(few) {
        let mut count = few.min(length - start);
        let mut each = interpolators
            .iter_mut()
            .zip(inputs)
            .zip(outputs.iter_mut().zip(&mut kept));
        let mut signals: [Through<'_, '_>; W] = core::array::from_fn(|_| {
            let ((interpolator, input), (output, kept)) = each.next().expect("a signal for each interpolator");
            Through {
                states: &mut interpolator.states,
                resets: &mut interpolator.resets,
                input,
                output,
                kept,
            }
        });
        for turn in 0..together {
            let place = first + turn;
            let at = At {
                place,
                turn,
                last: turn + 1 == stages,
                start,
                written,
                count,
                given: 2 * count,
            };
            let kernels = &plan.kernels[place];
            match &plan.stages[place] {
                Stage::Edge(design) => {
                    for signal in &mut signals {
                        let (state, _, inputs, outputs) = signal.stage(at);
                        interpolate_edge(design, kernels.edge(), state, inputs, outputs.numbers());
                    }
                }
                Stage::Windowed(design) => {
                    for signal in &mut signals {
                        let (state, _, inputs, outputs) = signal.stage(at);
                        interpolate_windowed(design, kernels.windowed(), state, inputs, outputs);
                    }
                }
                Stage::Elliptic(design) => {
                    interpolate_elliptic(&design.coefficients, kernels.elliptic(), &mut signals, at, flush);
                }
            }
            count = at.given;
        }
        if rest > 0 {
            let made = kept
                .each_ref()
                .map(|kept| &kept[usize::from(together % 2 == 0)].numbers()[..count]);
            let mut left = outputs.each_mut().map(|output| &mut output[written..]);
            interpolate::<W, N>(interpolators, plan, first + together, &made, &mut left, flush);
            count <<= rest;
        }
        written += count;
    }
    written
}

/// The inputs through an edge of an interpolator into their outputs, two for each: twice the sum of the odd taps, and twice
/// that of the even ones.
fn interpolate_edge(
    design: &Design,
    kernels: Option<&[arch::Windowed; 2]>,
    state: &mut State,
    inputs: &[f64],
    outputs: &mut [f64],
) {
    let State::Windowed { taken, .. } = state else {
        unreachable!("a state of its stage");
    };
    let half = taken.history;
    let count = taken.append(inputs);
    let line = &taken.samples[..];
    let mut memory = [const { Scratch::<CHUNK>::new() }; 2];
    let [first, second] = &mut memory;
    if let Some([of_odd, of_even]) = kernels {
        // The kernels put an input after each sum, in whose place the other sum comes.
        let sums = first.zeros(2 * count);
        of_odd.up(line, &line[half..], Room::over(outputs));
        of_even.up(&line[1..], &line[half..], Room::over(sums));
        for (out, sum) in outputs.as_chunks_mut::<2>().0.iter_mut().zip(sums.as_chunks::<2>().0) {
            out[1] = sum[0];
        }
    } else {
        let (odd, even) = (first.zeros(count), second.zeros(count));
        pairs(&design.taps, 2.0, line, odd);
        every_second(&design.taps, 2.0, &line[1..], even);
        for (out, (&odd, &even)) in outputs.as_chunks_mut::<2>().0.iter_mut().zip(odd.iter().zip(&*even)) {
            *out = [odd, even];
        }
    }
    taken.advance(count);
}

/// The inputs through one windowed stage of an interpolator into their outputs, two for each.
fn interpolate_windowed(
    design: &Design,
    kernel: Option<&arch::Windowed>,
    state: &mut State,
    inputs: &[f64],
    outputs: Room<'_>,
) {
    let State::Windowed { taken, .. } = state else {
        unreachable!("a state of its stage");
    };
    let count = taken.append(inputs);
    if let Some(kernel) = kernel {
        let line = &taken.samples[..];
        // The middle's input is (d − 1)/2 before the output's own.
        kernel.up(line, &line[taken.history.div_ceil(2)..], outputs);
    } else {
        let mut memory = Scratch::<CHUNK>::new();
        let sums = memory.zeros(count);
        pairs(&design.taps, 2.0, &taken.samples, sums);
        // The middle's input is (d − 1)/2 before the output's own.
        let half = taken.history;
        let middle = &taken.samples[half - (half - 1) / 2..];
        let outputs = outputs.numbers().as_chunks_mut::<2>().0;
        for ((out, &sum), &middle) in outputs.iter_mut().zip(&*sums).zip(middle) {
            *out = [sum, middle];
        }
    }
    taken.advance(count);
}

/// The inputs of W signals through one elliptic stage of an interpolator into their outputs, two for each.
fn interpolate_elliptic<const W: usize>(
    coefficients: &[f64],
    kernels: Option<&arch::Paths>,
    signals: &mut [Through<'_, '_>; W],
    at: At,
    flush: Flush,
) {
    let mut each = signals.iter_mut();
    let stands = kernels.and_then(|kernels| {
        kernels.up::<W>(at.count, flush, || {
            let (state, _, inputs, outputs) = each.next().expect("a signal for each place").stage(at);
            arch::Up {
                states: state.elliptic().0.both(),
                inputs,
                outputs,
            }
        })
    });
    let (tried, stands) = (stands.is_some(), stands.unwrap_or([false; W]));
    for (signal, stands) in signals.iter_mut().zip(stands) {
        if stands {
            signal.states[at.place].elliptic().0.turn();
        } else {
            let (state, resets, inputs, outputs) = signal.stage(at);
            let (sections, pairs) = (state.elliptic().0, outputs.numbers().as_chunks_mut().0);
            let lay = |pairs: &mut [[f64; 2]]| {
                for (pair, input) in pairs.iter_mut().zip(inputs) {
                    *pair = [*input; 2];
                }
            };
            sections.take(coefficients, pairs, lay, tried, flush, resets);
        }
        signal.states[at.place].elliptic().0.settle(flush);
    }
}
