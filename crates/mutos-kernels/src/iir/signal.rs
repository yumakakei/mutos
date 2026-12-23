// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a signal is while it goes through a plan's sections: its samples, and the states of each section before them
//! and after them. The states before stay as they are until all sections have taken the samples and every state after
//! them is known to be finite; where one is not, the signal goes through its sections again from the states before.

use std::collections::TryReserveError;
use std::ops::Range;

/// What a section holds between two stretches of samples: the two states in which it runs, its last output but one and
/// its last one. In direct form I the last outputs of a section are the next one's last inputs, by which another plan
/// goes on.
#[repr(C, align(32))]
#[derive(Clone, Copy, Debug)]
pub struct State(pub [f64; 4]);

impl State {
    pub const ZERO: Self = Self([0.0; 4]);

    /// The rule for small states, for the two in which the section runs, each `units` as large as what an output takes
    /// of it.
    #[expect(
        clippy::inline_always,
        reason = "a few operations, which the loops over the states take as vectors"
    )]
    #[inline(always)]
    pub fn settled(self, units: &[f64; 2], below: f64) -> Self {
        let Self([z1, z2, y2, y1]) = self;
        let settled = |z: f64, unit: f64| if z.abs() < below * unit { 0.0 } else { z };
        Self([settled(z1, units[0]), settled(z2, units[1]), y2, y1])
    }

    /// Whether the states in which the section runs are finite.
    pub fn is_finite(self) -> bool {
        self.0[0].is_finite() & self.0[1].is_finite()
    }
}

/// How many states lie behind those of a filter's sections, by which a kernel may read as many as its vectors have room
/// for wherever its first section lies.
pub const BEYOND: usize = 7;

/// The state of a section before a stretch of samples, and room for that after it, which then takes its place: the two
/// take turns.
pub type Both = [State; 2];

/// The states of a filter's sections, and of [`BEYOND`] more that there are not.
#[derive(Clone, Debug)]
pub struct States {
    both: Vec<Both>,
    /// Which of the two is the one before, 0 or 1.
    now: usize,
}

impl States {
    /// Those of so many sections at rest.
    ///
    /// # Errors
    ///
    /// Where their memory cannot be had.
    pub fn new(sections: usize) -> Result<Self, TryReserveError> {
        let mut both = Vec::new();
        both.try_reserve_exact(sections + BEYOND)?;
        both.resize(sections + BEYOND, [State::ZERO; 2]);
        Ok(Self { both, now: 0 })
    }

    /// The states as they are now.
    pub fn now(&self) -> impl Iterator<Item = &State> {
        self.both.iter().map(|both| &both[self.now & 1])
    }

    /// The same, to change them.
    pub fn now_mut(&mut self) -> impl Iterator<Item = &mut State> {
        self.both.iter_mut().map(|both| &mut both[self.now & 1])
    }

    /// Those of all sections, and which of each two is the one before.
    pub fn both(&mut self) -> (&mut [Both], usize) {
        (&mut self.both, self.now & 1)
    }

    /// Those that the last stretch of samples has made.
    pub fn next(&self) -> impl Iterator<Item = &State> {
        self.both.iter().map(|both| &both[!self.now & 1])
    }

    /// The states after a stretch of samples in the place of those before it.
    pub fn go_on(&mut self) {
        self.now ^= 1;
    }

    /// The same as another filter's of as many sections.
    ///
    /// # Panics
    ///
    /// If there are not as many.
    pub fn copy_from(&mut self, other: &Self) {
        self.both.copy_from_slice(&other.both);
        self.now = other.now;
    }
}

/// A signal on its way through a plan's sections.
#[derive(Debug)]
pub struct Signal<'a> {
    states: &'a mut [Both],
    now: usize,
    /// The inputs of the next sections, as many as there are outputs; none where they lie in the place of the outputs,
    /// where the sections before have written them.
    input: Option<&'a [f64]>,
    output: &'a mut [f64],
}

impl<'a> Signal<'a> {
    /// # Panics
    ///
    /// If there are not as many inputs as outputs.
    #[inline]
    pub fn new(states: &'a mut States, input: &'a [f64], output: &'a mut [f64]) -> Self {
        assert_eq!(input.len(), output.len(), "as many inputs as outputs");
        Self {
            states: &mut states.both,
            now: states.now & 1,
            input: Some(input),
            output,
        }
    }

    /// How many samples it has.
    pub fn len(&self) -> usize {
        self.output.len()
    }

    /// The next sections take what the last ones have written, and the samples from this one on, which those have not
    /// taken, as they are.
    #[inline]
    pub fn go_on(&mut self, from: usize) {
        if let Some(input) = self.input.take()
            && from < input.len()
        {
            self.output[from..].copy_from_slice(&input[from..]);
        }
    }

    /// The states of these sections and of [`BEYOND`] more, and which of the two of each is that before the samples.
    pub fn states(&mut self, sections: Range<usize>) -> (&mut [Both], usize) {
        (&mut self.states[sections.start..][..sections.len() + BEYOND], self.now)
    }

    /// A section's state before the samples.
    pub fn now(&self, section: usize) -> State {
        self.states[section][self.now & 1]
    }

    /// The place of that after them.
    pub fn next(&mut self, section: usize) -> &mut State {
        &mut self.states[section][!self.now & 1]
    }

    /// Where a kernel reads the inputs and where it writes the outputs, as many as [`Signal::len`]: at one place where
    /// the former lie in that of the latter.
    pub fn places(&mut self) -> (*const f64, *mut f64) {
        let outputs = self.output.as_mut_ptr();
        (self.input.map_or(outputs.cast_const(), <[f64]>::as_ptr), outputs)
    }

    /// The samples from this one on.
    pub fn samples(&mut self, from: usize) -> Samples<'_> {
        Samples {
            input: self.input.map(|input| &input[from..]),
            output: &mut self.output[from..],
        }
    }
}

/// Inputs and the place of as many outputs, or the place of both.
#[derive(Debug)]
pub struct Samples<'a> {
    pub input: Option<&'a [f64]>,
    pub output: &'a mut [f64],
}

impl Samples<'_> {
    /// The first samples, as many as there are in whole blocks of M, and those that are left.
    pub fn blocks<const M: usize>(self) -> (Self, Self) {
        let whole = self.output.len() / M * M;
        let (first, rest) = self.output.split_at_mut(whole);
        let inputs = self.input.map(|input| input.split_at(whole));
        (
            Self {
                input: inputs.map(|(input, _)| input),
                output: first,
            },
            Self {
                input: inputs.map(|(_, input)| input),
                output: rest,
            },
        )
    }
}
