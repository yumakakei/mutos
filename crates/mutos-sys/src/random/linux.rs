// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).
//! Random bits of Linux.

use std::ffi::{c_uint, c_void};
use std::io::{self, ErrorKind};

unsafe extern "C" {
    fn getrandom(bytes: *mut c_void, length: usize, flags: c_uint) -> isize;
}

/// Fills a place with random bits. Right after the system has started this waits until there are any.
pub fn fill(mut bytes: &mut [u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        // SAFETY: the call writes at most as many bytes as there are.
        let count = unsafe { getrandom(bytes.as_mut_ptr().cast(), bytes.len(), 0) };
        if let Ok(count) = usize::try_from(count) {
            bytes = bytes.get_mut(count..).unwrap_or_default();
        } else {
            let error = io::Error::last_os_error();
            if error.kind() != ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
    Ok(())
}
