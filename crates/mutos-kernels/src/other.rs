// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A processor for which no kernel is written.

use super::Choice;
use crate::level::Set;

/// A kernel, of which there is none.
pub type Kernel<C> = unsafe extern "C" fn(call: *const C);

/// Runs a kernel, were there one.
///
/// # Safety
///
/// The call has to have what the kernel takes.
pub unsafe fn run<C>(kernel: Kernel<C>, call: *const C) {
    // SAFETY: the caller answers for it.
    unsafe { kernel(call) };
}

impl Choice for Set {}

pub const STRIDE: usize = 1;
