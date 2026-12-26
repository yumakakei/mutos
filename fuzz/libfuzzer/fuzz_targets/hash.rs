// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-hash on what libFuzzer makes up: messages of any bytes, in parts of any lengths, under keys of any lengths, with no
//! panic, and each digest and each code the one that comes of the words of the standards (`properties::hash`, which the
//! crate's tests check as well).
#![no_main]
#![forbid(unsafe_code)]

use std::sync::LazyLock;

#[path = "../../../crates/mutos-hash/tests/properties/mod.rs"]
mod properties;

static PLAIN: LazyLock<properties::Plain> = LazyLock::new(properties::Plain::new);

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| properties::hash(&PLAIN, bytes));
