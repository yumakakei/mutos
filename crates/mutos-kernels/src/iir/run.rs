// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! Running a plan of sections a sample at a time: a [`Filter`] holds one channel's states, made
//! from a plan off the audio thread and run with it. Running allocates nothing, and every section
//! takes its samples one by one, so that the output is the same however the input is divided.

use std::collections::TryReserveError;

use super::{Plan, StateVariableSection, Structure};
use crate::flush::Flush;

/// The states of one channel of a plan of sections: four a section, as its structure takes them.
///
/// - Direct form I keeps the section's last two inputs and last two outputs, x₁, x₂, y₁ and y₂, and
///   computes y = b₀x + (b₁x₁ + (b₂x₂ + (−a₁y₁ + (−a₂)y₂))) by fused steps from the last term.
/// - Transposed direct form II keeps s₁ and s₂: y = b₀x + s₁ in one fused step, then
///   s₁ ← b₁x + (−a₁y + s₂) and s₂ ← b₂x + (−a₂)y, each by fused steps.
/// - The state-variable structure keeps its integrators' states ic₁ and ic₂: v₃ = x − ic₂,
///   v₁ = c₁ic₁ + c₂v₃, v₂ = c₂ic₁ + (c₃v₃ + ic₂), ic₁ ← 2v₁ − ic₁, ic₂ ← 2v₂ − ic₂, and
///   y = m₀x + (m₁v₁ + m₂v₂); a first-order section keeps one, s: v = G(x − s), l = v + s,
///   s ← l + v, and y = m₀x + m₁l.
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
        let resets = &mut self.resets;
        for (&x, y) in input.iter().zip(output.iter_mut()) {
            let mut value = x;
            match plan.structure {
                Structure::DirectI => {
                    for (section, state) in plan.sections.iter().zip(&mut self.states) {
                        let [x1, x2, y1, y2] = *state;
                        let sum = (-section.a2) * y2;
                        let sum = (-section.a1).mul_add(y1, sum);
                        let sum = section.b2.mul_add(x2, sum);
                        let sum = section.b1.mul_add(x1, sum);
                        let out = section.b0.mul_add(value, sum);
                        *state = [value, x1, out, y1];
                        // y₂ is the y₁ before, to which the rules applied then.
                        flush.apply(&mut state[2], resets);
                        value = out;
                    }
                }
                Structure::TransposedII => {
                    for (section, state) in plan.sections.iter().zip(&mut self.states) {
                        let out = section.b0.mul_add(value, state[0]);
                        state[0] = section.b1.mul_add(value, (-section.a1).mul_add(out, state[1]));
                        state[1] = section.b2.mul_add(value, (-section.a2) * out);
                        flush.apply(&mut state[0], resets);
                        flush.apply(&mut state[1], resets);
                        value = out;
                    }
                }
                Structure::StateVariable => {
                    for (variable, state) in plan.variables.iter().zip(&mut self.states) {
                        value = match *variable {
                            StateVariableSection::Second { c1, c2, c3, m0, m1, m2 } => {
                                let v3 = value - state[1];
                                let v1 = c1.mul_add(state[0], c2 * v3);
                                let v2 = c2.mul_add(state[0], c3.mul_add(v3, state[1]));
                                state[0] = 2.0_f64.mul_add(v1, -state[0]);
                                state[1] = 2.0_f64.mul_add(v2, -state[1]);
                                flush.apply(&mut state[0], resets);
                                flush.apply(&mut state[1], resets);
                                m0.mul_add(value, m1.mul_add(v1, m2 * v2))
                            }
                            StateVariableSection::First { gain, m0, m1 } => {
                                let v = gain * (value - state[0]);
                                let low = v + state[0];
                                state[0] = low + v;
                                flush.apply(&mut state[0], resets);
                                m0.mul_add(value, m1 * low)
                            }
                        };
                    }
                }
            }
            *y = value;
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
