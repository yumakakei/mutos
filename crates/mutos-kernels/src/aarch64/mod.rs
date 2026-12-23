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

use super::{Eights, bins, lanes as many, paths, stages, windowed};

pub use run::run;

/// A kernel, which takes what it goes by from memory.
pub type Kernel<C> = unsafe extern "C" fn(call: *const C);

/// The sets of instructions that kernels are written for here, the first of them none at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Set {
    Portable,
    /// The baseline's NEON, two lanes a vector, with its fused operations.
    Neon,
}

impl Set {
    /// The sets that this processor has, as every one has the baseline, the most preferred last.
    pub fn available() -> impl Iterator<Item = Self> {
        [Self::Portable, Self::Neon].into_iter()
    }

    /// The set's name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Neon => "neon",
        }
    }

    /// The kernels of a windowed halfband stage of this many taps besides the middle one.
    pub fn windowed(self, _: usize) -> Option<windowed::Kernels> {
        (self == Self::Neon).then_some(neon::WINDOWED)
    }

    /// The kernels of the complex transform's stages: none, as the compiler has registers enough for them here.
    pub fn stages(self) -> Option<&'static stages::Kernels> {
        match self {
            Self::Portable | Self::Neon => None,
        }
    }

    /// The kernels of the real transform's own steps: none.
    pub fn bins(self) -> Option<&'static bins::Kernels> {
        match self {
            Self::Portable | Self::Neon => None,
        }
    }

    /// The kernels of the two paths of an elliptic halfband stage for this many signals side by side.
    pub fn paths(self, signals: usize) -> Option<&'static paths::Kernels> {
        match (self, signals) {
            (Self::Neon, 1) => Some(&neon::PATHS[0]),
            (Self::Neon, 2) => Some(&neon::PATHS[1]),
            _ => None,
        }
    }

    /// The kernel of the outputs of a decimating elliptic stage from the pairs of its paths' outputs: none, as the portable
    /// form reads them one by one.
    pub fn halves(self) -> Option<Kernel<paths::Halves>> {
        match self {
            Self::Portable | Self::Neon => None,
        }
    }

    /// The kernel of a section by itself.
    pub fn eights(self) -> Option<Eights> {
        (self == Self::Neon).then_some(eights::NEON)
    }

    /// The kernels that run the sections of so many signals side by side.
    pub fn lanes(self, signals: usize) -> Option<[&'static many::Kernels; 2]> {
        let index = [1, 2, 4].iter().position(|count| *count == signals)?;
        (self == Self::Neon).then_some([&lanes::NEON[index]; 2])
    }
}

/// How many numbers lie from one input that the taps of a windowed stage take to the next, as a decimator
/// holds them: its even inputs and its odd ones lie in lines of their own, as a vector of two lanes
/// loads as many of them as it takes at once.
pub const STRIDE: usize = 1;
