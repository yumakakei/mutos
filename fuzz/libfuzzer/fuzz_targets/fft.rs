// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-kernels' FFT on what libFuzzer makes up: complex and real transforms, forward and
//! inverse, of any length and of any numbers, NaN, the infinities and the subnormal numbers among
//! them, planned and run with no panic, and at every level of instruction set within their bounds
//! of a reference in double-double where the numbers are finite (`properties::fft`, which the
//! crate's tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-kernels/tests/properties/mod.rs"]
mod properties;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| properties::fft(bytes));
