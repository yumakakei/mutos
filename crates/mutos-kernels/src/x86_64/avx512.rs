// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for x86-64-v4, on vectors of 512 bits.

use core::arch::naked_asm;

use super::cascade::{self, Rows};
use super::side_by_side::side_by_side;
use super::{Kernel, avx2, several as signals, windowed};
use crate::iir::Structure;

/// One windowed halfband kernel, of the vectors of outputs in `$v`, `$inputs` bytes from the inputs of
/// one of them to those of the next: AVX2's form, whose inputs are operands in memory here, handed to
/// all lanes, so that but for the rows, which lie at a boundary, no vector is read. Masks keep the sums
/// of the lanes that do not take a row as they are.
///
/// rsi the rows, rdx the inputs, rcx the middle ones, r8 the outputs, r9 the rows of every lane, r10 the
/// permutations; zmm0 up the sums, zmm24 a row, k1 its lanes.
macro_rules! windowed {
    ($name:ident, $v:literal, $inputs:literal, $setup:literal, $finish:literal) => {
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
                "vpxorq zmm\\v, zmm\\v, zmm\\v",
                ".endr",
                // Lane 0 alone, then lanes 0 and 1, and so on up to 0 to 6.
                "mov eax, 1",
                "2:",
                "kmovd k1, eax",
                "vmovupd zmm24, [rsi]",
                concat!(".irp v, ", $v),
                concat!(
                    "vfmadd231pd zmm\\v{{k1}}, zmm24, qword ptr [rdx + ",
                    $inputs,
                    "*\\v]{{1to8}}"
                ),
                ".endr",
                "add rsi, 64",
                concat!("add rdx, ", $inputs, "/8"),
                "lea eax, [rax + rax + 1]",
                "cmp eax, 255",
                "jne 2b",
                ".p2align 6",
                "3:",
                "vmovupd zmm24, [rsi]",
                concat!(".irp v, ", $v),
                concat!(
                    "vfmadd231pd zmm\\v, zmm24, qword ptr [rdx + ",
                    $inputs,
                    "*\\v]{{1to8}}"
                ),
                ".endr",
                "add rsi, 64",
                concat!("add rdx, ", $inputs, "/8"),
                "dec r9",
                "jnz 3b",
                // All lanes but 0, then all but 0 and 1, and so on down to 7.
                "mov eax, 254",
                "4:",
                "kmovd k1, eax",
                "vmovupd zmm24, [rsi]",
                concat!(".irp v, ", $v),
                concat!(
                    "vfmadd231pd zmm\\v{{k1}}, zmm24, qword ptr [rdx + ",
                    $inputs,
                    "*\\v]{{1to8}}"
                ),
                ".endr",
                "add rsi, 64",
                concat!("add rdx, ", $inputs, "/8"),
                "add eax, eax",
                "and eax, 255",
                "jnz 4b",
                $setup,
                concat!(".irp v, ", $v),
                $finish,
                ".endr",
                "vzeroupper",
                "ret",
            )
        }
    };
}

