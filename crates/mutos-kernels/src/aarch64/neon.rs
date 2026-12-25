// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for AArch64's baseline, on NEON's vectors of 128 bits.

use core::arch::naked_asm;

use super::{Kernel, paths, windowed};

/// One windowed halfband kernel, of the vectors of outputs in `$v`, by the registers of their sums.
///
/// Row s of the table holds the taps with which the outputs of a vector's two lanes take the input s places
/// after the oldest of lane 0. An input is handed to both lanes of a row, and the next one, from the same
/// vector, to both of the next row, so that a vector of inputs serves two rows. The first row is lane
/// 0's alone and the last one lane 1's: there the other lane multiplies +0 by the row's −1, whose sum
/// with −0 changes nothing.
///
/// Every output is two sums, one of its older inputs, from the first row on, and one of its newer ones, from the last row
/// back, which meet near the middle: the taps grow towards it, so that each sum is small, and rounded in small units, until
/// its last terms. The first sums wait in the place of the outputs, `$step` bytes a vector.
///
/// x1 the rows, x2 the inputs, x3 the middle ones, x4 the outputs, x5 half the rows of a sum but its first ones; v0 and v1 two
/// rows, v2 the inputs, v7 zeros.
macro_rules! windowed {
    ($name:ident, $v:literal, $step:literal, $finish:literal) => {
        #[unsafe(naked)]
        unsafe extern "C" fn $name(call: *const windowed::Call) {
            naked_asm!(
                "ldp x1, x2, [x0]",
                "ldp x3, x4, [x0, #16]",
                "ldr x5, [x0, #32]",
                "ldr d6, [x0, #48]",
                "movi v7.2d, #0",
                // The first row and the next one.
                "ldp q0, q1, [x1], #32",
                concat!(".irp v, ", $v),
                "ldr d2, [x2, #16*(\\v-16)]",
                "ldr d3, [x2, #16*(\\v-16)+8]",
                "fmul v\\v\\().2d, v0.2d, v2.2d",
                "fmla v\\v\\().2d, v1.2d, v3.d[0]",
                ".endr",
                "add x2, x2, #16",
                // Of an even number of taps, the other rows come in pairs. Of an odd one, a row by itself is left.
                "tbnz x5, #0, 1f",
                "ldr q0, [x1], #16",
                concat!(".irp v, ", $v),
                "ldr d2, [x2, #16*(\\v-16)]",
                "fmla v\\v\\().2d, v0.2d, v2.d[0]",
                ".endr",
                "add x2, x2, #8",
                "sub x5, x5, #1",
                "1:",
                "lsr x5, x5, #1",
                "cbz x5, 3f",
                ".p2align 4",
                "2:",
                "ldp q0, q1, [x1], #32",
                concat!(".irp v, ", $v),
                "ldr q2, [x2, #16*(\\v-16)]",
                "fmla v\\v\\().2d, v0.2d, v2.d[0]",
                "fmla v\\v\\().2d, v1.2d, v2.d[1]",
                ".endr",
                "add x2, x2, #16",
                "subs x5, x5, #1",
                "b.ne 2b",
                "3:",
                // The last row, whose inputs are the newest of each vector's lane 1.
                "ldr x1, [x0, #56]",
                "ldr x5, [x0, #72]",
                concat!(".irp v, ", $v),
                concat!("str q\\v, [x4, #", $step, "*(\\v-16)]"),
                ".endr",
                "ldr q0, [x1]",
                "ldr x2, [x0, #80]",
                concat!(".irp v, ", $v),
                "ldr d2, [x2, #16*(\\v-16)]",
                "zip1 v2.2d, v7.2d, v2.2d",
                "fmul v\\v\\().2d, v0.2d, v2.2d",
                ".endr",
                "lsr x5, x5, #1",
                "cbz x5, 5f",
                ".p2align 4",
                "4:",
                "ldp q0, q1, [x1, #-32]!",
                "sub x2, x2, #16",
                concat!(".irp v, ", $v),
                "ldr q2, [x2, #16*(\\v-16)]",
                "fmla v\\v\\().2d, v1.2d, v2.d[1]",
                "fmla v\\v\\().2d, v0.2d, v2.d[0]",
                ".endr",
                "subs x5, x5, #1",
                "b.ne 4b",
                "5:",
                concat!(".irp v, ", $v),
                concat!("ldr q2, [x4, #", $step, "*(\\v-16)]"),
                "fadd v\\v\\().2d, v\\v\\().2d, v2.2d",
                $finish,
                ".endr",
                "ret",
            )
        }
    };
}

/// The kernels of each count of vectors in `$v`: `$down`, whose outputs at last take their middle inputs, times
/// v6; and `$up`, whose outputs, doubled, alternate with the middle inputs.
macro_rules! windowed_both {
    ($($down:ident $up:ident $v:literal),+) => {
        $(
            windowed!(
                $down,
                $v,
                16,
                "ldr q2, [x3, #16*(\\v-16)]
                 fmla v\\v\\().2d, v2.2d, v6.d[0]
                 str q\\v, [x4, #16*(\\v-16)]"
            );
            windowed!(
                $up,
                $v,
                32,
                "fadd v\\v\\().2d, v\\v\\().2d, v\\v\\().2d
                 ldr q2, [x3, #16*(\\v-16)]
                 zip1 v3.2d, v\\v\\().2d, v2.2d
                 zip2 v4.2d, v\\v\\().2d, v2.2d
                 stp q3, q4, [x4, #32*(\\v-16)]"
            );
        )+
        /// Down by 2, for 1 vector of outputs, 2 and so on.
        const DOWN: &[Kernel<windowed::Call>] = &[$($down),+];
        /// Up by 2.
        const UP: &[Kernel<windowed::Call>] = &[$($up),+];
    };
}

/// The kernels of the windowed stages.
pub const WINDOWED: windowed::Kernels = windowed::Kernels {
    lanes: 2,
    down: DOWN,
    up: UP,
    others: &[],
};

// Sixteen sums take the four fused operations that the widest processors start in a cycle for as long as one of
// them takes.
windowed_both! {
    down_1 up_1 "16",
    down_2 up_2 "16, 17",
    down_3 up_3 "16, 17, 18",
    down_4 up_4 "16, 17, 18, 19",
    down_5 up_5 "16, 17, 18, 19, 20",
    down_6 up_6 "16, 17, 18, 19, 20, 21",
    down_7 up_7 "16, 17, 18, 19, 20, 21, 22",
    down_8 up_8 "16, 17, 18, 19, 20, 21, 22, 23",
    down_9 up_9 "16, 17, 18, 19, 20, 21, 22, 23, 24",
    down_10 up_10 "16, 17, 18, 19, 20, 21, 22, 23, 24, 25",
    down_11 up_11 "16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26",
    down_12 up_12 "16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27",
    down_13 up_13 "16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28",
    down_14 up_14 "16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29",
    down_15 up_15 "16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30",
    down_16 up_16 "16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31"
}

allpasses!(one_signal: pair_neon);
allpasses!(two_signals: pairs_neon);

/// The kernels of the two paths of an elliptic halfband for one signal, and for two side by side.
pub static PATHS: [paths::Kernels; 2] = [one_signal::KERNELS, two_signals::KERNELS];
