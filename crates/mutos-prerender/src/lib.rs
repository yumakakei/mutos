// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Prerendering (docs/DESIGN.md §5.2): parts of the graph rendered ahead of time into files, which
//! playback reads in place of computing those parts, with outputs that keep the same bounds of error. This
//! crate is to hold the keys that every prerendered output is filed under, their invalidation, the
//! rendering in the background, and the management of the cache.
//!
//! Nothing is here yet: the crate is filled in milestone M4 (docs/DESIGN.md §14).
#![forbid(unsafe_code)]
