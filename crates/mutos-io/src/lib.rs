// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The audio devices of MUTOS (docs/DESIGN.md §8.2): WASAPI in shared and exclusive mode and ASIO
//! on Windows, Core Audio on macOS, and PipeWire and ALSA on Linux. MUTOS quantises its output to
//! the device's format itself, so that the integer samples it makes reach the device bit for bit.
//!
//! Nothing is here yet: the crate is filled in milestone M5 (docs/DESIGN.md §14).
