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
use crate::arch;
use crate::cascade::{CHUNK, Rules, Step, cascade};
use crate::flush::Flush;
use crate::level::Level;
use crate::scratch::Scratch;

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
    /// takes; or, where its kernel takes them as they came, 2d of either kind in one line; of an
    /// interpolator, d inputs, and no line for the others.
    Windowed { taken: Line, middle: Line },
    /// An elliptic stage's sections, path 0's and then path 1's, each its last input and output, as
    /// [`cascade`] keeps them; and the odd input before a decimator's next even one, which path 1 takes
    /// with that one.
    Elliptic { sections: Vec<[f64; 4]>, pending: f64 },
}

impl State {
    /// A stage's state at rest, a decimator's (`decimating`) or an interpolator's, with its kernel's
    /// layout of a windowed stage's taps.
    fn new(stage: &Stage, kernel: Option<&arch::Windowed>, decimating: bool) -> Result<Self, TryReserveError> {
        match stage {
            Stage::Windowed(design) => {
                let [taken, middle] = histories(design.taps.len() - 1, kernel, decimating);
                Ok(Self::Windowed {
                    taken: Line::new(taken)?,
                    middle: Line::new(middle)?,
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
    fn fits(&self, stage: &Stage, kernel: Option<&arch::Windowed>, decimating: bool) -> bool {
        match (self, stage) {
            (Self::Windowed { taken, middle }, Stage::Windowed(design)) => {
                [taken.history, middle.history] == histories(design.taps.len() - 1, kernel, decimating)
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

/// How many inputs the two lines of a windowed stage of d = `half` hold.
fn histories(half: usize, kernel: Option<&arch::Windowed>, decimating: bool) -> [usize; 2] {
    match (decimating, kernel) {
        (false, _) => [half, 0],
        (true, Some(_)) if arch::Windowed::STRIDE == 2 => [2 * half, 0],
        (true, _) => [half, half.div_ceil(2)],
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

/// Both paths over pairs of samples in place, lane 0 a sample of path `first` and lane 1 one of the other,
/// by the level's kernel where it has one and the rules concern no state; else by [`path`], one after the
/// other, on the pairs that `fill` writes anew.
fn both_paths(
    level: Level,
    coefficients: &[f64],
    sections: &mut [[f64; 4]],
    first: usize,
    pairs: &mut [[f64; 2]],
    fill: impl Fn(&mut [[f64; 2]]),
    rules: &mut Rules<'_>,
) {
    fill(pairs);
    if arch::paths(level, coefficients, first, sections, pairs, rules.flush) {
        return;
    }
    fill(pairs);
    let mut lane = Scratch::<CHUNK>::new();
    let lane = lane.zeros(pairs.len());
    for which in 0..2 {
        for (sample, pair) in lane.iter_mut().zip(&*pairs) {
            *sample = pair[first ^ which];
        }
        path(coefficients, sections, which, lane, rules);
        for (sample, pair) in lane.iter().zip(&mut *pairs) {
            pair[first ^ which] = *sample;
        }
    }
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
        for (stage, kernel) in plan.stages.iter().zip(&plan.windowed) {
            states.push(State::new(stage, kernel.as_ref(), true)?);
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
                    .zip(plan.stages.iter().zip(&plan.windowed))
                    .all(|(state, (stage, kernel))| state.fits(stage, kernel.as_ref(), true)),
            "a decimator run with its own plan",
        );
        let mut rules = Rules {
            flush,
            resets: &mut self.resets,
        };
        let mut block = Scratch::<CHUNK>::new();
        let mut written = 0;
        for input in input.chunks(CHUNK) {
            let mut count = input.len();
            let block = block.copy_of(input);
            let stages = plan.stages.iter().zip(&plan.windowed);
            for ((stage, state), odd) in stages.zip(&mut self.states).zip(&mut self.odd).rev() {
                count = decimate(plan.level, stage, state, odd, &mut block[..count], &mut rules);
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
fn decimate(
    level: Level,
    stage: (&Stage, &Option<arch::Windowed>),
    held: &mut State,
    odd: &mut bool,
    block: &mut [f64],
    rules: &mut Rules<'_>,
) -> usize {
    // The first even input's place in the chunk, and the first odd one's.
    let (even_from, odd_from) = (usize::from(*odd), usize::from(!*odd));
    *odd ^= block.len() % 2 == 1;
    let every_second = |from: usize| block.iter().skip(from).step_by(2).copied();
    match (stage, held) {
        // The outputs' inputs lie two apart in the line, and the middle ones between them.
        ((Stage::Windowed(design), Some(kernel)), State::Windowed { taken, .. }) if arch::Windowed::STRIDE == 2 => {
            let inputs = taken.append(block.iter().copied());
            let count = inputs.saturating_sub(even_from).div_ceil(2);
            let line = &taken.samples[even_from..];
            kernel.down(line, &line[design.taps.len() - 1..], &mut block[..count]);
            taken.advance(inputs);
            count
        }
        ((Stage::Windowed(design), kernel), State::Windowed { taken, middle }) => {
            let count = taken.append(every_second(even_from));
            let others = middle.append(every_second(odd_from));
            let out = &mut block[..count];
            // The middle of an output's window is the odd input (d + 1)/2 before the one that
            // follows its even input.
            let between = &middle.samples[even_from..];
            if let Some(kernel) = kernel {
                kernel.down(&taken.samples, between, out);
            } else {
                pairs(&design.taps, 1.0, &taken.samples, out);
                for (y, middle) in out.iter_mut().zip(between) {
                    *y = design.taps[0].mul_add(*middle, *y);
                }
            }
            taken.advance(count);
            middle.advance(others);
            count
        }
        ((Stage::Elliptic(design), _), State::Elliptic { sections, pending }) => {
            // Each even input with the odd one before it, the first with the one held where it opens the
            // chunk.
            let count = block.len().saturating_sub(even_from).div_ceil(2);
            let opening = usize::from(even_from == 0 && count > 0);
            let mut pairs = Scratch::<{ CHUNK + 2 }>::new();
            let pairs = pairs.zeros(2 * count).as_chunks_mut::<2>().0;
            let fill = |pairs: &mut [[f64; 2]]| {
                if opening == 1 {
                    pairs[0] = [*pending, block[0]];
                }
                let rest = &mut pairs[opening..];
                let from = &block[opening..][..2 * rest.len()];
                rest.copy_from_slice(from.as_chunks::<2>().0);
            };
            both_paths(level, &design.coefficients, sections, 1, pairs, fill, rules);
            // Where the next input is an even one, the last was an odd one, and waits for it.
            if let Some(&last) = block.last()
                && !*odd
            {
                *pending = last;
            }
            for (y, [second, first]) in block.iter_mut().zip(&*pairs) {
                *y = 0.5_f64.mul_add(*first, 0.5 * second);
            }
            count
        }
        _ => unreachable!("a state of its stage"),
    }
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
        for (stage, kernel) in plan.stages.iter().zip(&plan.windowed) {
            states.push(State::new(stage, kernel.as_ref(), false)?);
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
                    .zip(plan.stages.iter().zip(&plan.windowed))
                    .all(|(state, (stage, kernel))| state.fits(stage, kernel.as_ref(), false)),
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
            let stages = plan.stages.iter().zip(&plan.windowed);
            for (stage, state) in stages.zip(&mut self.states) {
                interpolate(plan.level, stage, state, &mut out[..2 * count], &mut rules);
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
fn interpolate(
    level: Level,
    stage: (&Stage, &Option<arch::Windowed>),
    held: &mut State,
    out: &mut [f64],
    rules: &mut Rules<'_>,
) {
    let count = out.len() / 2;
    // The inputs wait in the second half: a chunk's outputs end no later than its inputs do.
    out.copy_within(..count, count);
    let mut memory = Scratch::<CHUNK>::new();
    for start in (0..count).step_by(CHUNK) {
        let chunk = CHUNK.min(count - start);
        let inputs = count + start..count + start + chunk;
        match (stage, &mut *held) {
            ((Stage::Windowed(_), Some(kernel)), State::Windowed { taken, .. }) => {
                taken.append(out[inputs].iter().copied());
                let line = &taken.samples[..];
                // The middle's input is (d − 1)/2 before the output's own.
                kernel.up(
                    line,
                    &line[taken.history.div_ceil(2)..],
                    &mut out[2 * start..2 * (start + chunk)],
                );
                taken.advance(chunk);
            }
            ((Stage::Windowed(design), None), State::Windowed { taken, .. }) => {
                taken.append(out[inputs].iter().copied());
                let sums = memory.zeros(chunk);
                pairs(&design.taps, 2.0, &taken.samples, sums);
                // The middle's input is (d − 1)/2 before the output's own.
                let half = taken.history;
                let middle = &taken.samples[half - (half - 1) / 2..];
                let outputs = out[2 * start..2 * (start + chunk)].as_chunks_mut::<2>().0;
                for ((out, &sum), &middle) in outputs.iter_mut().zip(&*sums).zip(middle) {
                    *out = [sum, middle];
                }
                taken.advance(chunk);
            }
            ((Stage::Elliptic(design), _), State::Elliptic { sections, .. }) => {
                let inputs = memory.copy_of(&out[inputs]);
                let fill = |pairs: &mut [[f64; 2]]| {
                    for (pair, &input) in pairs.iter_mut().zip(&*inputs) {
                        *pair = [input; 2];
                    }
                };
                let pairs = out[2 * start..2 * (start + chunk)].as_chunks_mut::<2>().0;
                both_paths(level, &design.coefficients, sections, 0, pairs, fill, rules);
            }
            _ => unreachable!("a state of its stage"),
        }
    }
}
