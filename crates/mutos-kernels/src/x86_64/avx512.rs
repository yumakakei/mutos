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
use super::halfbands::joined;
use super::side_by_side::side_by_side;
use super::{avx2, avx512vl, bins, paths, several as signals, stages, windowed};
use crate::iir::Structure;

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

allpasses!(four_signals: pairs_512 true);

/// The kernels of the two paths of an elliptic halfband for four signals side by side.
pub static PATHS: paths::Kernels = four_signals::KERNELS;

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
/// sections a vector; none for so few sections that one vector of 256 bits has room for them.
pub fn signals(structure: Structure, signals: usize) -> Option<signals::Kernels> {
    let kernel = |run, vectors, [lag, period]: [usize; 2]| {
        Some(signals::Kernel {
            run,
            rows: several(vectors, signals),
            lag,
            period,
            least: true,
            merged: false,
        })
    };
    Some(match (structure, signals) {
        (Structure::DirectI, 2) => [
            None,
            None,
            kernel(direct_3_of_2, 1, [4, 6]),
            kernel(direct_4_of_2, 1, [4, 6]),
            kernel(direct_5_of_2, 2, [4, 12]),
            kernel(direct_6_of_2, 2, [4, 12]),
            kernel(direct_7_of_2, 2, [4, 12]),
            kernel(direct_8_of_2, 2, [4, 12]),
        ],
        (Structure::DirectI, 4) => [
            None,
            kernel(direct_2_of_4, 1, [4, 6]),
            kernel(direct_3_of_4, 2, [4, 12]),
            kernel(direct_4_of_4, 2, [4, 12]),
            kernel(direct_5_of_4, 3, [2, 12]),
            kernel(direct_6_of_4, 3, [2, 12]),
            kernel(direct_7_of_4, 4, [2, 16]),
            kernel(direct_8_of_4, 4, [2, 16]),
        ],
        (Structure::TransposedII, 2) => [
            None,
            None,
            kernel(transposed_3_of_2, 1, [2, 4]),
            kernel(transposed_4_of_2, 1, [2, 4]),
            kernel(transposed_5_of_2, 2, [2, 4]),
            kernel(transposed_6_of_2, 2, [2, 4]),
            kernel(transposed_7_of_2, 2, [2, 4]),
            kernel(transposed_8_of_2, 2, [2, 4]),
        ],
        (Structure::TransposedII, 4) => [
            None,
            kernel(transposed_2_of_4, 1, [2, 4]),
            kernel(transposed_3_of_4, 2, [2, 4]),
            kernel(transposed_4_of_4, 2, [2, 4]),
            kernel(transposed_5_of_4, 3, [1, 6]),
            kernel(transposed_6_of_4, 3, [1, 6]),
            kernel(transposed_7_of_4, 4, [1, 6]),
            kernel(transposed_8_of_4, 4, [1, 6]),
        ],
        (Structure::StateVariable, 2) => [
            None,
            None,
            kernel(variable_3_of_2, 1, [2, 2]),
            kernel(variable_4_of_2, 1, [2, 2]),
            kernel(variable_5_of_2, 2, [2, 2]),
            kernel(variable_6_of_2, 2, [2, 2]),
            kernel(variable_7_of_2, 2, [2, 2]),
            kernel(variable_8_of_2, 2, [2, 2]),
        ],
        (Structure::StateVariable, 4) => [
            None,
            kernel(variable_2_of_4, 1, [2, 2]),
            kernel(variable_3_of_4, 2, [2, 2]),
            kernel(variable_4_of_4, 2, [2, 2]),
            kernel(variable_5_of_4, 3, [1, 2]),
            kernel(variable_6_of_4, 3, [1, 2]),
            kernel(variable_7_of_4, 4, [1, 2]),
            kernel(variable_8_of_4, 4, [1, 2]),
        ],
        _ => return None,
    })
}

