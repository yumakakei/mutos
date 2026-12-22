// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The cascades of second-order sections of the IIR filters by the kernels: up to eight sections side by
//! side, each LAG samples behind the one before it, so that none waits for another in the same step and
//! a vector holds one operation of all of them. A section's steps are those of the portable form, in the
//! same order, so that the bits are the same too.

use std::collections::TryReserveError;
use std::mem::MaybeUninit;
use std::ops::Range;

use super::Small;
use super::paths::divided;
use super::set::{Kernel as Function, run};
use crate::aligned::Table;
use crate::cascade::silent;
use crate::flush::Flush;
use crate::iir::{COEFFICIENTS, Structure};
use crate::level::Level;

/// The most sections that a kernel runs side by side.
const WIDEST: usize = 8;

/// The most numbers that a kernel keeps where a section has taken its last sample.
const KEPT: usize = 4 * WIDEST;

/// What a kernel goes by.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Call {
    inputs: *const f64,
    outputs: *mut f64,
    /// For each vector of a row in turn, its number for each coefficient, in the order of
    /// [`Structure::coefficients`], a number a section.
    coefficients: *const f64,
    /// Each section's states, before the samples.
    states: *const [f64; 4],
    /// Where the kernel keeps its rows of states, and after them what tells of the small ones, at each
    /// section's last sample.
    kept: *mut f64,
    /// The masks of the places in the rows that each section takes in turn.
    masks: *const u64,
    /// How many sections there are but the first.
    others: usize,
    /// Of the steps that both take an input and give an output, how many run alone, and how many periods
    /// come after them.
    ones: usize,
    periods: usize,
    /// The permutation that brings the last section's lane to the front.
    last: u64,
    /// [`Small::bias`], in every half, or the least magnitude of no state at all, +∞, for the kernels that
    /// take least magnitudes.
    bias: [u64; 4],
}

/// How the sections lie in a kernel's rows: a number of vectors, each of so many lanes, and the sections in turn
/// from vector to vector, so that they go on from one to the next without a shuffle. A lane holds a number of
/// each of so many signals side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rows {
    pub vectors: usize,
    pub lanes: usize,
    pub signals: usize,
}

impl Rows {
    /// How many numbers a vector has.
    pub const fn length(self) -> usize {
        self.lanes * self.signals
    }

    /// How many numbers a row has.
    pub const fn width(self) -> usize {
        self.vectors * self.length()
    }

    /// The place of a section's number of a signal in a row.
    pub const fn place(self, section: usize, signal: usize) -> usize {
        section % self.vectors * self.length() + section / self.vectors * self.signals + signal
    }

    /// The section and the signal whose number is at a place.
    pub const fn held(self, place: usize) -> (usize, usize) {
        let (vector, number) = (place / self.length(), place % self.length());
        (number / self.signals * self.vectors + vector, number % self.signals)
    }

    /// For each of the S sections of a full row in turn, a row of all bits at its places and of none elsewhere.
    pub const fn masks<const W: usize, const S: usize>(self) -> [[u64; W]; S] {
        assert!(
            W == self.width() && S == self.vectors * self.lanes,
            "a mask of a row's width for each section"
        );
        let mut out = [[0; W]; S];
        let mut place = 0;
        while place < W {
            out[self.held(place).0][place] = u64::MAX;
            place += 1;
        }
        out
    }
}

/// A kernel of one structure for a number of sections.
#[derive(Clone, Copy, Debug)]
pub struct Kernel {
    pub run: Function<Call>,
    pub rows: Rows,
    /// [`Rows::masks`], where the kernel takes them from memory.
    pub masks: &'static [u64],
    /// What brings the last section's number to the front, where the kernel takes it from memory.
    pub last: u64,
    /// How many samples each section is behind the one before it.
    pub lag: usize,
    /// How many steps bring every register back to its role.
    pub period: usize,
    /// Where it tells of small states.
    pub told: Told,
    /// Whether it does so by their least magnitudes, and not as [`Small`] does.
    pub least: bool,
    /// How many numbers it keeps at each section's end.
    pub kept: usize,
    /// The fewest samples of which it takes less time than the portable form, by the measurements of
    /// `mutos-tools bench`: a call costs more than the portable form's, and each sample less.
    pub from: usize,
}

/// The kernels of one structure at one level, for one section, two and so on; none where the portable form takes
/// no more time.
pub type Kernels = [Option<Kernel>; WIDEST];

/// Where a kernel tells of a state, the first or the second that the rules concern, of which the rows have the
/// number at a place, behind the two rows of states that it keeps: the place among the numbers, and by how
/// many bits to shift it.
pub type Told = fn(rows: Rows, place: usize, state: usize) -> (usize, u32);

