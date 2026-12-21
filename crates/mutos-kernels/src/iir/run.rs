// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running a plan of sections: a [`Filter`] holds one channel's states, made from a plan off the audio
//! thread and run with it. Running allocates nothing, and every section takes its samples one after
//! another with the same operations, whatever sections run beside it (`cascade`), so that the output
//! is the same however the input is divided.

#![expect(
    clippy::inline_always,
    reason = "a section's step has to be part of the loop over the sections for the compiler to take them as vectors"
)]

use std::collections::TryReserveError;

use super::{Plan, Section, StateVariableSection, Structure};
use crate::cascade::{CHUNK, Rules, Step, cascade};
use crate::flush::Flush;

/// The states of one channel of a plan of sections: four a section, as its structure takes them.
///
/// - Direct form I keeps the section's last two inputs and last two outputs, x₁, x₂, y₁ and y₂, and
///   computes y = −a₁y₁ + (−a₂y₂ + (b₀x + (b₁x₁ + b₂x₂))).
/// - Transposed direct form II keeps s₁ and s₂: y = b₀x + s₁, then s₁ ← −a₁y + (b₁x + s₂) and
///   s₂ ← −a₂y + b₂x.
/// - The state-variable structure keeps its integrators' states ic₁ and ic₂: v₃ = x − ic₂,
///   v₁ = c₂v₃ + c₁ic₁, v₂ = c₃v₃ + (c₂ic₁ + ic₂), ic₁ ← 2v₁ − ic₁, ic₂ ← 2v₂ − ic₂, and
///   y = m₀x + (m₁v₁ + m₂v₂); a first-order section keeps one, s: v = G(x − s), l = v + s,
///   s ← l + v, and y = m₀x + m₁l.
///
/// Each product is added to what stands in parentheses after it, or before it, in one fused step, and
/// the last of two products in a sum is rounded by itself. The terms with the section's last output
/// or states are the last to be added, as the next step waits for them.
///
/// The rules of a [`Flush`] apply to the recursive states after each sample of their section: the
/// output y₁ of direct form I, which becomes y₂ a sample later, its inputs x₁ and x₂ only holding
/// past inputs, and every state of the other structures.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    states: Vec<[f64; 4]>,
    resets: u64,
}

impl Filter {
    /// A filter of this plan at rest.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(plan: &Plan) -> Result<Self, TryReserveError> {
        let mut states = Vec::new();
        states.try_reserve_exact(plan.sections.len())?;
        states.resize(plan.sections.len(), [0.0; 4]);
        Ok(Self { states, resets: 0 })
    }

    /// Takes the input and writes as many outputs to the front of `output`. The rules of `flush`
    /// apply to the recursive states. It allocates nothing.
    ///
    /// # Panics
    ///
    /// If the filter is not of this plan's shape, or if `output` is shorter than `input`.
    pub fn run(&mut self, plan: &Plan, input: &[f64], output: &mut [f64], flush: Flush) {
        assert_eq!(self.states.len(), plan.sections.len(), "a filter run with its own plan");
        assert!(output.len() >= input.len(), "room for the outputs");
        for (input, output) in input.chunks(CHUNK).zip(output.chunks_mut(CHUNK)) {
            let samples = &mut output[..input.len()];
            samples.copy_from_slice(input);
            let states = &mut self.states[..];
            let rules = &mut Rules {
                flush,
                resets: &mut self.resets,
            };
            match plan.structure {
                Structure::DirectI => direct::<4>(Direct, &plan.sections, states, samples, rules),
                Structure::TransposedII => direct::<2>(Transposed, &plan.sections, states, samples, rules),
                Structure::StateVariable => state_variable(&plan.variables, states, samples, rules),
            }
        }
    }

    /// Every state set to 0, as a new filter's.
    pub fn reset(&mut self) {
        self.states.fill([0.0; 4]);
    }

    /// How many recursive states the rules have set to 0 for not being finite, since the filter was
    /// made or this count was last taken; the count is then 0.
    pub fn take_resets(&mut self) -> u64 {
        core::mem::take(&mut self.resets)
    }

    /// The recursive states of this plan's structure, to which the rules apply, as they are now.
    pub fn recursive_states<'a>(&'a self, plan: &'a Plan) -> impl Iterator<Item = f64> + 'a {
        let first = usize::from(plan.structure == Structure::DirectI) * 2;
        self.states
            .iter()
            .zip(&plan.sections)
            .flat_map(move |(state, section)| {
                let count = match plan.structure {
                    Structure::DirectI => 4,
                    Structure::TransposedII => 2,
                    Structure::StateVariable => {
                        if section.is_first_order() {
                            1
                        } else {
                            2
                        }
                    }
                };
                state[first..count].iter().copied()
            })
    }

    /// This filter made the same as another of the same plan's, a snapshot of it taken or restored,
    /// without allocating.
    ///
    /// # Panics
    ///
    /// If the other is not of the same plan's shape.
    pub fn copy_from(&mut self, other: &Self) {
        self.states.copy_from_slice(&other.states);
        self.resets = other.resets;
    }

    /// The same filter in memory of its own, for a snapshot.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn try_clone(&self) -> Result<Self, TryReserveError> {
        let mut states = Vec::new();
        states.try_reserve_exact(self.states.len())?;
        states.extend_from_slice(&self.states);
        Ok(Self {
            states,
            resets: self.resets,
        })
    }
}

