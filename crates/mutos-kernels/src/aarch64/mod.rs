// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for AArch64: functions of `extern "C"`, which leave alone, besides the registers that it keeps,
//! x18, which some systems keep for themselves, and the low halves of v8 to v15, so that they take v0 to v7
//! and v16 to v31.

#[macro_use]
mod neon;
#[cfg(not(test))]
mod run;
#[cfg(test)]
#[path = "run_checked.rs"]
mod run;
mod signals;

use super::{bins, cascade, paths, signals as several, stages, windowed};
use crate::iir::Structure;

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
    pub fn paths(self, signals: usize, _: usize) -> Option<&'static paths::Kernels> {
        (self == Self::Neon && signals == 1).then_some(&neon::PATHS)
    }

    /// The kernel of the outputs of a decimating elliptic stage from the pairs of its paths' outputs: none, as the portable
    /// form reads them one by one.
    pub fn halves(self) -> Option<Kernel<paths::Halves>> {
        match self {
            Self::Portable | Self::Neon => None,
        }
    }

    /// The kernels of the sections of a cascade.
    pub fn cascade(self, structure: Structure) -> Option<cascade::Kernels> {
        (self == Self::Neon).then(|| neon::cascade(structure))
    }

    /// The kernels of the sections of a cascade of so many for this many signals side by side.
    pub fn signals(self, structure: Structure, signals: usize, _: usize) -> Option<several::Kernels> {
        (self == Self::Neon)
            .then(|| signals::signals(structure, signals))
            .flatten()
    }
}

/// How many numbers lie from one input that the taps of a windowed stage take to the next, as a decimator
/// holds them: its even inputs and its odd ones lie in lines of their own, as a vector of two lanes
/// loads as many of them as it takes at once.
pub const STRIDE: usize = 1;
