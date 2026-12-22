// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the profiles of Cargo.toml promise to every crate (docs/DESIGN.md §9), in the profile that
//! this test is built with. The CI runs it in dev and in release, from which dist takes its settings.

use std::hint::black_box;

/// A size that an input leads to must not silently become a small one.
#[test]
#[should_panic(expected = "attempt to multiply with overflow")]
fn integer_overflow_panics() {
    let (count, size) = (black_box(1_usize << (usize::BITS - 1)), black_box(8_usize));
    black_box(count * size);
}
