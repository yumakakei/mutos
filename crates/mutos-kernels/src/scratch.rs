// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Memory on the stack for what a run holds of a chunk of samples. It is as large as a chunk may be, and
//! setting all of it to 0 would take a short block about as long as its samples do: here only as much is
//! written as a block needs.

use std::mem::MaybeUninit;

/// Room for up to N numbers, from the start of a cache line, so that the vectors of a loop over them straddle
/// no two, whatever the stack's place, which changes from one run of a program to the next.
#[repr(align(64))]
pub struct Scratch<const N: usize>([MaybeUninit<f64>; N]);

impl<const N: usize> Scratch<N> {
    const ZEROS: &'static [f64; N] = &[0.0; N];

    pub const fn new() -> Self {
        Self([const { MaybeUninit::uninit() }; N])
    }

    /// A copy of these numbers, at most N.
    pub fn copy_of(&mut self, numbers: &[f64]) -> &mut [f64] {
        self.0[..numbers.len()].write_copy_of_slice(numbers)
    }

    /// The room itself, for the kernels to write to.
    pub const fn room(&mut self) -> &mut [MaybeUninit<f64>] {
        &mut self.0
    }

    /// So many zeros, at most N.
    pub fn zeros(&mut self, count: usize) -> &mut [f64] {
        self.copy_of(Self::none(count))
    }

    /// So many zeros, at most N, that nothing changes.
    pub fn none(count: usize) -> &'static [f64] {
        &Self::ZEROS[..count]
    }
}
