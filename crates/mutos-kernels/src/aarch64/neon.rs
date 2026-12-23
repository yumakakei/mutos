// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for AArch64's baseline, on NEON's vectors of 128 bits.

use core::arch::naked_asm;

use super::cascade::{self, Rows};
use super::{Kernel, paths, windowed};
use crate::iir::Structure;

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

/// A level's two fused steps, y = (x₁ + ax) − ay₁, the output in the place of x1.
macro_rules! level {
    ($x:literal, $x1:literal, $y1:literal, $a:literal) => {
        concat!(
            "fmla v",
            $x1,
            ".2d, v",
            $a,
            ".2d, v",
            $x,
            ".2d\nfmls v",
            $x1,
            ".2d, v",
            $a,
            ".2d, v",
            $y1,
            ".2d\n"
        )
    };
}

/// What the last level does for a path that has no section there: its output is its input again. In the last level
/// both paths have one, or the path of lane 0 has none, or that of lane 1.
macro_rules! both {
    ($y:literal, $x:literal) => {
        ""
    };
}
macro_rules! not_first {
    ($y:literal, $x:literal) => {
        concat!("mov v", $y, ".d[0], v", $x, ".d[0]\n")
    };
}
macro_rules! not_second {
    ($y:literal, $x:literal) => {
        concat!("mov v", $y, ".d[1], v", $x, ".d[1]\n")
    };
}

/// Gathers in v23 what tells of small numbers in `$a` and `$b`, with the bias in v22.
macro_rules! small {
    ($a:literal, $b:literal) => {
        concat!(
            "uzp2 v24.4s, v",
            $a,
            ".4s, v",
            $b,
            ".4s\nadd v24.4s, v24.4s, v22.4s\norr v23.16b, v23.16b, v24.16b\n"
        )
    };
}

/// One pair through one to six levels in place. The registers in their roles are the pair before, which is the
/// first level's x₁, then each level's last output, which is the next one's x₁, and one that is free and
/// takes the pair. Each has the next role after the step, as a level's output comes in the place of its
/// x1.
macro_rules! pair {
    ($lone:ident, $p:literal $y1:literal $f:literal) => {
        concat!(
            "ldr q",
            $f,
            ", [x0]\n",
            level!($f, $p, $y1, "16"),
            $lone!($p, $f),
            small!($p, $p),
            "str q",
            $p,
            ", [x0], #16\n",
        )
    };
    ($lone:ident, $p:literal $y1:literal $y2:literal $f:literal) => {
        concat!(
            "ldr q",
            $f,
            ", [x0]\n",
            level!($f, $p, $y1, "16"),
            level!($p, $y1, $y2, "17"),
            $lone!($y1, $p),
            small!($p, $y1),
            "str q",
            $y1,
            ", [x0], #16\n",
        )
    };
    ($lone:ident, $p:literal $y1:literal $y2:literal $y3:literal $f:literal) => {
        concat!(
            "ldr q",
            $f,
            ", [x0]\n",
            level!($f, $p, $y1, "16"),
            level!($p, $y1, $y2, "17"),
            level!($y1, $y2, $y3, "18"),
            $lone!($y2, $y1),
            small!($p, $y1),
            small!($y2, $y2),
            "str q",
            $y2,
            ", [x0], #16\n",
        )
    };
    ($lone:ident, $p:literal $y1:literal $y2:literal $y3:literal $y4:literal $f:literal) => {
        concat!(
            "ldr q",
            $f,
            ", [x0]\n",
            level!($f, $p, $y1, "16"),
            level!($p, $y1, $y2, "17"),
            level!($y1, $y2, $y3, "18"),
            level!($y2, $y3, $y4, "19"),
            $lone!($y3, $y2),
            small!($p, $y1),
            small!($y2, $y3),
            "str q",
            $y3,
            ", [x0], #16\n",
        )
    };
    ($lone:ident, $p:literal $y1:literal $y2:literal $y3:literal $y4:literal $y5:literal $f:literal) => {
        concat!(
            "ldr q",
            $f,
            ", [x0]\n",
            level!($f, $p, $y1, "16"),
            level!($p, $y1, $y2, "17"),
            level!($y1, $y2, $y3, "18"),
            level!($y2, $y3, $y4, "19"),
            level!($y3, $y4, $y5, "20"),
            $lone!($y4, $y3),
            small!($p, $y1),
            small!($y2, $y3),
            small!($y4, $y4),
            "str q",
            $y4,
            ", [x0], #16\n",
        )
    };
    ($lone:ident, $p:literal $y1:literal $y2:literal $y3:literal $y4:literal $y5:literal $y6:literal $f:literal) => {
        concat!(
            "ldr q",
            $f,
            ", [x0]\n",
            level!($f, $p, $y1, "16"),
            level!($p, $y1, $y2, "17"),
            level!($y1, $y2, $y3, "18"),
            level!($y2, $y3, $y4, "19"),
            level!($y3, $y4, $y5, "20"),
            level!($y4, $y5, $y6, "21"),
            $lone!($y5, $y4),
            small!($p, $y1),
            small!($y2, $y3),
            small!($y4, $y5),
            "str q",
            $y5,
            ", [x0], #16\n",
        )
    };
}

/// One pass of the two allpass paths of an elliptic halfband over pairs of samples in place, through one to six
/// levels, a level a section of each path, every pair through all of them before the next. The paths are
/// the two lanes of a vector; and as a processor starts a pair while the ones before it are still on
/// their way, a level's own last output is all that the pair waits for.
///
/// The registers take turns in their roles ([`pair`]): `$round` is as many pairs as bring each back to its own, and
/// `$one` a pair and the moves that do. v0 up hold the states, which `$load` and `$store` take from memory
/// and back, v16 up the coefficients, v22 the bias of [`super::super::Small`] and v23 what tells of small
/// outputs.
///
/// x0 the pairs, x1 the coefficients, x2 the states and x6 where those after the pairs go, x3 what tells of small
/// outputs, x4 and x5 the steps.
macro_rules! paths {
    ($name:ident, $load:literal, $one:expr, $round:expr, $store:literal) => {
        #[unsafe(naked)]
        unsafe extern "C" fn $name(call: *const paths::Call) {
            naked_asm!(
                "ldr q22, [x0, #128]",
                "movi v23.2d, #0",
                "ldp x4, x5, [x0, #24]",
                "ldr x2, [x0, #320]",
                "ldr x6, [x0, #352]",
                "add x3, x0, #192",
                "ldp x0, x1, [x0, #8]",
                $load,
                "cbz x4, 3f",
                "2:",
                $one,
                "subs x4, x4, #1",
                "b.ne 2b",
                "3:",
                "cbz x5, 5f",
                ".p2align 4",
                "4:",
                $round,
                "subs x5, x5, #1",
                "b.ne 4b",
                "5:",
                $store,
                "str q23, [x3]",
                "ret",
            )
        }
    };
}

