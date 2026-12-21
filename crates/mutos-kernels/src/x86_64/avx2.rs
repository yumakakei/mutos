// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for x86-64-v3, on vectors of 256 bits, or of 128 where a part has no more than two lanes.

use core::arch::naked_asm;

use super::cascade::{self, Rows};
use super::side_by_side::side_by_side;
use super::{Kernel, paths, several as signals, windowed};
use crate::iir::Structure;

/// One windowed halfband kernel, of the vectors of outputs in `$v`, `$inputs` bytes from the inputs of
/// one of them to those of the next. Each input goes to every lane of a vector at once, times a row
/// of taps, a lane's each the one with which its output takes that input: no vector of inputs is
/// read, which would lie across two cache lines more often than not, and the sums stay in
/// registers. The first three rows and the last three are not every lane's: the masks give the
/// other lanes an input of 0, whose product with the row's −1 there, a zero of negative sign,
/// changes no sum.
///
/// rsi the rows, rdx the inputs, rcx the middle ones, r8 the outputs, r9 the rows of every lane, r10 the
/// masks; ymm0 up the sums, ymm12 a row, ymm13 a mask, ymm14 an input.
macro_rules! windowed {
    ($name:ident, $v:literal, $inputs:literal, $finish:literal) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const windowed::Call) {
            naked_asm!(
                "mov rsi, [rdi]",
                "mov rdx, [rdi + 8]",
                "mov rcx, [rdi + 16]",
                "mov r8, [rdi + 24]",
                "mov r9, [rdi + 32]",
                "mov r10, [rdi + 40]",
                concat!(".irp v, ", $v),
                "vxorpd ymm\\v, ymm\\v, ymm\\v",
                ".endr",
                "mov eax, 3",
                "2:",
                "vmovupd ymm12, [rsi]",
                "vmovupd ymm13, [r10]",
                concat!(".irp v, ", $v),
                concat!("vbroadcastsd ymm14, [rdx + ", $inputs, "*\\v]"),
                "vandpd ymm14, ymm14, ymm13",
                "vfmadd231pd ymm\\v, ymm12, ymm14",
                ".endr",
                "add rsi, 32",
                concat!("add rdx, ", $inputs, "/4"),
                "add r10, 32",
                "dec eax",
                "jnz 2b",
                ".p2align 5",
                "3:",
                "vmovupd ymm12, [rsi]",
                concat!(".irp v, ", $v),
                concat!("vbroadcastsd ymm14, [rdx + ", $inputs, "*\\v]"),
                "vfmadd231pd ymm\\v, ymm12, ymm14",
                ".endr",
                "add rsi, 32",
                concat!("add rdx, ", $inputs, "/4"),
                "dec r9",
                "jnz 3b",
                "mov eax, 3",
                "4:",
                "vmovupd ymm12, [rsi]",
                "vmovupd ymm13, [r10]",
                concat!(".irp v, ", $v),
                concat!("vbroadcastsd ymm14, [rdx + ", $inputs, "*\\v]"),
                "vandpd ymm14, ymm14, ymm13",
                "vfmadd231pd ymm\\v, ymm12, ymm14",
                ".endr",
                "add rsi, 32",
                concat!("add rdx, ", $inputs, "/4"),
                "add r10, 32",
                "dec eax",
                "jnz 4b",
                "vbroadcastsd ymm15, [rdi + 48]",
                concat!(".irp v, ", $v),
                $finish,
                ".endr",
                "vzeroupper",
                "ret",
            )
        }
    };
}

