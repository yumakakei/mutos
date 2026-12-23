// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A section of the IIR filters by itself by the kernel that takes eight samples at a time ([`crate::iir`]).

use std::mem::{MaybeUninit, offset_of};

use super::set::{Kernel, run};
use crate::iir::{EIGHT, Eight, NUMBERS, Samples, State};

/// What the kernel goes by.
#[repr(C)]
pub struct Call {
    section: *const Eight,
    /// The state before the samples, and the place of that after them.
    now: *const State,
    next: *mut State,
    inputs: *const f64,
    outputs: *mut f64,
    /// How many blocks there are, at least one.
    blocks: usize,
    /// The registers of its caller that the kernel takes.
    saved: [MaybeUninit<u64>; 8],
}

const _: () = assert!(
    offset_of!(Call, now) == 8
        && offset_of!(Call, next) == 16
        && offset_of!(Call, inputs) == 24
        && offset_of!(Call, outputs) == 32
        && offset_of!(Call, blocks) == 40
        && offset_of!(Call, saved) == 48
        && size_of::<Eight>() == 8 * NUMBERS
        && NUMBERS == 80,
    "the places that the kernels know"
);

/// The kernel of a level that has one.
#[derive(Clone, Copy, Debug)]
pub struct Eights(pub(super) Kernel<Call>);

impl Eights {
    /// The outputs of whole blocks of samples from this state, and the state after them.
    ///
    /// # Panics
    ///
    /// If there is no block, or are not as many inputs as outputs.
    #[inline]
    pub fn run(self, section: &Eight, now: State, samples: Samples<'_>) -> State {
        let Samples { input, output } = samples;
        let blocks = output.len() / EIGHT;
        assert!(
            blocks > 0 && input.is_none_or(|input| input.len() == output.len()),
            "blocks of inputs, and room for as many outputs"
        );
        let outputs = output.as_mut_ptr();
        let mut next = MaybeUninit::<State>::uninit();
        let mut call = Call {
            section,
            now: &raw const now,
            next: next.as_mut_ptr(),
            inputs: input.map_or(outputs.cast_const(), <[f64]>::as_ptr),
            outputs,
            blocks,
            saved: [MaybeUninit::uninit(); 8],
        };
        // SAFETY: the kernel is one of a level that this processor has, as that of a plan is. It reads the section's
        // numbers, a state and so many blocks of inputs, and writes as many of outputs, each after the inputs of the
        // same place where they lie at one, and the state after them; and it writes to the call through a pointer that
        // may.
        unsafe { run(self.0, (&raw mut call).cast_const()) };
        // SAFETY: the kernel has written it.
        unsafe { next.assume_init() }
    }
}
