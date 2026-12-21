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

/// The binary64 numbers of 64 bytes.
pub const LINE: usize = 8;

/// How many of the first `numbers` to leave out for the others to start at a boundary, below [`LINE`].
pub fn offset(numbers: &[f64]) -> usize {
    let offset = numbers.as_ptr().align_offset(64);
    // Rust lets align_offset find none, which costs time alone.
    if offset < LINE { offset } else { 0 }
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
