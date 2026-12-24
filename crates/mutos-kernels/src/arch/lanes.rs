// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The sections of the IIR filters by the kernels that run many side by side, of one signal, of two or of four, in the
//! lanes of vectors: two samples a step by the matrix of each section's states ([`crate::iir`]).
//!
//! Each section takes what the one before it gave some steps ago, so that none waits for another in the same step. In
//! the steps before a section begins its lanes hold zeros, and make zeros of zeros; and after it ends they go on with
//! what no section takes.

use std::collections::TryReserveError;
use std::mem::{MaybeUninit, offset_of};
use std::ptr;

use super::Choice;
use super::paths::beside;
use super::set::{Kernel as Function, run};
use crate::aligned::{LINE, Table};
use crate::iir::{BEYOND, Both, Signal, State};
use crate::level::Level;

/// The most sections of a signal that a kernel runs.
const SECTIONS: usize = BEYOND + 1;

const _: () = assert!(
    size_of::<Both>() == 64,
    "the places of the states that the kernels know"
);

/// The most numbers that a row of them has.
const WIDTH: usize = 16;

/// How many numbers a section has, in the order in which the sums of a step take them, for the next first state and for
/// the second one in turn: what they take of the first input, and of the second; the first of the second state and the
/// second of the first, and each of its own; then k₁, what the second output takes of the first state beside the second
/// one, and e₁, what it takes of the first input; what the rounding of the matrix leaves out of the first state and of
/// the second one, for the states before those of a step, and for those four steps before; and b₀, what an output takes
/// of its own input.
pub const ROWS: usize = 19;

/// Those of a section by itself, in pairs.
const PAIRED: usize = ROWS.next_multiple_of(2);

/// The most numbers that a kernel leaves of what it had as each section ended.
const KEPT: usize = 4 * SECTIONS * WIDTH;

/// What a kernel goes by.
#[repr(C, align(64))]
pub struct Call {
    /// The first signal's samples.
    inputs: *const f64,
    outputs: *mut f64,
    /// [`ROWS`] of numbers for each vector.
    numbers: *const f64,
    /// For each step in which sections may begin, a row of masks of those that do for each vector; and behind these,
    /// for each step in which sections may end, how many bytes on the kernel leaves what it has after the next one.
    masks: *const usize,
    /// Where the kernel leaves the states and the last two outputs, four rows for each vector, as the first section
    /// ends and after each step from there on, where a section has ended: what it leaves in between goes over by the
    /// next.
    kept: *mut f64,
    /// How many steps go before the last section begins, and how many after the first has ended.
    ramp: usize,
    /// Of the steps in which all sections run, how many go alone, and how many fours come after them.
    ones: usize,
    fours: usize,
    /// How many bytes the samples of the second signal, the third and the fourth lie from the first's.
    inputs_beside: [isize; 3],
    outputs_beside: [isize; 3],
    apart: [MaybeUninit<u64>; 2],
    /// The registers of its caller that a kernel takes.
    saved: [MaybeUninit<u64>; 8],
    /// Where it keeps the states of a step or of four before, if it has no registers for them.
    low: Aligned<WIDTH>,
    /// Where it gathers the states that the sections begin with, two rows for each vector.
    begin: Aligned<{ 2 * WIDTH }>,
    /// Of each signal the state of the first section, which those of as many as the vectors have room for follow, each
    /// as far from the last one as two of them take ([`Both`]).
    states: [*const State; 4],
}

const _: () = assert!(
    offset_of!(Call, masks) == 24
        && offset_of!(Call, ramp) == 40
        && offset_of!(Call, inputs_beside) == 64
        && offset_of!(Call, outputs_beside) == 88
        && offset_of!(Call, saved) == 128
        && offset_of!(Call, low) == 192
        && offset_of!(Call, begin) == 320
        && offset_of!(Call, states) == 576,
    "the places that the kernels know"
);

/// Room for rows of vectors, from the start of a cache line.
#[repr(C, align(64))]
struct Aligned<const N: usize>([MaybeUninit<f64>; N]);

