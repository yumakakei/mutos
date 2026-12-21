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
mod wide;

use super::{cascade, paths, signals as several, windowed};
use crate::iir::Structure;
use wide::Wide;

/// A kernel, which takes what it goes by from memory.
pub type Kernel<C> = unsafe extern "sysv64" fn(call: *const C);

/// The sets of instructions that kernels are written for here, the first of them none at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Set {
    Portable,
    /// x86-64-v3's AVX2 and FMA.
    Avx2,
    /// x86-64-v4's AVX-512 F, BW, CD, DQ and VL besides, for processors that run vectors of 512 bits whole.
    Avx512,
    /// The same instructions, for processors that run such vectors in two halves: AVX2's kernels, but where those of
    /// AVX-512 take less time there too.
    Avx512Halves,
}

impl Set {
    /// The sets that this processor has, the one whose kernels take the least time on it last. The macro asks
    /// the system too, whether it keeps the registers that a set takes.
    pub fn available() -> impl Iterator<Item = Self> {
        let v3 = is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma");
        let v4 = v3
            && is_x86_feature_detected!("avx512f")
            && is_x86_feature_detected!("avx512bw")
            && is_x86_feature_detected!("avx512cd")
            && is_x86_feature_detected!("avx512dq")
            && is_x86_feature_detected!("avx512vl");
        Self::preferred(v3, v4.then(Wide::here)).iter().copied()
    }

    /// The sets of a processor that has x86-64-v3 or not, and x86-64-v4 with vectors of 512 bits of a kind or not,
    /// the most preferred last. Both sets for AVX-512 serve wherever one does, so that every processor that
    /// has it can test and time both.
    fn preferred(v3: bool, v4: Option<Wide>) -> &'static [Self] {
        match v4 {
            None if v3 => &[Self::Portable, Self::Avx2],
            None => &[Self::Portable],
            Some(Wide::Whole) => &[Self::Portable, Self::Avx2, Self::Avx512Halves, Self::Avx512],
            Some(Wide::Halves) => &[Self::Portable, Self::Avx2, Self::Avx512, Self::Avx512Halves],
            Some(Wide::Few) => &[Self::Portable, Self::Avx512, Self::Avx512Halves, Self::Avx2],
        }
    }

    /// The set's name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Avx2 => "avx2",
            Self::Avx512 => "avx512",
            Self::Avx512Halves => "avx512-halves",
        }
    }

    /// The kernels of a windowed halfband stage of this many taps besides the middle one.
    pub fn windowed(self, taps: usize) -> Option<windowed::Kernels> {
        match self {
            Self::Avx512 | Self::Avx512Halves if taps >= 8 => Some(avx512::WINDOWED),
            Self::Avx512 | Self::Avx512Halves | Self::Avx2 if taps >= 4 => Some(avx2::WINDOWED),
            _ => None,
        }
    }

    /// The kernels of the two paths of an elliptic halfband stage, AVX2's for all: more lanes would not make
    /// a section wait less for its own last output.
    pub fn paths(self) -> Option<&'static paths::Kernels> {
        (self != Self::Portable).then_some(&avx2::PATHS)
    }

    /// The kernels of the sections of a cascade.
    pub fn cascade(self, structure: Structure) -> Option<cascade::Kernels> {
        match self {
            Self::Portable => None,
            Self::Avx2 | Self::Avx512Halves => Some(avx2::cascade(structure)),
            Self::Avx512 => Some(avx512::cascade(structure)),
        }
    }

    /// The kernels of the sections of a cascade of so many for this many signals side by side, where they take less
    /// time than those for fewer.
    pub fn signals(self, structure: Structure, signals: usize, sections: usize) -> Option<several::Kernels> {
        // In halves, vectors of 512 bits gain only where AVX2 has too few registers for the sections, and its kernels
        // would take some of them after the others.
        let many = match (structure, signals) {
            (Structure::DirectI, 2) => sections > 6,
            (_, 2) => false,
            _ => sections > 4,
        };
        match self {
            Self::Portable => None,
            Self::Avx512 => avx512::signals(structure, signals),
            Self::Avx512Halves if many => avx512::signals(structure, signals),
            Self::Avx2 | Self::Avx512Halves => avx2::signals(structure, signals, sections),
        }
    }
}

/// How many numbers lie from one input that the taps of a windowed stage take to the next, as a decimator
/// holds them: its inputs stay as they came, the middle ones between the others.
pub const STRIDE: usize = 2;

#[cfg(test)]
mod tests {
    use super::{Set, Wide};

    #[test]
    fn the_most_preferred_set_is_the_one_for_the_processor() {
        for (v3, v4, best) in [
            (false, None, Set::Portable),
            (true, None, Set::Avx2),
            (true, Some(Wide::Whole), Set::Avx512),
            (true, Some(Wide::Halves), Set::Avx512Halves),
            (true, Some(Wide::Few), Set::Avx2),
        ] {
            let sets = Set::preferred(v3, v4);
            assert_eq!(sets.first(), Some(&Set::Portable), "the reference comes first");
            assert_eq!(sets.last(), Some(&best), "with x86-64-v3 {v3} and x86-64-v4 {v4:?}");
            assert_eq!(sets.len(), 1 + usize::from(v3) + 2 * usize::from(v4.is_some()));
        }
    }
}
