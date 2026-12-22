// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running a kernel.

use super::Kernel;

/// Runs a kernel.
///
/// # Safety
///
/// The processor has to have the kernel's level, and the call what the kernel takes.
#[inline]
pub unsafe fn run<C>(kernel: Kernel<C>, call: *const C) {
    // SAFETY: the caller answers for both.
    unsafe { kernel(call) };
}
