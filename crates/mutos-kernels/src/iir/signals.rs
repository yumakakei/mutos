// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running a plan of sections on several signals at once, each through a [`Filter`] of its own, by the kernels
//! that take some of them side by side ([`arch::Signals`]). A section makes the next sample of a signal wait
//! for the one before it, but no signal waits for another, so that a vector holds the same operation of all
//! of them. What the signals are, the channels of any layout or sounds of their own, makes no difference.

use std::collections::TryReserveError;
use std::ops::Range;

use super::run::{Filter, turn};
use super::{COEFFICIENTS, Plan, SIDE_BY_SIDE, Structure};
use crate::arch::{self, Signal};
use crate::cascade::CHUNK;
use crate::flush::Flush;
use crate::level::Level;
use crate::scratch::{Kept, Room, Scratch};

impl Filter {
    /// Takes as many signals as there are filters, each through its own by the same plan, and writes the outputs of
    /// each to the front of its place in `outputs`. Where the plan's level has kernels for it, up to four signals at
    /// a time run side by side, which takes less time than one after another. Each signal's outputs lie within
    /// the same bounds of the exact ones as those of [`Filter::run`], of which their bits may differ, and do not
    /// depend on how the input is divided. The rules of `flush` apply to the recursive states. It allocates
    /// nothing.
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
        let mut from = 0;
        while from < filters.len() {
            let left = filters.len() - from;
            let kernels = plan.side_by_side(left, length);
            let taken = from..from + left.min(kernels.map_or(1, |(width, _)| width));
            from = taken.end;
            let (filters, inputs, outputs) = (&mut filters[taken.clone()], &inputs[taken.clone()], &mut outputs[taken]);
            match kernels {
                Some((2, kernels)) => beside::<2>(filters, plan, kernels, inputs, outputs, flush),
                Some((_, kernels)) => beside::<4>(filters, plan, kernels, inputs, outputs, flush),
                None => filters[0].run(plan, inputs[0], outputs[0], flush),
            }
        }
    }

    /// [`Filter::plainly`] for one signal beside others that the kernels have taken: no part of the functions that call it, whose
    /// usual way needs none of it.
    #[inline(never)]
    fn again(&mut self, plan: &Plan, sections: &Range<usize>, inputs: &[f64], outputs: Room<'_>, flush: Flush) {
        self.plainly(plan, sections, inputs, outputs, flush);
    }
}

/// The most sections that go side by side where the signals do: as many as there are kernels for, and fewer for the
/// blocks that are too short for these.
const MOST: [usize; 2] = [arch::Signals::SECTIONS, 4];

/// A plan's kernels for one number of signals side by side.
#[derive(Debug)]
pub(super) struct Several {
    /// With as many sections as [`MOST`] has, where that makes a difference.
    layouts: [Option<arch::Signals>; MOST.len()],
    /// The fewest samples that one of them serves.
    fewest: usize,
}

impl Several {
    pub(super) const NONE: Self = Self {
        layouts: [const { None }; MOST.len()],
        fewest: usize::MAX,
    };

    /// For sections of these coefficients in `structure` at `level`.
    pub(super) fn new(
        level: Level,
        structure: Structure,
        signals: usize,
        coefficients: &[[f64; COEFFICIENTS]],
    ) -> Result<Self, TryReserveError> {
        let mut several = Self::NONE;
        for (index, (layout, most)) in several.layouts.iter_mut().zip(MOST).enumerate() {
            if index == 0 || coefficients.len() > most {
                *layout = arch::Signals::new(level, structure, signals, most, coefficients)?;
                let fewest = layout.as_ref().map_or(usize::MAX, arch::Signals::fewest);
                several.fewest = several.fewest.min(fewest);
            }
        }
        Ok(several)
    }

    /// The first that serves blocks of so many samples.
    fn serving(&self, samples: usize) -> Option<&arch::Signals> {
        self.layouts
            .iter()
            .flatten()
            .find(|kernels| samples >= kernels.fewest())
    }
}

impl Plan {
    /// The kernels for the next signals of this length where so many are left, and how many these take: the most that
    /// serve them, but none of which half the lanes or more would hold no signal; none where one signal at a time
    /// takes less time.
    fn side_by_side(&self, left: usize, length: usize) -> Option<(usize, &Several)> {
        let samples = length.min(CHUNK);
        let mut each = SIDE_BY_SIDE.into_iter().zip(&self.several).rev();
        each.find(|&(width, several)| width < 2 * left && samples >= several.fewest)
    }
}

