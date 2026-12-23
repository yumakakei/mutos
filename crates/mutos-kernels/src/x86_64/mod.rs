// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for x86-64: functions of `extern "sysv64"`, the same on every system.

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
#[macro_use]
mod signals;
mod avx2;
mod avx512;
mod avx512vl;
#[cfg(not(test))]
mod run;
#[cfg(test)]
#[path = "run_checked.rs"]
mod run;
mod side_by_side;
mod wide;

use super::{bins, cascade, paths, signals as several, stages, windowed};
use crate::iir::Structure;
pub use run::run;
use wide::{Narrow, Wide};

/// A kernel, which takes what it goes by from memory.
pub type Kernel<C> = unsafe extern "sysv64" fn(call: *const C);

/// The sets of instructions that kernels are written for here, the first of them none at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Set {
    Portable,
    /// x86-64-v3's AVX2 and FMA.
    Avx2,
    /// The same instructions, for processors whose shuffles across the halves of a vector take the units of products
    /// ([`Narrow::Products`], AMD's Zen 3): the first stage of the Fourier transform takes its sums by additions rather
    /// than as fused steps with a factor of 1, which leave those units to the shuffles.
    Avx2Zen3,
    /// x86-64-v4's AVX-512 F, BW, CD, DQ and VL besides, for processors that gain by vectors of 512 bits.
    Avx512,
    /// The same instructions, for processors that run such vectors in halves ([`Wide::Halves`]): vectors of 256 bits for
    /// the recursive filters, as far as the registers go, but for one signal through more than four sections of direct
    /// form I.
    Avx512Halves,
    /// The same instructions, for processors that take shuffles of 512 bits at one port alone ([`Wide::FewShuffles`]): the
    /// kernels of `avx512` but for the first stage of the Fourier transform from the pairs of a real transform, which takes
    /// them apart by blends rather than shuffles, all its sums by additions, and the last exchange of its outputs by writing
    /// the halves of its vectors apart; and but for most kernels of the recursive filters on vectors of 256 bits, which tell
    /// of small states by integers ([`Set::signals`]).
    Avx512Intel,
    /// The same instructions and their 32 registers on vectors of 256 bits alone, for processors on which those of 512
    /// have a price ([`Wide::Dear`]). They are Intel's too, and small states are told of as in `avx512-intel`.
    Avx512Vl,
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
        Self::preferred(v3, v4.then(Wide::here), Narrow::here()).iter().copied()
    }

    /// The sets of a processor that has x86-64-v3 or not, and x86-64-v4 with vectors of 512 bits of a kind or not,
    /// the most preferred last, and, without x86-64-v4, vectors of 256 bits of a kind. All sets for AVX2 serve wherever
    /// one does, and all for AVX-512 too, so that every processor that has them can test and time them all.
    fn preferred(v3: bool, v4: Option<Wide>, narrow: Narrow) -> &'static [Self] {
        match v4 {
            None if v3 && narrow == Narrow::Products => &[Self::Portable, Self::Avx2, Self::Avx2Zen3],
            None if v3 => &[Self::Portable, Self::Avx2Zen3, Self::Avx2],
            None => &[Self::Portable],
            Some(Wide::Whole) => &[
                Self::Portable,
                Self::Avx2Zen3,
                Self::Avx2,
                Self::Avx512Vl,
                Self::Avx512Halves,
                Self::Avx512Intel,
                Self::Avx512,
            ],
            Some(Wide::FewShuffles) => &[
                Self::Portable,
                Self::Avx2Zen3,
                Self::Avx2,
                Self::Avx512Vl,
                Self::Avx512Halves,
                Self::Avx512,
                Self::Avx512Intel,
            ],
            Some(Wide::Halves) => &[
                Self::Portable,
                Self::Avx2Zen3,
                Self::Avx2,
                Self::Avx512Vl,
                Self::Avx512Intel,
                Self::Avx512,
                Self::Avx512Halves,
            ],
            Some(Wide::Dear) => &[
                Self::Portable,
                Self::Avx2Zen3,
                Self::Avx2,
                Self::Avx512Halves,
                Self::Avx512Intel,
                Self::Avx512,
                Self::Avx512Vl,
            ],
        }
    }

    /// The set's name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Avx2 => "avx2",
            Self::Avx2Zen3 => "avx2-zen3",
            Self::Avx512 => "avx512",
            Self::Avx512Halves => "avx512-halves",
            Self::Avx512Intel => "avx512-intel",
            Self::Avx512Vl => "avx512vl",
        }
    }

    /// The kernels of the complex transform's stages.
    pub fn stages(self) -> Option<&'static stages::Kernels> {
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

    /// The kernels of the real transform's own steps, where they take less time than the portable forms.
    pub fn bins(self) -> Option<&'static bins::Kernels> {
        match self {
            Self::Portable | Self::Avx2 | Self::Avx2Zen3 | Self::Avx512Vl => None,
            Self::Avx512 | Self::Avx512Halves => Some(&avx512::BINS),
            Self::Avx512Intel => Some(&avx512::BINS_INTEL),
        }
    }

    /// The kernels of a windowed halfband stage of this many taps besides the middle one.
    pub fn windowed(self, taps: usize) -> Option<windowed::Kernels> {
        match self {
            Self::Portable => None,
            Self::Avx2 | Self::Avx2Zen3 | Self::Avx512Vl => avx2::windowed(taps),
            Self::Avx512 | Self::Avx512Halves | Self::Avx512Intel => avx512::windowed(taps),
        }
    }

    /// The kernels of the two paths of an elliptic halfband stage of so many levels for this many signals side by side,
    /// where they take less time than those for fewer.
    pub fn paths(self, signals: usize, levels: usize) -> Option<&'static paths::Kernels> {
        match (self, signals) {
            (Self::Portable, _) => None,
            (_, 1) => Some(&avx2::PATHS[0]),
            // Those for AVX2 tell of small outputs by integers, which takes less time on Intel's processors, but where a
            // single level waits for its recursion alone.
            (Self::Avx2 | Self::Avx2Zen3 | Self::Avx512Vl, 2) => Some(&avx2::PATHS[1]),
            (Self::Avx512Intel, 2) if levels > 1 => Some(&avx2::PATHS[1]),
            (_, 2) => Some(&avx512vl::PATHS),
            (Self::Avx512 | Self::Avx512Intel, 4) => Some(&avx512::PATHS),
            _ => None,
        }
    }

    /// The kernel of the outputs of a decimating elliptic stage from the pairs of its paths' outputs.
    pub fn halves(self) -> Option<Kernel<paths::Halves>> {
        (self != Self::Portable).then_some(avx2::halves)
    }

    /// The kernels of the sections of a cascade.
    pub fn cascade(self, structure: Structure) -> Option<cascade::Kernels> {
        match self {
            Self::Portable => None,
            // The one kernel in a vector of 512 bits that takes less time than two of 256 where they run in halves.
            Self::Avx512Halves if structure == Structure::DirectI => Some(avx512::cascade(structure)),
            Self::Avx2 | Self::Avx2Zen3 | Self::Avx512Halves | Self::Avx512Vl => Some(avx2::cascade(structure)),
            Self::Avx512 | Self::Avx512Intel => Some(avx512::cascade(structure)),
        }
    }

    /// The kernels of the sections of a cascade of so many for this many signals side by side, where they take less
    /// time than those for fewer.
    pub fn signals(self, structure: Structure, signals: usize, sections: usize) -> Option<several::Kernels> {
        // How many sections vectors of 256 bits serve before those of 512: as many as go into one of them, or into four
        // where a vector of 512 bits does no more arithmetic or has a price; and two, or as many as go into two, where
        // that takes less time.
        let narrow = match self {
            Self::Portable => return None,
            Self::Avx2 | Self::Avx2Zen3 => return avx2::signals(structure, signals, sections),
            Self::Avx512 if structure == Structure::TransposedII => 8 / signals,
            Self::Avx512Intel if structure == Structure::TransposedII => 2,
            Self::Avx512 | Self::Avx512Intel => 4 / signals,
            Self::Avx512Halves => 16 / signals,
            Self::Avx512Vl => several::Signals::SECTIONS,
        };
        // Of these, those that tell of small states by integers take less time on Intel's processors, but for some where one
        // vector holds all sections of all signals, and the steps wait for the recursion alone.
        let by_integers = |index: usize| {
            let alone = (index + 1) * signals <= 4;
            match self {
                Self::Avx512Vl | Self::Avx512Intel if !alone => true,
                Self::Avx512Vl if structure == Structure::StateVariable => true,
                Self::Avx512Vl | Self::Avx512Intel => signals == 4 && structure != Structure::DirectI,
                _ => false,
            }
        };
        let ranges = avx512vl::ranges::signals(structure, signals)?;
        let integers = avx512vl::integers::signals(structure, signals)?;
        let wider = avx512::signals(structure, signals)?;
        Some(core::array::from_fn(|index| {
            if index >= narrow {
                wider[index]
            } else if by_integers(index) {
                integers[index]
            } else {
                ranges[index]
            }
        }))
    }
}

