// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-timeline's fractions, metres and tempo maps on what libFuzzer makes up: fractions of any two integers, metres of
//! any numbers from any beats on, and tempo maps of any points, whose tempi and handles have any bits, asked for any
//! beats and seconds, with no panic, each fraction exact or the nearest, each bar and note in its place, each map refused
//! for a fault that it has, and each beat falling on its second within the bounds (`properties::timeline`, which the
//! crate's tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-timeline/tests/properties/mod.rs"]
mod properties;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| properties::timeline(bytes));
