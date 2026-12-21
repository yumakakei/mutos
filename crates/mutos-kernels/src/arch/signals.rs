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

use super::Small;
use super::cascade::{Rows, numbers, rests};
use super::set::Kernel as Function;
use crate::aligned::Table;
use crate::cascade::silent;
use crate::flush::Flush;
use crate::iir::{COEFFICIENTS, Structure};
use crate::level::Level;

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
    saved: [u64; 5],
    /// [`Small::bias`], in every half, or +∞ for the kernels that take least magnitudes.
    bias: [u64; 8],
    /// What tells of small states, where a kernel has no register for it, and of all sections at once.
    told: [[u64; 8]; 2],
    all: [u64; 8],
    /// Four rows for each section, of a number a signal: its states before the samples, and after them the two that
    /// a kernel keeps, with what tells of them behind them.
    states: [MaybeUninit<f64>; Signals::SECTIONS * 4 * Signals::SIGNALS],
}

const _: () = assert!(
    offset_of!(Call, inputs_beside) == 40
        && offset_of!(Call, outputs_beside) == 64
        && offset_of!(Call, saved) == 88
        && offset_of!(Call, bias) == 128
        && offset_of!(Call, told) == 192
        && offset_of!(Call, all) == 320
        && offset_of!(Call, states) == 384,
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
    /// Whether it tells of all sections in one place, for each signal, in the steps in which they all run.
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
    /// Where its rows of coefficients begin in the table.
    rows: usize,
    /// For each section in turn, which of the two numbers that tell of small states are its own, the first and the
    /// second: all bits of a mask, or none.
    own: [[u64; 2]; Signals::SECTIONS],
}

/// A cascade's coefficients, laid out for the kernels of one level for a number of signals.
#[derive(Debug)]
pub struct Signals {
    structure: Structure,
    /// How many signals.
    width: usize,
    table: Table,
    groups: Vec<Group>,
}

impl Signals {
    /// The most sections, and the most signals, that a kernel runs side by side.
    pub const SECTIONS: usize = 8;
    pub const SIGNALS: usize = 4;