/// The kernels of each count of vectors in `$v`: `$down`, whose outputs take every second input from one
/// to the next, and at last the middle input, among the others in turn, times ymm15; and `$up`, whose
/// outputs, doubled, alternate with the middle inputs.
macro_rules! windowed_both {
    ($($down:ident $up:ident $v:literal),+) => {
        $(
            windowed!(
                $down,
                $v,
                "64",
                "vmovupd ymm12, [rcx + 64*\\v]
                 vunpcklpd ymm12, ymm12, [rcx + 64*\\v + 32]
                 vpermpd ymm12, ymm12, 0xd8
                 vfmadd231pd ymm\\v, ymm15, ymm12
                 vmovupd [r8 + 32*\\v], ymm\\v"
            );
            windowed!(
                $up,
                $v,
                "32",
                "vaddpd ymm\\v, ymm\\v, ymm\\v
                 vmovupd ymm12, [rcx + 32*\\v]
                 vunpcklpd ymm13, ymm\\v, ymm12
                 vunpckhpd ymm12, ymm\\v, ymm12
                 vperm2f128 ymm14, ymm13, ymm12, 0x20
                 vperm2f128 ymm13, ymm13, ymm12, 0x31
                 vmovupd [r8 + 64*\\v], ymm14
                 vmovupd [r8 + 64*\\v + 32], ymm13"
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
    lanes: 4,
    down: DOWN,
    up: UP,
    others: &TAKEN,
};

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

// Twelve sums take the two fused operations that a processor starts in a cycle for longer than one of
// them takes, and leave the registers for the row and the input.
windowed_both! {
    down_1 up_1 "0",
    down_2 up_2 "0, 1",
    down_3 up_3 "0, 1, 2",
    down_4 up_4 "0, 1, 2, 3",
    down_5 up_5 "0, 1, 2, 3, 4",
    down_6 up_6 "0, 1, 2, 3, 4, 5",
    down_7 up_7 "0, 1, 2, 3, 4, 5, 6",
    down_8 up_8 "0, 1, 2, 3, 4, 5, 6, 7",
    down_9 up_9 "0, 1, 2, 3, 4, 5, 6, 7, 8",
    down_10 up_10 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9",
    down_11 up_11 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10",
    down_12 up_12 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11"
}

/// A level's two fused steps, y = (x₁ + ax) − ay₁, the output in the place of x1.
macro_rules! level {
    ($x:literal, $x1:literal, $y1:literal, $a:literal) => {
        concat!(
            "vfmadd231pd xmm",
            $x1,
            ", xmm",
            $x,
            ", [rdx + ",
            $a,
            "]\n",
            "vfnmadd231pd xmm",
            $x1,
            ", xmm",
            $y1,
            ", [rdx + ",
            $a,
            "]\n",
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
        concat!("vblendpd xmm", $y, ", xmm", $y, ", xmm", $x, ", 1\n")
    };
}
macro_rules! not_second {
    ($y:literal, $x:literal) => {
        concat!("vblendpd xmm", $y, ", xmm", $y, ", xmm", $x, ", 2\n")
    };
}

/// One pair, `$at` bytes from the first, through one to six levels in place. The registers in their roles are the
/// pair before, which is the first level's x₁, then each level's last output, which is the next one's x₁,
/// and one that is free and takes the pair. Each has the next role after the step, as a level's output
/// comes in the place of its x1. What tells of the outputs of one or two levels fills half a vector, whose
/// other half stays 0 and tells of nothing.
macro_rules! pair {
    ($lone:ident, $at:literal, $p:literal $y1:literal $f:literal) => {
        concat!(
            "vmovupd xmm",
            $f,
            ", [rsi + ",
            $at,
            "]\n",
            level!($f, $p, $y1, "0"),
            $lone!($p, $f),
            "vshufps xmm8, xmm",
            $p,
            ", xmm",
            $p,
            ", 0xDD\n",
            "vpaddd xmm8, xmm8, xmm14\nvpor ymm15, ymm15, ymm8\n",
            "vmovupd [rsi + ",
            $at,
            "], xmm",
            $p,
            "\n",
        )
    };
    ($lone:ident, $at:literal, $p:literal $y1:literal $y2:literal $f:literal) => {
        concat!(
            "vmovupd xmm",
            $f,
            ", [rsi + ",
            $at,
            "]\n",
            level!($f, $p, $y1, "0"),
            level!($p, $y1, $y2, "16"),
            $lone!($y1, $p),
            "vshufps xmm8, xmm",
            $p,
            ", xmm",
            $y1,
            ", 0xDD\n",
            "vpaddd xmm8, xmm8, xmm14\nvpor ymm15, ymm15, ymm8\n",
            "vmovupd [rsi + ",
            $at,
            "], xmm",
            $y1,
            "\n",
        )
    };
    ($lone:ident, $at:literal, $p:literal $y1:literal $y2:literal $y3:literal $f:literal) => {
        concat!(
            "vmovupd xmm",
            $f,
            ", [rsi + ",
            $at,
            "]\n",
            level!($f, $p, $y1, "0"),
            level!($p, $y1, $y2, "16"),
            level!($y1, $y2, $y3, "32"),
            $lone!($y2, $y1),
            "vshufps xmm8, xmm",
            $p,
            ", xmm",
            $y1,
            ", 0xDD\n",
            "vshufps xmm9, xmm",
            $y2,
            ", xmm",
            $y2,
            ", 0xDD\n",
            "vinserti128 ymm8, ymm8, xmm9, 1\nvpaddd ymm8, ymm8, ymm14\nvpor ymm15, ymm15, ymm8\n",
            "vmovupd [rsi + ",
            $at,
            "], xmm",
            $y2,
            "\n",
        )
    };
    ($lone:ident, $at:literal, $p:literal $y1:literal $y2:literal $y3:literal $y4:literal $f:literal) => {
        concat!(
            "vmovupd xmm",
            $f,
            ", [rsi + ",
            $at,
            "]\n",
            level!($f, $p, $y1, "0"),
            level!($p, $y1, $y2, "16"),
            level!($y1, $y2, $y3, "32"),
            level!($y2, $y3, $y4, "48"),
            $lone!($y3, $y2),
            "vshufps xmm8, xmm",
            $p,
            ", xmm",
            $y1,
            ", 0xDD\n",
            "vshufps xmm9, xmm",
            $y2,
            ", xmm",
            $y3,
            ", 0xDD\n",
            "vinserti128 ymm8, ymm8, xmm9, 1\nvpaddd ymm8, ymm8, ymm14\nvpor ymm15, ymm15, ymm8\n",
            "vmovupd [rsi + ",
            $at,
            "], xmm",
            $y3,
            "\n",
        )
    };
    ($lone:ident, $at:literal, $p:literal $y1:literal $y2:literal $y3:literal $y4:literal $y5:literal $f:literal) => {
        concat!(
            "vmovupd xmm",
            $f,
            ", [rsi + ",
            $at,
            "]\n",
            level!($f, $p, $y1, "0"),
            level!($p, $y1, $y2, "16"),
            level!($y1, $y2, $y3, "32"),
            level!($y2, $y3, $y4, "48"),
            level!($y3, $y4, $y5, "64"),
            $lone!($y4, $y3),
            "vshufps xmm8, xmm",
            $p,
            ", xmm",
            $y1,
            ", 0xDD\n",
            "vshufps xmm9, xmm",
            $y2,
            ", xmm",
            $y3,
            ", 0xDD\n",
            "vshufps xmm10, xmm",
            $y4,
            ", xmm",
            $y4,
            ", 0xDD\n",
            "vinserti128 ymm8, ymm8, xmm9, 1\nvpaddd ymm8, ymm8, ymm14\nvpor ymm15, ymm15, ymm8\n",
            "vpaddd xmm10, xmm10, xmm14\nvpor ymm15, ymm15, ymm10\n",
            "vmovupd [rsi + ",
            $at,
            "], xmm",
            $y4,
            "\n",
        )
    };
    ($lone:ident, $at:literal, $p:literal $y1:literal $y2:literal $y3:literal $y4:literal $y5:literal $y6:literal $f:literal) => {
        concat!(
            "vmovupd xmm",
            $f,
            ", [rsi + ",
            $at,
            "]\n",
            level!($f, $p, $y1, "0"),
            level!($p, $y1, $y2, "16"),
            level!($y1, $y2, $y3, "32"),
            level!($y2, $y3, $y4, "48"),
            level!($y3, $y4, $y5, "64"),
            level!($y4, $y5, $y6, "80"),
            $lone!($y5, $y4),
            "vshufps xmm8, xmm",
            $p,
            ", xmm",
            $y1,
            ", 0xDD\n",
            "vshufps xmm9, xmm",
            $y2,
            ", xmm",
            $y3,
            ", 0xDD\n",
            "vshufps xmm10, xmm",
            $y4,
            ", xmm",
            $y5,
            ", 0xDD\n",
            "vinserti128 ymm8, ymm8, xmm9, 1\nvpaddd ymm8, ymm8, ymm14\nvpor ymm15, ymm15, ymm8\n",
            "vpaddd xmm10, xmm10, xmm14\nvpor ymm15, ymm15, ymm10\n",
            "vmovupd [rsi + ",
            $at,
            "], xmm",
            $y5,
            "\n",
        )
    };
}

/// One pass of the two allpass paths of an elliptic halfband over pairs of samples in place, through one to six
/// levels, a level a section of each path, every pair through all of them before the next. The paths are
/// the two lanes of a vector; and as a processor starts a pair while the ones before it are still on
/// their way, a level's own last output is all that the pair waits for.
///
/// The registers take turns in their roles ([`pair`]): `$round` is as many pairs as bring each back to its own,
/// `$bytes` of them, and `$one` a pair and the moves that do. xmm0 up hold the states, which `$load` and
/// `$store` take from memory and back, ymm14 the bias of [`super::super::Small`] and ymm15 what tells of small
/// outputs.
///
/// rsi the pairs, rdx the coefficients, r8 the states, r9 what tells of small outputs, rcx the steps.
macro_rules! paths {
    ($name:ident, $load:literal, $one:expr, $round:expr, $bytes:literal, $store:literal) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const paths::Call) {
            naked_asm!(
                "mov rsi, [rdi]",
                "mov rdx, [rdi + 8]",
                "mov r8, [rdi + 16]",
                "mov r9, [rdi + 24]",
                $load,
                "vmovupd ymm15, [r9]",
                "vmovupd ymm14, [rdi + 48]",
                "mov rcx, [rdi + 32]",
                "test rcx, rcx",
                "jz 3f",
                "2:",
                $one,
                "add rsi, 16",
                "dec rcx",
                "jnz 2b",
                "3:",
                "mov rcx, [rdi + 40]",
                "test rcx, rcx",
                "jz 5f",
                ".p2align 5",
                "4:",
                $round,
                concat!("add rsi, ", $bytes),
                "dec rcx",
                "jnz 4b",
                "5:",
                $store,
                "vmovupd [r9], ymm15",
                "vzeroupper",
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
                "vmovupd xmm0, [r8 + 0]
                 vmovupd xmm1, [r8 + 16]",
                concat!(
                    pair!($lone, "0", "0" "1" "2"),
                    "vmovapd xmm8, xmm2
                     vmovapd xmm2, xmm1
                     vmovapd xmm1, xmm0
                     vmovapd xmm0, xmm8"
                ),
                concat!(
                    pair!($lone, "0", "0" "1" "2"),
                    pair!($lone, "16", "2" "0" "1"),
                    pair!($lone, "32", "1" "2" "0")
                ),
                "48",
                "vmovupd [r8 + 0], xmm0
                 vmovupd [r8 + 16], xmm1"
            );
            paths!(
                $two,
                "vmovupd xmm0, [r8 + 0]
                 vmovupd xmm1, [r8 + 16]
                 vmovupd xmm2, [r8 + 32]",
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3"),
                    "vmovapd xmm8, xmm3
                     vmovapd xmm3, xmm2
                     vmovapd xmm2, xmm1
                     vmovapd xmm1, xmm0
                     vmovapd xmm0, xmm8"
                ),
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3"),
                    pair!($lone, "16", "3" "0" "1" "2"),
                    pair!($lone, "32", "2" "3" "0" "1"),
                    pair!($lone, "48", "1" "2" "3" "0")
                ),
                "64",
                "vmovupd [r8 + 0], xmm0
                 vmovupd [r8 + 16], xmm1
                 vmovupd [r8 + 32], xmm2"
            );
            paths!(
                $three,
                "vmovupd xmm0, [r8 + 0]
                 vmovupd xmm1, [r8 + 16]
                 vmovupd xmm2, [r8 + 32]
                 vmovupd xmm3, [r8 + 48]",
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3" "4"),
                    "vmovapd xmm8, xmm4
                     vmovapd xmm4, xmm3
                     vmovapd xmm3, xmm2
                     vmovapd xmm2, xmm1
                     vmovapd xmm1, xmm0
                     vmovapd xmm0, xmm8"
                ),
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3" "4"),
                    pair!($lone, "16", "4" "0" "1" "2" "3"),
                    pair!($lone, "32", "3" "4" "0" "1" "2"),
                    pair!($lone, "48", "2" "3" "4" "0" "1"),
                    pair!($lone, "64", "1" "2" "3" "4" "0")
                ),
                "80",
                "vmovupd [r8 + 0], xmm0
                 vmovupd [r8 + 16], xmm1
                 vmovupd [r8 + 32], xmm2
                 vmovupd [r8 + 48], xmm3"
            );
            paths!(
                $four,
                "vmovupd xmm0, [r8 + 0]
                 vmovupd xmm1, [r8 + 16]
                 vmovupd xmm2, [r8 + 32]
                 vmovupd xmm3, [r8 + 48]
                 vmovupd xmm4, [r8 + 64]",
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3" "4" "5"),
                    "vmovapd xmm8, xmm5
                     vmovapd xmm5, xmm4
                     vmovapd xmm4, xmm3
                     vmovapd xmm3, xmm2
                     vmovapd xmm2, xmm1
                     vmovapd xmm1, xmm0
                     vmovapd xmm0, xmm8"
                ),
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3" "4" "5"),
                    pair!($lone, "16", "5" "0" "1" "2" "3" "4"),
                    pair!($lone, "32", "4" "5" "0" "1" "2" "3"),
                    pair!($lone, "48", "3" "4" "5" "0" "1" "2"),
                    pair!($lone, "64", "2" "3" "4" "5" "0" "1"),
                    pair!($lone, "80", "1" "2" "3" "4" "5" "0")
                ),
                "96",
                "vmovupd [r8 + 0], xmm0
                 vmovupd [r8 + 16], xmm1
                 vmovupd [r8 + 32], xmm2
                 vmovupd [r8 + 48], xmm3
                 vmovupd [r8 + 64], xmm4"
            );
            paths!(
                $five,
                "vmovupd xmm0, [r8 + 0]
                 vmovupd xmm1, [r8 + 16]
                 vmovupd xmm2, [r8 + 32]
                 vmovupd xmm3, [r8 + 48]
                 vmovupd xmm4, [r8 + 64]
                 vmovupd xmm5, [r8 + 80]",
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3" "4" "5" "6"),
                    "vmovapd xmm8, xmm6
                     vmovapd xmm6, xmm5
                     vmovapd xmm5, xmm4
                     vmovapd xmm4, xmm3
                     vmovapd xmm3, xmm2
                     vmovapd xmm2, xmm1
                     vmovapd xmm1, xmm0
                     vmovapd xmm0, xmm8"
                ),
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3" "4" "5" "6"),
                    pair!($lone, "16", "6" "0" "1" "2" "3" "4" "5"),
                    pair!($lone, "32", "5" "6" "0" "1" "2" "3" "4"),
                    pair!($lone, "48", "4" "5" "6" "0" "1" "2" "3"),
                    pair!($lone, "64", "3" "4" "5" "6" "0" "1" "2"),
                    pair!($lone, "80", "2" "3" "4" "5" "6" "0" "1"),
                    pair!($lone, "96", "1" "2" "3" "4" "5" "6" "0")
                ),
                "112",
                "vmovupd [r8 + 0], xmm0
                 vmovupd [r8 + 16], xmm1
                 vmovupd [r8 + 32], xmm2
                 vmovupd [r8 + 48], xmm3
                 vmovupd [r8 + 64], xmm4
                 vmovupd [r8 + 80], xmm5"
            );
            paths!(
                $six,
                "vmovupd xmm0, [r8 + 0]
                 vmovupd xmm1, [r8 + 16]
                 vmovupd xmm2, [r8 + 32]
                 vmovupd xmm3, [r8 + 48]
                 vmovupd xmm4, [r8 + 64]
                 vmovupd xmm5, [r8 + 80]
                 vmovupd xmm6, [r8 + 96]",
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3" "4" "5" "6" "7"),
                    "vmovapd xmm8, xmm7
                     vmovapd xmm7, xmm6
                     vmovapd xmm6, xmm5
                     vmovapd xmm5, xmm4
                     vmovapd xmm4, xmm3
                     vmovapd xmm3, xmm2
                     vmovapd xmm2, xmm1
                     vmovapd xmm1, xmm0
                     vmovapd xmm0, xmm8"
                ),
                concat!(
                    pair!($lone, "0", "0" "1" "2" "3" "4" "5" "6" "7"),
                    pair!($lone, "16", "7" "0" "1" "2" "3" "4" "5" "6"),
                    pair!($lone, "32", "6" "7" "0" "1" "2" "3" "4" "5"),
                    pair!($lone, "48", "5" "6" "7" "0" "1" "2" "3" "4"),
                    pair!($lone, "64", "4" "5" "6" "7" "0" "1" "2" "3"),
                    pair!($lone, "80", "3" "4" "5" "6" "7" "0" "1" "2"),
                    pair!($lone, "96", "2" "3" "4" "5" "6" "7" "0" "1"),
                    pair!($lone, "112", "1" "2" "3" "4" "5" "6" "7" "0")
                ),
                "128",
                "vmovupd [r8 + 0], xmm0
                 vmovupd [r8 + 16], xmm1
                 vmovupd [r8 + 32], xmm2
                 vmovupd [r8 + 48], xmm3
                 vmovupd [r8 + 64], xmm4
                 vmovupd [r8 + 80], xmm5
                 vmovupd [r8 + 96], xmm6"
            );
        )+

        /// The kernels of the allpass paths, by which path lacks a section in the last level, neither, that of
        /// lane 0 or that of lane 1, and by the levels less 1.
        pub static PATHS: paths::Kernels = [$([$one, $two, $three, $four, $five, $six]),+];
    };
}
paths_each! {
    paths_1 paths_2 paths_3 paths_4 paths_5 paths_6 both,
    paths_1_not_first paths_2_not_first paths_3_not_first paths_4_not_first paths_5_not_first paths_6_not_first not_first,
    paths_1_not_second paths_2_not_second paths_3_not_second paths_4_not_second paths_5_not_second paths_6_not_second
        not_second
}

