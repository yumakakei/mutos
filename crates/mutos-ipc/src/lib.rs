// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The channel between MUTOS and the processes that host plugins (docs/DESIGN.md §10.1, §10.4):
//! rings of shared memory for audio and events, the synchronisation across processes, and the
//! checking of every message. Nothing from a plugin's process is trusted: the contents of shared
//! memory are copied once, then checked, and only the copy is used.
//!
//! Nothing is here yet: the crate is filled in milestone M6 (docs/DESIGN.md §14).
