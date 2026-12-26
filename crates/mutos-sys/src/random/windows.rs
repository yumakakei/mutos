// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).
//! Random bits of Windows.

use std::ffi::c_void;
use std::io::{self, ErrorKind};
use std::ptr::null_mut;

#[link(name = "bcrypt", kind = "raw-dylib")]
unsafe extern "system" {
    fn BCryptGenRandom(algorithm: *mut c_void, bytes: *mut u8, length: u32, flags: u32) -> i32;
}

/// `BCRYPT_USE_SYSTEM_PREFERRED_RNG`, with which no algorithm is named.
const OF_THE_SYSTEM: u32 = 0x2;

/// Fills a place with random bits.
pub fn fill(bytes: &mut [u8]) -> io::Result<()> {
    let length = u32::try_from(bytes.len()).map_err(|_| ErrorKind::InvalidInput)?;
    // SAFETY: the call writes as many bytes as there are, and these flags take no algorithm.
    let status = unsafe { BCryptGenRandom(null_mut(), bytes.as_mut_ptr(), length, OF_THE_SYSTEM) };
    if status >= 0 {
        Ok(())
    } else {
        Err(io::Error::other("the system gives no random bits"))
    }
}
