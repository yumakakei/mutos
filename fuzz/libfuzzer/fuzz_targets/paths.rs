// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-sys's files on what libFuzzer makes up: any operations by any paths in a folder in which someone else puts files,
//! directories and links. Each comes to what a look at every part of its path tells beforehand, and nothing outside the folder
//! changes (`any::paths`, which the crate's tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-sys/tests/any/mod.rs"]
mod any;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    // Each process has a folder of its own, and leaves one behind.
    let path = std::env::temp_dir().join(format!("mutos-paths-{}", std::process::id()));
    any::paths(&path, bytes);
});
