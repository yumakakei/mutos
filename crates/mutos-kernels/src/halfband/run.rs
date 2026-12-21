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
//! through one stage after another, each of whose outputs is the same operations on the same samples
//! however the input is divided.

#![expect(
    clippy::inline_always,
    reason = "these have to be part of the loops that call them for the compiler to take those as vectors"
)]

use std::collections::TryReserveError;

use super::{Plan, Stage};
use crate::cascade::{CHUNK, Rules, Step, cascade};
use crate::flush::Flush;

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
    /// A line of `history` inputs, all 0, and none at all where it holds none.
    fn new(history: usize) -> Result<Self, TryReserveError> {
        let length = if history == 0 { 0 } else { history + CHUNK };
        let mut samples = Vec::new();
        samples.try_reserve_exact(length)?;
        samples.resize(length, 0.0);
        Ok(Self { samples, history })
    }

    fn held(&self) -> &[f64] {
        &self.samples[..self.history]
    }

    /// Takes the inputs, at most [`CHUNK`], after those that it holds, and how many.
    fn append(&mut self, inputs: impl Iterator<Item = f64>) -> usize {
        let mut count = 0;
        for (sample, input) in self.samples[self.history..].iter_mut().zip(inputs) {
            *sample = input;
            count += 1;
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
    /// takes; of an interpolator, d inputs, and no line for the others.
    Windowed { taken: Line, middle: Line },
    /// An elliptic stage's sections, path 0's and then path 1's, each its last input and output, as
    /// [`cascade`] keeps them; and path 1's output for the odd input before the next even one, which
    /// a decimator holds.
    Elliptic { sections: Vec<[f64; 4]>, pending: f64 },
}

impl State {
    /// A stage's state at rest, a decimator's (`decimating`) or an interpolator's.
    fn new(stage: &Stage, decimating: bool) -> Result<Self, TryReserveError> {
        match stage {
            Stage::Windowed(design) => {
                let half = design.taps.len() - 1;
                Ok(Self::Windowed {
                    taken: Line::new(half)?,
                    middle: Line::new(if decimating { half.div_ceil(2) } else { 0 })?,
                })
            }
            Stage::Elliptic(design) => {
                let mut sections = Vec::new();
                sections.try_reserve_exact(design.coefficients.len())?;
                sections.resize(design.coefficients.len(), [0.0; 4]);
                Ok(Self::Elliptic { sections, pending: 0.0 })
            }
        }
    }

    /// Whether this state is one of this stage's, as [`State::new`] makes it.
    fn fits(&self, stage: &Stage, decimating: bool) -> bool {
        match (self, stage) {
            (Self::Windowed { taken, middle }, Stage::Windowed(design)) => {
                let half = design.taps.len() - 1;
                taken.history == half && middle.history == if decimating { half.div_ceil(2) } else { 0 }
            }
            (Self::Elliptic { sections, .. }, Stage::Elliptic(design)) => sections.len() == design.coefficients.len(),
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
                sections.fill([0.0; 4]);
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
                sections.copy_from_slice(from);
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
            Self::Elliptic { sections, pending } => {
                let mut copy = Vec::new();
                copy.try_reserve_exact(sections.len())?;
                copy.extend_from_slice(sections);
                Self::Elliptic {
                    sections: copy,
                    pending: *pending,
                }
            }
        })
    }
}

/// The recursive states of these stages' states: each elliptic stage's sections' last outputs.
fn recursive(states: &[State]) -> impl Iterator<Item = f64> + '_ {
    states.iter().flat_map(|state| {
        let sections: &[[f64; 4]] = match state {
            State::Windowed { .. } => &[],
            State::Elliptic { sections, .. } => sections,
        };
        sections.iter().map(|&[_, y, _, _]| y)
    })
}

/// A section (a + z⁻¹)/(1 + az⁻¹) of an elliptic stage's path, at the path's rate, half the stage's
/// higher rate: y = (ax + x₁) − ay₁, each of the two in one fused step, that with the section's own
/// last output the last, which the next step waits for.
#[derive(Clone, Copy)]
struct Allpass;

impl Step<1> for Allpass {
    // The last input only holds a past sample.
    const RULED: &'static [usize] = &[1];
    const SIDE_BY_SIDE: &'static [(usize, usize)] = &[(4, 128)];

