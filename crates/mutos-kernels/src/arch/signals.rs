// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The cascades of second-order sections of the IIR filters by the kernels that run several signals side by
//! side, each signal's numbers beside those of the others in every vector. The sections of a cascade lie
//! as they do for one signal ([`super::cascade`]), each some samples behind the one before it.

use std::collections::TryReserveError;
use std::mem::{MaybeUninit, offset_of};
use std::ops::Range;
use std::{ptr, slice};

use super::Small;
use super::cascade::{Reach, Rows, numbers, rests};
use super::paths::{beside, divided};
use super::set::{Kernel as Function, run};
use crate::aligned::Table;
use crate::cascade::silent;
use crate::flush::Flush;
use crate::iir::{COEFFICIENTS, Structure};
use crate::level::Level;
use crate::scratch::Room;

/// What a kernel goes by, where it also keeps what it has no register for.
#[repr(C, align(64))]
pub struct Call {
    /// The first signal's samples.
    inputs: *const f64,
    outputs: *mut f64,
    /// For each vector of a row in turn, its number for each coefficient, in the order of
    /// [`Structure::coefficients`].
    coefficients: *const f64,
    /// Of the steps that both take inputs and give outputs, how many run alone, and how many periods come after
    /// them.
    ones: usize,
    periods: usize,
    /// How many bytes the samples of the second signal, the third and the fourth lie from the first's.
    inputs_beside: [isize; 3],
    outputs_beside: [isize; 3],
    /// The registers of its caller that a kernel takes.
    saved: [MaybeUninit<u64>; 5],
    /// [`Small::bias`], in every half, or +∞ for the kernels that take least magnitudes.
    bias: [u64; 8],
    /// What tells of small states, where a kernel has no register for it, and of all sections at once.
    told: [[MaybeUninit<u64>; 8]; 2],
    all: [MaybeUninit<u64>; 4],
    /// Each signal's states, which a kernel takes as a section begins and in the place of which it writes the next ones as the
    /// section ends, but for the first one's last inputs in direct form I.
    states: [*mut [f64; 4]; Signals::SIGNALS],
    /// Four rows for each section, of a number a signal, in which a kernel leaves the states as it has taken them: all four
    /// of direct form I, and the first two of the other structures.
    before: [MaybeUninit<f64>; Signals::SECTIONS * 4 * Signals::SIGNALS],
    /// Two rows for each section of what tells of its states.
    tells: [MaybeUninit<f64>; Signals::SECTIONS * 2 * Signals::SIGNALS],
}

const _: () = assert!(
    offset_of!(Call, inputs_beside) == 40
        && offset_of!(Call, outputs_beside) == 64
        && offset_of!(Call, saved) == 88
        && offset_of!(Call, bias) == 128
        && offset_of!(Call, told) == 192
        && offset_of!(Call, all) == 320
        && offset_of!(Call, states) == 352
        && offset_of!(Call, before) == 384
        && offset_of!(Call, tells) == 1408,
    "the places that the kernels know"
);

/// A kernel of one structure for a number of sections and of signals.
#[derive(Clone, Copy, Debug)]
pub struct Kernel {
    pub run: Function<Call>,
    pub rows: Rows,
    /// How many samples each section is behind the one before it.
    pub lag: usize,
    /// How many steps bring every register back to its role.
    pub period: usize,
    /// Whether it tells of small states by their least magnitudes, a row for each of a section's two, and not as
    /// [`Small`] does, in halves of the numbers of one row.
    pub least: bool,
    /// Whether it tells of all sections in one place, for each signal, in the steps in which they all run: one vector of 256
    /// bits.
    pub merged: bool,
    /// The fewest samples of which it takes less time than one signal after another, by the measurements of
    /// `mutos-tools bench`.
    pub from: usize,
}

/// The kernels of one structure at one level for a number of signals, for one section, two and so on.
pub type Kernels = [Option<Kernel>; Signals::SECTIONS];

/// Some sections of a cascade that run side by side.
#[derive(Debug)]
struct Group {
    sections: Range<usize>,
    /// The kernel, none where the portable form serves the group.
    kernel: Option<Kernel>,
    reach: Reach,
    /// Where its rows of coefficients begin in the table.
    rows: usize,
    /// For each section in turn, the bits that tell of its own states in the numbers of a row in turn, by which those of even
    /// place tell of the first and the others of the second; or, where a row each tells of these, 1 for
    /// such numbers; and 0 where they tell of no state of its own.
    own: [[u64; Signals::SIGNALS]; Signals::SECTIONS],
}