/// How many numbers lie from one input that the taps of a windowed stage take to the next, as a decimator
/// holds them: its inputs stay as they came, the middle ones between the others.
pub const STRIDE: usize = 2;

#[cfg(test)]
mod tests {
    use super::{Narrow, Set, Wide};

    #[test]
    fn the_most_preferred_set_is_the_one_for_the_processor() {
        for narrow in [Narrow::Products, Narrow::Others] {
            for (v3, v4, best) in [
                (false, None, Set::Portable),
                (
                    true,
                    None,
                    if narrow == Narrow::Products {
                        Set::Avx2Zen3
                    } else {
                        Set::Avx2
                    },
                ),
                (true, Some(Wide::Whole), Set::Avx512),
                (true, Some(Wide::FewShuffles), Set::Avx512Intel),
                (true, Some(Wide::Halves), Set::Avx512Halves),
                (true, Some(Wide::Dear), Set::Avx512Vl),
            ] {
                let sets = Set::preferred(v3, v4, narrow);
                assert_eq!(sets.first(), Some(&Set::Portable), "the reference comes first");
                assert_eq!(
                    sets.last(),
                    Some(&best),
                    "with x86-64-v3 {v3}, x86-64-v4 {v4:?} and {narrow:?}"
                );
                assert_eq!(sets.len(), 1 + 2 * usize::from(v3) + 4 * usize::from(v4.is_some()));
            }
        }
    }
}
