// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The project files of MUTOS (docs/DESIGN.md §11): the folder form and the single-file form, which
//! hold the same files; the manifest, with the hash of every file; saving, made atomic by replacing
//! the manifest last; and the line-oriented formats of the graph and the timeline, which keep what
//! they do not know.
//!
//! Nothing is here yet: the folder form comes in milestone M2, the single-file form in M8
//! (docs/DESIGN.md §14).
#![forbid(unsafe_code)]