impl<const N: usize> Aligned<N> {
    const fn new() -> Self {
        Self([const { MaybeUninit::uninit() }; N])
    }
}

/// How sections and signals lie in a kernel's vectors: a section's signals beside one another, in more than one vector
/// where one does not hold them, and the sections in turn from vector to vector.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// How many numbers a vector has.
    lanes: usize,
    vectors: usize,
    signals: usize,
    sections: usize,
    /// How many steps the sections of the first vector are behind those before them; those of the others are one. In
    /// one vector, where what a section takes of the one before it goes through its states before the next one takes
    /// its outputs, four of them take less time than fewer; two vectors have more to compute in a step than to wait
    /// for.
    lag: usize,
    /// Whether the kernel takes each number of a section once, for all its signals, and not a row of vectors of them.
    once: bool,
}

impl Shape {
    pub const fn new(lanes: usize, vectors: usize, signals: usize, sections: usize, lag: usize) -> Self {
        let shape = Self {
            lanes,
            vectors,
            signals,
            sections,
            lag,
            once: false,
        };
        assert!(
            sections * signals <= shape.width() && shape.width() <= WIDTH && sections * 4 * shape.width() <= KEPT,
            "room for every section, and for what the kernel leaves of it"
        );
        shape
    }

    /// The same for a kernel that multiplies its vectors by single numbers.
    #[allow(dead_code, reason = "only some architectures have such kernels")]
    pub const fn once(self) -> Self {
        Self { once: true, ..self }
    }

    /// How many numbers a row of all vectors has.
    const fn width(self) -> usize {
        self.lanes * self.vectors
    }

    /// How many vectors a section's signals take, and how many sections go before one lies in the first of them again.
    const fn turn(self) -> (usize, usize) {
        let across = self.signals.div_ceil(self.lanes);
        (across, self.vectors / across)
    }

    /// The vector and the lane of a section of a signal.
    const fn place(self, section: usize, signal: usize) -> (usize, usize) {
        let (across, turn) = self.turn();
        (
            section % turn * across + signal / self.lanes,
            section / turn * self.signals + signal % self.lanes,
        )
    }

    /// Where a section of a signal has its first state in what a kernel leaves; the second one, its last output but one
    /// and its last one lie a row below each.
    const fn kept(self, section: usize, signal: usize) -> usize {
        let (vector, lane) = self.place(section, signal);
        4 * (section * self.width() + self.lanes * vector) + lane
    }

    /// The step in which a section begins, of which each has its own; and ends, counted from the first section's end.
    const fn begins(self, section: usize) -> usize {
        let (_, turn) = self.turn();
        section / turn * (self.lag + turn - 1) + section % turn
    }

    /// How many steps go before the last section begins.
    pub const fn ramp(self) -> usize {
        self.begins(self.sections - 1)
    }

    /// How many numbers it has in the table, in which those of every group begin with a cache line.
    pub const fn numbers(self) -> usize {
        let numbers = if self.once {
            PAIRED * self.sections
        } else {
            ROWS * self.width()
        };
        numbers.next_multiple_of(LINE)
    }

    /// How many numbers [`Shape::mask`] has.
    pub const fn masks(self) -> usize {
        (self.ramp() + 1) * (self.width() + 1)
    }

    /// For each step in which a section may begin, a row of all bits at the places of those that do and of none
    /// elsewhere; and for each in which one may end, how many bytes four rows of all vectors take where one does, and 0
    /// where none does.
    pub const fn mask<const N: usize>(self) -> [usize; N] {
        assert!(N == self.masks(), "a row and a number for each step");
        let mut masks = [0; N];
        let mut section = 0;
        while section < self.sections {
            let mut signal = 0;
            while signal < self.signals {
                let (vector, lane) = self.place(section, signal);
                masks[self.begins(section) * self.width() + vector * self.lanes + lane] = usize::MAX;
                signal += 1;
            }
            masks[(self.ramp() + 1) * self.width() + self.begins(section)] = 32 * self.width();
            section += 1;
        }
        masks
    }
}