/// How the sections of this many signals lie in vectors.
const fn several(vectors: usize, signals: usize) -> Rows {
    Rows {
        vectors,
        lanes: 4 / signals,
        signals,
    }
}

/// The kernels of a structure's sections for two signals side by side, two sections a vector, or for four, one
/// section a vector.
pub fn signals(structure: Structure, signals: usize, sections: usize) -> Option<signals::Kernels> {
    // Three vectors are the most that direct form I has registers for: from four sections on, two signals at a time
    // take less time than four.
    if structure == Structure::DirectI && signals == 4 && sections > 3 {
        return None;
    }
    let kernel = |run, vectors, [lag, period, from]: [usize; 3]| {
        Some(signals::Kernel {
            run,
            rows: several(vectors, signals),
            lag,
            period,
            least: false,
            // Where the registers do not go round for a place of each vector's own.
            merged: vectors == if structure == Structure::DirectI { 3 } else { 4 },
            from,
        })
    };
    Some(match (structure, signals) {
        (Structure::DirectI, 2) => [
            kernel(direct_1_of_2, 1, [4, 6, 40]),
            kernel(direct_2_of_2, 1, [4, 6, 12]),
            kernel(direct_3_of_2, 2, [4, 12, 12]),
            kernel(direct_4_of_2, 2, [4, 12, 12]),
            kernel(direct_5_of_2, 3, [2, 12, 12]),
            kernel(direct_6_of_2, 3, [2, 12, 12]),
            None,
            None,
        ],
        (Structure::DirectI, 4) => [
            kernel(direct_1_of_4, 1, [4, 6, 12]),
            kernel(direct_2_of_4, 2, [4, 12, 1]),
            kernel(direct_3_of_4, 3, [2, 12, 1]),
            None,
            None,
            None,
            None,
            None,
        ],
        (Structure::TransposedII, 2) => [
            kernel(transposed_1_of_2, 1, [2, 4, 16]),
            kernel(transposed_2_of_2, 1, [2, 4, 1]),
            kernel(transposed_3_of_2, 2, [2, 4, 1]),
            kernel(transposed_4_of_2, 2, [2, 4, 1]),
            kernel(transposed_5_of_2, 3, [1, 3, 1]),
            kernel(transposed_6_of_2, 3, [1, 3, 1]),
            kernel(transposed_7_of_2, 4, [1, 3, 1]),
            kernel(transposed_8_of_2, 4, [1, 3, 1]),
        ],
        (Structure::TransposedII, 4) => [
            kernel(transposed_1_of_4, 1, [2, 4, 1]),
            kernel(transposed_2_of_4, 2, [2, 4, 1]),
            kernel(transposed_3_of_4, 3, [1, 3, 1]),
            kernel(transposed_4_of_4, 4, [1, 3, 1]),
            None,
            None,
            None,
            None,
        ],
        (Structure::StateVariable, 2) => [
            kernel(variable_1_of_2, 1, [2, 2, 12]),
            kernel(variable_2_of_2, 1, [2, 2, 1]),
            kernel(variable_3_of_2, 2, [2, 2, 1]),
            kernel(variable_4_of_2, 2, [2, 2, 1]),
            kernel(variable_5_of_2, 3, [1, 1, 1]),
            kernel(variable_6_of_2, 3, [1, 1, 1]),
            kernel(variable_7_of_2, 4, [1, 1, 1]),
            kernel(variable_8_of_2, 4, [1, 1, 1]),
        ],
        (Structure::StateVariable, 4) => [
            kernel(variable_1_of_4, 1, [2, 2, 1]),
            kernel(variable_2_of_4, 2, [2, 2, 1]),
            kernel(variable_3_of_4, 3, [1, 1, 1]),
            kernel(variable_4_of_4, 4, [1, 1, 1]),
            None,
            None,
            None,
            None,
        ],
        _ => return None,
    })
}

