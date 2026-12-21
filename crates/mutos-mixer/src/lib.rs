// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The mixers of MUTOS (docs/DESIGN.md §2.1, §2.4). A mixer sums its inputs into one bus, each
//! input with the placement parameters of the mixer's kind: gain and pan for the stereo mixer, and
//! later a position in space for the spatial mixer. The sum is taken over a binary tree of fixed
//! shape, whatever the order in which the inputs are computed (docs/DESIGN.md §6.2).
//!
//! Nothing is here yet: the crate is filled in milestone M3 (docs/DESIGN.md §14).
#![forbid(unsafe_code)]