// The kernels by their sections and signals, each with the outputs of its last section and the vector where this lies;
// the samples of four signals come for two steps at once.
direct_in_1!(quarters_512 r32 ones: direct_3_of_2 third 0 (1 1 1), direct_4_of_2 fourth 0 (1 1 1 1));
direct_in_2!(
    quarters_512 r32 ones:
    direct_5_of_2 third 0 (1 1 1 1 1),
    direct_6_of_2 third 1 (1 1 1 1 1 1),
    direct_7_of_2 fourth 0 (1 1 1 1 1 1 1),
    direct_8_of_2 fourth 1 (1 1 1 1 1 1 1 1)
);
direct_in_1!(halves_512 r32 pairs: direct_2_of_4 high 0 (1 1));
direct_in_2!(halves_512 r32 pairs: direct_3_of_4 high 0 (1 1 1), direct_4_of_4 high 1 (1 1 1 1));
direct_in_3!(halves_512 r32 pairs: direct_5_of_4 high 1 (1 1 1 1 1), direct_6_of_4 high 2 (1 1 1 1 1 1));
direct_in_4!(halves_512 r32 pairs: direct_7_of_4 high 2 (1 1 1 1 1 1 1), direct_8_of_4 high 3 (1 1 1 1 1 1 1 1));
transposed_in_1!(quarters_512 r32 ones: transposed_3_of_2 third 0 (1 1 1), transposed_4_of_2 fourth 0 (1 1 1 1));
transposed_in_2!(
    quarters_512 r32 ones:
    transposed_5_of_2 third 0 (1 1 1 1 1),
    transposed_6_of_2 third 1 (1 1 1 1 1 1),
    transposed_7_of_2 fourth 0 (1 1 1 1 1 1 1),
    transposed_8_of_2 fourth 1 (1 1 1 1 1 1 1 1)
);
transposed_in_1!(halves_512 r32 pairs: transposed_2_of_4 high 0 (1 1));
transposed_in_2!(halves_512 r32 pairs: transposed_3_of_4 high 0 (1 1 1), transposed_4_of_4 high 1 (1 1 1 1));
transposed_in_3!(halves_512 r32 pairs: transposed_5_of_4 high 1 (1 1 1 1 1), transposed_6_of_4 high 2 (1 1 1 1 1 1));
transposed_in_4!(
    halves_512 r32 pairs:
    transposed_7_of_4 high 2 (1 1 1 1 1 1 1),
    transposed_8_of_4 high 3 (1 1 1 1 1 1 1 1)
);
variable_in_1!(quarters_512 r32 ones: variable_3_of_2 third 0 (1 1 1), variable_4_of_2 fourth 0 (1 1 1 1));
variable_in_2!(
    quarters_512 r32 ones:
    variable_5_of_2 third 0 (1 1 1 1 1),
    variable_6_of_2 third 1 (1 1 1 1 1 1),
    variable_7_of_2 fourth 0 (1 1 1 1 1 1 1),
    variable_8_of_2 fourth 1 (1 1 1 1 1 1 1 1)
);
variable_in_1!(halves_512 r32 pairs: variable_2_of_4 high 0 (1 1));
variable_in_2!(halves_512 r32 pairs: variable_3_of_4 high 0 (1 1 1), variable_4_of_4 high 1 (1 1 1 1));
variable_in_3!(halves_512 r32 pairs: variable_5_of_4 high 1 (1 1 1 1 1), variable_6_of_4 high 2 (1 1 1 1 1 1));
variable_in_4!(halves_512 r32 pairs: variable_7_of_4 high 2 (1 1 1 1 1 1 1), variable_8_of_4 high 3 (1 1 1 1 1 1 1 1));

// The parts of the kernels of sections side by side, all in one vector, which take the registers by their numbers,
// as AVX2's do. zmm6 and zmm7 hold the least magnitudes of the states, to which a section's end adds these 0
// times, so that they are no numbers where the states are not finite; zmm8 the inputs, zmm9 what is of no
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
    end: "vfmadd231pd zmm6, zmm0, zmm10
        vmovupd [r9], zmm0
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
    end: "vfmadd231pd zmm6, zmm0, zmm10
        vfmadd231pd zmm7, zmm1, zmm10
        vmovupd [r9], zmm0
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
    end: "vfmadd231pd zmm6, zmm0, zmm10
        vfmadd231pd zmm7, zmm1, zmm10
        vmovupd [r9], zmm0
        vmovupd [r9 + 64], zmm1
        vmovupd [r9 + 128], zmm6
        vmovupd [r9 + 192], zmm7
        add r9, 256"
);