/// The place of a half of a number: which number, and by how many bits to shift it.
pub fn half(half: usize) -> (usize, u32) {
    (half / 2, if half % 2 == 1 { 32 } else { 0 })
}

/// A lane's high half in a vector into which those of two were packed: in each two of its lanes lie the halves of
/// two lanes of the first vector, and then those of the second.
fn packed(which: usize, lane: usize) -> usize {
    4 * (lane / 2) + 2 * which + lane % 2
}

/// [`Told`] where the kernel packs the high halves of the one state of a vector and of the next one, and gathers
/// as [`Small`] does.
pub fn vectors(rows: Rows, place: usize, _: usize) -> (usize, u32) {
    let (vector, number) = (place / rows.length(), place % rows.length());
    half(vector / 2 * (2 * rows.length()) + packed(vector % 2, number))
}

/// [`Told`] where the kernel packs the high halves of the two states of each vector, and gathers as [`Small`]
/// does.
pub fn states(rows: Rows, place: usize, state: usize) -> (usize, u32) {
    let (vector, number) = (place / rows.length(), place % rows.length());
    half(vector * (2 * rows.length()) + packed(state, number))
}

/// Where a kernel keeps what it does of one section, among the numbers that it keeps as that section ends.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    /// The section's two states.
    states: [usize; 2],
    /// What tells whether each state was small, and by how many bits to shift it.
    told: [(usize, u32); 2],
    /// Whether the rules concern the state and the section does not keep it at 0: all bits of a mask, or none.
    own: [u64; 2],
}

/// Whether a section keeps its second state at 0, as one of the first order does.
pub fn rests(structure: Structure, &[_, _, c2, _, c4, c5, _]: &[f64; COEFFICIENTS]) -> bool {
    match structure {
        Structure::DirectI => false,
        Structure::TransposedII => c2 == 0.0 && c4 == 0.0,
        Structure::StateVariable => c4 == 0.0 && c5 == 0.0,
    }
}

impl Place {
    /// The place of what a kernel keeps of a section of these coefficients.
    fn new(structure: Structure, kernel: &Kernel, section: usize, coefficients: &[f64; COEFFICIENTS]) -> Self {
        // Of direct form I's two outputs, the one before was the last one a sample ago.
        let second = structure != Structure::DirectI && !rests(structure, coefficients);
        let (width, at) = (kernel.rows.width(), kernel.rows.place(section, 0));
        let told = |state: usize| {
            let (place, shift) = (kernel.told)(kernel.rows, at, state);
            (2 * width + place, shift)
        };
        Self {
            states: [at, width + at],
            // The rules concern the first state of every section.
            told: [told(0), if second { told(1) } else { told(0) }],
            own: [u64::MAX, if second { u64::MAX } else { 0 }],
        }
    }
}

/// The numbers of a table for some groups of sections, each a kernel's rows and its sections' coefficients: for
/// each vector of a row in turn its number for each coefficient, 0 where no section lies.
pub fn numbers<'a>(groups: impl Iterator<Item = (Rows, &'a [[f64; COEFFICIENTS]])>) -> impl Iterator<Item = f64> {
    groups.flat_map(|(rows, taken)| {
        (0..COEFFICIENTS * rows.width()).map(move |place| {
            let (place, number) = (place / rows.length(), place % rows.length());
            let (vector, coefficient) = (place / COEFFICIENTS, place % COEFFICIENTS);
            let (section, _) = rows.held(vector * rows.length() + number);
            taken.get(section).map_or(0.0, |taken| taken[coefficient])
        })
    })
}

/// Some sections of a cascade that run side by side.
#[derive(Debug)]
struct Group {
    sections: Range<usize>,
    /// The kernel, none where the portable form serves the group.
    kernel: Option<Kernel>,
    /// Where its rows of coefficients begin in the table.
    rows: usize,
    /// For each section in turn, found once: it takes divisions, which each block would wait for.
    places: [Place; WIDEST],
}

/// A cascade's coefficients, laid out for the kernels of one level.
#[derive(Debug)]
pub struct Cascade {
    structure: Structure,
    table: Table,
    groups: Vec<Group>,
}

