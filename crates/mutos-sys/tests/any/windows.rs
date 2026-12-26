// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Links under Windows, which are made for a file or for a directory, and for which one needs a right.

use std::os::windows::fs::{symlink_dir, symlink_file};
use std::path::Path;

/// Makes a link, if that can be done.
pub fn link(to: &Path, from: &Path, is_directory: bool) -> bool {
    if is_directory {
        symlink_dir(to, from).is_ok()
    } else {
        symlink_file(to, from).is_ok()
    }
}