    /// The layout of sections of these coefficients in `structure` for so many signals at `level`; none where the
    /// level has no kernel for them. The sections go in as few groups as may be, evenly.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(
        level: Level,
        structure: Structure,
        width: usize,
        coefficients: &[[f64; COEFFICIENTS]],
    ) -> Result<Option<Self>, TryReserveError> {
        let Some(kernels) = level.set().signals(structure, width, coefficients.len()) else {
            return Ok(None);
        };
        // What tells of all sections at once would tell of a state that stays 0.
        let resting = coefficients.iter().any(|coefficients| rests(structure, coefficients));
        let kernels = kernels.map(|kernel| kernel.filter(|kernel| !(kernel.merged && resting)));
        let most = kernels.iter().rposition(Option::is_some).map_or(0, |last| last + 1);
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
            let mut own = [[0; 2]; Self::SECTIONS];
            for (section, (own, coefficients)) in own.iter_mut().zip(&coefficients[sections.clone()]).enumerate() {
                // Direct form I has one state a section, of which two vectors' are told of together.
                let second = if structure == Structure::DirectI {
                    section % vectors % 2 == 1
                } else {
                    !rests(structure, coefficients)
                };
                let first = structure != Structure::DirectI || !second;
                *own = [first, second].map(|own| if own { u64::MAX } else { 0 });
            }
            groups.push(Group {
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

    /// A group's kernel, where it has one and there are samples enough for it.
    pub fn kernel(&self, group: usize, samples: usize) -> Option<&Kernel> {
        let Group { sections, kernel, .. } = &self.groups[group];
        let enough = |kernel: &&Kernel| samples >= kernel.from.max(2) && samples > kernel.lag * (sections.len() - 1);
        kernel.as_ref().filter(enough)
    }

    /// Whether every group has a kernel for so many samples.
    pub fn serves(&self, samples: usize) -> bool {
        (0..self.groups.len()).all(|group| self.kernel(group, samples).is_some())
    }

    /// A group's sections over the inputs of W signals, which stay as they are, from the states of each: of W signals,
    /// or of the first of them, beside which the others run from states of 0.
    ///
    /// They run without the rules. The result tells of each signal whether its outputs and its new states stand;
    /// where the rules had work to do on a signal's states on the way, or have it at the beginning, its
    /// states are left as they were, and its outputs are not to be used. It is `None`, and no output is
    /// written, where the group has no kernel for so few samples.
    pub fn run<const W: usize>(
        &self,
        group: usize,
        states: &mut [&mut [[f64; 4]]],
        inputs: &[&[f64]; W],
        outputs: &mut [&mut [f64]; W],
        flush: Flush,
    ) -> Option<[bool; W]> {
        let steps = inputs[0].len();
        let kernel = self.kernel(group, steps)?;
        let small = Small::of(flush.below)?;
        let Group {
            sections, rows, own, ..
        } = &self.groups[group];
        let count = sections.len();
        assert!(
            self.width == W && states.len() <= W && states.iter().all(|states| states.len() == count),
            "the states of a group's sections for each signal"
        );
        assert!(
            inputs.iter().all(|input| input.len() == steps) && outputs.iter().all(|output| output.len() == steps),
            "signals of one length"
        );
        let both = steps - kernel.lag * (count - 1);
        let bias = if kernel.least {
            f64::INFINITY.to_bits()
        } else {
            small.bias()
        };
        // Every signal's place is exposed, as the kernel makes those after the first from the first one's and their
        // distances, of which the compiler could not tell otherwise that it reads and writes there.
        let from = inputs.each_ref().map(|input| input.as_ptr());
        let to = outputs.each_mut().map(|output| output.as_mut_ptr());
        let mut call = Call {
            inputs: from[0],
            outputs: to[0],
            coefficients: self.table.numbers()[*rows..].as_ptr(),
            ones: both % kernel.period,
            periods: both / kernel.period,
            inputs_beside: beside(from.map(<*const f64>::expose_provenance)),
            outputs_beside: beside(to.map(<*mut f64>::expose_provenance)),
            saved: [0; 5],
            bias: [bias; 8],
            told: [[0; 8]; 2],
            all: [0; 8],
            states: [const { MaybeUninit::uninit() }; Self::SECTIONS * 4 * Self::SIGNALS],
        };
        // The states that the rules concern, among a section's four.
        let direct = self.structure == Structure::DirectI;
        let ruled = if direct { 2..3 } else { 0..2 };
        let mut stands: [bool; W] = core::array::from_fn(|w| w < states.len());
        let taken = call.states.as_chunks_mut::<W>().0.as_chunks_mut::<4>().0;
        for (section, taken) in taken[..count].iter_mut().enumerate() {
            let held: [[f64; 4]; W] =
                core::array::from_fn(|w| states.get(w).map_or([0.0; 4], |states| states[section]));
            for (k, row) in taken.iter_mut().enumerate() {
                *row = held.map(|held| MaybeUninit::new(held[k]));
            }
            for (stands, held) in stands.iter_mut().zip(held) {
                *stands &= !held[ruled.clone()].iter().any(|&state| flush.takes(state));
            }
        }
        if !stands.contains(&true) {
            return Some(stands);
        }
        // SAFETY: the kernel is one of a level that this processor has, as the layout was made for one. It
        // reads as many inputs, and writes as many outputs, of each signal as there are steps, those of the
        // others as far from the first's as the call says; the rows of its coefficients are in the table; the
        // call holds rows of states for each section; and the kernel writes to it through a pointer that may.
        unsafe { (kernel.run)((&raw mut call).cast_const()) };
        let kept = Kept::<W> {
            call: &call,
            kernel,
            own: &own[..count],
            ruled: ruled.len(),
            small,
            flush,
        };
        let quiet = kept.is_quiet();
        for (w, (stands, states)) in stands.iter_mut().zip(states).enumerate() {
            if !*stands {
                continue;
            }
            if !quiet && kept.is_concerned(w) && !silent(states, inputs[w]) {
                *stands = false;
                continue;
            }
            // A section's last inputs are the last outputs of the one before it, and the first one's those of all.
            let mut last = [inputs[w][steps - 1], inputs[w][steps - 2]];
            for (section, state) in states.iter_mut().enumerate() {
                let now = [0, 1].map(|row| kept.row(section, row)[w]);
                *state = if direct {
                    [last[0], last[1], now[0], now[1]]
                } else {
                    [now[0], now[1], 0.0, 0.0]
                };
                last = now;
            }
        }
        Some(stands)
    }
}

/// What a kernel has kept of the sections of a group: for each, two rows of states, a number a signal, and what tells
/// of small ones behind them.
struct Kept<'a, const W: usize> {
    call: &'a Call,
    kernel: &'a Kernel,
    own: &'a [[u64; 2]],
    /// How many states of a section the rules concern.
    ruled: usize,
    small: Small,
    flush: Flush,
}

impl<const W: usize> Kept<'_, W> {
    fn row(&self, section: usize, row: usize) -> [f64; W] {
        let rows = self.call.states.as_chunks::<W>().0.as_chunks::<4>().0;
        rows[section][row].map(|number| {
            // SAFETY: the rows of a group's sections were written before its kernel ran, and hold numbers after
            // it too.
            unsafe { number.assume_init() }
        })
    }

    /// Whether the rules have nothing to do on the states of any signal, by one look at what tells of all of them.
    fn is_quiet(&self) -> bool {
        let (mut told, mut finite, mut small) = (0, true, false);
        for (section, own) in self.own.iter().enumerate() {
            for row in 0..self.ruled {
                finite &= self.row(section, row).iter().all(|state| state.is_finite());
            }
            if self.kernel.least {
                for (which, &own) in own.iter().enumerate() {
                    let least = self.row(section, 2 + which);
                    small |= own != 0 && least.iter().any(|&least| least < self.flush.below);
                }
            } else {
                for pair in self.row(section, 2).as_chunks::<2>().0 {
                    told |= pair[0].to_bits() & own[0] | pair[1].to_bits() & own[1];
                }
            }
        }
        if self.kernel.merged {
            told |= self.call.all.iter().fold(0, |all, told| all | told);
        }
        finite && !small && !self.small.tells(told) && !self.small.tells(told >> 32)
    }

    /// Whether the rules may have had work to do on a signal's states on the way, or have it now.
    fn is_concerned(&self, w: usize) -> bool {
        // Of each two numbers the first tells of the first state of two signals, a half each, and the second of
        // the second.
        let half = |number: u64| self.small.tells(number >> (w % 2 * 32));
        let small = |(section, own): (usize, &[u64; 2])| {
            (0..2).any(|which| {
                own[which] != 0
                    && if self.kernel.least {
                        self.row(section, 2 + which)[w] < self.flush.below
                    } else {
                        half(self.row(section, 2)[w / 2 * 2 + which].to_bits())
                    }
            })
        };
        // Of all sections at once, in each part of the vector where some lie.
        let parts = if self.kernel.merged { self.kernel.rows.lanes } else { 0 };
        let mut all = (0..parts).flat_map(|part| [0, 1].map(|which| part * W + w / 2 * 2 + which));
        let now = |section: usize| [0, 1].map(|row| self.row(section, row)[w]);
        self.own.iter().enumerate().any(small)
            || all.any(|number| half(self.call.all[number]))
            || (0..self.own.len()).any(|section| self.flush.takes_any(now(section).into_iter().take(self.ruled)))
    }
}

/// How many bytes the second, the third and the fourth of these places lie from the first; 0 where there is none.
fn beside<const W: usize>(places: [usize; W]) -> [isize; 3] {
    [1, 2, 3].map(|w| {
        places
            .get(w)
            .map_or(0, |place| place.wrapping_sub(places[0]).cast_signed())
    })
}
