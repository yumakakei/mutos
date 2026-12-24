// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for x86-64: functions of `extern "sysv64"`, the same on every system.

/// A kernel that takes a call of this kind, by its code.
macro_rules! kernel_of {
    ($name:ident, $call:ty, $code:expr) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const $call) {
            core::arch::naked_asm!($code, "vzeroupper", "ret")
        }
    };
}

#[macro_use]
mod allpasses;
#[macro_use]
mod butterflies;
// After the macro of the instructions on vectors, which it takes.
#[macro_use]
#[path = "bins.rs"]
mod real_bins;
#[macro_use]
mod halfbands;
mod avx2;
mod avx512;
mod avx512vl;
mod eights;
mod lanes;
#[cfg(not(test))]
mod run;
#[cfg(test)]
#[path = "run_checked.rs"]
mod run;

use super::{Choice, Eights, bins, lanes as many, paths, stages, windowed};
use crate::level::Set;
pub use run::run;

/// A kernel, which takes what it goes by from memory.
pub type Kernel<C> = unsafe extern "sysv64" fn(call: *const C);

impl Choice for Set {
    fn stages(self) -> Option<&'static stages::Kernels> {
        match self {
            Self::Portable => None,
            Self::Avx2 => Some(&avx2::STAGES),
            Self::Avx2Zen3 => Some(&avx2::STAGES_ZEN3),
            Self::Avx512Vl => Some(&avx512vl::STAGES),
            Self::Avx512 => Some(&avx512::STAGES),
            Self::Avx512Halves => Some(&avx512::STAGES_IN_HALVES),
            Self::Avx512Intel => Some(&avx512::STAGES_INTEL),
        }
    }

    fn bins(self) -> Option<&'static bins::Kernels> {
        match self {
            Self::Portable | Self::Avx2 | Self::Avx2Zen3 | Self::Avx512Vl => None,
            Self::Avx512 | Self::Avx512Halves => Some(&avx512::BINS),
            Self::Avx512Intel => Some(&avx512::BINS_INTEL),
        }
    }

    fn windowed(self, taps: usize) -> Option<windowed::Kernels> {
        match self {
            Self::Portable => None,
            Self::Avx2 | Self::Avx2Zen3 | Self::Avx512Vl => avx2::windowed(taps),
            Self::Avx512 | Self::Avx512Halves | Self::Avx512Intel => avx512::windowed(taps),
        }
    }

    fn paths(self, signals: usize) -> Option<&'static paths::Kernels> {
        match (self, signals) {
            (Self::Portable, _) => None,
            (_, 1) => Some(&avx2::PATHS[0]),
            (Self::Avx2 | Self::Avx2Zen3, 2) => Some(&avx2::PATHS[1]),
            (_, 2) => Some(&avx512vl::PATHS),
            (Self::Avx512 | Self::Avx512Intel, 4) => Some(&avx512::PATHS),
            _ => None,
        }
    }

    fn halves(self) -> Option<Kernel<paths::Halves>> {
        (self != Self::Portable).then_some(avx2::halves)
    }

    fn eights(self) -> Option<Eights> {
        (self != Self::Portable).then_some(eights::YMM)
    }

    fn lanes(self, signals: usize) -> Option<[&'static many::Kernels; 2]> {
        let index = [1, 2, 4].iter().position(|count| *count == signals)?;
        let (most, fewer) = match self {
            Self::Portable => return None,
            Self::Avx2 | Self::Avx2Zen3 => (&lanes::YMM, &lanes::YMM),
            Self::Avx512Vl => (&lanes::YMM_OF_32, &lanes::YMM_OF_32),
            Self::Avx512 | Self::Avx512Intel => (&lanes::ZMM, &lanes::YMM_OF_32),
            Self::Avx512Halves => (&lanes::HALVES, &lanes::YMM_OF_32),
        };
        Some([&most[index], &fewer[index]])
    }
}

/// How many numbers lie from one input that the taps of a windowed stage take to the next, as a decimator
/// holds them: its inputs stay as they came, the middle ones between the others.
pub const STRIDE: usize = 2;
