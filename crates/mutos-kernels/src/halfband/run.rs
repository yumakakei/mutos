// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! Running a plan of halfband stages a sample at a time: a [`Decimator`] and an [`Interpolator`],
//! each the state of one channel, made from a plan off the audio thread and run with it, so that
//! one plan serves every channel and every node that takes it. Running allocates nothing, and each
//! stage takes its samples one by one, so that the output is the same however the input is divided.

use std::collections::TryReserveError;

use super::{Plan, Stage};

/// What becomes of a recursive state that is not finite (`engine.nonfinite_state`, NODES §1.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nonfinite {
    /// It is set to 0, and counted ([`Decimator::take_resets`], [`Interpolator::take_resets`]).
    Zero,
    /// It is kept.
    Keep,
}

/// The rules for the recursive states of the elliptic stages, applied to each after each of its
/// samples (`engine.flush_below` and `engine.nonfinite_state`, NODES §1.4). A windowed stage's delay
/// line only holds past inputs, and is left as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flush {
    /// A finite state of magnitude below this is set to 0; 0 sets none.
    pub below: f64,
    /// What becomes of a state that is not finite.
    pub nonfinite: Nonfinite,
}

impl Flush {
    /// The rules applied to one state; a reset counted.
    fn apply(self, state: &mut f64, resets: &mut u64) {
        if !state.is_finite() {
            if self.nonfinite == Nonfinite::Zero {
                *state = 0.0;
                *resets += 1;
            }
        } else if state.abs() < self.below {
            *state = 0.0;
        }
    }
}

/// The state of one stage.
#[derive(Clone, Debug, PartialEq)]
enum State {
    /// A windowed stage's delay line: its last inputs, each where it was written, the next going to
    /// `next`.
    Windowed { ring: Vec<f64>, next: usize },
    /// An elliptic stage's sections, in the order of their coefficients, the odd-numbered of path 0
    /// and the even-numbered of path 1: each its last input and output; and path 1's output for the
    /// odd input before the next even one, which a decimator keeps.
    Elliptic { sections: Vec<[f64; 2]>, pending: f64 },
}

impl State {
    /// A stage's state at rest, a decimator's (`decimating`) or an interpolator's.
    fn new(stage: &Stage, decimating: bool) -> Result<Self, TryReserveError> {
        match stage {
            Stage::Windowed(design) => {
                let half = design.taps.len() - 1;
                let length = if decimating { 2 * half + 1 } else { half + 1 };
                let mut ring = Vec::new();
                ring.try_reserve_exact(length)?;
                ring.resize(length, 0.0);
                Ok(Self::Windowed { ring, next: 0 })
            }
            Stage::Elliptic(design) => {
                let mut sections = Vec::new();
                sections.try_reserve_exact(design.coefficients.len())?;
                sections.resize(design.coefficients.len(), [0.0; 2]);
                Ok(Self::Elliptic { sections, pending: 0.0 })
            }
        }
    }

    /// Whether this state is one of this stage's, as [`State::new`] makes it.
    fn fits(&self, stage: &Stage, decimating: bool) -> bool {
        match (self, stage) {
            (Self::Windowed { ring, .. }, Stage::Windowed(design)) => {
                let half = design.taps.len() - 1;
                ring.len() == if decimating { 2 * half + 1 } else { half + 1 }
            }
            (Self::Elliptic { sections, .. }, Stage::Elliptic(design)) => sections.len() == design.coefficients.len(),
            _ => false,
        }
    }

    /// Every state set to 0.
    fn zero(&mut self) {
        match self {
            Self::Windowed { ring, next } => {
                ring.fill(0.0);
                *next = 0;
            }
            Self::Elliptic { sections, pending } => {
                sections.fill([0.0; 2]);
                *pending = 0.0;
            }
        }
    }

