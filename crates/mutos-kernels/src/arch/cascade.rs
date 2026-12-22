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
use crate::scratch::Room;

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
}

/// The kernels of one structure at one level, for one section, two and so on; none where the portable form takes
/// no more time.
pub type Kernels = [Option<Kernel>; WIDEST];

/// Where a kernel tells of a state, the first or the second that the rules concern, of which the rows have the
/// number at a place, behind the two rows of states that it keeps: the place among the numbers, and how many
/// bits the half that tells lies above the lowest.
pub type Told = fn(rows: Rows, place: usize, state: usize) -> (usize, u32);

/// The place of a half of a number: which number, and how many bits the half lies above its lowest.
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

/// Where a kernel keeps what it does of one section, among all the numbers that it keeps.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    /// The section's two states.
    states: [u8; 2],
    /// What tells whether each state was small, twice of the first where the rules do not concern the second one, or where the
    /// section keeps it at 0.
    told: [u8; 2],
    /// The bits of these that do, where the kernel tells as [`Small`] does.
    own: [u64; 2],
}

const _: () = assert!(
    KEPT * WIDEST <= 1 << u8::BITS,
    "every number that a kernel keeps has a place"
);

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
        // The rules concern the first state of every section. Of direct form I's two outputs, the one before was the last
        // one a sample ago.
        let second = structure != Structure::DirectI && !rests(structure, coefficients);
        let (width, at) = (kernel.rows.width(), kernel.rows.place(section, 0));
        let place = |number: usize| u8::try_from(section * kernel.kept + number).expect("a place of a number kept");
        let told = [0, usize::from(second)].map(|state| (kernel.told)(kernel.rows, at, state));
        Self {
            states: [at, width + at].map(place),
            told: told.map(|(number, _)| place(2 * width + number)),
            own: told.map(|(_, shift)| 1 << (30 + shift)),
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

/// How a kernel serves a group of so many sections, each `lag` samples behind the one before it: found once, as each block
/// would wait for it.
///
/// It serves every block that is long enough for its lags: from there on, by the measurements of `mutos-tools bench` on
/// ten kinds of processors, it takes at most 1.04 of the portable form's time, and mostly far less, but for one section
/// of a single signal on AArch64, which takes up to 1.26 of it in blocks of fewer than 48 samples on Apple's M1.
#[derive(Clone, Copy, Debug)]
pub struct Reach {
    /// The fewest samples that it takes: two at least for each section, and one for all of them together.
    pub samples: usize,
    /// By how many the steps in which all sections run are fewer than the samples.
    pub fewer: usize,
}

impl Reach {
    /// What serves no samples.
    pub const NONE: Self = Self {
        samples: usize::MAX,
        fewer: 0,
    };

    pub fn new(lag: usize, sections: usize) -> Self {
        let fewer = lag * (sections - 1);
        Self {
            samples: 2.max(fewer + 1),
            fewer,
        }
    }
}

/// Some sections of a cascade that run side by side.
#[derive(Debug)]
struct Group {
    sections: Range<usize>,
    /// The kernel, none where the portable form serves the group.
    kernel: Option<Kernel>,
    reach: Reach,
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
                reach: kernel.map_or(Reach::NONE, |kernel| Reach::new(kernel.lag, taken.len())),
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
    #[cfg(test)]
    pub fn kernel(&self, group: usize, samples: usize) -> Option<&Kernel> {
        let Group { kernel, reach, .. } = &self.groups[group];
        kernel.as_ref().filter(|_| samples >= reach.samples)
    }

    /// A group's sections over the inputs, from their states, to as many outputs.
    ///
    /// They run without the rules, which apply after each sample, so that nothing goes by the states that they begin with.
    /// Where the rules had work to do on the way, or where the group has no kernel for so few samples, the
    /// states are left as they were, the outputs are not to be used, and the result is `false`.
    pub fn run(
        &self,
        group: usize,
        states: &mut [[f64; 4]],
        inputs: &[f64],
        mut outputs: Room<'_>,
        flush: Flush,
    ) -> bool {
        let samples = inputs.len();
        let Group {
            sections,
            kernel: Some(kernel),
            reach,
            rows,
            places,
        } = &self.groups[group]
        else {
            return false;
        };
        if samples < reach.samples {
            return false;
        }
        let Some(small) = Small::of(flush.below) else {
            return false;
        };
        let count = states.len();
        assert!(
            count == sections.len() && outputs.len() == samples,
            "a group's states, and room for an output for each input"
        );
        let places = &places[..count];
        let (ones, periods) = divided(samples - reach.fewer, kernel.period);
        let bias = if kernel.least {
            f64::INFINITY.to_bits()
        } else {
            small.bias()
        };
        let mut kept = [const { MaybeUninit::<f64>::uninit() }; KEPT * WIDEST];
        let call = Call {
            inputs: inputs.as_ptr(),
            outputs: outputs.as_mut_ptr(),
            coefficients: self.table.numbers().as_ptr().wrapping_add(*rows),
            states: states.as_ptr(),
            kept: kept.as_mut_ptr().cast(),
            masks: kernel.masks.as_ptr(),
            others: count - 1,
            ones,
            periods,
            last: kernel.last,
            bias: [bias; 4],
        };
        // SAFETY: the kernel is one of a level that this processor has, as the layout was made for one. It
        // reads as many inputs, and writes as many outputs, as there are, in the steps that `ones` and `periods` count
        // and in the others, in which not all sections run; the rows of its coefficients are in the table; there is
        // a state and a mask for each section; and it keeps at most KEPT numbers for each of at most WIDEST
        // sections.
        unsafe { run(kernel.run, &raw const call) };
        // SAFETY: the kernel has written every output.
        unsafe { outputs.fill() };
        let number = |place: u8| {
            // SAFETY: the kernel has written every number that it keeps of every section, one of which lies at each place.
            unsafe { kept[usize::from(place)].assume_init() }
        };
        // The rules had no work to do where nothing tells of a state that was small or is not finite, by one look at all of it.
        let (mut told, mut least) = (0, false);
        for Place { told: at, own, .. } in places {
            let of = at.map(number);
            if kernel.least {
                least |= small.least_tells(of[0]) || small.least_tells(of[1]);
            } else {
                told |= of[0].to_bits() & own[0] | of[1].to_bits() & own[1];
            }
        }
        let direct = self.structure == Structure::DirectI;
        let clear = if kernel.least { !least } else { small.clears(told) };
        if !clear {
            // Of direct form I the rules concern the last output alone.
            let ruled = |place: &Place| [0, usize::from(!direct)].map(|state| number(place.states[state]));
            let large = flush.takes_any(places.iter().flat_map(ruled));
            let small = least || small.tells(told);
            if (small || large) && !silent(states, inputs) {
                return false;
            }
        }
        if direct {
            // A section's last inputs are the last outputs of the one before it, and the first one's those of all.
            let mut before = [inputs[samples - 1], inputs[samples - 2]];
            for (state, place) in states.iter_mut().zip(places) {
                let now = place.states.map(number);
                *state = [before[0], before[1], now[0], now[1]];
                before = now;
            }
        } else {
            for (state, place) in states.iter_mut().zip(places) {
                let [first, second] = place.states.map(number);
                *state = [first, second, 0.0, 0.0];
            }
        }
        true
    }
}
