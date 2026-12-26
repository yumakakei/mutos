// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-project on whole projects that libFuzzer makes up: any files under any names, or those of a song, and whatever is done to
//! the project that they tell of. After each step it comes back from its files, and in the end these are as they were
//! (`documents::projects`, which the crate's tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-project/tests/documents/mod.rs"]
mod documents;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    _ = documents::projects(bytes);
});