// The kernels by their sections and signals, each with the outputs of its last section and the vector where this lies.
direct_in_1!(halves_256: direct_1_of_2 low 0 (1), direct_2_of_2 high 0 (1 1));
direct_in_2!(halves_256: direct_3_of_2 high 0 (1 1 1), direct_4_of_2 high 1 (1 1 1 1));
direct_in_3!(halves_256 merged: direct_5_of_2 high 1 (1 1 1 1 1), direct_6_of_2 high 2 (1 1 1 1 1 1));
direct_in_1!(whole_256: direct_1_of_4 all 0 (1));
direct_in_2!(whole_256: direct_2_of_4 all 1 (1 1));
direct_in_3!(whole_256 merged: direct_3_of_4 all 2 (1 1 1));
transposed_in_1!(halves_256: transposed_1_of_2 low 0 (1), transposed_2_of_2 high 0 (1 1));
transposed_in_2!(halves_256: transposed_3_of_2 high 0 (1 1 1), transposed_4_of_2 high 1 (1 1 1 1));
transposed_in_3!(halves_256: transposed_5_of_2 high 1 (1 1 1 1 1), transposed_6_of_2 high 2 (1 1 1 1 1 1));
transposed_in_4!(
    halves_256 merged:
    transposed_7_of_2 high 2 (1 1 1 1 1 1 1),
    transposed_8_of_2 high 3 (1 1 1 1 1 1 1 1)
);
transposed_in_1!(whole_256: transposed_1_of_4 all 0 (1));
transposed_in_2!(whole_256: transposed_2_of_4 all 1 (1 1));
transposed_in_3!(whole_256: transposed_3_of_4 all 2 (1 1 1));
transposed_in_4!(whole_256 merged: transposed_4_of_4 all 3 (1 1 1 1));
variable_in_1!(halves_256: variable_1_of_2 low 0 (1), variable_2_of_2 high 0 (1 1));
variable_in_2!(halves_256: variable_3_of_2 high 0 (1 1 1), variable_4_of_2 high 1 (1 1 1 1));
variable_in_3!(halves_256: variable_5_of_2 high 1 (1 1 1 1 1), variable_6_of_2 high 2 (1 1 1 1 1 1));
variable_in_4!(halves_256 merged: variable_7_of_2 high 2 (1 1 1 1 1 1 1), variable_8_of_2 high 3 (1 1 1 1 1 1 1 1));
variable_in_1!(whole_256: variable_1_of_4 all 0 (1));
variable_in_2!(whole_256: variable_2_of_4 all 1 (1 1));
variable_in_3!(whole_256: variable_3_of_4 all 2 (1 1 1));
variable_in_4!(whole_256 merged: variable_4_of_4 all 3 (1 1 1 1));

/// Up to two sections in half a vector, up to four in one, and up to eight in two.
const TWO: Rows = Rows {
    vectors: 1,
    lanes: 2,
    signals: 1,
};
const FOUR: Rows = Rows {
    vectors: 1,
    lanes: 4,
    signals: 1,
};
const PAIRS: Rows = Rows {
    vectors: 2,
    lanes: 4,
    signals: 1,
};
static TWO_MASKS: [[u64; 2]; 2] = TWO.masks();
static FOUR_MASKS: [[u64; 4]; 4] = FOUR.masks();
static PAIRS_MASKS: [[u64; 8]; 8] = PAIRS.masks();

/// Where a kernel tells of the one state of one vector: its high halves stay in their lanes.
fn alone(_: Rows, place: usize, _: usize) -> (usize, u32) {
    cascade::half(2 * place + 1)
}

/// The kernels of a structure's sections, for one section to eight: in half a vector, whose last section lies in
/// the low lane or in the high one; in one vector; or in two, whose last section lies in the first where they
/// are odd in number and else in the second. One section alone of direct form I or of the state-variable
/// structure takes no less time by a kernel than by the portable form, as its own recursion is all that it
/// waits for.
pub fn cascade(structure: Structure) -> cascade::Kernels {
    let kernel = |run, rows: Rows, [lag, period, kept, from]: [usize; 4], told| cascade::Kernel {
        run,
        rows,
        masks: match rows.width() {
            2 => TWO_MASKS.as_flattened(),
            4 => FOUR_MASKS.as_flattened(),
            _ => PAIRS_MASKS.as_flattened(),
        },
        last: 0,
        lag,
        period,
        told,
        least: false,
        kept,
        from,
    };
    let (one, [two, few, odd, even]) = match structure {
        Structure::DirectI => (
            None,
            [
                kernel(direct_two, TWO, [4, 6, 6, 40], alone),
                kernel(direct, FOUR, [5, 7, 12, 24], alone),
                kernel(direct_odd, PAIRS, [4, 12, 20, 1], cascade::vectors),
                kernel(direct_even, PAIRS, [4, 12, 20, 1], cascade::vectors),
            ],
        ),
        Structure::TransposedII => (
            Some(kernel(transposed_one, TWO, [2, 4, 6, 64], cascade::states)),
            [
                kernel(transposed_two, TWO, [2, 4, 6, 1], cascade::states),
                kernel(transposed, FOUR, [2, 4, 12, 1], cascade::states),
                kernel(transposed_odd, PAIRS, [2, 4, 24, 1], cascade::states),
                kernel(transposed_even, PAIRS, [2, 4, 24, 1], cascade::states),
            ],
        ),
        Structure::StateVariable => (
            None,
            [
                kernel(variable_two, TWO, [2, 2, 6, 24], cascade::states),
                kernel(variable, FOUR, [2, 2, 12, 1], cascade::states),
                kernel(variable_odd, PAIRS, [2, 2, 24, 1], cascade::states),
                kernel(variable_even, PAIRS, [2, 2, 24, 1], cascade::states),
            ],
        ),
    };
    // The two halves of the last section's lane, for a permutation of halves.
    let last = |lane: u64| 0x1_0000_0000 + 0x2_0000_0002 * lane;
    [
        one,
        Some(two),
        Some(cascade::Kernel { last: last(2), ..few }),
        Some(cascade::Kernel { last: last(3), ..few }),
        Some(cascade::Kernel { last: last(2), ..odd }),
        Some(cascade::Kernel { last: last(2), ..even }),
        Some(cascade::Kernel { last: last(3), ..odd }),
        Some(cascade::Kernel { last: last(3), ..even }),
    ]
}

// The parts of the kernels of sections side by side. They take the registers by their numbers, as they take
// turns in their roles; ymm10 holds the inputs of the first vector, ymm11 what is of no more use at once, ymm14
// the permutation that brings the last section's lane to the front, and ymm15 the bias.

/// An input, `$at` bytes from the first, into every lane of ymm10.
macro_rules! load {
    ($at:literal) => {
        concat!("vbroadcastsd ymm10, [rsi + ", $at, "]\n")
    };
}

/// A 0 instead of an input.
macro_rules! zero {
    ($at:literal) => {
        "vxorpd xmm10, xmm10, xmm10\n"
    };
}

/// The last section's output from its vector `$y` to its place, `$at` bytes from the first.
macro_rules! store {
    ($y:expr, $at:literal) => {
        concat!("vpermd ymm11, ymm14, ymm", $y, "\nvmovsd [r11 + ", $at, "], xmm11\n")
    };
}

/// No output is stored, as the last section has not begun.
macro_rules! nothing {
    ($y:expr, $at:literal) => {
        ""
    };
}

/// The inputs of a vector of sections into `$x`: the one in ymm10 for lane 0, and the output in `$y` of the
/// lane below for each other.
macro_rules! shift {
    ($x:literal, $y:literal) => {
        concat!(
            "vinsertf128 ymm10, ymm10, xmm",
            $y,
            ", 1\nvshufpd ymm",
            $x,
            ", ymm10, ymm",
            $y,
            ", 4\n"
        )
    };
}

/// Gathers in `$gathered` what tells of small numbers in `$a` and `$b`.
macro_rules! small {
    ($gathered:literal, $a:literal, $b:literal) => {
        small!($gathered, $a, $b, "ymm15")
    };
    ($gathered:literal, $a:literal, $b:literal, $bias:literal) => {
        concat!(
            "vshufps ymm11, ymm",
            $a,
            ", ymm",
            $b,
            ", 0xDD\nvpaddd ymm11, ymm11, ",
            $bias,
            "\nvpor ymm",
            $gathered,
            ", ymm",
            $gathered,
            ", ymm11\n"
        )
    };
}

/// Which vector the last section lies in, that of the sections of even place or of odd place.
macro_rules! first {
    ($first:literal, $second:literal) => {
        $first
    };
}
macro_rules! second {
    ($first:literal, $second:literal) => {
        $second
    };
}

/// An operation on the registers `$x` and `$y` of the class `$v`, xmm or ymm, and row `$k` of the coefficients of a
/// vector, `$from` bytes from the first, whose rows are `$row` bytes long.
macro_rules! by {
    ($operation:literal, $v:literal, $x:literal, $y:literal, $k:literal, $row:literal, $from:literal) => {
        concat!(
            $operation,
            " ",
            $v,
            $x,
            ", ",
            $v,
            $y,
            ", [rdx + ",
            $k,
            "*",
            $row,
            " + ",
            $from,
            "]\n"
        )
    };
}

/// One step of a vector of sections of direct form I: the outputs in the place of the inputs x2.
macro_rules! direct_step {
    (
        $v:literal, $row:literal, $x:literal, $x1:literal, $x2:literal, $y1:literal, $y2:literal, $from:literal
    ) => {
        concat!(
            by!("vmulpd", $v, $x2, $x2, "2", $row, $from),
            by!("vfmadd231pd", $v, $x2, $x1, "1", $row, $from),
            by!("vfmadd231pd", $v, $x2, $x, "0", $row, $from),
            by!("vfnmadd231pd", $v, $x2, $y2, "4", $row, $from),
            by!("vfnmadd231pd", $v, $x2, $y1, "3", $row, $from),
        )
    };
}

