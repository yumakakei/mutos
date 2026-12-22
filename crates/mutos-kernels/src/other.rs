// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A processor for which no kernel is written.

#![allow(clippy::unused_self, reason = "the same calls as where there are kernels")]

use super::{bins, cascade, paths, signals, stages, windowed};
use crate::iir::Structure;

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

/// The sets of instructions that kernels are written for: none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Set {
    Portable,
}

impl Set {
    pub fn available() -> impl Iterator<Item = Self> {
        std::iter::once(Self::Portable)
    }

    pub fn name(self) -> &'static str {
        "portable"
    }

    pub fn windowed(self, _: usize) -> Option<windowed::Kernels> {
        None
    }

    pub fn stages(self) -> Option<&'static stages::Kernels> {
        None
    }

    pub fn bins(self) -> Option<&'static bins::Kernels> {
        None
    }

    pub fn paths(self, _: usize) -> Option<&'static paths::Kernels> {
        None
    }

    pub fn halves(self) -> Option<Kernel<paths::Halves>> {
        None
    }

    pub fn cascade(self, _: Structure) -> Option<cascade::Kernels> {
        None
    }

    pub fn signals(self, _: Structure, _: usize, _: usize) -> Option<signals::Kernels> {
        None
    }
}

pub const STRIDE: usize = 1;
