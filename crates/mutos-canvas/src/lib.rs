// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The model of the timeline's and the graph's canvases, which every frontend shares
//! (docs/DESIGN.md §8.1): layout, hit testing, the display list, and the accessibility tree of
//! nodes, ports, edges, lanes and clips that each system's accessibility interface is given. The
//! frontends rasterise the display list and render its text.
//!
//! Nothing is here yet: the crate is filled in milestone M7 (docs/DESIGN.md §14).
#![forbid(unsafe_code)]