/// One step of a vector of sections of the transposed direct form II: the outputs in the place of s₁, the next s₁
/// in that of s₂, and the next s₂ in `$free`.
macro_rules! transposed_step {
    (
        $v:literal, $row:literal, $x:literal, $s1:literal, $s2:literal, $free:literal, $from:literal
    ) => {
        concat!(
            by!("vfmadd231pd", $v, $s2, $x, "1", $row, $from),
            by!("vfnmadd231pd", $v, $s2, $s1, "3", $row, $from),
            by!("vmulpd", $v, $free, $x, "2", $row, $from),
            by!("vfnmadd231pd", $v, $free, $s1, "4", $row, $from),
            by!("vfmadd231pd", $v, $s1, $x, "0", $row, $from),
        )
    };
}

/// One step of a vector of state-variable sections: the outputs in `$y`, and the states in their own places. The
/// next step waits for the states, so that their operations come as early as the output's, which read
/// them first, let them.
macro_rules! variable_step {
    ($v:literal, $row:literal, $y:literal, $x:literal, $s1:literal, $s2:literal, $from:literal) => {
        concat!(
            concat!("vsubpd ", $v, "11, ", $v, $x, ", ", $v, $s2, "\n"),
            by!("vmulpd", $v, $y, $s2, "2", $row, $from),
            by!("vfmadd231pd", $v, $s2, $s1, "4", $row, $from),
            by!("vfmadd231pd", $v, $s2, "11", "5", $row, $from),
            by!("vfmadd231pd", $v, $y, $s1, "1", $row, $from),
            by!("vfnmadd231pd", $v, $s1, $s1, "6", $row, $from),
            by!("vfmadd231pd", $v, $s1, "11", "3", $row, $from),
            by!("vfmadd231pd", $v, $y, $x, "0", $row, $from),
        )
    };
}

/// The input of a step in the low lane of xmm10, a 0 in the high one.
macro_rules! load_low {
    ($at:literal) => {
        concat!("vmovsd xmm10, [rsi + ", $at, "]\n")
    };
}

/// The inputs of up to two sections into `$x`: the one in xmm10, and the output in `$y` of the low lane.
macro_rules! shift_low {
    ($x:literal, $y:literal) => {
        concat!("vunpcklpd xmm", $x, ", xmm10, xmm", $y, "\n")
    };
}

/// The output of the last of up to two sections from its lane of `$y`.
macro_rules! low {
    ($y:literal, $at:literal) => {
        concat!("vmovsd [r11 + ", $at, "], xmm", $y, "\n")
    };
}
macro_rules! high {
    ($y:literal, $at:literal) => {
        concat!("vmovhpd [r11 + ", $at, "], xmm", $y, "\n")
    };
}

/// Gathers in xmm8 what tells of small numbers in `$a` and `$b`.
macro_rules! small_low {
    ($a:literal, $b:literal) => {
        concat!(
            "vshufps xmm11, xmm",
            $a,
            ", xmm",
            $b,
            ", 0xDD\nvpaddd xmm11, xmm11, xmm15\nvpor xmm8, xmm8, xmm11\n"
        )
    };
}

/// One step of up to two sections of direct form I. The registers in their roles are the outputs of the last four
/// steps, the last one's first, and the inputs of the last two; each has the next role after the step.
macro_rules! direct_pair {
    ($input:ident, $output:ident, $at:literal, $y1:literal $y2:literal $y3:literal $y4:literal $x1:literal $x2:literal) => {
        concat!(
            $input!($at),
            shift_low!($y4, $y4),
            direct_step!("xmm", "16", $y4, $x1, $x2, $y1, $y2, "0"),
            "vpaddd xmm11, xmm",
            $x2,
            ", xmm15\nvpor xmm8, xmm8, xmm11\n",
            $output!($x2, $at),
        )
    };
}
macro_rules! direct_pair_lag {
    ($input:ident, $output:ident) => {
        concat!(
            direct_pair!($input, $output, "0", "0" "1" "2" "3" "4" "5"),
            direct_pair!($input, $output, "8", "5" "0" "1" "2" "3" "4"),
            direct_pair!($input, $output, "16", "4" "5" "0" "1" "2" "3"),
            direct_pair!($input, $output, "24", "3" "4" "5" "0" "1" "2"),
            // Each has gone four roles on, two back from its first.
            "vmovapd xmm11, xmm0
             vmovapd xmm0, xmm2
             vmovapd xmm2, xmm4
             vmovapd xmm4, xmm11
             vmovapd xmm11, xmm1
             vmovapd xmm1, xmm3
             vmovapd xmm3, xmm5
             vmovapd xmm5, xmm11\n"
        )
    };
}
macro_rules! direct_pair_kernel {
    ($name:ident, $output:ident) => {
        side_by_side!(
            $name, lag: "4", period: "6",
            clear: "vxorpd xmm0, xmm0, xmm0
                vxorpd xmm1, xmm1, xmm1
                vxorpd xmm2, xmm2, xmm2
                vxorpd xmm3, xmm3, xmm3
                vxorpd xmm4, xmm4, xmm4
                vxorpd xmm5, xmm5, xmm5
                vxorpd xmm8, xmm8, xmm8
                vmovupd xmm15, [rdi + 80]",
            head: direct_pair_lag!(load_low, nothing),
            one: concat!(
                direct_pair!(load_low, $output, "0", "0" "1" "2" "3" "4" "5"),
                "vmovapd xmm11, xmm5
                 vmovapd xmm5, xmm4
                 vmovapd xmm4, xmm3
                 vmovapd xmm3, xmm2
                 vmovapd xmm2, xmm1
                 vmovapd xmm1, xmm0
                 vmovapd xmm0, xmm11"
            ),
            round: concat!(
                direct_pair!(load_low, $output, "0", "0" "1" "2" "3" "4" "5"),
                direct_pair!(load_low, $output, "8", "5" "0" "1" "2" "3" "4"),
                direct_pair!(load_low, $output, "16", "4" "5" "0" "1" "2" "3"),
                direct_pair!(load_low, $output, "24", "3" "4" "5" "0" "1" "2"),
                direct_pair!(load_low, $output, "32", "2" "3" "4" "5" "0" "1"),
                direct_pair!(load_low, $output, "40", "1" "2" "3" "4" "5" "0")
            ),
            tail: direct_pair_lag!(zero, $output),
            begin: "vmovupd xmm10, [r10]
                vmovddup xmm11, [r8]
                vblendvpd xmm4, xmm4, xmm11, xmm10
                vmovddup xmm11, [r8 + 8]
                vblendvpd xmm5, xmm5, xmm11, xmm10
                vmovddup xmm11, [r8 + 16]
                vblendvpd xmm0, xmm0, xmm11, xmm10
                vmovddup xmm11, [r8 + 24]
                vblendvpd xmm1, xmm1, xmm11, xmm10
                vpandn xmm8, xmm10, xmm8
                add r8, 32
                add r10, 16",
            end: "vmovupd [r9], xmm0
                vmovupd [r9 + 16], xmm1
                vmovupd [r9 + 32], xmm8
                add r9, 48"
        );
    };
}
direct_pair_kernel!(direct_two, high);

