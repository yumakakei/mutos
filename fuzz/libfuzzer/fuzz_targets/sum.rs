// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-kernels' sum by a binary tree of fixed shape on what libFuzzer makes up: any number of
//! inputs of any length and any numbers, NaN, the infinities, the zeros and the subnormal numbers
//! among them, summed with no panic, each element as the tree gives it, within its bound where the
//! inputs are finite, and the same in two calls as in one (`properties::sum`, which the crate's
//! tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-kernels/tests/properties/mod.rs"]
mod properties;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| properties::sum(bytes));