/// At most W signals through the plan's sections by the kernels for W, some of which serve the first [`CHUNK`] samples,
/// or all where there are fewer.
fn beside<const W: usize>(
    filters: &mut [Filter],
    plan: &Plan,
    kernels: &Several,
    inputs: &[&[f64]],
    outputs: &mut [&mut [f64]],
    flush: Flush,
) {
    for filter in &mut *filters {
        filter.begin(plan);
    }
    let length = inputs[0].len();
    let mut from = 0;
    while from < length {
        let chunk = from..length.min(from + CHUNK);
        from = chunk.end;
        match kernels.serving(chunk.len()) {
            Some(kernels) if filters.len() == W && kernels.groups() == 1 => {
                one_group::<W>(filters, plan, kernels, inputs, outputs, &chunk, flush);
            }
            Some(kernels) => in_groups::<W>(filters, plan, kernels, inputs, outputs, &chunk, flush),
            None => {
                // The last samples, too few for the kernels to take less time.
                for ((filter, input), output) in filters.iter_mut().zip(inputs).zip(&mut *outputs) {
                    filter.run(plan, &input[chunk.clone()], &mut output[chunk.clone()], flush);
                }
            }
        }
    }
}

/// These samples of W signals through all of the plan's sections at once.
fn one_group<const W: usize>(
    filters: &mut [Filter],
    plan: &Plan,
    kernels: &arch::Signals,
    inputs: &[&[f64]],
    outputs: &mut [&mut [f64]],
    chunk: &Range<usize>,
    flush: Flush,
) {
    let (from, samples) = (chunk.start, chunk.len());
    let mut each = filters.iter_mut().zip(inputs).zip(&mut *outputs);
    let stands = kernels.run::<W>(0, samples, flush, || {
        let ((filter, input), output) = each.next().expect("as many signals as go side by side");
        Signal {
            states: &mut filter.states,
            inputs: &input[from..][..samples],
            outputs: Room::over(&mut output[from..][..samples]),
        }
    });
    let stands = stands.unwrap_or([false; W]);
    if stands == [true; W] {
        return;
    }
    // The signals of which the rules had work to do go through the sections again, by themselves.
    let each = filters.iter_mut().zip(inputs).zip(outputs).zip(stands);
    for (((filter, input), output), _) in each.filter(|(_, stands)| !stands) {
        let to = Room::over(&mut output[chunk.clone()]);
        filter.again(plan, &kernels.sections(0), &input[chunk.clone()], to, flush);
    }
}

/// A signal on its way through the groups of the plan's sections over a chunk.
struct Through<'a, 'b> {
    filter: &'a mut Filter,
    input: &'a [f64],
    output: &'a mut [f64],
    held: &'a mut Kept<'b>,
}

/// These samples of at most W signals through one group of the plan's sections after another. Where there is a signal fewer,
/// zeros go beside the others, and their outputs nowhere.
///
/// It holds up to 20 KB on the stack, of which every page is touched as it begins, so that it stays apart from
/// [`beside`], which often needs none of it.
#[inline(never)]
fn in_groups<const W: usize>(
    filters: &mut [Filter],
    plan: &Plan,
    kernels: &arch::Signals,
    inputs: &[&[f64]],
    outputs: &mut [&mut [f64]],
    chunk: &Range<usize>,
    flush: Flush,
) {
    let (from, samples, groups) = (chunk.start, chunk.len(), kernels.groups());
    let mut held = [const { Scratch::<CHUNK>::new() }; W];
    let mut held = held.each_mut().map(Kept::new);
    let mut unused = Scratch::<CHUNK>::new();
    let mut unused = (Kept::new(&mut unused), [[0.0; 4]; arch::Signals::SECTIONS]);
    let mut each = filters.iter_mut().zip(inputs).zip(outputs).zip(&mut held);
    let mut signals: [Option<Through<'_, '_>>; W] = core::array::from_fn(|_| {
        let (((filter, input), output), held) = each.next()?;
        Some(Through {
            filter,
            input: &input[from..][..samples],
            output: &mut output[from..][..samples],
            held,
        })
    });
    for group in 0..groups {
        let sections = kernels.sections(group);
        let mut each = signals.iter_mut();
        let mut unused = Some(&mut unused);
        let stands = kernels.run::<W>(group, samples, flush, || {
            if let Some(Some(signal)) = each.next() {
                let (inputs, outputs) = turn(group, groups, signal.input, signal.output, signal.held);
                Signal {
                    states: &mut signal.filter.states[sections.clone()],
                    inputs,
                    outputs,
                }
            } else {
                // From states of 0 on, which stay so.
                let (outputs, states) = unused.take().expect("a signal fewer at most");
                Signal {
                    states: &mut states[..sections.len()],
                    inputs: Scratch::<CHUNK>::none(samples),
                    outputs: outputs.room(samples),
                }
            }
        });
        let stands = stands.unwrap_or([false; W]);
        if stands == [true; W] {
            continue;
        }
        // The signals of which the rules had work to do go through the sections again, by themselves.
        for (signal, _) in signals.iter_mut().flatten().zip(stands).filter(|(_, stands)| !stands) {
            let (inputs, outputs) = turn(group, groups, signal.input, signal.output, signal.held);
            signal.filter.again(plan, &sections, inputs, outputs, flush);
        }
    }
}
