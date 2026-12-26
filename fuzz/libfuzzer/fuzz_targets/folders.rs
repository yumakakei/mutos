// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-project's saving of a folder on what libFuzzer makes up: projects that are read and saved while someone else writes
//! anything into their folder, and any operation or the power fails. What was whole is whole in the end, and what someone else
//! has written is there still, unless it is given up (`folders::saves`, which the crate's tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-project/tests/folders/mod.rs"]
mod folders;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    folders::saves(bytes);
});
