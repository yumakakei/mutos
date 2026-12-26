// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-edit on what libFuzzer makes up: any steps on a project, some of them undone and made again on the way. A step is made
//! just where a plain way of making it leaves nothing wrong, where it is refused nothing has changed, and what has been made
//! is undone and made again exactly (`properties::edits`, which the crate's tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-edit/tests/properties/mod.rs"]
mod properties;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| {
    properties::edits(bytes);
});