impl Cascade {
    /// The layout of sections of these coefficients in `structure` for `level`; none where the level has no
    /// kernel for any of them.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(
        level: Level,
        structure: Structure,
        coefficients: &[[f64; COEFFICIENTS]],
    ) -> Result<Option<Self>, TryReserveError> {
        let Some(kernels) = level.set().cascade(structure) else {
            return Ok(None);
        };
        let mut groups = Vec::new();
        groups.try_reserve_exact(coefficients.len().div_ceil(WIDEST))?;
        let mut rows = 0;
        for (index, taken) in coefficients.chunks(WIDEST).enumerate() {
            let kernel = kernels[taken.len() - 1];
            let from = index * WIDEST;
            let mut places = [Place::default(); WIDEST];
            if let Some(kernel) = &kernel {
                for (section, (place, coefficients)) in places.iter_mut().zip(taken).enumerate() {
                    *place = Place::new(structure, kernel, section, coefficients);
                }
            }
            groups.push(Group {
                sections: from..from + taken.len(),
                kernel,
                rows,
                places,
            });
            rows += kernel.map_or(0, |kernel| COEFFICIENTS * kernel.rows.width());
        }
        if groups.iter().all(|group| group.kernel.is_none()) {
            return Ok(None);
        }
        let laid = groups
            .iter()
            .filter_map(|group| Some((group.kernel?.rows, &coefficients[group.sections.clone()])));
        let table = Table::new(rows, numbers(laid))?;
        Ok(Some(Self {
            structure,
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

    /// A group's sections over the inputs, which stay as they are, from their states.
    ///
    /// They run without the rules, and where these had work to do on the way or have it at the beginning,
    /// or where the group has no kernel for so few samples, the states are left as they were, the outputs
    /// are not to be used, and the result is `false`.
    pub fn run(
        &self,
        group: usize,
        states: &mut [[f64; 4]],
        inputs: &[f64],
        outputs: &mut [f64],
        flush: Flush,
    ) -> bool {
        let Some(kernel) = self.kernel(group, inputs.len()) else {
            return false;
        };
        let Group {
            sections, rows, places, ..
        } = &self.groups[group];
        assert!(
            states.len() == sections.len() && outputs.len() == inputs.len(),
            "a group's states, and an output for each input"
        );
        let count = sections.len();
        let ramp = kernel.lag * (count - 1);
        let direct = self.structure == Structure::DirectI;
        let Some(small) = Small::of(flush.below) else {
            return false;
        };
        // Of direct form I the rules concern the last output, and of the others all of a section's numbers, of which those that
        // are no states are 0.
        let taken = if direct {
            states.iter().any(|state| flush.takes(state[2]))
        } else {
            flush.takes_some(states.as_flattened())
        };
        if taken {
            return false;
        }
        let (ones, periods) = divided(inputs.len() - ramp, kernel.period);
        let mut kept = [const { MaybeUninit::<f64>::uninit() }; KEPT * WIDEST];
        let call = Call {
            inputs: inputs.as_ptr(),
            outputs: outputs.as_mut_ptr(),
            coefficients: self.table.numbers()[*rows..].as_ptr(),
            states: states.as_ptr(),
            kept: kept.as_mut_ptr().cast(),
            masks: kernel.masks.as_ptr(),
            others: count - 1,
            ones,
            periods,
            last: kernel.last,
            bias: [if kernel.least {
                f64::INFINITY.to_bits()
            } else {
                small.bias()
            }; 4],
        };
        // SAFETY: the kernel is one of a level that this processor has, as the layout was made for one. It
        // reads as many inputs, and writes as many outputs, as there are, `both` and `ramp` of them; the
        // rows of its coefficients are in the table; there is a state and a mask for each section; and it
        // keeps at most KEPT numbers for each of at most WIDEST sections.
        unsafe { run(kernel.run, &raw const call) };
        // SAFETY: the kernel has written every number that it keeps of every section.
        let kept = unsafe { kept[..count * kernel.kept].assume_init_ref() };
        let mut now = [[0.0; 4]; WIDEST];
        let (mut told, mut least) = (0, false);
        // A section's last inputs are the last outputs of the one before it, and the first one's those of all.
        let mut before = [inputs[inputs.len() - 1], inputs[inputs.len() - 2]];
        for ((kept, place), now) in kept.chunks_exact(kernel.kept).zip(places).zip(&mut now) {
            let [first, second] = place.states.map(|place| kept[place]);
            *now = if direct {
                [before[0], before[1], first, second]
            } else {
                [first, second, 0.0, 0.0]
            };
            before = [first, second];
            for ((at, shift), own) in place.told.into_iter().zip(place.own) {
                if kernel.least {
                    least |= own != 0 && kept[at] < flush.below;
                } else {
                    told |= kept[at].to_bits() >> shift & own;
                }
            }
        }
        let now = &now[..count];
        let large = if direct {
            flush.takes_any(now.iter().map(|state| state[2]))
        } else {
            flush.takes_any(now.as_flattened().iter().copied())
        };
        let concerned = least || large || small.tells(told);
        if concerned && !silent(states, inputs) {
            return false;
        }
        states.copy_from_slice(now);
        true
    }
}
