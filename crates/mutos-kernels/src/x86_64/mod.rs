// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for x86-64: functions of `extern "sysv64"`, the same on every system.

#[macro_use]
mod signals;
mod avx2;
mod avx512;
mod side_by_side;

use super::{cascade, paths, signals as several, windowed};
use crate::iir::Structure;

/// A kernel, which takes what it goes by from memory.
pub type Kernel<C> = unsafe extern "sysv64" fn(call: *const C);

/// The sets of instructions that kernels are written for here, from the least preferred, the first of
/// them none at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Set {
    Portable,
    /// x86-64-v3's AVX2 and FMA.
    Avx2,
    /// x86-64-v4's AVX-512 F, BW, CD, DQ and VL besides.
    Avx512,
}

impl Set {
    /// The sets that this processor has. The macro asks the system too, whether it keeps the registers
    /// that a set takes.
    pub fn available() -> impl Iterator<Item = Self> {
        let v3 = is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma");
        let v4 = v3
            && is_x86_feature_detected!("avx512f")
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512cd")
            && is_x86_feature_detected!("avx512dq")
            && is_x86_feature_detected!("avx512vl");
        [(true, Self::Portable), (v3, Self::Avx2), (v4, Self::Avx512)]
            .into_iter()
            .filter_map(|(has, set)| has.then_some(set))
    }

    /// The set's name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Avx2 => "avx2",
            Self::Avx512 => "avx512",
        }
    }

    /// The kernels of a windowed halfband stage of this many taps besides the middle one.
    pub fn windowed(self, taps: usize) -> Option<windowed::Kernels> {
        match self {
            Self::Avx512 if taps >= 8 => Some(avx512::WINDOWED),
            Self::Avx512 | Self::Avx2 if taps >= 4 => Some(avx2::WINDOWED),
            _ => None,
        }
    }

    /// The kernels of the two paths of an elliptic halfband stage, AVX2's for both: more lanes would not
    /// make a section wait less for its own last output.
    pub fn paths(self) -> Option<&'static paths::Kernels> {
        (self >= Self::Avx2).then_some(&avx2::PATHS)
    }

    /// The kernels of the sections of a cascade.
    pub fn cascade(self, structure: Structure) -> Option<cascade::Kernels> {
        match self {
            Self::Portable => None,
            Self::Avx2 => Some(avx2::cascade(structure)),
            Self::Avx512 => Some(avx512::cascade(structure)),
        }
    }

    /// The kernels of the sections of a cascade of so many for this many signals side by side, where they take less
    /// time than those for fewer.
    pub fn signals(self, structure: Structure, signals: usize, sections: usize) -> Option<several::Kernels> {
        match self {
            Self::Portable => None,
            Self::Avx2 => avx2::signals(structure, signals, sections),
            Self::Avx512 => avx512::signals(structure, signals),
        }
    }
}

/// How many numbers lie from one input that the taps of a windowed stage take to the next, as a decimator
/// holds them: its inputs stay as they came, the middle ones between the others.
pub const STRIDE: usize = 2;
