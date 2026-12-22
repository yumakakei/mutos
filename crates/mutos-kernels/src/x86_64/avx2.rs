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
use super::halfbands::joined;
use super::side_by_side::side_by_side;
use super::{paths, several as signals, stages, windowed};
use crate::iir::Structure;

butterflies!(of_16_registers: ymm of 16);
butterflies!(by_additions: ymm of 16 by additions);

/// The kernels of the complex transform's stages.
pub static STAGES: stages::Kernels = stages::Kernels {
    firsts: &[of_16_registers::FIRST],
    later: of_16_registers::LATER,
};

/// Those for AMD's Zen 3, whose shuffles across the halves of a vector take the units of products: the first stage takes its
/// sums by additions, which leave those units to the shuffles. Fused steps with a factor of 1 made a loop of the stage take
/// 1.23 cycles a number there, where additions take 1.12, and 1.33 of pairs, where they take 1.29.
pub static STAGES_ZEN3: stages::Kernels = stages::Kernels {
    firsts: &[by_additions::FIRST],
    later: of_16_registers::LATER,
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
        0..4 => None,
        4..16 => Some(ALONE),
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

allpasses!(one_signal: pair_128 false);
allpasses!(two_signals: pairs_256 false);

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

/// How the sections of this many signals lie in vectors.
pub const fn several(vectors: usize, signals: usize) -> Rows {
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
            kernel(direct_1_of_2, 1, [4, 6, 24]),
            kernel(direct_2_of_2, 1, [4, 6, 1]),
            kernel(direct_3_of_2, 2, [4, 12, 1]),
            kernel(direct_4_of_2, 2, [4, 12, 1]),
            kernel(direct_5_of_2, 3, [2, 12, 1]),
            kernel(direct_6_of_2, 3, [2, 12, 1]),
            None,
            None,
        ],
        (Structure::DirectI, 4) => [
            kernel(direct_1_of_4, 1, [4, 6, 1]),
            kernel(direct_2_of_4, 2, [4, 12, 1]),
            kernel(direct_3_of_4, 3, [2, 12, 1]),
            None,
            None,
            None,
            None,
            None,
        ],
        (Structure::TransposedII, 2) => [
            kernel(transposed_1_of_2, 1, [2, 4, 1]),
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
// The samples of four signals come for two steps at once where that takes less time.
direct_in_1!(halves_256 r16 ones: direct_1_of_2 low 0 (1), direct_2_of_2 high 0 (1 1));
direct_in_2!(halves_256 r16 ones: direct_3_of_2 high 0 (1 1 1), direct_4_of_2 high 1 (1 1 1 1));
direct_in_3!(halves_256 r16 ones: direct_5_of_2 high 1 (1 1 1 1 1), direct_6_of_2 high 2 (1 1 1 1 1 1));
direct_in_1!(whole_256 r16 pairs: direct_1_of_4 all 0 (1));
direct_in_2!(whole_256 r16 pairs: direct_2_of_4 all 1 (1 1));
direct_in_3!(whole_256 r16 ones: direct_3_of_4 all 2 (1 1 1));
transposed_in_1!(halves_256 r16 ones: transposed_1_of_2 low 0 (1), transposed_2_of_2 high 0 (1 1));
transposed_in_2!(halves_256 r16 ones: transposed_3_of_2 high 0 (1 1 1), transposed_4_of_2 high 1 (1 1 1 1));
transposed_in_3!(halves_256 r16 ones: transposed_5_of_2 high 1 (1 1 1 1 1), transposed_6_of_2 high 2 (1 1 1 1 1 1));
transposed_in_4!(
    halves_256 r16 ones:
    transposed_7_of_2 high 2 (1 1 1 1 1 1 1),
    transposed_8_of_2 high 3 (1 1 1 1 1 1 1 1)
);
transposed_in_1!(whole_256 r16 pairs: transposed_1_of_4 all 0 (1));
transposed_in_2!(whole_256 r16 pairs: transposed_2_of_4 all 1 (1 1));
transposed_in_3!(whole_256 r16 ones: transposed_3_of_4 all 2 (1 1 1));
transposed_in_4!(whole_256 r16 ones: transposed_4_of_4 all 3 (1 1 1 1));
variable_in_1!(halves_256 r16 ones: variable_1_of_2 low 0 (1), variable_2_of_2 high 0 (1 1));
variable_in_2!(halves_256 r16 ones: variable_3_of_2 high 0 (1 1 1), variable_4_of_2 high 1 (1 1 1 1));
variable_in_3!(halves_256 r16 ones: variable_5_of_2 high 1 (1 1 1 1 1), variable_6_of_2 high 2 (1 1 1 1 1 1));
variable_in_4!(halves_256 r16 ones: variable_7_of_2 high 2 (1 1 1 1 1 1 1), variable_8_of_2 high 3 (1 1 1 1 1 1 1 1));
variable_in_1!(whole_256 r16 ones: variable_1_of_4 all 0 (1));
variable_in_2!(whole_256 r16 ones: variable_2_of_4 all 1 (1 1));
variable_in_3!(whole_256 r16 ones: variable_3_of_4 all 2 (1 1 1));
variable_in_4!(whole_256 r16 ones: variable_4_of_4 all 3 (1 1 1 1));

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
