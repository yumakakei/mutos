// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for x86-64-v4, on vectors of 512 bits.

use core::arch::naked_asm;

use super::halfbands::joined;
use super::{avx2, avx512vl, bins, paths, stages, windowed};

butterflies!(whole_blocks: zmm);

/// The kernels of the complex transform's stages.
pub static STAGES: stages::Kernels = stages::Kernels {
    firsts: &[whole_blocks::FIRST, avx512vl::FIRST],
    later: whole_blocks::LATER,
    least: 48,
};

butterflies!(one_shuffle: zmm pairs for one shuffle);

/// Those for Intel's processors from Sapphire Rapids on, which take shuffles of 512 bits at one port alone: the first stage
/// of pairs takes them apart by blends, its sums by additions alone, and the last exchange of its outputs by writing the
/// halves of its vectors apart; that of two arrays is the one above.
pub static STAGES_INTEL: stages::Kernels = stages::Kernels {
    firsts: &[
        stages::First {
            pairs: one_shuffle::PAIRS,
            ..whole_blocks::FIRST
        },
        avx512vl::FIRST,
    ],
    later: whole_blocks::LATER,
    least: 32,
};

/// Those for processors that run vectors of 512 bits in halves, which take the first stage, half of whose instructions are
/// shuffles, on vectors of 256 bits for transforms of fewer than 2048 numbers, 256 butterflies: on Zen 4 it takes up to 0.9 of
/// the time on these, and from 2048 on, where two arrays of them no longer fit in its first cache, up to 1.05 times as long.
pub static STAGES_IN_HALVES: stages::Kernels = stages::Kernels {
    firsts: &[
        stages::First {
            least: 256,
            ..whole_blocks::FIRST
        },
        avx512vl::FIRST,
    ],
    later: whole_blocks::LATER,
    least: 48,
};

bins!(separate: 0x3fe0000000000000, separated!());
bins!(join: 0x4000000000000000, joined_bins!());

/// The numbers of two arrays in turn, eight of each at a time.
#[unsafe(naked)]
unsafe extern "sysv64" fn pairs(call: *const bins::Pairs) {
    naked_asm!(
        "mov rsi, [rdi]",
        "mov r8, [rdi + 8]",
        "mov rdx, [rdi + 16]",
        "mov rcx, [rdi + 24]",
        "vmovdqu64 zmm30, [rdi + 32]",
        "vmovdqu64 zmm31, [rdi + 96]",
        ".p2align 5",
        "2:",
        "vmovupd zmm0, [rsi]",
        "vmovupd zmm1, [r8]",
        "vmovapd zmm2, zmm30",
        "vmovapd zmm3, zmm31",
        "vpermi2pd zmm2, zmm0, zmm1",
        "vpermi2pd zmm3, zmm0, zmm1",
        "vmovupd [rdx], zmm2",
        "vmovupd [rdx + 64], zmm3",
        "add rsi, 64",
        "add r8, 64",
        "add rdx, 128",
        "dec rcx",
        "jnz 2b",
        "vzeroupper",
        "ret",
    )
}

/// The kernels of the real transform's own steps.
pub static BINS: bins::Kernels = bins::Kernels {
    separate,
    join,
    pairs: Some(pairs),
    least: [64, 64],
};

/// The same for Intel's processors from Sapphire Rapids on.
pub static BINS_INTEL: bins::Kernels = bins::Kernels {
    separate,
    join,
    pairs: Some(pairs),
    least: [32, 64],
};

halfbands!(one_group: halfband_8 1);
halfbands!(two_groups: halfband_8 2);

/// The kernels on vectors of 8 numbers for a stage of this many taps besides the middle one.
pub fn windowed(taps: usize) -> Option<windowed::Kernels> {
    const ALONE: windowed::Kernels = windowed::Kernels {
        lanes: 8,
        down: &one_group::DOWN,
        up: &one_group::UP,
        others: &PLACES,
    };
    const GROUPED: windowed::Kernels = windowed::Kernels {
        down: &joined(one_group::DOWN, two_groups::DOWN, 12),
        up: &joined(one_group::UP, two_groups::UP, 12),
        ..ALONE
    };
    match taps {
        0..10 => avx2::windowed(taps),
        10..32 => Some(ALONE),
        32.. => Some(GROUPED),
    }
}

/// The permutations of the numbers of two vectors: every second of them, and the numbers of the two in turn, the
/// first eight and the last.
static PLACES: [u64; 24] = [
    0, 2, 4, 6, 8, 10, 12, 14, //
    0, 8, 1, 9, 2, 10, 3, 11, //
    4, 12, 5, 13, 6, 14, 7, 15,
];

allpasses!(four_signals: pairs_512);

/// The kernels of the two paths of an elliptic halfband for four signals side by side.
pub static PATHS: paths::Kernels = four_signals::KERNELS;
