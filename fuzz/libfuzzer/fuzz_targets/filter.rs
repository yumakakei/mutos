// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-kernels' IIR filters on what libFuzzer makes up: cascades of up to four sections, of
//! coefficients of any bits or of the cookbook's designs, in each structure, run on any numbers,
//! NaN, the infinities and the subnormal numbers among them, under any threshold of the rules for
//! their states: run with no panic, the same numbers however the input is divided and across a
//! snapshot, the operations that their documentation states, and within their bounds of
//! double-double where the numbers are finite (`properties::filter::filter`, which the crate's tests
//! check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-kernels/tests/properties/mod.rs"]
mod properties;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| properties::filter::filter(bytes));