/// The kernels of each count of vectors in `$v`, down and up, as AVX2's. zmm25 and zmm26 take the
/// permutations: every second number of two vectors, or the numbers of two vectors in turn.
macro_rules! windowed_both {
    ($($down:ident $up:ident $v:literal),+) => {
        $(
            windowed!(
                $down,
                $v,
                "128",
                "vmovupd zmm25, [r10]
                 vbroadcastsd zmm26, [rdi + 48]",
                "vmovapd zmm27, zmm25
                 vmovupd zmm28, [rcx + 128*\\v]
                 vpermi2pd zmm27, zmm28, [rcx + 128*\\v + 64]
                 vfmadd231pd zmm\\v, zmm26, zmm27
                 vmovupd [r8 + 64*\\v], zmm\\v"
            );
            windowed!(
                $up,
                $v,
                "64",
                "vmovupd zmm25, [r10 + 64]
                 vmovupd zmm26, [r10 + 128]",
                "vaddpd zmm\\v, zmm\\v, zmm\\v
                 vmovupd zmm28, [rcx + 64*\\v]
                 vmovapd zmm27, zmm25
                 vpermi2pd zmm27, zmm\\v, zmm28
                 vpermt2pd zmm\\v, zmm26, zmm28
                 vmovupd [r8 + 128*\\v], zmm27
                 vmovupd [r8 + 128*\\v + 64], zmm\\v"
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
    lanes: 8,
    down: DOWN,
    up: UP,
    others: &PLACES,
};

/// The permutations of the numbers of two vectors: every second of them, and the numbers of the two in turn, the
/// first eight and the last.
static PLACES: [u64; 24] = [
    0, 2, 4, 6, 8, 10, 12, 14, //
    0, 8, 1, 9, 2, 10, 3, 11, //
    4, 12, 5, 13, 6, 14, 7, 15,
];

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
    down_12 up_12 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
    down_13 up_13 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12",
    down_14 up_14 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13",
    down_15 up_15 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14",
    down_16 up_16 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15"
}

/// Where a kernel keeps the least magnitude of a state: in a row for each state.
fn least(rows: Rows, place: usize, state: usize) -> (usize, u32) {
    (state * rows.width() + place, 0)
}

/// The kernels of a structure's sections, for one section to eight: AVX2's for up to four, and all others in one
/// vector.
pub fn cascade(structure: Structure) -> cascade::Kernels {
    let kernel = |run, [lag, period, kept]: [usize; 3]| cascade::Kernel {
        run,
        rows: Rows {
            vectors: 1,
            lanes: 8,
            signals: 1,
        },
        masks: &[],
        last: 0,
        lag,
        period,
        told: least,
        least: true,
        kept,
        from: 1,
    };
    let more = match structure {
        Structure::DirectI => kernel(direct, [4, 6, 24]),
        Structure::TransposedII => kernel(transposed, [2, 4, 32]),
        Structure::StateVariable => kernel(variable, [2, 2, 32]),
    };
    let [one, two, three, four, ..] = avx2::cascade(structure);
    [
        one,
        two,
        three,
        four,
        Some(cascade::Kernel { last: 4, ..more }),
        Some(cascade::Kernel { last: 5, ..more }),
        Some(cascade::Kernel { last: 6, ..more }),
        Some(cascade::Kernel { last: 7, ..more }),
    ]
}

/// How the sections of this many signals lie in vectors.
const fn several(vectors: usize, signals: usize) -> Rows {
    Rows {
        vectors,
        lanes: 8 / signals,
        signals,
    }
}

/// The kernels of a structure's sections for two signals side by side, four sections a vector, or for four, two
/// sections a vector; and AVX2's where the sections would leave half a vector empty.
pub fn signals(structure: Structure, signals: usize) -> Option<signals::Kernels> {
    let kernel = |run, vectors, [lag, period]: [usize; 2]| {
        Some(signals::Kernel {
            run,
            rows: several(vectors, signals),
            lag,
            period,
            least: true,
            merged: false,
            from: 1,
        })
    };
    let [one, two, ..] = avx2::signals(structure, signals, 1).unwrap_or_default();
    Some(match (structure, signals) {
        (Structure::DirectI, 2) => [
            one,
            two,
            kernel(direct_3_of_2, 1, [4, 6]),
            kernel(direct_4_of_2, 1, [4, 6]),
            kernel(direct_5_of_2, 2, [4, 12]),
            kernel(direct_6_of_2, 2, [4, 12]),
            kernel(direct_7_of_2, 2, [4, 12]),
            kernel(direct_8_of_2, 2, [4, 12]),
        ],
        (Structure::DirectI, 4) => [
            one,
            kernel(direct_2_of_4, 1, [4, 6]),
            kernel(direct_3_of_4, 2, [4, 12]),
            kernel(direct_4_of_4, 2, [4, 12]),
            kernel(direct_5_of_4, 3, [2, 12]),
            kernel(direct_6_of_4, 3, [2, 12]),
            kernel(direct_7_of_4, 4, [2, 16]),
            kernel(direct_8_of_4, 4, [2, 16]),
        ],
        (Structure::TransposedII, 2) => [
            one,
            two,
            kernel(transposed_3_of_2, 1, [2, 4]),
            kernel(transposed_4_of_2, 1, [2, 4]),
            kernel(transposed_5_of_2, 2, [2, 4]),
            kernel(transposed_6_of_2, 2, [2, 4]),
            kernel(transposed_7_of_2, 2, [2, 4]),
            kernel(transposed_8_of_2, 2, [2, 4]),
        ],
        (Structure::TransposedII, 4) => [
            one,
            kernel(transposed_2_of_4, 1, [2, 4]),
            kernel(transposed_3_of_4, 2, [2, 4]),
            kernel(transposed_4_of_4, 2, [2, 4]),
            kernel(transposed_5_of_4, 3, [1, 3]),
            kernel(transposed_6_of_4, 3, [1, 3]),
            kernel(transposed_7_of_4, 4, [1, 3]),
            kernel(transposed_8_of_4, 4, [1, 3]),
        ],
        (Structure::StateVariable, 2) => [
            one,
            two,
            kernel(variable_3_of_2, 1, [2, 2]),
            kernel(variable_4_of_2, 1, [2, 2]),
            kernel(variable_5_of_2, 2, [2, 2]),
            kernel(variable_6_of_2, 2, [2, 2]),
            kernel(variable_7_of_2, 2, [2, 2]),
            kernel(variable_8_of_2, 2, [2, 2]),
        ],
        (Structure::StateVariable, 4) => [
            one,
            kernel(variable_2_of_4, 1, [2, 2]),
            kernel(variable_3_of_4, 2, [2, 2]),
            kernel(variable_4_of_4, 2, [2, 2]),
            kernel(variable_5_of_4, 3, [1, 1]),
            kernel(variable_6_of_4, 3, [1, 1]),
            kernel(variable_7_of_4, 4, [1, 1]),
            kernel(variable_8_of_4, 4, [1, 1]),
        ],
        _ => return None,
    })
}

// The kernels by their sections and signals, each with the outputs of its last section and the vector where this lies.
direct_in_1!(quarters_512: direct_3_of_2 third 0 (1 1 1), direct_4_of_2 fourth 0 (1 1 1 1));
direct_in_2!(
    quarters_512:
    direct_5_of_2 third 0 (1 1 1 1 1),
    direct_6_of_2 third 1 (1 1 1 1 1 1),
    direct_7_of_2 fourth 0 (1 1 1 1 1 1 1),
    direct_8_of_2 fourth 1 (1 1 1 1 1 1 1 1)
);
direct_in_1!(halves_512: direct_2_of_4 high 0 (1 1));
direct_in_2!(halves_512: direct_3_of_4 high 0 (1 1 1), direct_4_of_4 high 1 (1 1 1 1));
direct_in_3!(halves_512 apart: direct_5_of_4 high 1 (1 1 1 1 1), direct_6_of_4 high 2 (1 1 1 1 1 1));
direct_in_4!(halves_512: direct_7_of_4 high 2 (1 1 1 1 1 1 1), direct_8_of_4 high 3 (1 1 1 1 1 1 1 1));
transposed_in_1!(quarters_512: transposed_3_of_2 third 0 (1 1 1), transposed_4_of_2 fourth 0 (1 1 1 1));
transposed_in_2!(
    quarters_512:
    transposed_5_of_2 third 0 (1 1 1 1 1),
    transposed_6_of_2 third 1 (1 1 1 1 1 1),
    transposed_7_of_2 fourth 0 (1 1 1 1 1 1 1),
    transposed_8_of_2 fourth 1 (1 1 1 1 1 1 1 1)
);
transposed_in_1!(halves_512: transposed_2_of_4 high 0 (1 1));
transposed_in_2!(halves_512: transposed_3_of_4 high 0 (1 1 1), transposed_4_of_4 high 1 (1 1 1 1));
transposed_in_3!(halves_512: transposed_5_of_4 high 1 (1 1 1 1 1), transposed_6_of_4 high 2 (1 1 1 1 1 1));
transposed_in_4!(
    halves_512 apart:
    transposed_7_of_4 high 2 (1 1 1 1 1 1 1),
    transposed_8_of_4 high 3 (1 1 1 1 1 1 1 1)
);
variable_in_1!(quarters_512: variable_3_of_2 third 0 (1 1 1), variable_4_of_2 fourth 0 (1 1 1 1));
variable_in_2!(
    quarters_512:
    variable_5_of_2 third 0 (1 1 1 1 1),
    variable_6_of_2 third 1 (1 1 1 1 1 1),
    variable_7_of_2 fourth 0 (1 1 1 1 1 1 1),
    variable_8_of_2 fourth 1 (1 1 1 1 1 1 1 1)
);
variable_in_1!(halves_512: variable_2_of_4 high 0 (1 1));
variable_in_2!(halves_512: variable_3_of_4 high 0 (1 1 1), variable_4_of_4 high 1 (1 1 1 1));
variable_in_3!(halves_512: variable_5_of_4 high 1 (1 1 1 1 1), variable_6_of_4 high 2 (1 1 1 1 1 1));
variable_in_4!(halves_512 apart: variable_7_of_4 high 2 (1 1 1 1 1 1 1), variable_8_of_4 high 3 (1 1 1 1 1 1 1 1));

// The parts of the kernels of sections side by side, all in one vector, which take the registers by their numbers,
// as AVX2's do. zmm6 and zmm7 hold the least magnitudes of the states, zmm8 the inputs, zmm9 what is of no
// more use at once, zmm10 zeros, zmm11 the permutation that brings the last section's lane to the front,
// zmm16 up the coefficients, and k1 the lane of the section that begins.

/// The inputs of the sections into `$x`: one from memory for lane 0, `$at` bytes from the first, and the output in
/// `$y` of the lane below for each other.
macro_rules! load {
    ($x:literal, $y:literal, $at:literal) => {
        concat!(
            "valignq zmm",
            $x,
            ", zmm",
            $y,
            ", qword ptr [rsi + ",
            $at,
            "]{{1to8}}, 7\n"
        )
    };
}

/// The same with a 0 for lane 0.
macro_rules! zero {
    ($x:literal, $y:literal, $at:literal) => {
        concat!("valignq zmm", $x, ", zmm", $y, ", zmm10, 7\n")
    };
}

/// The last section's output from its vector `$y` to its place, `$at` bytes from the first.
macro_rules! store {
    ($y:literal, $at:literal) => {
        concat!("vpermpd zmm9, zmm11, zmm", $y, "\nvmovsd [r11 + ", $at, "], xmm9\n")
    };
}

/// No output is stored, as the last section has not begun.
macro_rules! nothing {
    ($y:literal, $at:literal) => {
        ""
    };
}

/// Takes the least magnitudes of the states in `$a` to `$least`.
macro_rules! least {
    ($least:literal, $a:literal) => {
        concat!("vrangepd zmm", $least, ", zmm", $least, ", zmm", $a, ", 10\n")
    };
}

/// One step of sections of direct form I. The registers in their roles are the outputs of the last four steps, the
/// last one's first, and the inputs of the last two; each has the next role after the step.
macro_rules! direct_step {
    ($input:ident, $output:ident, $at:literal, $y1:literal $y2:literal $y3:literal $y4:literal $x1:literal $x2:literal) => {
        concat!(
            $input!($y4, $y4, $at),
            "vmulpd zmm",
            $x2,
            ", zmm",
            $x2,
            ", zmm18\n",
            "vfmadd231pd zmm",
            $x2,
            ", zmm",
            $x1,
            ", zmm17\n",
            "vfmadd231pd zmm",
            $x2,
            ", zmm",
            $y4,
            ", zmm16\n",
            "vfnmadd231pd zmm",
            $x2,
            ", zmm",
            $y2,
            ", zmm20\n",
            "vfnmadd231pd zmm",
            $x2,
            ", zmm",
            $y1,
            ", zmm19\n",
            least!("6", $x2),
            $output!($x2, $at),
        )
    };
}
macro_rules! direct_lag {
    ($input:ident, $output:ident) => {
        concat!(
            direct_step!($input, $output, "0", "0" "1" "2" "3" "4" "5"),
            direct_step!($input, $output, "8", "5" "0" "1" "2" "3" "4"),
            direct_step!($input, $output, "16", "4" "5" "0" "1" "2" "3"),
            direct_step!($input, $output, "24", "3" "4" "5" "0" "1" "2"),
            // Each has gone four roles on, two back from its first.
            "vmovapd zmm9, zmm0
             vmovapd zmm0, zmm2
             vmovapd zmm2, zmm4
             vmovapd zmm4, zmm9
             vmovapd zmm9, zmm1
             vmovapd zmm1, zmm3
             vmovapd zmm3, zmm5
             vmovapd zmm5, zmm9\n"
        )
    };
}
side_by_side!(
    direct, lag: "4", period: "6",
    clear: "vxorpd xmm0, xmm0, xmm0
        vxorpd xmm1, xmm1, xmm1
        vxorpd xmm2, xmm2, xmm2
        vxorpd xmm3, xmm3, xmm3
        vxorpd xmm4, xmm4, xmm4
        vxorpd xmm5, xmm5, xmm5
        vxorpd xmm10, xmm10, xmm10
        vmovq xmm11, [rdi + 72]
        vbroadcastsd zmm6, [rdi + 80]
        vmovupd zmm16, [rdx]
        vmovupd zmm17, [rdx + 64]
        vmovupd zmm18, [rdx + 128]
        vmovupd zmm19, [rdx + 192]
        vmovupd zmm20, [rdx + 256]
        mov r10d, 1",
    head: direct_lag!(load, nothing),
    one: concat!(
        direct_step!(load, store, "0", "0" "1" "2" "3" "4" "5"),
        "vmovapd zmm9, zmm5
         vmovapd zmm5, zmm4
         vmovapd zmm4, zmm3
         vmovapd zmm3, zmm2
         vmovapd zmm2, zmm1
         vmovapd zmm1, zmm0
         vmovapd zmm0, zmm9"
    ),
    round: concat!(
        direct_step!(load, store, "0", "0" "1" "2" "3" "4" "5"),
        direct_step!(load, store, "8", "5" "0" "1" "2" "3" "4"),
        direct_step!(load, store, "16", "4" "5" "0" "1" "2" "3"),
        direct_step!(load, store, "24", "3" "4" "5" "0" "1" "2"),
        direct_step!(load, store, "32", "2" "3" "4" "5" "0" "1"),
        direct_step!(load, store, "40", "1" "2" "3" "4" "5" "0")
    ),
    tail: direct_lag!(zero, store),
    begin: "kmovb k1, r10d
        vbroadcastsd zmm4{{k1}}, [r8]
        vbroadcastsd zmm5{{k1}}, [r8 + 8]
        vbroadcastsd zmm0{{k1}}, [r8 + 16]
        vbroadcastsd zmm1{{k1}}, [r8 + 24]
        vbroadcastsd zmm6{{k1}}, [rdi + 80]
        add r8, 32
        add r10d, r10d",
    end: "vmovupd [r9], zmm0
        vmovupd [r9 + 64], zmm1
        vmovupd [r9 + 128], zmm6
        add r9, 192"
);

/// One step of sections of the transposed direct form II. The registers in their roles are s₁, s₂ and the outputs of
/// the last two steps. After it s₂'s holds s₁, the older outputs' s₂, and s₁'s the outputs.
macro_rules! transposed_step {
    ($input:ident, $output:ident, $at:literal, $s1:literal $s2:literal $y1:literal $y2:literal) => {
        concat!(
            $input!("8", $y2, $at),
            "vfmadd231pd zmm",
            $s2,
            ", zmm8, zmm17\n",
            "vfnmadd231pd zmm",
            $s2,
            ", zmm",
            $s1,
            ", zmm19\n",
            "vmulpd zmm",
            $y2,
            ", zmm8, zmm18\n",
            "vfnmadd231pd zmm",
            $y2,
            ", zmm",
            $s1,
            ", zmm20\n",
            "vfmadd231pd zmm",
            $s1,
            ", zmm8, zmm16\n",
            least!("6", $s2),
            least!("7", $y2),
            $output!($s1, $at),
        )
    };
}
macro_rules! transposed_lag {
    ($input:ident, $output:ident) => {
        concat!(
            transposed_step!($input, $output, "0", "0" "1" "2" "3"),
            transposed_step!($input, $output, "8", "1" "3" "0" "2"),
            "vmovapd zmm9, zmm0
             vmovapd zmm0, zmm3
             vmovapd zmm3, zmm9
             vmovapd zmm9, zmm1
             vmovapd zmm1, zmm2
             vmovapd zmm2, zmm9\n"
        )
    };
}
side_by_side!(
    transposed, lag: "2", period: "4",
    clear: "vxorpd xmm0, xmm0, xmm0
        vxorpd xmm1, xmm1, xmm1
        vxorpd xmm2, xmm2, xmm2
        vxorpd xmm3, xmm3, xmm3
        vxorpd xmm10, xmm10, xmm10
        vmovq xmm11, [rdi + 72]
        vbroadcastsd zmm6, [rdi + 80]
        vmovapd zmm7, zmm6
        vmovupd zmm16, [rdx]
        vmovupd zmm17, [rdx + 64]
        vmovupd zmm18, [rdx + 128]
        vmovupd zmm19, [rdx + 192]
        vmovupd zmm20, [rdx + 256]
        mov r10d, 1",
    head: transposed_lag!(load, nothing),
    one: concat!(
        transposed_step!(load, store, "0", "0" "1" "2" "3"),
        "vmovapd zmm9, zmm0
         vmovapd zmm0, zmm1
         vmovapd zmm1, zmm3
         vmovapd zmm3, zmm2
         vmovapd zmm2, zmm9"
    ),
    round: concat!(
        transposed_step!(load, store, "0", "0" "1" "2" "3"),
        transposed_step!(load, store, "8", "1" "3" "0" "2"),
        transposed_step!(load, store, "16", "3" "2" "1" "0"),
        transposed_step!(load, store, "24", "2" "0" "3" "1")
    ),
    tail: transposed_lag!(zero, store),
    begin: "kmovb k1, r10d
        vbroadcastsd zmm0{{k1}}, [r8]
        vbroadcastsd zmm1{{k1}}, [r8 + 8]
        vbroadcastsd zmm6{{k1}}, [rdi + 80]
        vbroadcastsd zmm7{{k1}}, [rdi + 80]
        add r8, 32
        add r10d, r10d",
    end: "vmovupd [r9], zmm0
        vmovupd [r9 + 64], zmm1
        vmovupd [r9 + 128], zmm6
        vmovupd [r9 + 192], zmm7
        add r9, 256"
);

/// One step of state-variable sections, s₁ and s₂ in zmm0 and zmm1, in the order of AVX2's: the outputs take the
/// place of those of two steps before, `$y₂`.
macro_rules! variable_step {
    ($input:ident, $output:ident, $at:literal, $y2:literal) => {
        concat!(
            $input!("8", $y2, $at),
            "vsubpd zmm9, zmm8, zmm1\n",
            "vmulpd zmm",
            $y2,
            ", zmm1, zmm18\n",
            "vfmadd231pd zmm1, zmm0, zmm20\n",
            "vfmadd231pd zmm1, zmm9, zmm21\n",
            "vfmadd231pd zmm",
            $y2,
            ", zmm0, zmm17\n",
            "vfnmadd231pd zmm0, zmm0, zmm22\n",
            "vfmadd231pd zmm0, zmm9, zmm19\n",
            "vfmadd231pd zmm",
            $y2,
            ", zmm8, zmm16\n",
            least!("6", "0"),
            least!("7", "1"),
            $output!($y2, $at),
        )
    };
}
macro_rules! variable_lag {
    ($input:ident, $output:ident) => {
        concat!(
            variable_step!($input, $output, "0", "3"),
            variable_step!($input, $output, "8", "2")
        )
    };
}
side_by_side!(
    variable, lag: "2", period: "2",
    clear: "vxorpd xmm0, xmm0, xmm0
        vxorpd xmm1, xmm1, xmm1
        vxorpd xmm2, xmm2, xmm2
        vxorpd xmm3, xmm3, xmm3
        vxorpd xmm10, xmm10, xmm10
        vmovq xmm11, [rdi + 72]
        vbroadcastsd zmm6, [rdi + 80]
        vmovapd zmm7, zmm6
        vmovupd zmm16, [rdx]
        vmovupd zmm17, [rdx + 64]
        vmovupd zmm18, [rdx + 128]
        vmovupd zmm19, [rdx + 192]
        vmovupd zmm20, [rdx + 256]
        vmovupd zmm21, [rdx + 320]
        vmovupd zmm22, [rdx + 384]
        mov r10d, 1",
    head: variable_lag!(load, nothing),
    one: concat!(
        variable_step!(load, store, "0", "3"),
        "vmovapd zmm9, zmm2
         vmovapd zmm2, zmm3
         vmovapd zmm3, zmm9"
    ),
    round: variable_lag!(load, store),
    tail: variable_lag!(zero, store),
    begin: "kmovb k1, r10d
        vbroadcastsd zmm0{{k1}}, [r8]
        vbroadcastsd zmm1{{k1}}, [r8 + 8]
        vbroadcastsd zmm6{{k1}}, [rdi + 80]
        vbroadcastsd zmm7{{k1}}, [rdi + 80]
        add r8, 32
        add r10d, r10d",
    end: "vmovupd [r9], zmm0
        vmovupd [r9 + 64], zmm1
        vmovupd [r9 + 128], zmm6
        vmovupd [r9 + 192], zmm7
        add r9, 256"
);
