// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! The timeline of MUTOS: its lanes, each of which is a source node of the graph, positions held as
//! rational numbers of beats and of seconds, and the tempo map that turns them into samples
//! (docs/DESIGN.md §3.3, §4).
//!
//! Nothing is here yet: the crate is filled in milestone M2 (docs/DESIGN.md §14).
#![forbid(unsafe_code)]
