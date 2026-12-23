// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for x86-64-v3, on vectors of 256 bits, or of 128 where a part has no more than two lanes.

use core::arch::naked_asm;

use super::halfbands::joined;
use super::{paths, stages, windowed};

butterflies!(of_16_registers: ymm of 16);
butterflies!(by_additions: ymm of 16 by additions);

/// The kernels of the complex transform's stages.
pub static STAGES: stages::Kernels = stages::Kernels {
    firsts: &[of_16_registers::FIRST],
    later: of_16_registers::LATER,
    least: 32,
};

/// Those for AMD's Zen 3, whose shuffles across the halves of a vector take the units of products: the first stage takes its
/// sums by additions, which leave those units to the shuffles. Fused steps with a factor of 1 made a loop of the stage take
/// 1.23 cycles a number there, where additions take 1.12, and 1.33 of pairs, where they take 1.29.
pub static STAGES_ZEN3: stages::Kernels = stages::Kernels {
    firsts: &[by_additions::FIRST],
    later: of_16_registers::LATER,
    least: 48,
};

halfbands!(one_group: halfband_4 1);
halfbands!(two_groups: halfband_4 2);

/// The kernels on vectors of 4 numbers for a stage of this many taps besides the middle one. Two groups gain on
/// processors that read as many inputs in a cycle as they multiply, and take as long as one on those that
/// read more; but the second one begins and ends later, which counts where there are few vectors or rows.
pub fn windowed(taps: usize) -> Option<windowed::Kernels> {
    const ALONE: windowed::Kernels = windowed::Kernels {
        lanes: 4,
        down: &one_group::DOWN,
        up: &one_group::UP,
        others: &TAKEN,
    };
    const GROUPED: windowed::Kernels = windowed::Kernels {
        down: &joined(one_group::DOWN, two_groups::DOWN, 8),
        up: &joined(one_group::UP, two_groups::UP, 8),
        ..ALONE
    };
    match taps {
        0..6 => None,
        6..16 => Some(ALONE),
        16.. => Some(GROUPED),
    }
}

/// The lanes that take each of the first three rows, and each of the last three, all bits set.
static TAKEN: [u64; 24] = {
    let mut out = [0; 24];
    let mut place = 0;
    while place < 24 {
        let (row, lane) = (place / 4, place % 4);
        if (row < 3) == (lane <= row % 3) {
            out[place] = u64::MAX;
        }
        place += 1;
    }
    out
};

allpasses!(one_signal: pair_128);
allpasses!(two_signals: pairs_256);

/// The kernels of the two paths of an elliptic halfband for one signal, and for two side by side.
pub static PATHS: [paths::Kernels; 2] = [one_signal::KERNELS, two_signals::KERNELS];

/// The outputs of a decimating stage from the pairs of its paths' outputs ([`paths::halves`]), four at a time and then one.
/// The pairs are taken one by one, as the kernels of the paths have just written them: a processor that finds what it
/// reads in two writes that have not reached the cache yet waits until they have.
///
/// rsi the pairs, rdx the outputs, rcx how many; ymm15 a half.
#[unsafe(naked)]
pub unsafe extern "sysv64" fn halves(call: *const paths::Halves) {
    naked_asm!(
        "mov rsi, [rdi]",
        "mov rdx, [rdi + 8]",
        "mov rcx, [rdi + 16]",
        "vbroadcastsd ymm15, [rdi + 24]",
        "sub rcx, 4",
        "jb 3f",
        ".p2align 5",
        "2:",
        "vmovupd xmm0, [rsi]",
        "vinsertf128 ymm0, ymm0, [rsi + 32], 1",
        "vmovupd xmm1, [rsi + 16]",
        "vinsertf128 ymm1, ymm1, [rsi + 48], 1",
        "vunpcklpd ymm2, ymm0, ymm1",
        "vunpckhpd ymm3, ymm0, ymm1",
        "vmulpd ymm2, ymm2, ymm15",
        "vfmadd231pd ymm2, ymm3, ymm15",
        "vmovupd [rdx], ymm2",
        "add rsi, 64",
        "add rdx, 32",
        "sub rcx, 4",
        "jae 2b",
        "3:",
        "add rcx, 4",
        "jz 5f",
        "4:",
        "vmulsd xmm0, xmm15, [rsi]",
        "vfmadd231sd xmm0, xmm15, [rsi + 8]",
        "vmovsd [rdx], xmm0",
        "add rsi, 16",
        "add rdx, 8",
        "dec rcx",
        "jnz 4b",
        "5:",
        "vzeroupper",
        "ret",
    )
}
