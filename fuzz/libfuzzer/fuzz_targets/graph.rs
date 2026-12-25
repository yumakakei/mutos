// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! mutos-graph's check and expansion on what libFuzzer makes up: graphs with definitions of subgraphs in one another, nodes
//! of known and unknown kinds, edges between any ports, and parameters set to anything, checked and expanded with no panic,
//! and coming to what going through every instance and along every edge comes to (`properties::graph`, which the crate's
//! tests check as well).
#![no_main]
#![forbid(unsafe_code)]

#[path = "../../../crates/mutos-graph/tests/properties/mod.rs"]
mod properties;

libfuzzer_sys::fuzz_target!(|bytes: &[u8]| properties::graph(bytes));