/// One step of up to four sections of direct form I. The registers in their roles are the outputs of the last
/// five steps, the last one's first, and the inputs of the last two; each has the next role after the step.
macro_rules! direct_four {
    ($input:ident, $output:ident, $at:literal, $y1:literal $y2:literal $y3:literal $y4:literal $y5:literal $x1:literal $x2:literal) => {
        concat!(
            $input!($at),
            shift!($y5, $y5),
            direct_step!("ymm", "32", $y5, $x1, $x2, $y1, $y2, "0"),
            "vpaddd ymm11, ymm",
            $x2,
            ", ymm15\nvpor ymm12, ymm12, ymm11\n",
            $output!($x2, $at),
        )
    };
}
macro_rules! direct_four_lag {
    ($input:ident, $output:ident) => {
        concat!(
            direct_four!($input, $output, "0", "0" "1" "2" "3" "4" "5" "6"),
            direct_four!($input, $output, "8", "6" "0" "1" "2" "3" "4" "5"),
            direct_four!($input, $output, "16", "5" "6" "0" "1" "2" "3" "4"),
            direct_four!($input, $output, "24", "4" "5" "6" "0" "1" "2" "3"),
            direct_four!($input, $output, "32", "3" "4" "5" "6" "0" "1" "2"),
            // Each has gone five roles on, two back from its first.
            "vmovapd ymm11, ymm0
             vmovapd ymm0, ymm2
             vmovapd ymm2, ymm4
             vmovapd ymm4, ymm6
             vmovapd ymm6, ymm1
             vmovapd ymm1, ymm3
             vmovapd ymm3, ymm5
             vmovapd ymm5, ymm11\n"
        )
    };
}
side_by_side!(
    direct, lag: "5", period: "7",
    clear: "vxorpd xmm0, xmm0, xmm0
        vxorpd xmm1, xmm1, xmm1
        vxorpd xmm2, xmm2, xmm2
        vxorpd xmm3, xmm3, xmm3
        vxorpd xmm4, xmm4, xmm4
        vxorpd xmm5, xmm5, xmm5
        vxorpd xmm6, xmm6, xmm6
        vxorpd xmm12, xmm12, xmm12
        vmovq xmm14, [rdi + 72]
        vmovupd ymm15, [rdi + 80]",
    head: direct_four_lag!(load, nothing),
    one: concat!(
        direct_four!(load, store, "0", "0" "1" "2" "3" "4" "5" "6"),
        "vmovapd ymm11, ymm6
         vmovapd ymm6, ymm5
         vmovapd ymm5, ymm4
         vmovapd ymm4, ymm3
         vmovapd ymm3, ymm2
         vmovapd ymm2, ymm1
         vmovapd ymm1, ymm0
         vmovapd ymm0, ymm11"
    ),
    round: concat!(
        direct_four!(load, store, "0", "0" "1" "2" "3" "4" "5" "6"),
        direct_four!(load, store, "8", "6" "0" "1" "2" "3" "4" "5"),
        direct_four!(load, store, "16", "5" "6" "0" "1" "2" "3" "4"),
        direct_four!(load, store, "24", "4" "5" "6" "0" "1" "2" "3"),
        direct_four!(load, store, "32", "3" "4" "5" "6" "0" "1" "2"),
        direct_four!(load, store, "40", "2" "3" "4" "5" "6" "0" "1"),
        direct_four!(load, store, "48", "1" "2" "3" "4" "5" "6" "0")
    ),
    tail: direct_four_lag!(zero, store),
    begin: "vmovupd ymm10, [r10]
        vbroadcastsd ymm11, [r8]
        vblendvpd ymm5, ymm5, ymm11, ymm10
        vbroadcastsd ymm11, [r8 + 8]
        vblendvpd ymm6, ymm6, ymm11, ymm10
        vbroadcastsd ymm11, [r8 + 16]
        vblendvpd ymm0, ymm0, ymm11, ymm10
        vbroadcastsd ymm11, [r8 + 24]
        vblendvpd ymm1, ymm1, ymm11, ymm10
        vpandn ymm12, ymm10, ymm12
        add r8, 32
        add r10, 32",
    end: "vmovupd [r9], ymm0
        vmovupd [r9 + 32], ymm1
        vmovupd [r9 + 64], ymm12
        add r9, 96"
);

/// One step of the sections of direct form I in pairs, those of even place first. The registers in their roles are
/// the first ones' outputs of the last six steps, of which the fourth are the second ones' inputs and the
/// two after them those before; the second ones' of the last four, of which the fourth go to the first
/// ones; and the first ones' inputs of the last two. Each has the next role after the step.
macro_rules! direct_pairs {
    (
        $input:ident, $output:ident, $last:ident, $at:literal,
        $a1:literal $a2:literal $a3:literal $a4:literal $a5:literal $a6:literal
        $b1:literal $b2:literal $b3:literal $b4:literal $x1:literal $x2:literal
    ) => {
        concat!(
            $input!($at),
            shift!($b4, $b4),
            direct_step!("ymm", "32", $b4, $x1, $x2, $a1, $a2, "0"),
            direct_step!("ymm", "32", $a4, $a5, $a6, $b1, $b2, "224"),
            small!("15", $x2, $a6, "[rdi + 80]"),
            $output!($last!($x2, $a6), $at),
        )
    };
}
macro_rules! direct_pairs_lag {
    ($input:ident, $output:ident, $last:ident) => {
        concat!(
            direct_pairs!($input, $output, $last, "0", "0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "12" "13"),
            direct_pairs!($input, $output, $last, "8", "13" "0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "12"),
            direct_pairs!($input, $output, $last, "16", "12" "13" "0" "1" "2" "3" "4" "5" "6" "7" "8" "9"),
            direct_pairs!($input, $output, $last, "24", "9" "12" "13" "0" "1" "2" "3" "4" "5" "6" "7" "8"),
            "vmovapd ymm11, ymm0
             vmovapd ymm0, ymm8
             vmovapd ymm8, ymm4
             vmovapd ymm4, ymm11
             vmovapd ymm11, ymm1
             vmovapd ymm1, ymm9
             vmovapd ymm9, ymm5
             vmovapd ymm5, ymm11
             vmovapd ymm11, ymm2
             vmovapd ymm2, ymm12
             vmovapd ymm12, ymm6
             vmovapd ymm6, ymm11
             vmovapd ymm11, ymm3
             vmovapd ymm3, ymm13
             vmovapd ymm13, ymm7
             vmovapd ymm7, ymm11\n"
        )
    };
}
macro_rules! direct_pairs_kernel {
    ($name:ident, $last:ident) => {
        side_by_side!(
            $name, lag: "4", period: "12",
            clear: "vxorpd xmm0, xmm0, xmm0
                vxorpd xmm1, xmm1, xmm1
                vxorpd xmm2, xmm2, xmm2
                vxorpd xmm3, xmm3, xmm3
                vxorpd xmm4, xmm4, xmm4
                vxorpd xmm5, xmm5, xmm5
                vxorpd xmm6, xmm6, xmm6
                vxorpd xmm7, xmm7, xmm7
                vxorpd xmm8, xmm8, xmm8
                vxorpd xmm9, xmm9, xmm9
                vxorpd xmm12, xmm12, xmm12
                vxorpd xmm13, xmm13, xmm13
                vxorpd xmm15, xmm15, xmm15
                vmovq xmm14, [rdi + 72]",
            head: direct_pairs_lag!(load, nothing, $last),
            one: concat!(
                direct_pairs!(load, store, $last, "0", "0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "12" "13"),
                "vmovapd ymm11, ymm0
                 vmovapd ymm0, ymm13
                 vmovapd ymm13, ymm12
                 vmovapd ymm12, ymm9
                 vmovapd ymm9, ymm8
                 vmovapd ymm8, ymm7
                 vmovapd ymm7, ymm6
                 vmovapd ymm6, ymm5
                 vmovapd ymm5, ymm4
                 vmovapd ymm4, ymm3
                 vmovapd ymm3, ymm2
                 vmovapd ymm2, ymm1
                 vmovapd ymm1, ymm11"
            ),
            round: concat!(
                direct_pairs!(load, store, $last, "0", "0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "12" "13"),
                direct_pairs!(load, store, $last, "8", "13" "0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "12"),
                direct_pairs!(load, store, $last, "16", "12" "13" "0" "1" "2" "3" "4" "5" "6" "7" "8" "9"),
                direct_pairs!(load, store, $last, "24", "9" "12" "13" "0" "1" "2" "3" "4" "5" "6" "7" "8"),
                direct_pairs!(load, store, $last, "32", "8" "9" "12" "13" "0" "1" "2" "3" "4" "5" "6" "7"),
                direct_pairs!(load, store, $last, "40", "7" "8" "9" "12" "13" "0" "1" "2" "3" "4" "5" "6"),
                direct_pairs!(load, store, $last, "48", "6" "7" "8" "9" "12" "13" "0" "1" "2" "3" "4" "5"),
                direct_pairs!(load, store, $last, "56", "5" "6" "7" "8" "9" "12" "13" "0" "1" "2" "3" "4"),
                direct_pairs!(load, store, $last, "64", "4" "5" "6" "7" "8" "9" "12" "13" "0" "1" "2" "3"),
                direct_pairs!(load, store, $last, "72", "3" "4" "5" "6" "7" "8" "9" "12" "13" "0" "1" "2"),
                direct_pairs!(load, store, $last, "80", "2" "3" "4" "5" "6" "7" "8" "9" "12" "13" "0" "1"),
                direct_pairs!(load, store, $last, "88", "1" "2" "3" "4" "5" "6" "7" "8" "9" "12" "13" "0")
            ),
            tail: direct_pairs_lag!(zero, store, $last),
            begin: "vmovupd ymm10, [r10]
                vbroadcastsd ymm11, [r8]
                vblendvpd ymm12, ymm12, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 8]
                vblendvpd ymm13, ymm13, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 16]
                vblendvpd ymm0, ymm0, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 24]
                vblendvpd ymm1, ymm1, ymm11, ymm10
                vshufps ymm11, ymm10, [r10 + 32], 0xDD
                vpandn ymm15, ymm11, ymm15
                vmovupd ymm10, [r10 + 32]
                vbroadcastsd ymm11, [r8]
                vblendvpd ymm4, ymm4, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 8]
                vblendvpd ymm5, ymm5, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 16]
                vblendvpd ymm6, ymm6, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 24]
                vblendvpd ymm7, ymm7, ymm11, ymm10
                add r8, 32
                add r10, 64",
            end: "vmovupd [r9], ymm0
                vmovupd [r9 + 32], ymm6
                vmovupd [r9 + 64], ymm1
                vmovupd [r9 + 96], ymm7
                vmovupd [r9 + 128], ymm15
                add r9, 160"
        );
    };
}
direct_pairs_kernel!(direct_even, second);
direct_pairs_kernel!(direct_odd, first);

