// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Numbers that start at a boundary of 64 bytes, a cache line and the longest vector of any system: a
//! vector that lies across two lines takes two reads or writes. Where they start changes no result.

use std::collections::TryReserveError;
use std::hint::black_box;
use std::mem::MaybeUninit;

/// The binary64 numbers of 64 bytes.
pub const LINE: usize = 8;

/// How many of the first `numbers` to leave out for the others to start at a boundary, below [`LINE`].
pub fn offset(numbers: &[f64]) -> usize {
    let offset = numbers.as_ptr().align_offset(64);
    // Rust lets align_offset find none, which costs time alone.
    if offset < LINE { offset } else { 0 }
}

/// A cache line in a function's frame.
#[repr(align(64))]
struct Line {
    _bytes: [u8; 64],
}

/// Has the function that this becomes part of begin its frame at a boundary.
///
/// A loop that has more vectors than there are registers keeps some in its function's frame, and the compiler finds this out
/// too late to align the frame to more than the 16 bytes that calls keep. Whether a vector of 256 bits there lies across
/// two lines is then up to the frames of the callers: a change of these made the same stages of a transform take up to
/// 1.15 times as long. A place in the frame that is to begin at a boundary has the frame aligned from the start. Nothing
/// is ever written to it.
#[expect(clippy::inline_always, reason = "the frame is that of the function that calls it")]
#[inline(always)]
pub fn frame() {
    let line = MaybeUninit::<Line>::uninit();
    black_box(line.as_ptr());
}

/// A table of numbers that starts at a boundary.
#[derive(Debug)]
pub struct Table {
    /// The numbers, after `start` others.
    numbers: Vec<f64>,
    /// Where they start: a vector's memory stays where it is.
    start: usize,
}

impl Table {
    /// The table of `length` numbers that `fill` gives.
    ///
    /// # Errors
    ///
    /// If its memory cannot be had.
    pub fn new(length: usize, fill: impl Iterator<Item = f64>) -> Result<Self, TryReserveError> {
        let mut numbers = Vec::new();
        numbers.try_reserve_exact(length + LINE - 1)?;
        let start = offset(&numbers);
        numbers.resize(start, 0.0);
        numbers.extend(fill.take(length));
        Ok(Self { numbers, start })
    }

    /// The numbers.
    pub fn numbers(&self) -> &[f64] {
        &self.numbers[self.start..]
    }
}