    #[inline(always)]
    fn step(self, [a]: [f64; 1], [x1, y1, _, _]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
        let y = (-a).mul_add(y1, a.mul_add(x, x1));
        (y, [x, y, 0.0, 0.0])
    }
}

/// One path of an elliptic stage, path 0 or 1, over its samples in place: its sections in the order
/// of their coefficients, of which path 0 takes the odd-numbered and path 1 the even-numbered.
fn path(coefficients: &[f64], sections: &mut [[f64; 4]], which: usize, samples: &mut [f64], rules: &mut Rules<'_>) {
    let first = coefficients.len().div_ceil(2);
    let held = if which == 0 {
        &mut sections[..first]
    } else {
        &mut sections[first..]
    };
    cascade::<_, 1, 4>(Allpass, |l| [coefficients[2 * l + which]], held, samples, rules);
}

/// How many outputs of a windowed stage are summed together.
const TILE: usize = 32;

/// How many of a windowed stage's taps are taken between two visits to the sums in memory.
const TAPS: usize = 4;

/// For each output k of a windowed stage, Σⱼ c·hⱼ(xₖ₋₍d₋ⱼ₎/₂ + xₖ₋₍d₊ⱼ₎/₂) over the odd j from d down
/// to 1, c = `scale`, each pair's sum rounded and taken by one fused step: `line` holds x from d
/// samples before the first output's. [`TILE`] outputs are summed at a time, a few taps of each and
/// then the next's, so that vectors of any length serve them; each output takes its own terms in the
/// same order whichever tile it lies in.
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
    let half = taps.len() - 1;
    let count = out.len();
    out.fill(0.0);
    // The tap of j and the two inputs that it takes for the tile's first output.
    let term = |j: usize| {
        let (newer, older) = (half - (half - j) / 2, half - usize::midpoint(half, j));
        (
            scale * taps[j],
            &line[newer..newer + count],
            &line[older..older + count],
        )
    };
    let mut j = half;
    while j >= 2 * TAPS {
        let terms = [term(j), term(j - 2), term(j - 4), term(j - 6)];
        let [(c0, new0, old0), (c1, new1, old1), (c2, new2, old2), (c3, new3, old3)] = terms;
        for i in 0..count {
            let sum = c0.mul_add(new0[i] + old0[i], out[i]);
            let sum = c1.mul_add(new1[i] + old1[i], sum);
            let sum = c2.mul_add(new2[i] + old2[i], sum);
            out[i] = c3.mul_add(new3[i] + old3[i], sum);
        }
        j -= 2 * TAPS;
    }
    loop {
        let (tap, new, old) = term(j);
        for i in 0..count {
            out[i] = tap.mul_add(new[i] + old[i], out[i]);
        }
        if j == 1 {
            return;
        }
        j -= 2;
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
        for stage in &plan.stages {
            states.push(State::new(stage, true)?);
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
        assert!(
            self.states.len() == plan.stages.len()
                && self
                    .states
                    .iter()
                    .zip(&plan.stages)
                    .all(|(state, stage)| state.fits(stage, true)),
            "a decimator run with its own plan",
        );
        let mut rules = Rules {
            flush,
            resets: &mut self.resets,
        };
        let mut block = [0.0; CHUNK];
        let mut written = 0;
        for input in input.chunks(CHUNK) {
            let mut count = input.len();
            block[..count].copy_from_slice(input);
            for ((stage, state), odd) in plan.stages.iter().zip(&mut self.states).zip(&mut self.odd).rev() {
                count = decimate(stage, state, odd, &mut block[..count], &mut rules);
            }
            output[written..written + count].copy_from_slice(&block[..count]);
            written += count;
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

/// A chunk of inputs through one stage of a decimator, in place, and the count of its outputs, one
/// for each even input.
fn decimate(stage: &Stage, held: &mut State, odd: &mut bool, block: &mut [f64], rules: &mut Rules<'_>) -> usize {
    // The first even input's place in the chunk, and the first odd one's.
    let (even_from, odd_from) = (usize::from(*odd), usize::from(!*odd));
    *odd ^= block.len() % 2 == 1;
    let every_second = |from: usize| block.iter().skip(from).step_by(2).copied();
    match (stage, held) {
        (Stage::Windowed(design), State::Windowed { taken, middle }) => {
            let count = taken.append(every_second(even_from));
            let others = middle.append(every_second(odd_from));
            let out = &mut block[..count];
            pairs(&design.taps, 1.0, &taken.samples, out);
            // The middle of an output's window is the odd input (d + 1)/2 before the one that
            // follows its even input.
            for (y, middle) in out.iter_mut().zip(&middle.samples[even_from..]) {
                *y = design.taps[0].mul_add(*middle, *y);
            }
            taken.advance(count);
            middle.advance(others);
            count
        }
        (Stage::Elliptic(design), State::Elliptic { sections, pending }) => {
            let mut first = [0.0; CHUNK / 2 + 1];
            // The second path's output for the odd input before the chunk, and its outputs.
            let mut second = [0.0; CHUNK / 2 + 1];
            second[0] = *pending;
            let count = gather(&mut first, every_second(even_from));
            let others = gather(&mut second[1..], every_second(odd_from));
            path(&design.coefficients, sections, 0, &mut first[..count], rules);
            path(&design.coefficients, sections, 1, &mut second[1..=others], rules);
            for ((y, &first), &second) in block.iter_mut().zip(&first[..count]).zip(&second[even_from..]) {
                *y = 0.5_f64.mul_add(first, 0.5 * second);
            }
            *pending = second[others];
            count
        }
        _ => unreachable!("a state of its stage"),
    }
}

/// The samples to the front of `out`, and their count.
fn gather(out: &mut [f64], samples: impl Iterator<Item = f64>) -> usize {
    let mut count = 0;
    for (out, sample) in out.iter_mut().zip(samples) {
        *out = sample;
        count += 1;
    }
    count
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
        for stage in &plan.stages {
            states.push(State::new(stage, false)?);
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
        assert!(
            self.states.len() == plan.stages.len()
                && self
                    .states
                    .iter()
                    .zip(&plan.stages)
                    .all(|(state, stage)| state.fits(stage, false)),
            "an interpolator run with its own plan",
        );
        let mut rules = Rules {
            flush,
            resets: &mut self.resets,
        };
        // Few enough inputs at a time that their outputs, which the stages make in place in the
        // output, stay in the first cache.
        let stages = u32::try_from(plan.stages.len()).unwrap_or(u32::MAX);
        let few = CHUNK.checked_shr(stages).unwrap_or(0).max(1);
        let mut written = 0;
        for input in input.chunks(few) {
            let mut count = input.len();
            let out = &mut output[written..];
            out[..count].copy_from_slice(input);
            for (stage, state) in plan.stages.iter().zip(&mut self.states) {
                interpolate(stage, state, &mut out[..2 * count], &mut rules);
                count *= 2;
            }
            written += count;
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

/// The inputs in the first half of `out` through one stage of an interpolator, their outputs, two for
/// each, over all of it.
fn interpolate(stage: &Stage, held: &mut State, out: &mut [f64], rules: &mut Rules<'_>) {
    let count = out.len() / 2;
    // The inputs wait in the second half: a chunk's outputs end no later than its inputs do.
    out.copy_within(..count, count);
    let (mut first, mut second) = ([0.0; CHUNK], [0.0; CHUNK]);
    for start in (0..count).step_by(CHUNK) {
        let chunk = CHUNK.min(count - start);
        let inputs = count + start..count + start + chunk;
        let (first, second) = (&mut first[..chunk], &mut second[..chunk]);
        match (stage, &mut *held) {
            (Stage::Windowed(design), State::Windowed { taken, .. }) => {
                taken.append(out[inputs].iter().copied());
                pairs(&design.taps, 2.0, &taken.samples, first);
                // The middle's input is (d − 1)/2 before the output's own.
                let half = taken.history;
                second.copy_from_slice(&taken.samples[half - (half - 1) / 2..][..chunk]);
                taken.advance(chunk);
            }
            (Stage::Elliptic(design), State::Elliptic { sections, .. }) => {
                first.copy_from_slice(&out[inputs]);
                second.copy_from_slice(first);
                path(&design.coefficients, sections, 0, first, rules);
                path(&design.coefficients, sections, 1, second, rules);
            }
            _ => unreachable!("a state of its stage"),
        }
        let pairs = out[2 * start..2 * (start + chunk)].as_chunks_mut::<2>().0;
        for ((out, &first), &second) in pairs.iter_mut().zip(first.iter()).zip(second.iter()) {
            *out = [first, second];
        }
    }
}
