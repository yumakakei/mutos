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
use std::slice;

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

/// A [`Scratch`]'s room for numbers that one part writes and the next one reads, and how many of them it has written: none
/// is set to 0 before. The count lies apart from the room, all of which the compiler would copy with it.
pub struct Kept<'a> {
    room: &'a mut [MaybeUninit<f64>],
    written: usize,
}

impl<'a> Kept<'a> {
    pub fn new<const N: usize>(room: &'a mut Scratch<N>) -> Self {
        Self {
            room: room.room(),
            written: 0,
        }
    }

    /// The numbers that have been written.
    pub fn numbers(&self) -> &[f64] {
        // SAFETY: as many have been written, from the first on.
        unsafe { self.room[..self.written].assume_init_ref() }
    }

    /// Room for so many numbers, at most as many as there is, in the place of those that it holds, which it holds no longer.
    pub fn room(&mut self, count: usize) -> Room<'_> {
        self.written = 0;
        Room {
            numbers: &mut self.room[..count],
            written: Some(&mut self.written),
        }
    }
}

/// Room for the outputs of a part, which writes every one of them: that of a [`Kept`], or the place of numbers that its
/// caller has. What lies there is reached only by a pointer, or once all of them are numbers.
pub struct Room<'a> {
    numbers: &'a mut [MaybeUninit<f64>],
    /// How many a [`Kept`] holds, which counts them once all have been written.
    written: Option<&'a mut usize>,
}

impl<'a> Room<'a> {
    /// The place of these numbers.
    pub fn over(numbers: &'a mut [f64]) -> Self {
        let (first, count) = (numbers.as_mut_ptr().cast(), numbers.len());
        // SAFETY: they are as many places of the same size and are borrowed for as long; and nothing but numbers is written
        // there, as `Room` says how they are reached.
        let numbers = unsafe { slice::from_raw_parts_mut(first, count) };
        Self { numbers, written: None }
    }

    pub fn len(&self) -> usize {
        self.numbers.len()
    }

    /// The first place, for a kernel to write from there on.
    pub fn as_mut_ptr(&mut self) -> *mut f64 {
        self.numbers.as_mut_ptr().cast()
    }

    /// Takes the numbers as written.
    ///
    /// # Safety
    ///
    /// Every one of them has been.
    pub unsafe fn fill(self) {
        if let Some(written) = self.written {
            *written = self.numbers.len();
        }
    }

    /// A copy of as many numbers there.
    pub fn copy_of(self, numbers: &[f64]) -> &'a mut [f64] {
        let copy = self.numbers.write_copy_of_slice(numbers);
        if let Some(written) = self.written {
            *written = copy.len();
        }
        copy
    }

    /// The numbers themselves, of whatever values, 0 where there were none, for the portable forms, which write them all.
    pub fn numbers(self) -> &'a mut [f64] {
        if let Some(written) = self.written {
            for number in &mut *self.numbers {
                number.write(0.0);
            }
            *written = self.numbers.len();
        }
        // SAFETY: they are numbers that the caller has, or have just been written.
        unsafe { self.numbers.assume_init_mut() }
    }
}
