// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The graph of MUTOS: nodes, their typed ports, and the edges between them (docs/DESIGN.md §3).
//!
//! An audio edge carries a channel layout, a sequence of what each channel means rather than one of
//! a list of formats (docs/DESIGN.md §2.4); a control edge carries a value space, which says how
//! its values are interpolated; a note edge carries events. This crate is to hold the data model,
//! subgraphs among it, the checks of the edges' types, the check that the graph with its subgraphs
//! expanded has no cycle, and the computation of delay compensation.
//!
//! Nothing is here yet: the crate is filled in milestones M2 and M3 (docs/DESIGN.md §14).
#![forbid(unsafe_code)]