/// One step of up to two sections of the transposed direct form II, in the roles of [`transposed_four`].
macro_rules! transposed_pair {
    ($input:ident, $output:ident, $at:literal, $s1:literal $s2:literal $y1:literal $y2:literal) => {
        concat!(
            $input!($at),
            shift_low!("10", $y2),
            transposed_step!("xmm", "16", "10", $s1, $s2, $y2, "0"),
            small_low!($s2, $y2),
            $output!($s1, $at),
        )
    };
}
macro_rules! transposed_pair_lag {
    ($input:ident, $output:ident) => {
        concat!(
            transposed_pair!($input, $output, "0", "0" "1" "2" "3"),
            transposed_pair!($input, $output, "8", "1" "3" "0" "2"),
            "vmovapd xmm11, xmm0
             vmovapd xmm0, xmm3
             vmovapd xmm3, xmm11
             vmovapd xmm11, xmm1
             vmovapd xmm1, xmm2
             vmovapd xmm2, xmm11\n"
        )
    };
}
macro_rules! transposed_pair_kernel {
    ($name:ident, $output:ident) => {
        side_by_side!(
            $name, lag: "2", period: "4",
            clear: "vxorpd xmm0, xmm0, xmm0
                vxorpd xmm1, xmm1, xmm1
                vxorpd xmm2, xmm2, xmm2
                vxorpd xmm3, xmm3, xmm3
                vxorpd xmm8, xmm8, xmm8
                vmovupd xmm15, [rdi + 80]",
            head: transposed_pair_lag!(load_low, nothing),
            one: concat!(
                transposed_pair!(load_low, $output, "0", "0" "1" "2" "3"),
                "vmovapd xmm11, xmm0
                 vmovapd xmm0, xmm1
                 vmovapd xmm1, xmm3
                 vmovapd xmm3, xmm2
                 vmovapd xmm2, xmm11"
            ),
            round: concat!(
                transposed_pair!(load_low, $output, "0", "0" "1" "2" "3"),
                transposed_pair!(load_low, $output, "8", "1" "3" "0" "2"),
                transposed_pair!(load_low, $output, "16", "3" "2" "1" "0"),
                transposed_pair!(load_low, $output, "24", "2" "0" "3" "1")
            ),
            tail: transposed_pair_lag!(zero, $output),
            begin: "vmovupd xmm10, [r10]
                vmovddup xmm11, [r8]
                vblendvpd xmm0, xmm0, xmm11, xmm10
                vmovddup xmm11, [r8 + 8]
                vblendvpd xmm1, xmm1, xmm11, xmm10
                vshufps xmm11, xmm10, xmm10, 0xDD
                vpandn xmm8, xmm11, xmm8
                add r8, 32
                add r10, 16",
            end: "vmovupd [r9], xmm0
                vmovupd [r9 + 16], xmm1
                vmovupd [r9 + 32], xmm8
                add r9, 48"
        );
    };
}
transposed_pair_kernel!(transposed_one, low);
transposed_pair_kernel!(transposed_two, high);

/// One step of up to four sections of the transposed direct form II. The registers in their roles are s₁, s₂ and
/// the outputs of the last two steps. After it s₂'s holds s₁, the older outputs' s₂, and s₁'s the outputs.
macro_rules! transposed_four {
    ($input:ident, $output:ident, $at:literal, $s1:literal $s2:literal $y1:literal $y2:literal) => {
        concat!(
            $input!($at),
            shift!("10", $y2),
            transposed_step!("ymm", "32", "10", $s1, $s2, $y2, "0"),
            small!("8", $s2, $y2),
            $output!($s1, $at),
        )
    };
}
macro_rules! transposed_four_lag {
    ($input:ident, $output:ident) => {
        concat!(
            transposed_four!($input, $output, "0", "0" "1" "2" "3"),
            transposed_four!($input, $output, "8", "1" "3" "0" "2"),
            // s₁ and s₂ are in ymm3 and ymm2, the outputs in ymm1 and ymm0.
            "vmovapd ymm11, ymm0
             vmovapd ymm0, ymm3
             vmovapd ymm3, ymm11
             vmovapd ymm11, ymm1
             vmovapd ymm1, ymm2
             vmovapd ymm2, ymm11\n"
        )
    };
}
side_by_side!(
    transposed, lag: "2", period: "4",
    clear: "vxorpd xmm0, xmm0, xmm0
        vxorpd xmm1, xmm1, xmm1
        vxorpd xmm2, xmm2, xmm2
        vxorpd xmm3, xmm3, xmm3
        vxorpd xmm8, xmm8, xmm8
        vmovq xmm14, [rdi + 72]
        vmovupd ymm15, [rdi + 80]",
    head: transposed_four_lag!(load, nothing),
    one: concat!(
        transposed_four!(load, store, "0", "0" "1" "2" "3"),
        "vmovapd ymm11, ymm0
         vmovapd ymm0, ymm1
         vmovapd ymm1, ymm3
         vmovapd ymm3, ymm2
         vmovapd ymm2, ymm11"
    ),
    round: concat!(
        transposed_four!(load, store, "0", "0" "1" "2" "3"),
        transposed_four!(load, store, "8", "1" "3" "0" "2"),
        transposed_four!(load, store, "16", "3" "2" "1" "0"),
        transposed_four!(load, store, "24", "2" "0" "3" "1")
    ),
    tail: transposed_four_lag!(zero, store),
    begin: "vmovupd ymm10, [r10]
        vbroadcastsd ymm11, [r8]
        vblendvpd ymm0, ymm0, ymm11, ymm10
        vbroadcastsd ymm11, [r8 + 8]
        vblendvpd ymm1, ymm1, ymm11, ymm10
        vshufps ymm11, ymm10, ymm10, 0xDD
        vpandn ymm8, ymm11, ymm8
        add r8, 32
        add r10, 32",
    end: "vmovupd [r9], ymm0
        vmovupd [r9 + 32], ymm1
        vmovupd [r9 + 64], ymm8
        add r9, 96"
);

/// One step of the sections of the transposed direct form II in pairs: the registers of the first ones and then
/// those of the second ones, each in the roles of [`transposed_four`]. The first ones' older outputs are the
/// second ones' inputs, and the second ones' go to the first ones.
macro_rules! transposed_pairs {
    (
        $input:ident, $output:ident, $last:ident, $at:literal,
        $a1:literal $a2:literal $ay1:literal $ay2:literal, $b1:literal $b2:literal $by1:literal $by2:literal
    ) => {
        concat!(
            $input!($at),
            shift!("10", $by2),
            transposed_step!("ymm", "32", $ay2, $b1, $b2, $by2, "224"),
            transposed_step!("ymm", "32", "10", $a1, $a2, $ay2, "0"),
            small!("8", $a2, $ay2),
            small!("9", $b2, $by2),
            $output!($last!($a1, $b1), $at),
        )
    };
}
macro_rules! transposed_pairs_lag {
    ($input:ident, $output:ident, $last:ident) => {
        concat!(
            transposed_pairs!($input, $output, $last, "0", "0" "1" "2" "3", "4" "5" "6" "7"),
            transposed_pairs!($input, $output, $last, "8", "1" "3" "0" "2", "5" "7" "4" "6"),
            "vmovapd ymm11, ymm0
             vmovapd ymm0, ymm3
             vmovapd ymm3, ymm11
             vmovapd ymm11, ymm1
             vmovapd ymm1, ymm2
             vmovapd ymm2, ymm11
             vmovapd ymm11, ymm4
             vmovapd ymm4, ymm7
             vmovapd ymm7, ymm11
             vmovapd ymm11, ymm5
             vmovapd ymm5, ymm6
             vmovapd ymm6, ymm11\n"
        )
    };
}
macro_rules! transposed_pairs_kernel {
    ($name:ident, $last:ident) => {
        side_by_side!(
            $name, lag: "2", period: "4",
            clear: "vxorpd xmm0, xmm0, xmm0
                vxorpd xmm1, xmm1, xmm1
                vxorpd xmm2, xmm2, xmm2
                vxorpd xmm3, xmm3, xmm3
                vxorpd xmm4, xmm4, xmm4
                vxorpd xmm5, xmm5, xmm5
                vxorpd xmm6, xmm6, xmm6
                vxorpd xmm7, xmm7, xmm7
                vxorpd xmm8, xmm8, xmm8
                vxorpd xmm9, xmm9, xmm9
                vmovq xmm14, [rdi + 72]
                vmovupd ymm15, [rdi + 80]",
            head: transposed_pairs_lag!(load, nothing, $last),
            one: concat!(
                transposed_pairs!(load, store, $last, "0", "0" "1" "2" "3", "4" "5" "6" "7"),
                "vmovapd ymm11, ymm0
                 vmovapd ymm0, ymm1
                 vmovapd ymm1, ymm3
                 vmovapd ymm3, ymm2
                 vmovapd ymm2, ymm11
                 vmovapd ymm11, ymm4
                 vmovapd ymm4, ymm5
                 vmovapd ymm5, ymm7
                 vmovapd ymm7, ymm6
                 vmovapd ymm6, ymm11"
            ),
            round: concat!(
                transposed_pairs!(load, store, $last, "0", "0" "1" "2" "3", "4" "5" "6" "7"),
                transposed_pairs!(load, store, $last, "8", "1" "3" "0" "2", "5" "7" "4" "6"),
                transposed_pairs!(load, store, $last, "16", "3" "2" "1" "0", "7" "6" "5" "4"),
                transposed_pairs!(load, store, $last, "24", "2" "0" "3" "1", "6" "4" "7" "5")
            ),
            tail: transposed_pairs_lag!(zero, store, $last),
            begin: "vmovupd ymm10, [r10]
                vbroadcastsd ymm11, [r8]
                vblendvpd ymm0, ymm0, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 8]
                vblendvpd ymm1, ymm1, ymm11, ymm10
                vshufps ymm11, ymm10, ymm10, 0xDD
                vpandn ymm8, ymm11, ymm8
                vmovupd ymm10, [r10 + 32]
                vbroadcastsd ymm11, [r8]
                vblendvpd ymm4, ymm4, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 8]
                vblendvpd ymm5, ymm5, ymm11, ymm10
                vshufps ymm11, ymm10, ymm10, 0xDD
                vpandn ymm9, ymm11, ymm9
                add r8, 32
                add r10, 64",
            end: "vmovupd [r9], ymm0
                vmovupd [r9 + 32], ymm4
                vmovupd [r9 + 64], ymm1
                vmovupd [r9 + 96], ymm5
                vmovupd [r9 + 128], ymm8
                vmovupd [r9 + 160], ymm9
                add r9, 192"
        );
    };
}
transposed_pairs_kernel!(transposed_even, second);
transposed_pairs_kernel!(transposed_odd, first);