/// A kernel for a number of sections and of signals.
#[derive(Clone, Copy, Debug)]
pub struct Kernel {
    pub run: Function<Call>,
    pub shape: Shape,
    /// [`Shape::mask`].
    pub masks: &'static [usize],
    /// [`Shape::numbers`].
    pub numbers: usize,
    /// [`Laid::pass`] for this shape.
    pub pass: Pass,
}

type Pass = fn(kernel: &Kernel, task: &Task<'_>, signals: &mut [Signal<'_>]) -> bool;

/// Which sections go through a kernel.
pub struct Task<'a> {
    first: usize,
    /// How many times as many as the kernel is for, one after another.
    turns: usize,
    /// Their numbers, for the kernel.
    numbers: &'a [f64],
    /// Those of all sections of the plan ([`State::settled`]).
    units: &'a [[f64; 2]],
    below: f64,
}

/// A shape as a type, for what is made of it alone.
pub struct Laid<const LANES: usize, const VECTORS: usize, const SIGNALS: usize, const SECTIONS: usize, const LAG: usize>;

impl<const LANES: usize, const VECTORS: usize, const SIGNALS: usize, const SECTIONS: usize, const LAG: usize>
    Laid<LANES, VECTORS, SIGNALS, SECTIONS, LAG>
{
    const SHAPE: Shape = Shape::new(LANES, VECTORS, SIGNALS, SECTIONS, LAG);

    /// Where each signal's sections have their numbers in what the kernel leaves ([`Shape::kept`]).
    const KEPT: [[usize; SECTIONS]; SIGNALS] = {
        let mut places = [[0; SECTIONS]; SIGNALS];
        let mut signal = 0;
        while signal < SIGNALS {
            let mut section = 0;
            while section < SECTIONS {
                places[signal][section] = Self::SHAPE.kept(section, signal);
                section += 1;
            }
            signal += 1;
        }
        places
    };

    /// Sections over signals of one length by the kernel, all samples but the last one where their number is odd, and
    /// whether all states after them are finite. It is made for each shape, as the places of all states are then known
    /// where it is compiled.
    ///
    /// # Panics
    ///
    /// If there are not as many signals as the kernel is for, all of one length and of samples enough for every section
    /// to begin; or not as many sections, or numbers of them, as the task says.
    pub fn pass(kernel: &Kernel, task: &Task<'_>, signals: &mut [Signal<'_>]) -> bool {
        let signals: &mut [Signal<'_>; SIGNALS] = signals.try_into().expect("as many signals as the kernel is for");
        let (length, ramp) = (signals[0].len(), const { Self::SHAPE.ramp() });
        let steps = length / 2;
        assert!(
            steps > ramp && signals.iter().all(|signal| signal.len() == length),
            "signals of one length, of samples enough"
        );
        let all = task.first..task.first + task.turns * SECTIONS;
        let (mut from, mut to) = ([ptr::null(); SIGNALS], [ptr::null_mut(); SIGNALS]);
        for (signal, (from, to)) in signals.iter_mut().zip(from.iter_mut().zip(&mut to)) {
            (*from, *to) = signal.places();
        }
        let mut states = signals.each_mut().map(|signal| signal.states(all.clone()));
        let mut kept = Aligned::<KEPT>::new();
        let together = steps - ramp;
        let mut call = Call {
            inputs: from[0],
            outputs: to[0],
            numbers: ptr::null(),
            masks: kernel.masks.as_ptr(),
            kept: kept.0.as_mut_ptr().cast(),
            ramp,
            ones: together % 4,
            fours: together / 4,
            // Every signal's place is exposed, as the kernel makes those after the first from the first one's and their
            // distances, of which the compiler could not tell otherwise that it reads and writes there.
            inputs_beside: beside(from.map(<*const f64>::expose_provenance)),
            outputs_beside: beside(to.map(<*mut f64>::expose_provenance)),
            apart: [MaybeUninit::uninit(); 2],
            saved: [MaybeUninit::uninit(); 8],
            low: Aligned::new(),
            begin: Aligned::new(),
            states: [ptr::null(); 4],
        };
        let (units, _) = task.units[all].as_chunks::<SECTIONS>();
        // 0 times a number that is not finite is none.
        let mut sums = [0.0; 2];
        for (turn, units) in units.iter().enumerate() {
            call.numbers = task.numbers[turn * kernel.numbers..][..kernel.numbers].as_ptr();
            for (place, (both, now)) in call.states.iter_mut().zip(&states) {
                let both: &[Both] = &both[turn * SECTIONS..][..=BEYOND];
                *place = both.as_flattened()[*now & 1..].as_ptr();
            }
            // SAFETY: the kernel is one of a level that this processor has, as the layout was made for one, and of this
            // shape. It takes `ramp`, `ones` and four times `fours` steps with inputs, which are `steps` of two
            // samples, and gives as many steps' outputs, of each signal as far from the first one's as the call says,
            // each after the inputs of the same place where they lie at one; the numbers of its rows are in the table,
            // and of each signal as many states as the vectors have room for from the first section's on; there are a
            // row of masks and a number for each step in which a section may begin or end, and in `kept` room for what
            // it leaves, as `Shape::new` checks; and it writes to the call through a pointer that may.
            unsafe { run(kernel.run, (&raw mut call).cast_const()) };
            for ((both, now), places) in states.iter_mut().zip(const { &Self::KEPT }) {
                let both = &mut both[turn * SECTIONS..][..SECTIONS];
                for section in 0..SECTIONS {
                    // SAFETY: the kernel has written four rows for each vector as each section ended, one behind
                    // another.
                    let of = |row: usize| unsafe { kept.0[places[section] + row * LANES].assume_init() };
                    let state = [of(0), of(1), of(2), of(3)];
                    sums = [state[0].mul_add(0.0, sums[0]), state[1].mul_add(0.0, sums[1])];
                    both[section][!*now & 1] = State(state).settled(&units[section], task.below);
                }
            }
            // The next sections take what these have given, in its place.
            (call.inputs, call.inputs_beside) = (call.outputs.cast_const(), call.outputs_beside);
        }
        sums.iter().all(|sum| *sum == 0.0)
    }
}

