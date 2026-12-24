// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for AArch64: functions of `extern "C"`, which leave alone x18, which some systems keep for themselves,
//! and put away the low halves of v8 to v15, which the calling convention keeps, where they take these.

/// A kernel that takes a call of this kind, by its code.
macro_rules! kernel_of {
    ($name:ident, $call:ty, $code:expr) => {
        #[unsafe(naked)]
        unsafe extern "C" fn $name(call: *const $call) {
            core::arch::naked_asm!($code, "ret")
        }
    };
}

#[macro_use]
mod allpasses;
mod eights;
mod lanes;
mod neon;
#[cfg(not(test))]
mod run;
#[cfg(test)]
#[path = "run_checked.rs"]
mod run;

use super::{Choice, Eights, lanes as many, paths, windowed};
use crate::level::Set;

pub use run::run;

/// A kernel, which takes what it goes by from memory.
pub type Kernel<C> = unsafe extern "C" fn(call: *const C);

/// None of the complex transform's stages, for which the compiler has registers enough here, nor of the real transform's own
/// steps, nor of the outputs of a decimating elliptic stage, which the portable form reads one by one.
impl Choice for Set {
    fn windowed(self, _: usize) -> Option<windowed::Kernels> {
        (self == Self::Neon).then_some(neon::WINDOWED)
    }

    fn paths(self, signals: usize) -> Option<&'static paths::Kernels> {
        match (self, signals) {
            (Self::Neon, 1) => Some(&neon::PATHS[0]),
            (Self::Neon, 2) => Some(&neon::PATHS[1]),
            _ => None,
        }
    }

    fn eights(self) -> Option<Eights> {
        (self == Self::Neon).then_some(eights::NEON)
    }

    fn lanes(self, signals: usize) -> Option<[&'static many::Kernels; 2]> {
        let index = [1, 2, 4].iter().position(|count| *count == signals)?;
        (self == Self::Neon).then_some([&lanes::NEON[index]; 2])
    }
}

/// How many numbers lie from one input that the taps of a windowed stage take to the next, as a decimator
/// holds them: its even inputs and its odd ones lie in lines of their own, as a vector of two lanes
/// loads as many of them as it takes at once.
pub const STRIDE: usize = 1;