#[derive(Clone, Copy)]
struct Direct;

impl Step<5> for Direct {
    // y₂ is the y₁ before, to which the rules applied then.
    const RULED: &'static [usize] = &[2];
    const SIDE_BY_SIDE: &'static [(usize, usize)] = &[(2, 96)];

    #[inline(always)]
    fn step(self, [b0, b1, b2, a1, a2]: [f64; 5], [x1, x2, y1, y2]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
        let inputs = b0.mul_add(x, b1.mul_add(x1, b2 * x2));
        let y = (-a1).mul_add(y1, (-a2).mul_add(y2, inputs));
        (y, [x, x1, y, y1])
    }
}

#[derive(Clone, Copy)]
struct Transposed;

impl Step<5> for Transposed {
    const RULED: &'static [usize] = &[0, 1];
    const SIDE_BY_SIDE: &'static [(usize, usize)] = &[(4, 32), (2, 48)];

    #[inline(always)]
    fn step(self, [b0, b1, b2, a1, a2]: [f64; 5], [s1, s2, _, _]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
        let y = b0.mul_add(x, s1);
        let first = (-a1).mul_add(y, b1.mul_add(x, s2));
        let second = (-a2).mul_add(y, b2 * x);
        (y, [first, second, 0.0, 0.0])
    }
}

/// A second-order state-variable section.
#[derive(Clone, Copy)]
struct Second;

impl Step<6> for Second {
    const RULED: &'static [usize] = &[0, 1];
    const SIDE_BY_SIDE: &'static [(usize, usize)] = &[(8, 32), (4, 32), (2, 96)];

    #[inline(always)]
    fn step(self, [c1, c2, c3, m0, m1, m2]: [f64; 6], [ic1, ic2, _, _]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
        let v3 = x - ic2;
        let v1 = c2.mul_add(v3, c1 * ic1);
        let v2 = c3.mul_add(v3, c2.mul_add(ic1, ic2));
        let y = m0.mul_add(x, m1.mul_add(v1, m2 * v2));
        (y, [2.0_f64.mul_add(v1, -ic1), 2.0_f64.mul_add(v2, -ic2), 0.0, 0.0])
    }
}

/// A first-order state-variable section.
#[derive(Clone, Copy)]
struct First;

impl Step<3> for First {
    const RULED: &'static [usize] = &[0];
    const SIDE_BY_SIDE: &'static [(usize, usize)] = &[];

    #[inline(always)]
    fn step(self, [gain, m0, m1]: [f64; 3], [s, _, _, _]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
        let v = gain * (x - s);
        let low = v + s;
        (m0.mul_add(x, m1 * low), [low + v, 0.0, 0.0, 0.0])
    }
}

/// A cascade in a direct form, in place.
fn direct<const LAG: usize>(
    step: impl Step<5>,
    sections: &[Section],
    states: &mut [[f64; 4]],
    samples: &mut [f64],
    rules: &mut Rules<'_>,
) {
    let coefficients = |s: &Section| [s.b0, s.b1, s.b2, s.a1, s.a2];
    cascade::<_, 5, LAG>(step, |l| coefficients(&sections[l]), states, samples, rules);
}

/// A cascade of state-variable sections, in place: a first-order one, whose step is another, alone.
fn state_variable(
    sections: &[StateVariableSection],
    states: &mut [[f64; 4]],
    samples: &mut [f64],
    rules: &mut Rules<'_>,
) {
    // The first-order sections' coefficients are not asked for.
    let coefficients = |s: &StateVariableSection| match *s {
        StateVariableSection::Second { c1, c2, c3, m0, m1, m2 } => [c1, c2, c3, m0, m1, m2],
        StateVariableSection::First { .. } => [0.0; 6],
    };
    let (mut sections, mut states) = (sections, states);
    while !sections.is_empty() {
        let seconds = sections
            .iter()
            .position(|s| matches!(s, StateVariableSection::First { .. }))
            .unwrap_or(sections.len());
        let (group, after) = sections.split_at(seconds);
        let (held, rest) = states.split_at_mut(seconds);
        // A section's way from its input to its output is longer than its recursion: two samples
        // between the sections let the next step begin before it ends.
        cascade::<_, 6, 2>(Second, |l| coefficients(&group[l]), held, samples, rules);
        let [StateVariableSection::First { gain, m0, m1 }, ..] = *after else {
            return;
        };
        cascade::<_, 3, 1>(First, |_| [gain, m0, m1], &mut rest[..1], samples, rules);
        (sections, states) = (&after[1..], &mut rest[1..]);
    }
}
