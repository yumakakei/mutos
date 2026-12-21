// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A processor for which no kernel is written.

#![allow(clippy::unused_self, reason = "the same calls as where there are kernels")]

use super::{cascade, paths, signals, windowed};
use crate::iir::Structure;

/// A kernel, of which there is none.
pub type Kernel<C> = unsafe extern "C" fn(call: *const C);

/// The sets of instructions that kernels are written for: none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

    pub fn paths(self) -> Option<&'static paths::Kernels> {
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