/// A cascade's coefficients, laid out for the kernels of one level for a number of signals.
#[derive(Debug)]
pub struct Signals {
    structure: Structure,
    /// How many signals.
    width: usize,
    table: Table,
    groups: Vec<Group>,
    /// The fewest samples for which every group has a kernel.
    fewest: usize,
}

/// A signal on its way through a group of sections.
pub struct Signal<'a> {
    /// Its states of the sections.
    pub states: &'a mut [[f64; 4]],
    pub inputs: &'a [f64],
    pub outputs: Room<'a>,
}

impl Signals {
    /// The most sections, and the most signals, that a kernel runs side by side.
    pub const SECTIONS: usize = 8;
    pub const SIGNALS: usize = 4;

    /// The layout of sections of these coefficients in `structure` for so many signals at `level`; none where the
    /// level has no kernel for them. The sections go in as few groups as may be, evenly, of at most `most`
    /// each: the last section of a group waits for all those before it, so that only a block long enough
    /// is worth it, and fewer in a group serve shorter ones.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(
        level: Level,
        structure: Structure,
        width: usize,
        most: usize,
        coefficients: &[[f64; COEFFICIENTS]],
    ) -> Result<Option<Self>, TryReserveError> {
        let Some(kernels) = level.set().signals(structure, width, coefficients.len()) else {
            return Ok(None);
        };
        // What tells of all sections at once would tell of a state that stays 0.
        let resting = coefficients.iter().any(|coefficients| rests(structure, coefficients));
        let kernels = kernels.map(|kernel| kernel.filter(|kernel| !(kernel.merged && resting)));
        let most = kernels
            .iter()
            .take(most)
            .rposition(Option::is_some)
            .map_or(0, |last| last + 1);
        if most == 0 || coefficients.is_empty() {
            return Ok(None);
        }
        let count = coefficients.len().div_ceil(most);
        let mut groups = Vec::new();
        groups.try_reserve_exact(count)?;
        let mut rows = 0;
        for group in 0..count {
            let sections = coefficients.len() * group / count..coefficients.len() * (group + 1) / count;
            let kernel = kernels[sections.len() - 1];
            let vectors = kernel.map_or(1, |kernel| kernel.rows.vectors);
            let mut own = [[0; Self::SIGNALS]; Self::SECTIONS];
            let bits = if kernel.is_some_and(|kernel| kernel.least) {
                1
            } else {
                Small::TOLD
            };
            for (section, (own, coefficients)) in own.iter_mut().zip(&coefficients[sections.clone()]).enumerate() {
                // Direct form I has one state a section, of which two vectors' are told of together.
                let second = if structure == Structure::DirectI {
                    section % vectors % 2 == 1
                } else {
                    !rests(structure, coefficients)
                };
                let first = structure != Structure::DirectI || !second;
                *own = [first, second, first, second].map(|own| if own { bits } else { 0 });
            }
            groups.push(Group {
                reach: kernel.map_or(Reach::NONE, |kernel| {
                    Reach::new(kernel.from, kernel.lag, sections.len())
                }),
                sections,
                kernel,
                rows,
                own,
            });
            rows += kernel.map_or(0, |kernel| COEFFICIENTS * kernel.rows.width());
        }
        let laid = groups
            .iter()
            .filter_map(|group| Some((group.kernel?.rows, &coefficients[group.sections.clone()])));
        let table = Table::new(rows, numbers(laid))?;
        Ok(Some(Self {
            structure,
            width,
            table,
            fewest: groups
                .iter()
                .map(|group| group.reach.samples)
                .max()
                .unwrap_or(usize::MAX),
            groups,
        }))
    }

    /// How many groups of sections run one after another.
    pub fn groups(&self) -> usize {
        self.groups.len()
    }

    /// The sections of a group.
    pub fn sections(&self, group: usize) -> Range<usize> {
        self.groups[group].sections.clone()
    }

    /// The fewest samples for which every group has a kernel.
    pub fn fewest(&self) -> usize {
        self.fewest
    }

    /// A group's sections over so many samples of W signals, which `signal` gives in turn, each from its states, to as many
    /// outputs.
    ///
    /// They run without the rules, which apply after each sample, so that nothing goes by the states that they begin with.
    /// The result tells of each signal whether its outputs and its next states stand; where the rules had work to
    /// do on them on the way, its states are as they were, and its outputs are not to be used. It is `None`,
    /// before any signal is taken, where the group has no kernel for so few samples.
    #[inline]
    pub fn run<'a, const W: usize>(
        &self,
        group: usize,
        samples: usize,
        flush: Flush,
        mut signal: impl FnMut() -> Signal<'a>,
    ) -> Option<[bool; W]> {
        let Group {
            sections,
            kernel: Some(kernel),
            reach,
            rows,
            own,
        } = &self.groups[group]
        else {
            return None;
        };
        if samples < reach.samples {
            return None;
        }
        let small = Small::of(flush.below)?;
        assert_eq!(self.width, W, "as many signals as the kernels are for");
        let count = sections.len();
        let (ones, periods) = divided(samples - reach.fewer, kernel.period);
        let bias = if kernel.least {
            f64::INFINITY.to_bits()
        } else {
            small.bias()
        };
        let mut call = Call {
            inputs: ptr::null(),
            outputs: ptr::null_mut(),
            coefficients: self.table.numbers().as_ptr().wrapping_add(*rows),
            ones,
            periods,
            inputs_beside: [0; 3],
            outputs_beside: [0; 3],
            saved: [MaybeUninit::uninit(); 5],
            bias: [bias; 8],
            told: [[MaybeUninit::uninit(); 8]; 2],
            all: [MaybeUninit::uninit(); 4],
            states: [ptr::null_mut(); Self::SIGNALS],
            before: [MaybeUninit::uninit(); Self::SECTIONS * 4 * Self::SIGNALS],
            tells: [MaybeUninit::uninit(); Self::SECTIONS * 2 * Self::SIGNALS],
        };
        let (mut inputs, mut outputs) = ([&[][..]; W], [const { None }; W]);
        let (mut from, mut to) = ([ptr::null(); W], [ptr::null_mut(); W]);
        for w in 0..W {
            let mut signal = signal();
            assert!(
                signal.states.len() == count && signal.inputs.len() == samples && signal.outputs.len() == samples,
                "a signal's states of the group's sections, an input for each sample and room for an output"
            );
            call.states[w] = signal.states.as_mut_ptr();
            (from[w], to[w]) = (signal.inputs.as_ptr(), signal.outputs.as_mut_ptr());
            (inputs[w], outputs[w]) = (signal.inputs, Some(signal.outputs));
        }
        // Every signal's place is exposed, as the kernel makes those after the first from the first one's and their
        // distances, of which the compiler could not tell otherwise that it reads and writes there.
        (call.inputs, call.outputs) = (from[0], to[0]);
        call.inputs_beside = beside(from.map(<*const f64>::expose_provenance));
        call.outputs_beside = beside(to.map(<*mut f64>::expose_provenance));
        // SAFETY: the kernel is one of a level that this processor has, as the layout was made for one. It
        // reads as many inputs, and writes as many outputs, of each signal as there are samples, those of the
        // others as far from the first's as the call says; the rows of its coefficients are in the table; of each
        // signal's states there are those of every section, which are borrowed for as long as the signal is; the
        // call holds rows for each section; and the kernel writes to it through a pointer that may.
        unsafe { run(kernel.run, (&raw mut call).cast_const()) };
        for outputs in &mut outputs {
            if let Some(outputs) = outputs.take() {
                // SAFETY: the kernel has written every output.
                unsafe { outputs.fill() };
            }
        }
        if self.structure == Structure::DirectI {
            for (states, inputs) in call.states.iter().zip(inputs) {
                let (first, last) = (states.cast::<[f64; 2]>(), [inputs[samples - 1], inputs[samples - 2]]);
                // SAFETY: the last inputs are the first two of the first section's states.
                unsafe { first.write(last) };
            }
        }
        let kept = Kept::<W> {
            call: &call,
            kernel,
            own: &own[..count],
            direct: self.structure == Structure::DirectI,
            small,
        };
        let mut stands = [true; W];
        if !kept.is_clear() {
            for w in 0..W {
                // SAFETY: the signal's states of every section, borrowed for as long as the signal is.
                let states = unsafe { slice::from_raw_parts_mut(call.states[w], count) };
                stands[w] = kept.stands(w, states, inputs[w], flush);
            }
        }
        Some(stands)
    }
}

