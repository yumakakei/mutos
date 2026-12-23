// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What is x86-64's: the loops, with the macros around them, and the levels that they may need.

use std::arch::global_asm;

use super::Memory;

global_asm!(
    sections!(),
    include_str!("x86_64.s"),
    include_str!(env!("LOOPS")),
    options(raw)
);

/// A loop, which makes so many passes over the memory.
pub type Run = unsafe extern "sysv64" fn(memory: *mut Memory, passes: usize);

/// Whether this processor has this level.
pub fn has(level: &[u8]) -> bool {
    let avx2 = is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma");
    match level {
        b"avx2" => avx2,
        b"avx512" => {
            avx2 && is_x86_feature_detected!("avx512f")
                && is_x86_feature_detected!("avx512bw")
                && is_x86_feature_detected!("avx512cd")
                && is_x86_feature_detected!("avx512dq")
                && is_x86_feature_detected!("avx512vl")
        }
        _ => false,
    }
}