/// The kernels for a number of signals, for one section, two and so on; none where the sections take less time each by
/// itself (`Eights`).
pub type Kernels = [Option<Kernel>; SECTIONS];

/// Sections of a plan that run side by side, as many as a kernel is for, and as many after them, a number of times.
#[derive(Debug)]
struct Group {
    kernel: Kernel,
    first: usize,
    turns: usize,
    /// Where the numbers begin in the table.
    from: usize,
}

/// The sections of a plan, laid out for the kernels of one level for a number of signals: as many times the most
/// sections that one of them runs as there are, since the time of a kernel goes by its vectors more than by its
/// sections, and then those that are left, where there is a kernel for as many.
#[derive(Debug)]
pub struct Lanes {
    groups: [Option<Group>; 2],
    /// How many sections they have.
    count: usize,
    table: Table,
    /// The fewest samples that every group takes.
    fewest: usize,
}

impl Lanes {
    /// The layouts of a plan's sections, of which `numbers` has those of each one, for so many signals at `level`: the
    /// one that takes the least time, and where another one takes fewer samples, that for as few; none where the level
    /// has no kernels for any of them.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(level: Level, signals: usize, numbers: &[[f64; ROWS]]) -> Result<[Option<Self>; 2], TryReserveError> {
        let Some([most, fewer]) = level.set().lanes(signals) else {
            return Ok([None, None]);
        };
        let most = Self::with(most, numbers)?;
        let least = most.as_ref().map_or(0, |most| most.fewest);
        let fewer = Self::with(fewer, numbers)?.filter(|fewer| fewer.fewest < least);
        Ok([most, fewer])
    }

    /// The layout for these kernels.
    fn with(kernels: &Kernels, numbers: &[[f64; ROWS]]) -> Result<Option<Self>, TryReserveError> {
        let Some(most) = kernels.iter().rposition(Option::is_some).map(|last| last + 1) else {
            return Ok(None);
        };
        let (turns, left) = (numbers.len() / most, numbers.len() % most);
        let (mut count, mut length, mut fewest) = (0, 0, 0);
        let groups = [(turns, most), (1, left)].map(|(turns, sections)| {
            let kernel = kernels[sections.checked_sub(1)?].filter(|_| turns > 0)?;
            let group = Group {
                kernel,
                first: count,
                turns,
                from: length,
            };
            count += turns * sections;
            length += turns * kernel.numbers;
            // At least one step has to have all sections run.
            fewest = fewest.max(2 * kernel.shape.ramp() + 2);
            Some(group)
        });
        if count == 0 {
            return Ok(None);
        }
        let rows = |group: &Group| {
            let Group {
                kernel, first, turns, ..
            } = *group;
            let numbers = &numbers[first..][..turns * kernel.shape.sections];
            let numbers = numbers.chunks(kernel.shape.sections);
            numbers.flat_map(move |numbers| rows(kernel.shape, numbers))
        };
        let table = Table::new(length, groups.iter().flatten().flat_map(rows))?;
        Ok(Some(Self {
            groups,
            count,
            table,
            fewest,
        }))
    }

    /// The sections of each group.
    #[cfg(test)]
    pub fn groups(&self) -> impl Iterator<Item = std::ops::Range<usize>> {
        let groups = self.groups.iter().flatten();
        groups.map(|group| group.first..group.first + group.turns * group.kernel.shape.sections)
    }

    /// How many sections the kernels run, from the first one on.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The fewest samples that they take.
    pub fn fewest(&self) -> usize {
        self.fewest
    }

    /// Those sections over signals of one length, as many as the layout is for, of at least [`Lanes::fewest`] samples,
    /// and whether all states after them are finite. The last sample of an odd number is left for them to take. `units`
    /// and `below` are for [`State::settled`].
    #[inline]
    pub fn run(&self, signals: &mut [Signal<'_>], units: &[[f64; 2]], below: f64) -> bool {
        let mut finite = true;
        for group in self.groups.iter().flatten() {
            let task = Task {
                first: group.first,
                turns: group.turns,
                numbers: &self.table.numbers()[group.from..],
                units,
                below,
            };
            finite &= (group.kernel.pass)(&group.kernel, &task, signals);
            for signal in &mut *signals {
                signal.go_on(signal.len() & !1);
            }
        }
        finite
    }
}

/// The numbers of a kernel for these sections: those of one after another, or in rows of a vector, those of its first
/// vector first; with zeros where no section lies.
fn rows(shape: Shape, numbers: &[[f64; ROWS]]) -> impl Iterator<Item = f64> + '_ {
    (0..shape.numbers()).map(move |place| {
        let (section, row) = if shape.once {
            (place / PAIRED, place % PAIRED)
        } else {
            let (vector, place) = (place / (ROWS * shape.lanes), place % (ROWS * shape.lanes));
            // Behind the last vector's rows lie zeros.
            if vector == shape.vectors {
                return 0.0;
            }
            (
                place % shape.lanes / shape.signals * shape.vectors + vector,
                place / shape.lanes,
            )
        };
        let numbers = numbers.get(section).and_then(|numbers| numbers.get(row));
        numbers.copied().unwrap_or(0.0)
    })
}

/// From how many sections of so many signals on a level's kernels serve; none where it has no kernels.
#[cfg(test)]
pub fn fewest_in_lanes(level: Level, signals: usize) -> Option<usize> {
    let [kernels, _] = level.set().lanes(signals)?;
    kernels.iter().position(Option::is_some).map(|first| first + 1)
}