/// The kernels of one to six levels, by the paths that have a section in the last.
macro_rules! paths_each {
    ($($one:ident $two:ident $three:ident $four:ident $five:ident $six:ident $lone:ident),+) => {
        $(
            paths!(
                $one,
                "ldr q0, [x2, #0]
                 ldr q1, [x2, #16]
                 ldr q16, [x1, #0]",
                concat!(
                    pair!($lone, "0" "1" "2"),
                    "mov v24.16b, v2.16b
                     mov v2.16b, v1.16b
                     mov v1.16b, v0.16b
                     mov v0.16b, v24.16b"
                ),
                concat!(
                    pair!($lone, "0" "1" "2"),
                    pair!($lone, "2" "0" "1"),
                    pair!($lone, "1" "2" "0")
                ),
                "str q0, [x6, #0]
                 str q1, [x6, #16]"
            );
            paths!(
                $two,
                "ldr q0, [x2, #0]
                 ldr q1, [x2, #16]
                 ldr q2, [x2, #32]
                 ldr q16, [x1, #0]
                 ldr q17, [x1, #64]",
                concat!(
                    pair!($lone, "0" "1" "2" "3"),
                    "mov v24.16b, v3.16b
                     mov v3.16b, v2.16b
                     mov v2.16b, v1.16b
                     mov v1.16b, v0.16b
                     mov v0.16b, v24.16b"
                ),
                concat!(
                    pair!($lone, "0" "1" "2" "3"),
                    pair!($lone, "3" "0" "1" "2"),
                    pair!($lone, "2" "3" "0" "1"),
                    pair!($lone, "1" "2" "3" "0")
                ),
                "str q0, [x6, #0]
                 str q1, [x6, #16]
                 str q2, [x6, #32]"
            );
            paths!(
                $three,
                "ldr q0, [x2, #0]
                 ldr q1, [x2, #16]
                 ldr q2, [x2, #32]
                 ldr q3, [x2, #48]
                 ldr q16, [x1, #0]
                 ldr q17, [x1, #64]
                 ldr q18, [x1, #128]",
                concat!(
                    pair!($lone, "0" "1" "2" "3" "4"),
                    "mov v24.16b, v4.16b
                     mov v4.16b, v3.16b
                     mov v3.16b, v2.16b
                     mov v2.16b, v1.16b
                     mov v1.16b, v0.16b
                     mov v0.16b, v24.16b"
                ),
                concat!(
                    pair!($lone, "0" "1" "2" "3" "4"),
                    pair!($lone, "4" "0" "1" "2" "3"),
                    pair!($lone, "3" "4" "0" "1" "2"),
                    pair!($lone, "2" "3" "4" "0" "1"),
                    pair!($lone, "1" "2" "3" "4" "0")
                ),
                "str q0, [x6, #0]
                 str q1, [x6, #16]
                 str q2, [x6, #32]
                 str q3, [x6, #48]"
            );
            paths!(
                $four,
                "ldr q0, [x2, #0]
                 ldr q1, [x2, #16]
                 ldr q2, [x2, #32]
                 ldr q3, [x2, #48]
                 ldr q4, [x2, #64]
                 ldr q16, [x1, #0]
                 ldr q17, [x1, #64]
                 ldr q18, [x1, #128]
                 ldr q19, [x1, #192]",
                concat!(
                    pair!($lone, "0" "1" "2" "3" "4" "5"),
                    "mov v24.16b, v5.16b
                     mov v5.16b, v4.16b
                     mov v4.16b, v3.16b
                     mov v3.16b, v2.16b
                     mov v2.16b, v1.16b
                     mov v1.16b, v0.16b
                     mov v0.16b, v24.16b"
                ),
                concat!(
                    pair!($lone, "0" "1" "2" "3" "4" "5"),
                    pair!($lone, "5" "0" "1" "2" "3" "4"),
                    pair!($lone, "4" "5" "0" "1" "2" "3"),
                    pair!($lone, "3" "4" "5" "0" "1" "2"),
                    pair!($lone, "2" "3" "4" "5" "0" "1"),
                    pair!($lone, "1" "2" "3" "4" "5" "0")
                ),
                "str q0, [x6, #0]
                 str q1, [x6, #16]
                 str q2, [x6, #32]
                 str q3, [x6, #48]
                 str q4, [x6, #64]"
            );
            paths!(
                $five,
                "ldr q0, [x2, #0]
                 ldr q1, [x2, #16]
                 ldr q2, [x2, #32]
                 ldr q3, [x2, #48]
                 ldr q4, [x2, #64]
                 ldr q5, [x2, #80]
                 ldr q16, [x1, #0]
                 ldr q17, [x1, #64]
                 ldr q18, [x1, #128]
                 ldr q19, [x1, #192]
                 ldr q20, [x1, #256]",
                concat!(
                    pair!($lone, "0" "1" "2" "3" "4" "5" "6"),
                    "mov v24.16b, v6.16b
                     mov v6.16b, v5.16b
                     mov v5.16b, v4.16b
                     mov v4.16b, v3.16b
                     mov v3.16b, v2.16b
                     mov v2.16b, v1.16b
                     mov v1.16b, v0.16b
                     mov v0.16b, v24.16b"
                ),
                concat!(
                    pair!($lone, "0" "1" "2" "3" "4" "5" "6"),
                    pair!($lone, "6" "0" "1" "2" "3" "4" "5"),
                    pair!($lone, "5" "6" "0" "1" "2" "3" "4"),
                    pair!($lone, "4" "5" "6" "0" "1" "2" "3"),
                    pair!($lone, "3" "4" "5" "6" "0" "1" "2"),
                    pair!($lone, "2" "3" "4" "5" "6" "0" "1"),
                    pair!($lone, "1" "2" "3" "4" "5" "6" "0")
                ),
                "str q0, [x6, #0]
                 str q1, [x6, #16]
                 str q2, [x6, #32]
                 str q3, [x6, #48]
                 str q4, [x6, #64]
                 str q5, [x6, #80]"
            );
            paths!(
                $six,
                "ldr q0, [x2, #0]
                 ldr q1, [x2, #16]
                 ldr q2, [x2, #32]
                 ldr q3, [x2, #48]
                 ldr q4, [x2, #64]
                 ldr q5, [x2, #80]
                 ldr q6, [x2, #96]
                 ldr q16, [x1, #0]
                 ldr q17, [x1, #64]
                 ldr q18, [x1, #128]
                 ldr q19, [x1, #192]
                 ldr q20, [x1, #256]
                 ldr q21, [x1, #320]",
                concat!(
                    pair!($lone, "0" "1" "2" "3" "4" "5" "6" "7"),
                    "mov v24.16b, v7.16b
                     mov v7.16b, v6.16b
                     mov v6.16b, v5.16b
                     mov v5.16b, v4.16b
                     mov v4.16b, v3.16b
                     mov v3.16b, v2.16b
                     mov v2.16b, v1.16b
                     mov v1.16b, v0.16b
                     mov v0.16b, v24.16b"
                ),
                concat!(
                    pair!($lone, "0" "1" "2" "3" "4" "5" "6" "7"),
                    pair!($lone, "7" "0" "1" "2" "3" "4" "5" "6"),
                    pair!($lone, "6" "7" "0" "1" "2" "3" "4" "5"),
                    pair!($lone, "5" "6" "7" "0" "1" "2" "3" "4"),
                    pair!($lone, "4" "5" "6" "7" "0" "1" "2" "3"),
                    pair!($lone, "3" "4" "5" "6" "7" "0" "1" "2"),
                    pair!($lone, "2" "3" "4" "5" "6" "7" "0" "1"),
                    pair!($lone, "1" "2" "3" "4" "5" "6" "7" "0")
                ),
                "str q0, [x6, #0]
                 str q1, [x6, #16]
                 str q2, [x6, #32]
                 str q3, [x6, #48]
                 str q4, [x6, #64]
                 str q5, [x6, #80]
                 str q6, [x6, #96]"
            );
        )+

        /// The kernels of the allpass paths, by which path lacks a section in the last level, neither, that of
        /// lane 0 or that of lane 1, and by the levels less 1.
        pub static PATHS: paths::Kernels = paths::Kernels {
            pairs: [$([$one, $two, $three, $four, $five, $six]),+],
            singles: None,
            lags: false,
            least: false,
        };
    };
}
paths_each! {
    paths_1 paths_2 paths_3 paths_4 paths_5 paths_6 both,
    paths_1_not_first paths_2_not_first paths_3_not_first paths_4_not_first paths_5_not_first paths_6_not_first not_first,
    paths_1_not_second paths_2_not_second paths_3_not_second paths_4_not_second paths_5_not_second paths_6_not_second
        not_second
}

/// The kernels of a structure's sections, for one section to eight: in as many vectors of two
/// lanes as they fill. The last one lies in the high lane of the last vector where they are even in number,
/// and else in that of the one before it.
pub fn cascade(structure: Structure) -> cascade::Kernels {
    let kernel = |run, vectors, [lag, period, kept]: [usize; 3], told| {
        Some(cascade::Kernel {
            run,
            rows: Rows {
                vectors,
                lanes: 2,
                signals: 1,
            },
            masks: match vectors {
                1 => MASKS_1.as_flattened(),
                2 => MASKS_2.as_flattened(),
                3 => MASKS_3.as_flattened(),
                _ => MASKS_4.as_flattened(),
            },
            last: 0,
            lag,
            period,
            told,
            least: false,
            kept,
        })
    };
    match structure {
        Structure::DirectI => [
            kernel(direct_1, 1, [4, 6, 6], cascade::vectors),
            kernel(direct_2, 1, [4, 6, 6], cascade::vectors),
            kernel(direct_3, 2, [4, 12, 10], cascade::vectors),
            kernel(direct_4, 2, [4, 12, 10], cascade::vectors),
            kernel(direct_5, 3, [3, 15, 16], cascade::vectors),
            kernel(direct_6, 3, [3, 15, 16], cascade::vectors),
            kernel(direct_7, 4, [2, 16, 20], cascade::vectors),
            kernel(direct_8, 4, [2, 16, 20], cascade::vectors),
        ],
        Structure::TransposedII => [
            kernel(transposed_1, 1, [2, 4, 6], cascade::states),
            kernel(transposed_2, 1, [2, 4, 6], cascade::states),
            kernel(transposed_3, 2, [2, 4, 12], cascade::states),
            kernel(transposed_4, 2, [2, 4, 12], cascade::states),
            kernel(transposed_5, 3, [2, 4, 18], cascade::states),
            kernel(transposed_6, 3, [2, 4, 18], cascade::states),
            kernel(transposed_7, 4, [1, 3, 24], cascade::states),
            kernel(transposed_8, 4, [1, 3, 24], cascade::states),
        ],
        Structure::StateVariable => [
            kernel(variable_1, 1, [2, 2, 6], cascade::states),
            kernel(variable_2, 1, [2, 2, 6], cascade::states),
            kernel(variable_3, 2, [2, 2, 12], cascade::states),
            kernel(variable_4, 2, [2, 2, 12], cascade::states),
            kernel(variable_5, 3, [2, 2, 18], cascade::states),
            kernel(variable_6, 3, [2, 2, 18], cascade::states),
            kernel(variable_7, 4, [1, 1, 24], cascade::states),
            kernel(variable_8, 4, [1, 1, 24], cascade::states),
        ],
    }
}

static MASKS_1: [[u64; 2]; 2] = Rows {
    vectors: 1,
    lanes: 2,
    signals: 1,
}
.masks();
static MASKS_2: [[u64; 4]; 4] = Rows {
    vectors: 2,
    lanes: 2,
    signals: 1,
}
.masks();
static MASKS_3: [[u64; 6]; 6] = Rows {
    vectors: 3,
    lanes: 2,
    signals: 1,
}
.masks();
static MASKS_4: [[u64; 8]; 8] = Rows {
    vectors: 4,
    lanes: 2,
    signals: 1,
}
.masks();

/// The kernel of sections side by side from the code of its parts, each a string of instructions.
///
/// The registers of a kernel take turns in their roles, so that what a step made is where the next one looks
/// for it with no move: `$round` is as many steps as bring every register back to its first role; `$one` a
/// single step, and `$head` and `$tail` as many as a section lags behind the one before it, each with the
/// moves that bring the registers back. `$head` takes inputs and stores no output, `$tail` takes a 0 for an
/// input, and the others do both. `$begin` takes a section's states into its lanes, as its first sample
/// comes, and `$end` keeps the rows as its last one has gone; a lane before its section begins and after it
/// ends holds what no section takes.
///
/// x1 the inputs, x2 the outputs, x3 the coefficients, x4 the states and x5 what is kept, x6 the masks of the
/// section that begins, x7 the sections still to begin or to end, x8 the steps.
macro_rules! side_by_side {
    (
        $name:ident, clear: $clear:literal, head: $head:expr, one: $one:expr, round: $round:expr, tail: $tail:expr,
        begin: $begin:literal, end: $end:literal
    ) => {
        #[unsafe(naked)]
        unsafe extern "C" fn $name(call: *const cascade::Call) {
            naked_asm!(
                "ldp x1, x2, [x0]",
                "ldp x3, x4, [x0, #16]",
                "ldp x5, x6, [x0, #32]",
                "ldr x7, [x0, #48]",
                $clear,
                $begin,
                "cbz x7, 3f",
                "2:",
                $head,
                $begin,
                "subs x7, x7, #1",
                "b.ne 2b",
                "3:",
                "ldr x8, [x0, #56]",
                "cbz x8, 5f",
                "4:",
                $one,
                "subs x8, x8, #1",
                "b.ne 4b",
                "5:",
                "ldr x8, [x0, #64]",
                "cbz x8, 7f",
                ".p2align 4",
                "6:",
                $round,
                "subs x8, x8, #1",
                "b.ne 6b",
                "7:",
                "ldr x7, [x0, #48]",
                $end,
                "cbz x7, 9f",
                "8:",
                $tail,
                $end,
                "subs x7, x7, #1",
                "b.ne 8b",
                "9:",
                "ret",
            )
        }
    };
}

// The parts of the kernels of sections side by side, which take the registers by their numbers, as they take turns
// in their roles.

/// The next input in the low lane of `$x`, and a 0 instead.
macro_rules! load {
    ($x:literal) => {
        concat!("ldr d", $x, ", [x1], #8\n")
    };
}
macro_rules! zero {
    ($x:literal) => {
        concat!("movi v", $x, ".2d, #0\n")
    };
}

/// The last section's output from the high lane of its vector or from the low one, or none, as it has not begun.
macro_rules! high {
    ($y:expr) => {
        concat!("st1 {{v", $y, ".d}}[1], [x2], #8\n")
    };
}
macro_rules! low {
    ($y:expr) => {
        concat!("str d", $y, ", [x2], #8\n")
    };
}
macro_rules! nothing {
    ($y:expr) => {
        ""
    };
}

/// The vector in which the last section lies: the last one, or the one before it.
macro_rules! last {
    ($a:literal) => {
        $a
    };
    ($a:literal, $b:literal) => {
        $b
    };
    ($a:literal, $b:literal, $c:literal) => {
        $c
    };
    ($a:literal, $b:literal, $c:literal, $d:literal) => {
        $d
    };
}
macro_rules! before_last {
    ($a:literal, $b:literal) => {
        $a
    };
    ($a:literal, $b:literal, $c:literal) => {
        $b
    };
    ($a:literal, $b:literal, $c:literal, $d:literal) => {
        $c
    };
}

/// The inputs of the first vector into `$x`: the one in `$input` for the low lane, and for the high one the output
/// in the low lane of the last vector, `$y`.
macro_rules! shift {
    ($x:expr, $input:literal, $y:expr) => {
        concat!("zip1 v", $x, ".2d, v", $input, ".2d, v", $y, ".2d\n")
    };
}

/// Gathers in `$gathered` what tells of small numbers in `$a` and `$b`, by way of `$free`.
macro_rules! small {
    ($gathered:literal, $a:literal, $b:literal, $bias:literal, $free:literal) => {
        concat!(
            "uzp2 v",
            $free,
            ".4s, v",
            $a,
            ".4s, v",
            $b,
            ".4s\nadd v",
            $free,
            ".4s, v",
            $free,
            ".4s, v",
            $bias,
            ".4s\norr v",
            $gathered,
            ".16b, v",
            $gathered,
            ".16b, v",
            $free,
            ".16b\n"
        )
    };
}

/// One step of a vector of sections of direct form I, whose coefficients are `$from` bytes from the first: the
/// outputs in the place of the inputs x2.
macro_rules! direct_step {
    ($x:literal, $x1:literal, $x2:literal, $y1:literal, $y2:literal, $from:literal) => {
        concat!(
            "ldp q28, q29, [x3, #",
            $from,
            "]\n",
            "ldp q30, q31, [x3, #",
            $from,
            "+32]\n",
            "fmul v",
            $x2,
            ".2d, v",
            $x2,
            ".2d, v30.2d\n",
            "ldr q30, [x3, #",
            $from,
            "+64]\n",
            "fmla v",
            $x2,
            ".2d, v",
            $x1,
            ".2d, v29.2d\n",
            "fmla v",
            $x2,
            ".2d, v",
            $x,
            ".2d, v28.2d\n",
            "fmls v",
            $x2,
            ".2d, v",
            $y2,
            ".2d, v30.2d\n",
            "fmls v",
            $x2,
            ".2d, v",
            $y1,
            ".2d, v31.2d\n",
        )
    };
}

/// One step of a vector of sections of the transposed direct form II: the outputs in the place of s₁, the next s₁
/// in that of s₂, and the next s₂ in `$free`.
macro_rules! transposed_step {
    ($x:literal, $s1:literal, $s2:literal, $free:literal, $from:literal) => {
        concat!(
            "ldp q27, q28, [x3, #",
            $from,
            "]\n",
            "ldp q29, q30, [x3, #",
            $from,
            "+32]\n",
            "ldr q31, [x3, #",
            $from,
            "+64]\n",
            "fmla v",
            $s2,
            ".2d, v",
            $x,
            ".2d, v28.2d\n",
            "fmls v",
            $s2,
            ".2d, v",
            $s1,
            ".2d, v30.2d\n",
            "fmul v",
            $free,
            ".2d, v",
            $x,
            ".2d, v29.2d\n",
            "fmls v",
            $free,
            ".2d, v",
            $s1,
            ".2d, v31.2d\n",
            "fmla v",
            $s1,
            ".2d, v",
            $x,
            ".2d, v27.2d\n",
        )
    };
}

/// One step of a vector of state-variable sections: the outputs in `$y`, and the states in their own places.
macro_rules! variable_step {
    ($y:literal, $x:literal, $s1:literal, $s2:literal, $from:literal) => {
        concat!(
            "ldp q29, q30, [x3, #",
            $from,
            "+16]\n",
            "fsub v28.2d, v",
            $x,
            ".2d, v",
            $s2,
            ".2d\n",
            "fmul v",
            $y,
            ".2d, v",
            $s2,
            ".2d, v30.2d\n",
            "ldp q30, q31, [x3, #",
            $from,
            "+64]\n",
            "fmla v",
            $s2,
            ".2d, v",
            $s1,
            ".2d, v30.2d\n",
            "fmla v",
            $s2,
            ".2d, v28.2d, v31.2d\n",
            "fmla v",
            $y,
            ".2d, v",
            $s1,
            ".2d, v29.2d\n",
            "ldr q30, [x3, #",
            $from,
            "+96]\n",
            "ldr q31, [x3, #",
            $from,
            "+48]\n",
            "ldr q29, [x3, #",
            $from,
            "]\n",
            "fmls v",
            $s1,
            ".2d, v",
            $s1,
            ".2d, v30.2d\n",
            "fmla v",
            $s1,
            ".2d, v28.2d, v31.2d\n",
            "fmla v",
            $y,
            ".2d, v",
            $x,
            ".2d, v29.2d\n",
        )
    };
}

// The steps of all vectors. In direct form I the registers in their roles are each vector's last outputs, the last
// one's first, of which the next vector takes one as its input and the two after it as those before; and
// last the first vector's inputs of the last two steps. Each has the next role after the step.
macro_rules! direct_one {
    ($input:ident, $output:ident, $last:ident, $a1:literal $a2:literal $a3:literal $a4:literal $x1:literal $x2:literal) => {
        concat!(
            $input!("27"),
            shift!($a4, "27", $a4),
            direct_step!($a4, $x1, $x2, $a1, $a2, "0"),
            small!("24", $x2, $x2, "26", "28"),
            $output!($last!($x2)),
        )
    };
}

macro_rules! direct_two {
    ($input:ident, $output:ident, $last:ident, $a1:literal $a2:literal $a3:literal $a4:literal $a5:literal $a6:literal $b1:literal $b2:literal $b3:literal $b4:literal $x1:literal $x2:literal) => {
        concat!(
            $input!("27"),
            shift!($b4, "27", $b4),
            direct_step!($b4, $x1, $x2, $a1, $a2, "0"),
            direct_step!($a4, $a5, $a6, $b1, $b2, "112"),
            small!("24", $x2, $a6, "26", "28"),
            $output!($last!($x2, $a6)),
        )
    };
}

macro_rules! direct_three {
    ($input:ident, $output:ident, $last:ident, $a1:literal $a2:literal $a3:literal $a4:literal $a5:literal $b1:literal $b2:literal $b3:literal $b4:literal $b5:literal $c1:literal $c2:literal $c3:literal $x1:literal $x2:literal) => {
        concat!(
            $input!("27"),
            shift!($c3, "27", $c3),
            direct_step!($c3, $x1, $x2, $a1, $a2, "0"),
            direct_step!($a3, $a4, $a5, $b1, $b2, "112"),
            direct_step!($b3, $b4, $b5, $c1, $c2, "224"),
            small!("24", $x2, $a5, "26", "28"),
            small!("25", $b5, $b5, "26", "28"),
            $output!($last!($x2, $a5, $b5)),
        )
    };
}

macro_rules! direct_four {
    ($input:ident, $output:ident, $last:ident, $a1:literal $a2:literal $a3:literal $a4:literal $b1:literal $b2:literal $b3:literal $b4:literal $c1:literal $c2:literal $c3:literal $c4:literal $d1:literal $d2:literal $x1:literal $x2:literal) => {
        concat!(
            $input!("27"),
            direct_step!($c2, $c3, $c4, $d1, $d2, "336"),
            shift!($d2, "27", $d2),
            direct_step!($d2, $x1, $x2, $a1, $a2, "0"),
            direct_step!($a2, $a3, $a4, $b1, $b2, "112"),
            direct_step!($b2, $b3, $b4, $c1, $c2, "224"),
            small!("24", $x2, $a4, "26", "28"),
            small!("25", $b4, $c4, "26", "28"),
            $output!($last!($x2, $a4, $b4, $c4)),
        )
    };
}

// In the transposed direct form II they are each vector's s₁, s₂ and last outputs. After the step s₂'s holds s₁,
// the oldest outputs' s₂, and s₁'s the outputs.
macro_rules! transposed_one {
    ($input:ident, $output:ident, $last:ident, $a1:literal $a2:literal $ay1:literal $ay2:literal) => {
        concat!(
            $input!("25"),
            shift!("25", "25", $ay2),
            transposed_step!("25", $a1, $a2, $ay2, "0"),
            small!("20", $a2, $ay2, "24", "26"),
            $output!($last!($a1)),
        )
    };
}

macro_rules! transposed_two {
    ($input:ident, $output:ident, $last:ident, $a1:literal $a2:literal $ay1:literal $ay2:literal, $b1:literal $b2:literal $by1:literal $by2:literal) => {
        concat!(
            $input!("25"),
            shift!("25", "25", $by2),
            transposed_step!($ay2, $b1, $b2, $by2, "112"),
            transposed_step!("25", $a1, $a2, $ay2, "0"),
            small!("20", $a2, $ay2, "24", "26"),
            small!("21", $b2, $by2, "24", "26"),
            $output!($last!($a1, $b1)),
        )
    };
}

macro_rules! transposed_three {
    ($input:ident, $output:ident, $last:ident, $a1:literal $a2:literal $ay1:literal $ay2:literal, $b1:literal $b2:literal $by1:literal $by2:literal, $c1:literal $c2:literal $cy1:literal $cy2:literal) => {
        concat!(
            $input!("25"),
            shift!("25", "25", $cy2),
            transposed_step!($by2, $c1, $c2, $cy2, "224"),
            transposed_step!($ay2, $b1, $b2, $by2, "112"),
            transposed_step!("25", $a1, $a2, $ay2, "0"),
            small!("20", $a2, $ay2, "24", "26"),
            small!("21", $b2, $by2, "24", "26"),
            small!("22", $c2, $cy2, "24", "26"),
            $output!($last!($a1, $b1, $c1)),
        )
    };
}

macro_rules! transposed_four {
    ($input:ident, $output:ident, $last:ident, $a1:literal $a2:literal $ay1:literal, $b1:literal $b2:literal $by1:literal, $c1:literal $c2:literal $cy1:literal, $d1:literal $d2:literal $dy1:literal) => {
        concat!(
            $input!("25"),
            shift!("25", "25", $dy1),
            transposed_step!($cy1, $d1, $d2, $dy1, "336"),
            transposed_step!($by1, $c1, $c2, $cy1, "224"),
            transposed_step!($ay1, $b1, $b2, $by1, "112"),
            transposed_step!("25", $a1, $a2, $ay1, "0"),
            small!("20", $a2, $ay1, "24", "26"),
            small!("21", $b2, $by1, "24", "26"),
            small!("22", $c2, $cy1, "24", "26"),
            small!("23", $d2, $dy1, "24", "26"),
            $output!($last!($a1, $b1, $c1, $d1)),
        )
    };
}

// In the state-variable structure v0 to v7 hold the states, and each vector's outputs come in the place of its
// oldest, which the next vector has taken.
macro_rules! variable_one {
    ($input:ident, $output:ident, $last:ident, $ay:literal) => {
        concat!(
            $input!("27"),
            shift!("27", "27", $ay),
            variable_step!($ay, "27", "0", "1", "0"),
            small!("22", "0", "1", "26", "28"),
            $output!($last!($ay)),
        )
    };
}

macro_rules! variable_two {
    ($input:ident, $output:ident, $last:ident, $ay:literal $by:literal) => {
        concat!(
            $input!("27"),
            shift!("27", "27", $by),
            variable_step!($by, $ay, "2", "3", "112"),
            variable_step!($ay, "27", "0", "1", "0"),
            small!("22", "0", "1", "26", "28"),
            small!("23", "2", "3", "26", "28"),
            $output!($last!($ay, $by)),
        )
    };
}

macro_rules! variable_three {
    ($input:ident, $output:ident, $last:ident, $ay:literal $by:literal $cy:literal) => {
        concat!(
            $input!("27"),
            shift!("27", "27", $cy),
            variable_step!($cy, $by, "4", "5", "224"),
            variable_step!($by, $ay, "2", "3", "112"),
            variable_step!($ay, "27", "0", "1", "0"),
            small!("22", "0", "1", "26", "28"),
            small!("23", "2", "3", "26", "28"),
            small!("24", "4", "5", "26", "28"),
            $output!($last!($ay, $by, $cy)),
        )
    };
}

macro_rules! variable_four {
    ($input:ident, $output:ident, $last:ident, $ay:literal $by:literal $cy:literal $dy:literal) => {
        concat!(
            $input!("27"),
            shift!("27", "27", $dy),
            variable_step!($dy, $cy, "6", "7", "336"),
            variable_step!($cy, $by, "4", "5", "224"),
            variable_step!($by, $ay, "2", "3", "112"),
            variable_step!($ay, "27", "0", "1", "0"),
            small!("22", "0", "1", "26", "28"),
            small!("23", "2", "3", "26", "28"),
            small!("24", "4", "5", "26", "28"),
            small!("25", "6", "7", "26", "28"),
            $output!($last!($ay, $by, $cy, $dy)),
        )
    };
}

/// The sections of direct form I in one vector, four samples apart.
macro_rules! direct_one_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v4.2d, #0
            movi v5.2d, #0
            movi v24.2d, #0
            ldr q26, [x0, #80]",
            head: concat!(
                direct_one!(load, nothing, $last, "0" "1" "2" "3" "4" "5"),
                direct_one!(load, nothing, $last, "5" "0" "1" "2" "3" "4"),
                direct_one!(load, nothing, $last, "4" "5" "0" "1" "2" "3"),
                direct_one!(load, nothing, $last, "3" "4" "5" "0" "1" "2"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v2.16b
                 mov v2.16b, v4.16b
                 mov v4.16b, v27.16b
                 mov v27.16b, v1.16b
                 mov v1.16b, v3.16b
                 mov v3.16b, v5.16b
                 mov v5.16b, v27.16b\n"
            ),
            one: concat!(
                direct_one!(load, $output, $last, "0" "1" "2" "3" "4" "5"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v5.16b
                 mov v5.16b, v4.16b
                 mov v4.16b, v3.16b
                 mov v3.16b, v2.16b
                 mov v2.16b, v1.16b
                 mov v1.16b, v27.16b\n"
            ),
            round: concat!(
                direct_one!(load, $output, $last, "0" "1" "2" "3" "4" "5"),
                direct_one!(load, $output, $last, "5" "0" "1" "2" "3" "4"),
                direct_one!(load, $output, $last, "4" "5" "0" "1" "2" "3"),
                direct_one!(load, $output, $last, "3" "4" "5" "0" "1" "2"),
                direct_one!(load, $output, $last, "2" "3" "4" "5" "0" "1"),
                direct_one!(load, $output, $last, "1" "2" "3" "4" "5" "0")
            ),
            tail: concat!(
                direct_one!(zero, $output, $last, "0" "1" "2" "3" "4" "5"),
                direct_one!(zero, $output, $last, "5" "0" "1" "2" "3" "4"),
                direct_one!(zero, $output, $last, "4" "5" "0" "1" "2" "3"),
                direct_one!(zero, $output, $last, "3" "4" "5" "0" "1" "2"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v2.16b
                 mov v2.16b, v4.16b
                 mov v4.16b, v27.16b
                 mov v27.16b, v1.16b
                 mov v1.16b, v3.16b
                 mov v3.16b, v5.16b
                 mov v5.16b, v27.16b\n"
            ),
            begin: "ldr q27, [x6, #0]
            uzp2 v27.4s, v27.4s, v27.4s
            bic v24.16b, v24.16b, v27.16b
            ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v4.16b, v28.16b, v27.16b
            bit v5.16b, v29.16b, v27.16b
            bit v0.16b, v30.16b, v27.16b
            bit v1.16b, v31.16b, v27.16b",
            end: "str q0, [x5], #16
            str q1, [x5], #16
            str q24, [x5], #16"
        );
    };
}

/// The sections of direct form I in two vectors, four samples apart.
macro_rules! direct_two_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v4.2d, #0
            movi v5.2d, #0
            movi v6.2d, #0
            movi v7.2d, #0
            movi v16.2d, #0
            movi v17.2d, #0
            movi v18.2d, #0
            movi v19.2d, #0
            movi v24.2d, #0
            ldr q26, [x0, #80]",
            head: concat!(
                direct_two!(load, nothing, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19"),
                direct_two!(load, nothing, $last, "19" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18"),
                direct_two!(load, nothing, $last, "18" "19" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17"),
                direct_two!(load, nothing, $last, "17" "18" "19" "0" "1" "2" "3" "4" "5" "6" "7" "16"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v16.16b
                 mov v16.16b, v4.16b
                 mov v4.16b, v27.16b
                 mov v27.16b, v1.16b
                 mov v1.16b, v17.16b
                 mov v17.16b, v5.16b
                 mov v5.16b, v27.16b
                 mov v27.16b, v2.16b
                 mov v2.16b, v18.16b
                 mov v18.16b, v6.16b
                 mov v6.16b, v27.16b
                 mov v27.16b, v3.16b
                 mov v3.16b, v19.16b
                 mov v19.16b, v7.16b
                 mov v7.16b, v27.16b\n"
            ),
            one: concat!(
                direct_two!(load, $output, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v19.16b
                 mov v19.16b, v18.16b
                 mov v18.16b, v17.16b
                 mov v17.16b, v16.16b
                 mov v16.16b, v7.16b
                 mov v7.16b, v6.16b
                 mov v6.16b, v5.16b
                 mov v5.16b, v4.16b
                 mov v4.16b, v3.16b
                 mov v3.16b, v2.16b
                 mov v2.16b, v1.16b
                 mov v1.16b, v27.16b\n"
            ),
            round: concat!(
                direct_two!(load, $output, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19"),
                direct_two!(load, $output, $last, "19" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18"),
                direct_two!(load, $output, $last, "18" "19" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17"),
                direct_two!(load, $output, $last, "17" "18" "19" "0" "1" "2" "3" "4" "5" "6" "7" "16"),
                direct_two!(load, $output, $last, "16" "17" "18" "19" "0" "1" "2" "3" "4" "5" "6" "7"),
                direct_two!(load, $output, $last, "7" "16" "17" "18" "19" "0" "1" "2" "3" "4" "5" "6"),
                direct_two!(load, $output, $last, "6" "7" "16" "17" "18" "19" "0" "1" "2" "3" "4" "5"),
                direct_two!(load, $output, $last, "5" "6" "7" "16" "17" "18" "19" "0" "1" "2" "3" "4"),
                direct_two!(load, $output, $last, "4" "5" "6" "7" "16" "17" "18" "19" "0" "1" "2" "3"),
                direct_two!(load, $output, $last, "3" "4" "5" "6" "7" "16" "17" "18" "19" "0" "1" "2"),
                direct_two!(load, $output, $last, "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "0" "1"),
                direct_two!(load, $output, $last, "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "0")
            ),
            tail: concat!(
                direct_two!(zero, $output, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19"),
                direct_two!(zero, $output, $last, "19" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18"),
                direct_two!(zero, $output, $last, "18" "19" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17"),
                direct_two!(zero, $output, $last, "17" "18" "19" "0" "1" "2" "3" "4" "5" "6" "7" "16"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v16.16b
                 mov v16.16b, v4.16b
                 mov v4.16b, v27.16b
                 mov v27.16b, v1.16b
                 mov v1.16b, v17.16b
                 mov v17.16b, v5.16b
                 mov v5.16b, v27.16b
                 mov v27.16b, v2.16b
                 mov v2.16b, v18.16b
                 mov v18.16b, v6.16b
                 mov v6.16b, v27.16b
                 mov v27.16b, v3.16b
                 mov v3.16b, v19.16b
                 mov v19.16b, v7.16b
                 mov v7.16b, v27.16b\n"
            ),
            begin: "ldp q27, q28, [x6, #0]
            uzp2 v27.4s, v27.4s, v28.4s
            bic v24.16b, v24.16b, v27.16b
            ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v18.16b, v28.16b, v27.16b
            bit v19.16b, v29.16b, v27.16b
            bit v0.16b, v30.16b, v27.16b
            bit v1.16b, v31.16b, v27.16b
            ldr q27, [x6], #16
            bit v4.16b, v28.16b, v27.16b
            bit v5.16b, v29.16b, v27.16b
            bit v6.16b, v30.16b, v27.16b
            bit v7.16b, v31.16b, v27.16b",
            end: "stp q0, q6, [x5], #32
            stp q1, q7, [x5], #32
            str q24, [x5], #16"
        );
    };
}

/// The sections of direct form I in three vectors, three samples apart.
macro_rules! direct_three_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v4.2d, #0
            movi v5.2d, #0
            movi v6.2d, #0
            movi v7.2d, #0
            movi v16.2d, #0
            movi v17.2d, #0
            movi v18.2d, #0
            movi v19.2d, #0
            movi v20.2d, #0
            movi v21.2d, #0
            movi v22.2d, #0
            movi v24.2d, #0
            movi v25.2d, #0
            ldr q26, [x0, #80]",
            head: concat!(
                direct_three!(load, nothing, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22"),
                direct_three!(load, nothing, $last, "22" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21"),
                direct_three!(load, nothing, $last, "21" "22" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v20.16b
                 mov v20.16b, v17.16b
                 mov v17.16b, v6.16b
                 mov v6.16b, v3.16b
                 mov v3.16b, v27.16b
                 mov v27.16b, v1.16b
                 mov v1.16b, v21.16b
                 mov v21.16b, v18.16b
                 mov v18.16b, v7.16b
                 mov v7.16b, v4.16b
                 mov v4.16b, v27.16b
                 mov v27.16b, v2.16b
                 mov v2.16b, v22.16b
                 mov v22.16b, v19.16b
                 mov v19.16b, v16.16b
                 mov v16.16b, v5.16b
                 mov v5.16b, v27.16b\n"
            ),
            one: concat!(
                direct_three!(load, $output, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v22.16b
                 mov v22.16b, v21.16b
                 mov v21.16b, v20.16b
                 mov v20.16b, v19.16b
                 mov v19.16b, v18.16b
                 mov v18.16b, v17.16b
                 mov v17.16b, v16.16b
                 mov v16.16b, v7.16b
                 mov v7.16b, v6.16b
                 mov v6.16b, v5.16b
                 mov v5.16b, v4.16b
                 mov v4.16b, v3.16b
                 mov v3.16b, v2.16b
                 mov v2.16b, v1.16b
                 mov v1.16b, v27.16b\n"
            ),
            round: concat!(
                direct_three!(load, $output, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22"),
                direct_three!(load, $output, $last, "22" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21"),
                direct_three!(load, $output, $last, "21" "22" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20"),
                direct_three!(load, $output, $last, "20" "21" "22" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19"),
                direct_three!(load, $output, $last, "19" "20" "21" "22" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18"),
                direct_three!(load, $output, $last, "18" "19" "20" "21" "22" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17"),
                direct_three!(load, $output, $last, "17" "18" "19" "20" "21" "22" "0" "1" "2" "3" "4" "5" "6" "7" "16"),
                direct_three!(load, $output, $last, "16" "17" "18" "19" "20" "21" "22" "0" "1" "2" "3" "4" "5" "6" "7"),
                direct_three!(load, $output, $last, "7" "16" "17" "18" "19" "20" "21" "22" "0" "1" "2" "3" "4" "5" "6"),
                direct_three!(load, $output, $last, "6" "7" "16" "17" "18" "19" "20" "21" "22" "0" "1" "2" "3" "4" "5"),
                direct_three!(load, $output, $last, "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "0" "1" "2" "3" "4"),
                direct_three!(load, $output, $last, "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "0" "1" "2" "3"),
                direct_three!(load, $output, $last, "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "0" "1" "2"),
                direct_three!(load, $output, $last, "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "0" "1"),
                direct_three!(load, $output, $last, "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "0")
            ),
            tail: concat!(
                direct_three!(zero, $output, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22"),
                direct_three!(zero, $output, $last, "22" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21"),
                direct_three!(zero, $output, $last, "21" "22" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v20.16b
                 mov v20.16b, v17.16b
                 mov v17.16b, v6.16b
                 mov v6.16b, v3.16b
                 mov v3.16b, v27.16b
                 mov v27.16b, v1.16b
                 mov v1.16b, v21.16b
                 mov v21.16b, v18.16b
                 mov v18.16b, v7.16b
                 mov v7.16b, v4.16b
                 mov v4.16b, v27.16b
                 mov v27.16b, v2.16b
                 mov v2.16b, v22.16b
                 mov v22.16b, v19.16b
                 mov v19.16b, v16.16b
                 mov v16.16b, v5.16b
                 mov v5.16b, v27.16b\n"
            ),
            begin: "ldp q27, q28, [x6, #0]
            uzp2 v27.4s, v27.4s, v28.4s
            bic v24.16b, v24.16b, v27.16b
            ldr q27, [x6, #32]
            uzp2 v27.4s, v27.4s, v27.4s
            bic v25.16b, v25.16b, v27.16b
            ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v21.16b, v28.16b, v27.16b
            bit v22.16b, v29.16b, v27.16b
            bit v0.16b, v30.16b, v27.16b
            bit v1.16b, v31.16b, v27.16b
            ldr q27, [x6], #16
            bit v3.16b, v28.16b, v27.16b
            bit v4.16b, v29.16b, v27.16b
            bit v5.16b, v30.16b, v27.16b
            bit v6.16b, v31.16b, v27.16b
            ldr q27, [x6], #16
            bit v16.16b, v28.16b, v27.16b
            bit v17.16b, v29.16b, v27.16b
            bit v18.16b, v30.16b, v27.16b
            bit v19.16b, v31.16b, v27.16b",
            end: "stp q0, q5, [x5], #32
            str q18, [x5], #16
            stp q1, q6, [x5], #32
            str q19, [x5], #16
            stp q24, q25, [x5], #32"
        );
    };
}

/// The sections of direct form I in four vectors, two samples apart.
macro_rules! direct_four_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v4.2d, #0
            movi v5.2d, #0
            movi v6.2d, #0
            movi v7.2d, #0
            movi v16.2d, #0
            movi v17.2d, #0
            movi v18.2d, #0
            movi v19.2d, #0
            movi v20.2d, #0
            movi v21.2d, #0
            movi v22.2d, #0
            movi v23.2d, #0
            movi v24.2d, #0
            movi v25.2d, #0
            ldr q26, [x0, #80]",
            head: concat!(
                direct_four!(load, nothing, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "23"),
                direct_four!(load, nothing, $last, "23" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v22.16b
                 mov v22.16b, v20.16b
                 mov v20.16b, v18.16b
                 mov v18.16b, v16.16b
                 mov v16.16b, v6.16b
                 mov v6.16b, v4.16b
                 mov v4.16b, v2.16b
                 mov v2.16b, v27.16b
                 mov v27.16b, v1.16b
                 mov v1.16b, v23.16b
                 mov v23.16b, v21.16b
                 mov v21.16b, v19.16b
                 mov v19.16b, v17.16b
                 mov v17.16b, v7.16b
                 mov v7.16b, v5.16b
                 mov v5.16b, v3.16b
                 mov v3.16b, v27.16b\n"
            ),
            one: concat!(
                direct_four!(load, $output, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "23"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v23.16b
                 mov v23.16b, v22.16b
                 mov v22.16b, v21.16b
                 mov v21.16b, v20.16b
                 mov v20.16b, v19.16b
                 mov v19.16b, v18.16b
                 mov v18.16b, v17.16b
                 mov v17.16b, v16.16b
                 mov v16.16b, v7.16b
                 mov v7.16b, v6.16b
                 mov v6.16b, v5.16b
                 mov v5.16b, v4.16b
                 mov v4.16b, v3.16b
                 mov v3.16b, v2.16b
                 mov v2.16b, v1.16b
                 mov v1.16b, v27.16b\n"
            ),
            round: concat!(
                direct_four!(load, $output, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "23"),
                direct_four!(load, $output, $last, "23" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22"),
                direct_four!(load, $output, $last, "22" "23" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21"),
                direct_four!(load, $output, $last, "21" "22" "23" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20"),
                direct_four!(load, $output, $last, "20" "21" "22" "23" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19"),
                direct_four!(load, $output, $last, "19" "20" "21" "22" "23" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18"),
                direct_four!(load, $output, $last, "18" "19" "20" "21" "22" "23" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17"),
                direct_four!(load, $output, $last, "17" "18" "19" "20" "21" "22" "23" "0" "1" "2" "3" "4" "5" "6" "7" "16"),
                direct_four!(load, $output, $last, "16" "17" "18" "19" "20" "21" "22" "23" "0" "1" "2" "3" "4" "5" "6" "7"),
                direct_four!(load, $output, $last, "7" "16" "17" "18" "19" "20" "21" "22" "23" "0" "1" "2" "3" "4" "5" "6"),
                direct_four!(load, $output, $last, "6" "7" "16" "17" "18" "19" "20" "21" "22" "23" "0" "1" "2" "3" "4" "5"),
                direct_four!(load, $output, $last, "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "23" "0" "1" "2" "3" "4"),
                direct_four!(load, $output, $last, "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "23" "0" "1" "2" "3"),
                direct_four!(load, $output, $last, "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "23" "0" "1" "2"),
                direct_four!(load, $output, $last, "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "23" "0" "1"),
                direct_four!(load, $output, $last, "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "23" "0")
            ),
            tail: concat!(
                direct_four!(zero, $output, $last, "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22" "23"),
                direct_four!(zero, $output, $last, "23" "0" "1" "2" "3" "4" "5" "6" "7" "16" "17" "18" "19" "20" "21" "22"),
                "mov v27.16b, v0.16b
                 mov v0.16b, v22.16b
                 mov v22.16b, v20.16b
                 mov v20.16b, v18.16b
                 mov v18.16b, v16.16b
                 mov v16.16b, v6.16b
                 mov v6.16b, v4.16b
                 mov v4.16b, v2.16b
                 mov v2.16b, v27.16b
                 mov v27.16b, v1.16b
                 mov v1.16b, v23.16b
                 mov v23.16b, v21.16b
                 mov v21.16b, v19.16b
                 mov v19.16b, v17.16b
                 mov v17.16b, v7.16b
                 mov v7.16b, v5.16b
                 mov v5.16b, v3.16b
                 mov v3.16b, v27.16b\n"
            ),
            begin: "ldp q27, q28, [x6, #0]
            uzp2 v27.4s, v27.4s, v28.4s
            bic v24.16b, v24.16b, v27.16b
            ldp q27, q28, [x6, #32]
            uzp2 v27.4s, v27.4s, v28.4s
            bic v25.16b, v25.16b, v27.16b
            ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v22.16b, v28.16b, v27.16b
            bit v23.16b, v29.16b, v27.16b
            bit v0.16b, v30.16b, v27.16b
            bit v1.16b, v31.16b, v27.16b
            ldr q27, [x6], #16
            bit v2.16b, v28.16b, v27.16b
            bit v3.16b, v29.16b, v27.16b
            bit v4.16b, v30.16b, v27.16b
            bit v5.16b, v31.16b, v27.16b
            ldr q27, [x6], #16
            bit v6.16b, v28.16b, v27.16b
            bit v7.16b, v29.16b, v27.16b
            bit v16.16b, v30.16b, v27.16b
            bit v17.16b, v31.16b, v27.16b
            ldr q27, [x6], #16
            bit v18.16b, v28.16b, v27.16b
            bit v19.16b, v29.16b, v27.16b
            bit v20.16b, v30.16b, v27.16b
            bit v21.16b, v31.16b, v27.16b",
            end: "stp q0, q4, [x5], #32
            stp q16, q20, [x5], #32
            stp q1, q5, [x5], #32
            stp q17, q21, [x5], #32
            stp q24, q25, [x5], #32"
        );
    };
}

/// The sections of the transposed direct form II in one vector, two samples apart.
macro_rules! transposed_one_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v20.2d, #0
            ldr q24, [x0, #80]",
            head: concat!(
                transposed_one!(load, nothing, $last, "0" "1" "2" "3"),
                transposed_one!(load, nothing, $last, "1" "3" "0" "2"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v3.16b
                 mov v3.16b, v26.16b
                 mov v26.16b, v1.16b
                 mov v1.16b, v2.16b
                 mov v2.16b, v26.16b\n"
            ),
            one: concat!(
                transposed_one!(load, $output, $last, "0" "1" "2" "3"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v1.16b
                 mov v1.16b, v3.16b
                 mov v3.16b, v2.16b
                 mov v2.16b, v26.16b\n"
            ),
            round: concat!(
                transposed_one!(load, $output, $last, "0" "1" "2" "3"),
                transposed_one!(load, $output, $last, "1" "3" "0" "2"),
                transposed_one!(load, $output, $last, "3" "2" "1" "0"),
                transposed_one!(load, $output, $last, "2" "0" "3" "1")
            ),
            tail: concat!(
                transposed_one!(zero, $output, $last, "0" "1" "2" "3"),
                transposed_one!(zero, $output, $last, "1" "3" "0" "2"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v3.16b
                 mov v3.16b, v26.16b
                 mov v26.16b, v1.16b
                 mov v1.16b, v2.16b
                 mov v2.16b, v26.16b\n"
            ),
            begin: "ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v0.16b, v28.16b, v27.16b
            bit v1.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v20.16b, v20.16b, v27.16b",
            end: "str q0, [x5], #16
            str q1, [x5], #16
            str q20, [x5], #16"
        );
    };
}

/// The sections of the transposed direct form II in two vectors, two samples apart.
macro_rules! transposed_two_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v4.2d, #0
            movi v5.2d, #0
            movi v6.2d, #0
            movi v7.2d, #0
            movi v20.2d, #0
            movi v21.2d, #0
            ldr q24, [x0, #80]",
            head: concat!(
                transposed_two!(load, nothing, $last, "0" "1" "2" "3", "4" "5" "6" "7"),
                transposed_two!(load, nothing, $last, "1" "3" "0" "2", "5" "7" "4" "6"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v3.16b
                 mov v3.16b, v26.16b
                 mov v26.16b, v1.16b
                 mov v1.16b, v2.16b
                 mov v2.16b, v26.16b
                 mov v26.16b, v4.16b
                 mov v4.16b, v7.16b
                 mov v7.16b, v26.16b
                 mov v26.16b, v5.16b
                 mov v5.16b, v6.16b
                 mov v6.16b, v26.16b\n"
            ),
            one: concat!(
                transposed_two!(load, $output, $last, "0" "1" "2" "3", "4" "5" "6" "7"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v1.16b
                 mov v1.16b, v3.16b
                 mov v3.16b, v2.16b
                 mov v2.16b, v26.16b
                 mov v26.16b, v4.16b
                 mov v4.16b, v5.16b
                 mov v5.16b, v7.16b
                 mov v7.16b, v6.16b
                 mov v6.16b, v26.16b\n"
            ),
            round: concat!(
                transposed_two!(load, $output, $last, "0" "1" "2" "3", "4" "5" "6" "7"),
                transposed_two!(load, $output, $last, "1" "3" "0" "2", "5" "7" "4" "6"),
                transposed_two!(load, $output, $last, "3" "2" "1" "0", "7" "6" "5" "4"),
                transposed_two!(load, $output, $last, "2" "0" "3" "1", "6" "4" "7" "5")
            ),
            tail: concat!(
                transposed_two!(zero, $output, $last, "0" "1" "2" "3", "4" "5" "6" "7"),
                transposed_two!(zero, $output, $last, "1" "3" "0" "2", "5" "7" "4" "6"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v3.16b
                 mov v3.16b, v26.16b
                 mov v26.16b, v1.16b
                 mov v1.16b, v2.16b
                 mov v2.16b, v26.16b
                 mov v26.16b, v4.16b
                 mov v4.16b, v7.16b
                 mov v7.16b, v26.16b
                 mov v26.16b, v5.16b
                 mov v5.16b, v6.16b
                 mov v6.16b, v26.16b\n"
            ),
            begin: "ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v0.16b, v28.16b, v27.16b
            bit v1.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v20.16b, v20.16b, v27.16b
            ldr q27, [x6], #16
            bit v4.16b, v28.16b, v27.16b
            bit v5.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v21.16b, v21.16b, v27.16b",
            end: "stp q0, q4, [x5], #32
            stp q1, q5, [x5], #32
            stp q20, q21, [x5], #32"
        );
    };
}

/// The sections of the transposed direct form II in three vectors, two samples apart.
macro_rules! transposed_three_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v4.2d, #0
            movi v5.2d, #0
            movi v6.2d, #0
            movi v7.2d, #0
            movi v16.2d, #0
            movi v17.2d, #0
            movi v18.2d, #0
            movi v19.2d, #0
            movi v20.2d, #0
            movi v21.2d, #0
            movi v22.2d, #0
            ldr q24, [x0, #80]",
            head: concat!(
                transposed_three!(load, nothing, $last, "0" "1" "2" "3", "4" "5" "6" "7", "16" "17" "18" "19"),
                transposed_three!(load, nothing, $last, "1" "3" "0" "2", "5" "7" "4" "6", "17" "19" "16" "18"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v3.16b
                 mov v3.16b, v26.16b
                 mov v26.16b, v1.16b
                 mov v1.16b, v2.16b
                 mov v2.16b, v26.16b
                 mov v26.16b, v4.16b
                 mov v4.16b, v7.16b
                 mov v7.16b, v26.16b
                 mov v26.16b, v5.16b
                 mov v5.16b, v6.16b
                 mov v6.16b, v26.16b
                 mov v26.16b, v16.16b
                 mov v16.16b, v19.16b
                 mov v19.16b, v26.16b
                 mov v26.16b, v17.16b
                 mov v17.16b, v18.16b
                 mov v18.16b, v26.16b\n"
            ),
            one: concat!(
                transposed_three!(load, $output, $last, "0" "1" "2" "3", "4" "5" "6" "7", "16" "17" "18" "19"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v1.16b
                 mov v1.16b, v3.16b
                 mov v3.16b, v2.16b
                 mov v2.16b, v26.16b
                 mov v26.16b, v4.16b
                 mov v4.16b, v5.16b
                 mov v5.16b, v7.16b
                 mov v7.16b, v6.16b
                 mov v6.16b, v26.16b
                 mov v26.16b, v16.16b
                 mov v16.16b, v17.16b
                 mov v17.16b, v19.16b
                 mov v19.16b, v18.16b
                 mov v18.16b, v26.16b\n"
            ),
            round: concat!(
                transposed_three!(load, $output, $last, "0" "1" "2" "3", "4" "5" "6" "7", "16" "17" "18" "19"),
                transposed_three!(load, $output, $last, "1" "3" "0" "2", "5" "7" "4" "6", "17" "19" "16" "18"),
                transposed_three!(load, $output, $last, "3" "2" "1" "0", "7" "6" "5" "4", "19" "18" "17" "16"),
                transposed_three!(load, $output, $last, "2" "0" "3" "1", "6" "4" "7" "5", "18" "16" "19" "17")
            ),
            tail: concat!(
                transposed_three!(zero, $output, $last, "0" "1" "2" "3", "4" "5" "6" "7", "16" "17" "18" "19"),
                transposed_three!(zero, $output, $last, "1" "3" "0" "2", "5" "7" "4" "6", "17" "19" "16" "18"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v3.16b
                 mov v3.16b, v26.16b
                 mov v26.16b, v1.16b
                 mov v1.16b, v2.16b
                 mov v2.16b, v26.16b
                 mov v26.16b, v4.16b
                 mov v4.16b, v7.16b
                 mov v7.16b, v26.16b
                 mov v26.16b, v5.16b
                 mov v5.16b, v6.16b
                 mov v6.16b, v26.16b
                 mov v26.16b, v16.16b
                 mov v16.16b, v19.16b
                 mov v19.16b, v26.16b
                 mov v26.16b, v17.16b
                 mov v17.16b, v18.16b
                 mov v18.16b, v26.16b\n"
            ),
            begin: "ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v0.16b, v28.16b, v27.16b
            bit v1.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v20.16b, v20.16b, v27.16b
            ldr q27, [x6], #16
            bit v4.16b, v28.16b, v27.16b
            bit v5.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v21.16b, v21.16b, v27.16b
            ldr q27, [x6], #16
            bit v16.16b, v28.16b, v27.16b
            bit v17.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v22.16b, v22.16b, v27.16b",
            end: "stp q0, q4, [x5], #32
            str q16, [x5], #16
            stp q1, q5, [x5], #32
            str q17, [x5], #16
            stp q20, q21, [x5], #32
            str q22, [x5], #16"
        );
    };
}

/// The sections of the transposed direct form II in four vectors, one sample apart.
macro_rules! transposed_four_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v4.2d, #0
            movi v5.2d, #0
            movi v6.2d, #0
            movi v7.2d, #0
            movi v16.2d, #0
            movi v17.2d, #0
            movi v18.2d, #0
            movi v19.2d, #0
            movi v20.2d, #0
            movi v21.2d, #0
            movi v22.2d, #0
            movi v23.2d, #0
            ldr q24, [x0, #80]",
            head: concat!(
                transposed_four!(load, nothing, $last, "0" "1" "2", "3" "4" "5", "6" "7" "16", "17" "18" "19"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v1.16b
                 mov v1.16b, v2.16b
                 mov v2.16b, v26.16b
                 mov v26.16b, v3.16b
                 mov v3.16b, v4.16b
                 mov v4.16b, v5.16b
                 mov v5.16b, v26.16b
                 mov v26.16b, v6.16b
                 mov v6.16b, v7.16b
                 mov v7.16b, v16.16b
                 mov v16.16b, v26.16b
                 mov v26.16b, v17.16b
                 mov v17.16b, v18.16b
                 mov v18.16b, v19.16b
                 mov v19.16b, v26.16b\n"
            ),
            one: concat!(
                transposed_four!(load, $output, $last, "0" "1" "2", "3" "4" "5", "6" "7" "16", "17" "18" "19"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v1.16b
                 mov v1.16b, v2.16b
                 mov v2.16b, v26.16b
                 mov v26.16b, v3.16b
                 mov v3.16b, v4.16b
                 mov v4.16b, v5.16b
                 mov v5.16b, v26.16b
                 mov v26.16b, v6.16b
                 mov v6.16b, v7.16b
                 mov v7.16b, v16.16b
                 mov v16.16b, v26.16b
                 mov v26.16b, v17.16b
                 mov v17.16b, v18.16b
                 mov v18.16b, v19.16b
                 mov v19.16b, v26.16b\n"
            ),
            round: concat!(
                transposed_four!(load, $output, $last, "0" "1" "2", "3" "4" "5", "6" "7" "16", "17" "18" "19"),
                transposed_four!(load, $output, $last, "1" "2" "0", "4" "5" "3", "7" "16" "6", "18" "19" "17"),
                transposed_four!(load, $output, $last, "2" "0" "1", "5" "3" "4", "16" "6" "7", "19" "17" "18")
            ),
            tail: concat!(
                transposed_four!(zero, $output, $last, "0" "1" "2", "3" "4" "5", "6" "7" "16", "17" "18" "19"),
                "mov v26.16b, v0.16b
                 mov v0.16b, v1.16b
                 mov v1.16b, v2.16b
                 mov v2.16b, v26.16b
                 mov v26.16b, v3.16b
                 mov v3.16b, v4.16b
                 mov v4.16b, v5.16b
                 mov v5.16b, v26.16b
                 mov v26.16b, v6.16b
                 mov v6.16b, v7.16b
                 mov v7.16b, v16.16b
                 mov v16.16b, v26.16b
                 mov v26.16b, v17.16b
                 mov v17.16b, v18.16b
                 mov v18.16b, v19.16b
                 mov v19.16b, v26.16b\n"
            ),
            begin: "ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v0.16b, v28.16b, v27.16b
            bit v1.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v20.16b, v20.16b, v27.16b
            ldr q27, [x6], #16
            bit v3.16b, v28.16b, v27.16b
            bit v4.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v21.16b, v21.16b, v27.16b
            ldr q27, [x6], #16
            bit v6.16b, v28.16b, v27.16b
            bit v7.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v22.16b, v22.16b, v27.16b
            ldr q27, [x6], #16
            bit v17.16b, v28.16b, v27.16b
            bit v18.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v23.16b, v23.16b, v27.16b",
            end: "stp q0, q3, [x5], #32
            stp q6, q17, [x5], #32
            stp q1, q4, [x5], #32
            stp q7, q18, [x5], #32
            stp q20, q21, [x5], #32
            stp q22, q23, [x5], #32"
        );
    };
}

/// The state-variable sections in one vector, two samples apart.
macro_rules! variable_one_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v16.2d, #0
            movi v17.2d, #0
            movi v22.2d, #0
            ldr q26, [x0, #80]",
            head: concat!(
                variable_one!(load, nothing, $last, "17"),
                variable_one!(load, nothing, $last, "16")
            ),
            one: concat!(
                variable_one!(load, $output, $last, "17"),
                "mov v28.16b, v16.16b
                 mov v16.16b, v17.16b
                 mov v17.16b, v28.16b\n"
            ),
            round: concat!(
                variable_one!(load, $output, $last, "17"),
                variable_one!(load, $output, $last, "16")
            ),
            tail: concat!(
                variable_one!(zero, $output, $last, "17"),
                variable_one!(zero, $output, $last, "16")
            ),
            begin: "ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v0.16b, v28.16b, v27.16b
            bit v1.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v22.16b, v22.16b, v27.16b",
            end: "str q0, [x5], #16
            str q1, [x5], #16
            str q22, [x5], #16"
        );
    };
}

/// The state-variable sections in two vectors, two samples apart.
macro_rules! variable_two_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v16.2d, #0
            movi v17.2d, #0
            movi v18.2d, #0
            movi v19.2d, #0
            movi v22.2d, #0
            movi v23.2d, #0
            ldr q26, [x0, #80]",
            head: concat!(
                variable_two!(load, nothing, $last, "17" "19"),
                variable_two!(load, nothing, $last, "16" "18")
            ),
            one: concat!(
                variable_two!(load, $output, $last, "17" "19"),
                "mov v28.16b, v16.16b
                 mov v16.16b, v17.16b
                 mov v17.16b, v28.16b
                 mov v28.16b, v18.16b
                 mov v18.16b, v19.16b
                 mov v19.16b, v28.16b\n"
            ),
            round: concat!(
                variable_two!(load, $output, $last, "17" "19"),
                variable_two!(load, $output, $last, "16" "18")
            ),
            tail: concat!(
                variable_two!(zero, $output, $last, "17" "19"),
                variable_two!(zero, $output, $last, "16" "18")
            ),
            begin: "ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v0.16b, v28.16b, v27.16b
            bit v1.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v22.16b, v22.16b, v27.16b
            ldr q27, [x6], #16
            bit v2.16b, v28.16b, v27.16b
            bit v3.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v23.16b, v23.16b, v27.16b",
            end: "stp q0, q2, [x5], #32
            stp q1, q3, [x5], #32
            stp q22, q23, [x5], #32"
        );
    };
}

/// The state-variable sections in three vectors, two samples apart.
macro_rules! variable_three_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v4.2d, #0
            movi v5.2d, #0
            movi v16.2d, #0
            movi v17.2d, #0
            movi v18.2d, #0
            movi v19.2d, #0
            movi v20.2d, #0
            movi v21.2d, #0
            movi v22.2d, #0
            movi v23.2d, #0
            movi v24.2d, #0
            ldr q26, [x0, #80]",
            head: concat!(
                variable_three!(load, nothing, $last, "17" "19" "21"),
                variable_three!(load, nothing, $last, "16" "18" "20")
            ),
            one: concat!(
                variable_three!(load, $output, $last, "17" "19" "21"),
                "mov v28.16b, v16.16b
                 mov v16.16b, v17.16b
                 mov v17.16b, v28.16b
                 mov v28.16b, v18.16b
                 mov v18.16b, v19.16b
                 mov v19.16b, v28.16b
                 mov v28.16b, v20.16b
                 mov v20.16b, v21.16b
                 mov v21.16b, v28.16b\n"
            ),
            round: concat!(
                variable_three!(load, $output, $last, "17" "19" "21"),
                variable_three!(load, $output, $last, "16" "18" "20")
            ),
            tail: concat!(
                variable_three!(zero, $output, $last, "17" "19" "21"),
                variable_three!(zero, $output, $last, "16" "18" "20")
            ),
            begin: "ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v0.16b, v28.16b, v27.16b
            bit v1.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v22.16b, v22.16b, v27.16b
            ldr q27, [x6], #16
            bit v2.16b, v28.16b, v27.16b
            bit v3.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v23.16b, v23.16b, v27.16b
            ldr q27, [x6], #16
            bit v4.16b, v28.16b, v27.16b
            bit v5.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v24.16b, v24.16b, v27.16b",
            end: "stp q0, q2, [x5], #32
            str q4, [x5], #16
            stp q1, q3, [x5], #32
            str q5, [x5], #16
            stp q22, q23, [x5], #32
            str q24, [x5], #16"
        );
    };
}

/// The state-variable sections in four vectors, one sample apart.
macro_rules! variable_four_kernel {
    ($name:ident, $output:ident, $last:ident) => {
        side_by_side!(
            $name,
            clear: "movi v0.2d, #0
            movi v1.2d, #0
            movi v2.2d, #0
            movi v3.2d, #0
            movi v4.2d, #0
            movi v5.2d, #0
            movi v6.2d, #0
            movi v7.2d, #0
            movi v16.2d, #0
            movi v17.2d, #0
            movi v18.2d, #0
            movi v19.2d, #0
            movi v22.2d, #0
            movi v23.2d, #0
            movi v24.2d, #0
            movi v25.2d, #0
            ldr q26, [x0, #80]",
            head: concat!(
                variable_four!(load, nothing, $last, "16" "17" "18" "19")
            ),
            one: concat!(
                variable_four!(load, $output, $last, "16" "17" "18" "19")
            ),
            round: concat!(
                variable_four!(load, $output, $last, "16" "17" "18" "19")
            ),
            tail: concat!(
                variable_four!(zero, $output, $last, "16" "17" "18" "19")
            ),
            begin: "ld4r {{v28.2d, v29.2d, v30.2d, v31.2d}}, [x4], #32
            ldr q27, [x6], #16
            bit v0.16b, v28.16b, v27.16b
            bit v1.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v22.16b, v22.16b, v27.16b
            ldr q27, [x6], #16
            bit v2.16b, v28.16b, v27.16b
            bit v3.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v23.16b, v23.16b, v27.16b
            ldr q27, [x6], #16
            bit v4.16b, v28.16b, v27.16b
            bit v5.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v24.16b, v24.16b, v27.16b
            ldr q27, [x6], #16
            bit v6.16b, v28.16b, v27.16b
            bit v7.16b, v29.16b, v27.16b
            uzp2 v27.4s, v27.4s, v27.4s
            bic v25.16b, v25.16b, v27.16b",
            end: "stp q0, q2, [x5], #32
            stp q4, q6, [x5], #32
            stp q1, q3, [x5], #32
            stp q5, q7, [x5], #32
            stp q22, q23, [x5], #32
            stp q24, q25, [x5], #32"
        );
    };
}

direct_one_kernel!(direct_1, low, last);
direct_one_kernel!(direct_2, high, last);
direct_two_kernel!(direct_3, high, before_last);
direct_two_kernel!(direct_4, high, last);
direct_three_kernel!(direct_5, high, before_last);
direct_three_kernel!(direct_6, high, last);
direct_four_kernel!(direct_7, high, before_last);
direct_four_kernel!(direct_8, high, last);
transposed_one_kernel!(transposed_1, low, last);
transposed_one_kernel!(transposed_2, high, last);
transposed_two_kernel!(transposed_3, high, before_last);
transposed_two_kernel!(transposed_4, high, last);
transposed_three_kernel!(transposed_5, high, before_last);
transposed_three_kernel!(transposed_6, high, last);
transposed_four_kernel!(transposed_7, high, before_last);
transposed_four_kernel!(transposed_8, high, last);
variable_one_kernel!(variable_1, low, last);
variable_one_kernel!(variable_2, high, last);
variable_two_kernel!(variable_3, high, before_last);
variable_two_kernel!(variable_4, high, last);
variable_three_kernel!(variable_5, high, before_last);
variable_three_kernel!(variable_6, high, last);
variable_four_kernel!(variable_7, high, before_last);
variable_four_kernel!(variable_8, high, last);
