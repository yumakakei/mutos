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

use std::ops::Range;

use super::run::{Filter, plain};
use super::{Plan, SIDE_BY_SIDE};
use crate::arch;
use crate::cascade::{CHUNK, Rules};
use crate::flush::Flush;
use crate::scratch::Scratch;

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
        for filter in &mut *filters {
            filter.begin(plan);
        }
        let mut from = 0;
        while from < filters.len() {
            let left = filters.len() - from;
            let kernels = plan.side_by_side(left);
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

    /// Some sections over the samples in place, by the portable form with the rules.
    fn again(&mut self, plan: &Plan, sections: &Range<usize>, samples: &mut [f64], flush: Flush) {
        let rules = &mut Rules {
            flush,
            resets: &mut self.resets,
        };
        plain(
            plan,
            sections.clone(),
            &mut self.states[sections.clone()],
            samples,
            rules,
        );
    }
}

impl Plan {
    /// The kernels for the next signals where this many are left, and how many these take: the fewest that take them
    /// all, or else the most; none where one signal at a time takes less time.
    fn side_by_side(&self, left: usize) -> Option<(usize, &arch::Signals)> {
        let layouts = SIDE_BY_SIDE.into_iter().zip(&self.several);
        let mut layouts = layouts.filter_map(|(width, kernels)| Some((width, kernels.as_ref()?)));
        let mut taken = layouts.next().filter(|_| left > 1)?;
        for layout in layouts {
            if taken.0 >= left {
                break;
            }
            taken = layout;
        }
        Some(taken)
    }
}

/// At most W signals through the plan's sections by the kernels for W. Where there are fewer, zeros go beside them,
/// and their outputs nowhere.
fn beside<const W: usize>(
    filters: &mut [Filter],
    plan: &Plan,
    kernels: &arch::Signals,
    inputs: &[&[f64]],
    outputs: &mut [&mut [f64]],
    flush: Flush,
) {
    let length = inputs[0].len();
    let mut held = [const { Scratch::<CHUNK>::new() }; W];
    let mut unused = [const { Scratch::<CHUNK>::new() }; W];
    for from in (0..length).step_by(CHUNK) {
        let chunk = from..length.min(from + CHUNK);
        if !(0..kernels.groups()).all(|group| kernels.kernel(group, chunk.len()).is_some()) {
            // Too few samples for the kernels to take less time.
            for ((filter, input), output) in filters.iter_mut().zip(inputs).zip(&mut *outputs) {
                filter.run(plan, &input[chunk.clone()], &mut output[chunk.clone()], flush);
            }
            continue;
        }
        let given = outputs.iter_mut().map(|output| &mut output[chunk.clone()]);
        let mut given = given.chain(unused.iter_mut().map(|unused| unused.zeros(chunk.len())));
        let mut outputs: [&mut [f64]; W] = core::array::from_fn(|_| given.next().unwrap_or_default());
        for group in 0..kernels.groups() {
            let sections = kernels.sections(group);
            // The first group takes the inputs themselves, and each after it a copy of the last one's outputs.
            let mut held = held.iter_mut();
            let inputs: [&[f64]; W] = core::array::from_fn(|w| match (held.next(), inputs.get(w)) {
                (_, Some(input)) if group == 0 => &input[chunk.clone()],
                (Some(held), Some(_)) => &*held.copy_of(outputs[w]),
                _ => Scratch::<CHUNK>::none(chunk.len()),
            });
            let taken = filters.len();
            let mut held = filters.iter_mut();
            let mut states: [&mut [[f64; 4]]; W] = core::array::from_fn(|_| {
                let filter = held.next();
                filter.map_or_else(Default::default, |filter| &mut filter.states[sections.clone()])
            });
            let stands = kernels.run(group, &mut states[..taken], &inputs, &mut outputs, flush);
            let stands = stands.unwrap_or([false; W]);
            // The signals of which the rules had work to do go through the sections again, by themselves.
            for (w, filter) in filters.iter_mut().enumerate().filter(|&(w, _)| !stands[w]) {
                outputs[w].copy_from_slice(inputs[w]);
                filter.again(plan, &sections, outputs[w], flush);
            }
        }
    }
}
