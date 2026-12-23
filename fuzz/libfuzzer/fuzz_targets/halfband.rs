// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-kernels' halfband stages on what libFuzzer makes up: plans of up to three stages, windowed
//! and elliptic, of any passbands and attenuations, every bit of them where the input asks, run as
//! decimators and interpolators on any numbers, NaN, the infinities and the subnormal numbers among
//! them, under any threshold of the rules for their states: designed and run with no panic, and at
//! every level of instruction set, for one signal and for several, however the input is divided and
//! across a snapshot, within their bounds of the exact stages in double-double
//! (`properties::resample::halfband`, which the crate's tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-kernels/tests/properties/mod.rs"]
mod properties;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| properties::resample::halfband(bytes));
