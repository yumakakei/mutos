// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-project's lines that tell of what is done to a project: any steps are made, undone and made again, and a copy that hears of them
//! has the same files after each; and any other lines are refused, or lead to a project that comes back from its files
//! (`documents::deeds`, which the crate's tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-project/tests/documents/mod.rs"]
mod documents;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    _ = documents::deeds(bytes);
});
