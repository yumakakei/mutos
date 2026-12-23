// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The built-in nodes of MUTOS (docs/NODES.md). Each node is a combination of the shared parts of
//! `mutos-kernels` and `mutos-optim`, and computes the same thing whatever the length of the host's
//! blocks. Every node's internal state can be taken as a snapshot and restored.
//!
//! Nothing is here yet: the first nodes come in milestone M3, the rest of the initial ones in M8
//! (docs/DESIGN.md §14).
#![forbid(unsafe_code)]
