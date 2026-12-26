// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Links under Linux and macOS.

use std::os::unix::fs::symlink;
use std::path::Path;

/// Makes a link, if that can be done.
pub fn link(to: &Path, from: &Path, _: bool) -> bool {
    symlink(to, from).is_ok()
}