/// One step of up to two state-variable sections, in the registers of [`variable_four`].
macro_rules! variable_pair {
    ($input:ident, $output:ident, $at:literal, $y2:literal) => {
        concat!(
            $input!($at),
            shift_low!("10", $y2),
            variable_step!("xmm", "16", $y2, "10", "0", "1", "0"),
            small_low!("0", "1"),
            $output!($y2, $at),
        )
    };
}
macro_rules! variable_pair_lag {
    ($input:ident, $output:ident) => {
        concat!(
            variable_pair!($input, $output, "0", "3"),
            variable_pair!($input, $output, "8", "2")
        )
    };
}
macro_rules! variable_pair_kernel {
    ($name:ident, $output:ident) => {
        side_by_side!(
            $name, lag: "2", period: "2",
            clear: "vxorpd xmm0, xmm0, xmm0
                vxorpd xmm1, xmm1, xmm1
                vxorpd xmm2, xmm2, xmm2
                vxorpd xmm3, xmm3, xmm3
                vxorpd xmm8, xmm8, xmm8
                vmovupd xmm15, [rdi + 80]",
            head: variable_pair_lag!(load_low, nothing),
            one: concat!(
                variable_pair!(load_low, $output, "0", "3"),
                "vmovapd xmm11, xmm2
                 vmovapd xmm2, xmm3
                 vmovapd xmm3, xmm11"
            ),
            round: variable_pair_lag!(load_low, $output),
            tail: variable_pair_lag!(zero, $output),
            begin: "vmovupd xmm10, [r10]
                vmovddup xmm11, [r8]
                vblendvpd xmm0, xmm0, xmm11, xmm10
                vmovddup xmm11, [r8 + 8]
                vblendvpd xmm1, xmm1, xmm11, xmm10
                vshufps xmm11, xmm10, xmm10, 0xDD
                vpandn xmm8, xmm11, xmm8
                add r8, 32
                add r10, 16",
            end: "vmovupd [r9], xmm0
                vmovupd [r9 + 16], xmm1
                vmovupd [r9 + 32], xmm8
                add r9, 48"
        );
    };
}
variable_pair_kernel!(variable_two, high);

/// One step of up to four state-variable sections, s₁ and s₂ in ymm0 and ymm1: the outputs take the place of
/// those of two steps before, `$y₂`.
macro_rules! variable_four {
    ($input:ident, $output:ident, $at:literal, $y2:literal) => {
        concat!(
            $input!($at),
            shift!("10", $y2),
            variable_step!("ymm", "32", $y2, "10", "0", "1", "0"),
            small!("8", "0", "1"),
            $output!($y2, $at),
        )
    };
}
macro_rules! variable_four_lag {
    ($input:ident, $output:ident) => {
        concat!(
            variable_four!($input, $output, "0", "3"),
            variable_four!($input, $output, "8", "2")
        )
    };
}
side_by_side!(
    variable, lag: "2", period: "2",
    clear: "vxorpd xmm0, xmm0, xmm0
        vxorpd xmm1, xmm1, xmm1
        vxorpd xmm2, xmm2, xmm2
        vxorpd xmm3, xmm3, xmm3
        vxorpd xmm8, xmm8, xmm8
        vmovq xmm14, [rdi + 72]
        vmovupd ymm15, [rdi + 80]",
    head: variable_four_lag!(load, nothing),
    one: concat!(
        variable_four!(load, store, "0", "3"),
        "vmovapd ymm11, ymm2
         vmovapd ymm2, ymm3
         vmovapd ymm3, ymm11"
    ),
    round: variable_four_lag!(load, store),
    tail: variable_four_lag!(zero, store),
    begin: "vmovupd ymm10, [r10]
        vbroadcastsd ymm11, [r8]
        vblendvpd ymm0, ymm0, ymm11, ymm10
        vbroadcastsd ymm11, [r8 + 8]
        vblendvpd ymm1, ymm1, ymm11, ymm10
        vshufps ymm11, ymm10, ymm10, 0xDD
        vpandn ymm8, ymm11, ymm8
        add r8, 32
        add r10, 32",
    end: "vmovupd [r9], ymm0
        vmovupd [r9 + 32], ymm1
        vmovupd [r9 + 64], ymm8
        add r9, 96"
);

/// One step of the state-variable sections in pairs, the first ones' s₁ and s₂ in ymm0 and ymm1 and the second
/// ones' in ymm4 and ymm5: `$ay2` and `$by2` are their outputs of two steps before, which the others take,
/// and in whose places their own come.
macro_rules! variable_pairs {
    ($input:ident, $output:ident, $last:ident, $at:literal, $ay2:literal, $by2:literal) => {
        concat!(
            $input!($at),
            shift!("10", $by2),
            variable_step!("ymm", "32", $by2, $ay2, "4", "5", "224"),
            variable_step!("ymm", "32", $ay2, "10", "0", "1", "0"),
            small!("8", "0", "1"),
            small!("9", "4", "5"),
            $output!($last!($ay2, $by2), $at),
        )
    };
}
macro_rules! variable_pairs_lag {
    ($input:ident, $output:ident, $last:ident) => {
        concat!(
            variable_pairs!($input, $output, $last, "0", "3", "7"),
            variable_pairs!($input, $output, $last, "8", "2", "6")
        )
    };
}
macro_rules! variable_pairs_kernel {
    ($name:ident, $last:ident) => {
        side_by_side!(
            $name, lag: "2", period: "2",
            clear: "vxorpd xmm0, xmm0, xmm0
                vxorpd xmm1, xmm1, xmm1
                vxorpd xmm2, xmm2, xmm2
                vxorpd xmm3, xmm3, xmm3
                vxorpd xmm4, xmm4, xmm4
                vxorpd xmm5, xmm5, xmm5
                vxorpd xmm6, xmm6, xmm6
                vxorpd xmm7, xmm7, xmm7
                vxorpd xmm8, xmm8, xmm8
                vxorpd xmm9, xmm9, xmm9
                vmovq xmm14, [rdi + 72]
                vmovupd ymm15, [rdi + 80]",
            head: variable_pairs_lag!(load, nothing, $last),
            one: concat!(
                variable_pairs!(load, store, $last, "0", "3", "7"),
                "vmovapd ymm11, ymm2
                 vmovapd ymm2, ymm3
                 vmovapd ymm3, ymm11
                 vmovapd ymm11, ymm6
                 vmovapd ymm6, ymm7
                 vmovapd ymm7, ymm11"
            ),
            round: variable_pairs_lag!(load, store, $last),
            tail: variable_pairs_lag!(zero, store, $last),
            begin: "vmovupd ymm10, [r10]
                vbroadcastsd ymm11, [r8]
                vblendvpd ymm0, ymm0, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 8]
                vblendvpd ymm1, ymm1, ymm11, ymm10
                vshufps ymm11, ymm10, ymm10, 0xDD
                vpandn ymm8, ymm11, ymm8
                vmovupd ymm10, [r10 + 32]
                vbroadcastsd ymm11, [r8]
                vblendvpd ymm4, ymm4, ymm11, ymm10
                vbroadcastsd ymm11, [r8 + 8]
                vblendvpd ymm5, ymm5, ymm11, ymm10
                vshufps ymm11, ymm10, ymm10, 0xDD
                vpandn ymm9, ymm11, ymm9
                add r8, 32
                add r10, 64",
            end: "vmovupd [r9], ymm0
                vmovupd [r9 + 32], ymm4
                vmovupd [r9 + 64], ymm1
                vmovupd [r9 + 96], ymm5
                vmovupd [r9 + 128], ymm8
                vmovupd [r9 + 160], ymm9
                add r9, 192"
        );
    };
}
variable_pairs_kernel!(variable_even, second);
variable_pairs_kernel!(variable_odd, first);