    /// This state made the same as another of the same stage's, without allocating.
    fn copy_from(&mut self, other: &Self) {
        match (self, other) {
            (Self::Windowed { ring, next }, Self::Windowed { ring: from, next: at }) => {
                ring.copy_from_slice(from);
                *next = *at;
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
            Self::Windowed { ring, next } => {
                let mut copy = Vec::new();
                copy.try_reserve_exact(ring.len())?;
                copy.extend_from_slice(ring);
                Self::Windowed {
                    ring: copy,
                    next: *next,
                }
            }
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

/// The recursive states of these stages' states: each elliptic stage's sections' and its pending one.
fn recursive(states: &[State]) -> impl Iterator<Item = f64> + '_ {
    states.iter().flat_map(|state| {
        let (sections, pending): (&[[f64; 2]], Option<f64>) = match state {
            State::Windowed { .. } => (&[], None),
            State::Elliptic { sections, pending } => (sections, Some(*pending)),
        };
        sections.iter().flatten().copied().chain(pending)
    })
}

/// One path of an elliptic stage, path 0 or 1, at its rate, half the stage's higher rate: its
/// sections (a + z⁻¹)/(1 + az⁻¹) in the order of their coefficients, each y = a(x − y₁) + x₁, the
/// difference rounded and the rest one fused step, each the input of the next; each section's
/// states then go through the rules.
fn path(coefficients: &[f64], sections: &mut [[f64; 2]], which: usize, x: f64, flush: Flush, resets: &mut u64) -> f64 {
    let mut x = x;
    for (&a, section) in coefficients.iter().zip(sections.iter_mut()).skip(which).step_by(2) {
        let y = a.mul_add(x - section[1], section[0]);
        *section = [x, y];
        flush.apply(&mut section[0], resets);
        flush.apply(&mut section[1], resets);
        x = y;
    }
    x
}

/// The state of a decimator for one channel: each stage's state, and whether its next input is an
/// odd one.
///
/// Stage ℓ takes its inputs xₙ one by one and gives its output at each even n = 2k, from the inputs up
/// to x₂ₖ, so that the decimator gives its kth output at its input 2ᵐk. A windowed stage of 2d + 1
/// taps gives Σⱼ hⱼ(x₂ₖ₋d₊ⱼ + x₂ₖ₋d₋ⱼ) over the odd j from d down to 1, each pair's sum rounded and
/// taken by one fused step, and the middle's input last, times h₀ = 1/2; an elliptic stage takes
/// x₂ₖ through A₀ and x₂ₖ₋₁ through A₁, at half its input rate, and gives ((A₀e)ₖ + (A₁o)ₖ)/2, their
/// midpoint rounded once (`f64::midpoint`, which halves before it adds only where the sum would
/// overflow).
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
        let mut written = 0;
        for &x in input {
            let mut value = Some(x);
            for ((stage, state), odd) in plan.stages.iter().zip(&mut self.states).zip(&mut self.odd).rev() {
                let Some(x) = value else { break };
                value = decimate(stage, state, odd, x, flush, &mut self.resets);
            }
            if let Some(y) = value {
                output[written] = y;
                written += 1;
            }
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

/// One input through one stage of a decimator, and its output where the input is an even one.
fn decimate(stage: &Stage, held: &mut State, odd: &mut bool, x: f64, flush: Flush, resets: &mut u64) -> Option<f64> {
    let even = !*odd;
    *odd = even;
    match (stage, held) {
        (Stage::Windowed(design), State::Windowed { ring, next }) => {
            let length = ring.len();
            let latest = *next;
            ring[latest] = x;
            *next = if latest + 1 == length { 0 } else { latest + 1 };
            even.then(|| {
                let taps = &design.taps;
                let half = taps.len() - 1;
                // The input m samples before the latest is at latest − m round the ring, the
                // middle's at m = d.
                let at = |m: usize| ring[(latest + length - m) % length];
                let mut sum = 0.0_f64;
                for j in (1..=half).rev().step_by(2) {
                    sum = taps[j].mul_add(at(half - j) + at(half + j), sum);
                }
                taps[0].mul_add(at(half), sum)
            })
        }
        (Stage::Elliptic(design), State::Elliptic { sections, pending }) => {
            if even {
                let first = path(&design.coefficients, sections, 0, x, flush, resets);
                Some(f64::midpoint(first, *pending))
            } else {
                *pending = path(&design.coefficients, sections, 1, x, flush, resets);
                flush.apply(pending, resets);
                None
            }
        }
        _ => unreachable!("a held of its stage"),
    }
}

/// The state of an interpolator for one channel: each stage's state.
///
/// Stage ℓ takes its inputs xₖ one by one and gives two outputs for each, y₂ₖ and y₂ₖ₊₁, twice the
/// response of its filter to its input with a 0 inserted after each sample, so that its passband's
/// gain is 1. A windowed stage of 2d + 1 taps gives y₂ₖ = Σⱼ 2hⱼ(xₖ₋₍d₋ⱼ₎/₂ + xₖ₋₍d₊ⱼ₎/₂) over the
/// odd j from d down to 1, each pair's sum rounded and taken by one fused step, and
/// y₂ₖ₊₁ = xₖ₋₍d₋₁₎/₂, the middle's tap 2h₀ = 1; an elliptic stage gives y₂ₖ = (A₀x)ₖ and
/// y₂ₖ₊₁ = (A₁x)ₖ, each path at its input's rate.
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
        let mut written = 0;
        for &x in input {
            self.push(plan, 0, x, output, &mut written, flush);
        }
        written
    }

    /// One input through the stages from `level` up, its outputs written from `written` on.
    fn push(&mut self, plan: &Plan, level: usize, x: f64, output: &mut [f64], written: &mut usize, flush: Flush) {
        if level == plan.stages.len() {
            output[*written] = x;
            *written += 1;
            return;
        }
        let (first, second) = interpolate(&plan.stages[level], &mut self.states[level], x, flush, &mut self.resets);
        self.push(plan, level + 1, first, output, written, flush);
        self.push(plan, level + 1, second, output, written, flush);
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

/// One input through one stage of an interpolator, and its two outputs.
fn interpolate(stage: &Stage, held: &mut State, x: f64, flush: Flush, resets: &mut u64) -> (f64, f64) {
    match (stage, held) {
        (Stage::Windowed(design), State::Windowed { ring, next }) => {
            let length = ring.len();
            let latest = *next;
            ring[latest] = x;
            *next = if latest + 1 == length { 0 } else { latest + 1 };
            let taps = &design.taps;
            let half = taps.len() - 1;
            // The input m samples before the latest.
            let at = |m: usize| ring[(latest + length - m) % length];
            let mut sum = 0.0_f64;
            for j in (1..=half).rev().step_by(2) {
                sum = (2.0 * taps[j]).mul_add(at((half - j) / 2) + at(usize::midpoint(half, j)), sum);
            }
            (sum, at((half - 1) / 2))
        }
        (Stage::Elliptic(design), State::Elliptic { sections, .. }) => {
            let first = path(&design.coefficients, sections, 0, x, flush, resets);
            let second = path(&design.coefficients, sections, 1, x, flush, resets);
            (first, second)
        }
        _ => unreachable!("a held of its stage"),
    }
}
