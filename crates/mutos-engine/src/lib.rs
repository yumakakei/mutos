// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The engine of MUTOS (docs/DESIGN.md §5, §6.2). It compiles the graph into a schedule off the
//! audio thread, hands the schedule to the audio thread, runs it on worker threads as the graph's
//! dependencies allow, and takes the old schedule back to free it off the audio thread. Whatever the
//! timing of the threads and the length of the host's blocks, its output lies within the bounds of
//! the errors that the nodes promise.
//!
//! Nothing is here yet: the crate is filled in milestone M3 (docs/DESIGN.md §14).
