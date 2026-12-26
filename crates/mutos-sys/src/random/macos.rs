// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).
//! Random bits of macOS.

use std::ffi::{c_int, c_void};
use std::io;

unsafe extern "C" {
    fn getentropy(bytes: *mut c_void, length: usize) -> c_int;
}

/// Fills a place of at most 256 bytes with random bits.
pub fn fill(bytes: &mut [u8]) -> io::Result<()> {
    // SAFETY: the call writes as many bytes as there are, or none.
    if unsafe { getentropy(bytes.as_mut_ptr().cast(), bytes.len()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
