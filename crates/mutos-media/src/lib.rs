// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Importing media (docs/DESIGN.md §11.5, §11.6): each file's format told by decoding its headers
//! strictly, never by its extension; the decoders, WAV and BW64 first, then FLAC and MP3; and the
//! audio tracks taken out of video containers without encoding them again.
//!
//! Nothing is here yet: WAV and BW64 come in milestone M3, FLAC and MP3 in M8 (docs/DESIGN.md §14).
#![forbid(unsafe_code)]
