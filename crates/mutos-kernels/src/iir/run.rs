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
use std::ops::Range;

use super::{Plan, Structure};
use crate::arch::Cascade;
use crate::cascade::{CHUNK, Rules, Step, cascade};
use crate::flush::Flush;
use crate::scratch::{Kept, Room, Scratch};

/// The states of one channel of a plan of sections: four a section, as its structure takes them, with
/// the coefficients that [`Structure::coefficients`] gives.
///
/// - Direct form I keeps the section's last two inputs and last two outputs, x₁, x₂, y₁ and y₂, and
///   computes y = −a₁y₁ + (−a₂y₂ + (b₀x + (b₁x₁ + b₂x₂))).
/// - Transposed direct form II keeps s₁ and s₂: y = b₀x + s₁, s₁ ← −a₁s₁ + (e₁x + s₂) and
///   s₂ ← −a₂s₁ + e₂x.
/// - The state-variable structure keeps its integrators' states s₁ and s₂: y = b₀x + (n₁s₁ + n₂s₂),
///   and with v = x − s₂, s₁ ← hv + (−ds₁ + s₁) and s₂ ← pv + (qs₁ + s₂).
///
/// The states on the right are the former ones. Each product is added to what stands in parentheses
/// after it, or alone, in one fused step, and the last of two products in a sum is rounded by itself.
/// The order is that by which the next step waits for the fewest operations: for one in direct form I,
/// for three every two steps in the transposed direct form II, and for two in the state-variable
/// structure.
///
/// The rules of a [`Flush`] apply to the recursive states after each sample of their section: the
/// output y₁ of direct form I, which becomes y₂ a sample later, its inputs x₁ and x₂ only holding
/// past inputs, and both states of the other structures.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    pub(super) states: Vec<[f64; 4]>,
    pub(super) resets: u64,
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
        assert!(output.len() >= input.len(), "room for the outputs");
        self.begin(plan);
        let mut from = 0;
        while from < input.len() {
            let samples = CHUNK.min(input.len() - from);
            let (input, output) = (&input[from..][..samples], &mut output[from..][..samples]);
            from += samples;
            match &plan.kernels {
                Some(kernels) if kernels.groups() > 1 => self.in_groups(plan, kernels, input, output, flush),
                Some(kernels) if kernels.run(0, &mut self.states, input, Room::over(output), flush) => {}
                _ => self.plainly(plan, &(0..plan.sections.len()), input, Room::over(output), flush),
            }
        }
    }

    /// A chunk through one group of the plan's sections after another.
    #[inline(never)]
    fn in_groups(&mut self, plan: &Plan, kernels: &Cascade, input: &[f64], output: &mut [f64], flush: Flush) {
        let mut held = Scratch::<CHUNK>::new();
        let mut held = Kept::new(&mut held);
        let groups = kernels.groups();
        for group in 0..groups {
            let sections = kernels.sections(group);
            let (from, to) = turn(group, groups, input, output, &mut held);
            if !kernels.run(group, &mut self.states[sections.clone()], from, to, flush) {
                let (from, to) = turn(group, groups, input, output, &mut held);
                self.plainly(plan, &sections, from, to, flush);
            }
        }
    }

    /// Some sections over the inputs by the portable form with the rules, to as many outputs.
    #[inline]
    pub(super) fn plainly(
        &mut self,
        plan: &Plan,
        sections: &Range<usize>,
        inputs: &[f64],
        outputs: Room<'_>,
        flush: Flush,
    ) {
        let rules = &mut Rules {
            flush,
            resets: &mut self.resets,
        };
        let states = &mut self.states[sections.clone()];
        plain(plan, sections, states, outputs.copy_of(inputs), rules);
    }

    /// The states made ready for a run with this plan, which is to be of the filter's shape.
    pub(super) fn begin(&mut self, plan: &Plan) {
        assert_eq!(self.states.len(), plan.sections.len(), "a filter run with its own plan");
        // A first-order section leaves its second state as it is, which another plan may have moved. One that is not
        // finite stays, as a run that was not divided here would keep it: 0 times an input that is not finite
        // makes one of the section's own.
        for &section in &plan.leaving {
            let second = &mut self.states[section][1];
            if second.is_finite() {
                *second = 0.0;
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
    fn step(self, [b0, e1, e2, a1, a2]: [f64; 5], [s1, s2, _, _]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
        let y = b0.mul_add(x, s1);
        let first = (-a1).mul_add(s1, e1.mul_add(x, s2));
        let second = (-a2).mul_add(s1, e2 * x);
        (y, [first, second, 0.0, 0.0])
    }

    fn rests([_, _, e2, _, a2]: [f64; 5], state: usize) -> bool {
        state == 1 && e2 == 0.0 && a2 == 0.0
    }
}

#[derive(Clone, Copy)]
struct Variable;

impl Step<7> for Variable {
    const RULED: &'static [usize] = &[0, 1];
    const SIDE_BY_SIDE: &'static [(usize, usize)] = &[(8, 32), (4, 32), (2, 96)];

    #[inline(always)]
    #[expect(
        clippy::many_single_char_names,
        reason = "the names of the operations that the documentation of Filter states"
    )]
    fn step(self, [b0, n1, n2, h, q, p, d]: [f64; 7], [s1, s2, _, _]: [f64; 4], x: f64) -> (f64, [f64; 4]) {
        let v = x - s2;
        let y = b0.mul_add(x, n1.mul_add(s1, n2 * s2));
        let first = h.mul_add(v, (-d).mul_add(s1, s1));
        let second = p.mul_add(v, q.mul_add(s1, s2));
        (y, [first, second, 0.0, 0.0])
    }

    fn rests([_, _, _, _, q, p, _]: [f64; 7], state: usize) -> bool {
        state == 1 && q == 0.0 && p == 0.0
    }
}

/// The inputs of a group of the plan's sections and the place of its outputs, where the groups run one after another over a
/// chunk: what one gives to the next lies in two places in turn, so that the last one's outputs are those of the whole.
#[inline(always)]
pub(super) fn turn<'a>(
    group: usize,
    groups: usize,
    input: &'a [f64],
    output: &'a mut [f64],
    held: &'a mut Kept<'_>,
) -> (&'a [f64], Room<'a>) {
    let count = input.len();
    if (groups - group) % 2 == 1 {
        let from = if group == 0 { input } else { held.numbers() };
        (from, Room::over(output))
    } else {
        let from = if group == 0 { input } else { output };
        (from, held.room(count))
    }
}

/// These sections of a plan by the portable form, in place.
fn plain(plan: &Plan, sections: &Range<usize>, states: &mut [[f64; 4]], samples: &mut [f64], rules: &mut Rules<'_>) {
    let taken = &plan.coefficients[sections.clone()];
    let five = |l: usize| {
        let [c0, c1, c2, c3, c4, ..] = taken[l];
        [c0, c1, c2, c3, c4]
    };
    match plan.structure {
        Structure::DirectI => cascade::<_, 5, 4>(Direct, five, states, samples, rules),
        Structure::TransposedII => cascade::<_, 5, 2>(Transposed, five, states, samples, rules),
        Structure::StateVariable => cascade::<_, 7, 2>(Variable, |l| taken[l], states, samples, rules),
    }
}