/// What a kernel has kept of the sections of a group.
struct Kept<'a, const W: usize> {
    call: &'a Call,
    kernel: &'a Kernel,
    own: &'a [[u64; Signals::SIGNALS]],
    /// Whether the sections are of direct form I.
    direct: bool,
    small: Small,
}

impl<const W: usize> Kept<'_, W> {
    /// The states of a section for each signal, a row for each of the four, before the samples.
    fn before(&self, section: usize) -> [[f64; W]; 4] {
        let rows = &self.call.before.as_chunks::<W>().0.as_chunks::<4>().0[section];
        core::array::from_fn(|row| {
            if row > 1 && !self.direct {
                return [0.0; W];
            }
            // SAFETY: the kernel has written those of every section, all of direct form I and the first two of the others.
            rows[row].map(|number| unsafe { number.assume_init() })
        })
    }

    /// Whether what tells of all signals together says for certain that the rules had no work to do on any.
    #[expect(
        clippy::inline_always,
        reason = "most calls end with it, and a call of its own takes as long as it"
    )]
    #[inline(always)]
    fn is_clear(&self) -> bool {
        let Kernel { least, merged, .. } = *self.kernel;
        let tells = self.call.tells.as_chunks::<W>().0.as_chunks::<2>().0;
        let mut told = [0; W];
        for (own, [first, second]) in self.own.iter().zip(tells) {
            for w in 0..W {
                // SAFETY: the kernel has written a row for each section.
                let one = unsafe { first[w].assume_init() };
                told[w] |= if least {
                    // SAFETY: and a second one where it takes least magnitudes.
                    let other = unsafe { second[w].assume_init() };
                    own[0] & u64::from(self.small.least_tells(one)) | own[1] & u64::from(self.small.least_tells(other))
                } else {
                    own[w] & one.to_bits()
                };
            }
        }
        let mut all = told.iter().fold(0, |all, told| all | told);
        if merged {
            for told in &self.call.all {
                // SAFETY: the kernel has written a vector of what tells of all sections at once.
                all |= unsafe { told.assume_init() };
            }
        }
        if least { all == 0 } else { self.small.clears(all) }
    }

    /// Whether the rules had no work to do on a signal's states, which are now `states`, or whether the signal is silent,
    /// whose states stay 0, which the rules leave as they are. Else its states are made those before again.
    #[inline(never)]
    fn stands(&self, w: usize, states: &mut [[f64; 4]], inputs: &[f64], flush: Flush) -> bool {
        let tells = self.call.tells.as_chunks::<W>().0.as_chunks::<2>().0;
        // Of each two numbers the first tells of the first state of two signals, a half each, and the second of the second.
        let (pair, half) = (w / 2 * 2, 1 << (30 + w % 2 * 32));
        let told = |(own, [first, second]): (&[u64; Signals::SIGNALS], &[[MaybeUninit<f64>; W]; 2])| {
            (0..2).any(|state| {
                if self.kernel.least {
                    // SAFETY: the kernel has written a row for each of a section's two states.
                    let least = unsafe { [first, second][state][w].assume_init() };
                    own[state] != 0 && self.small.least_tells(least)
                } else {
                    // SAFETY: the kernel has written a row for each section.
                    let told = unsafe { first[pair + state].assume_init() };
                    self.small.tells(told.to_bits() & own[state] & half)
                }
            })
        };
        // Of all sections at once, in each part of the vector where some lie.
        let parts = if self.kernel.merged { self.kernel.rows.lanes } else { 0 };
        let mut all = (0..parts).flat_map(|part| [0, 1].map(|state| part * W + pair + state));
        let merged = |place: usize| {
            // SAFETY: the kernel has written a vector of what tells of all sections at once.
            let told = unsafe { self.call.all[place].assume_init() };
            self.small.tells(told & half)
        };
        // Of direct form I the rules concern the last output alone.
        let ruled = if self.direct { 2..3 } else { 0..2 };
        let now = states.iter().flat_map(|state| state[ruled.clone()].iter().copied());
        if !flush.takes_any(now) && !self.own.iter().zip(tells).any(told) && !all.any(merged) {
            return true;
        }
        let mut before = [[0.0; 4]; Signals::SECTIONS];
        let before = &mut before[..states.len()];
        for (section, state) in before.iter_mut().enumerate() {
            *state = self.before(section).map(|row| row[w]);
        }
        if silent(before, inputs) {
            return true;
        }
        states.copy_from_slice(before);
        false
    }
}
