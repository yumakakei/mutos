// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The numbers that the functions of signals take from memory: the tables, and the constants as the kernels take them.

use crate::dd::{LN_2, LOG2_E};
use crate::parts::{SHIFT, SHIFT_STEPS, SHIFT_TURNS};
use crate::tables::{
    COSINE_TAIL, DECIBELS, DECIBELS_LO, EXP_PER, EXP_STEP, EXP_STEP_LO, EXP_TAIL, EXP2_TAIL, EXP2M1_TAIL, EXPM1_TAIL,
    FIRST_MANTISSA, GAIN_PER, GAIN_RATE, GAIN_STEP, GAIN_STEP_LO, GAIN_TAIL, LOG2_TAIL, LOGARITHMS, POWERS, SINE_TAIL,
    TURNS,
};

/// All of them, from a cache line on. A constant is there four times over, for a vector of 256 bits to read; the kernels
/// know it by its place, and the tables by how many bytes on they lie.
#[derive(Debug)]
#[repr(C, align(64))]
pub struct Numbers {
    constants: [[f64; 4]; 72],
    pub powers: [[u64; 2]; 128],
    pub logarithms: [[u64; 4]; 128],
    pub turns: [[u64; 4]; 161],
}

const _: () = assert!(
    core::mem::offset_of!(Numbers, powers) == 2304
        && core::mem::offset_of!(Numbers, logarithms) == 4352
        && core::mem::offset_of!(Numbers, turns) == 8448,
    "the places that the kernels know"
);

/// A constant given by its bits.
const fn raw(bits: u64) -> f64 {
    f64::from_bits(bits)
}

/// The number before this one, by whose bits numbers from it on are told.
const fn below(x: f64) -> f64 {
    f64::from_bits(x.to_bits() - 1)
}

/// Each number four times over.
const fn spread<const N: usize>(numbers: &[f64; N]) -> [[f64; 4]; N] {
    let mut out = [[0.0; 4]; N];
    let mut i = 0;
    while i < N {
        out[i] = [numbers[i]; 4];
        i += 1;
    }
    out
}

pub static NUMBERS: Numbers = Numbers {
    #[rustfmt::skip] // As many a line as belong together, after the place of the first.
    constants: spread(&[
        /* 0 */ SHIFT_STEPS, SHIFT,
        /* 2 */ raw(0x7FFF_FFFF_FFFF_FFFF), raw(0x8000_0000_0000_0000), raw(0x8000_0000_8000_0000),
        /* 5 */ 1.0, 2.0,
        /* 7 */ below(1022.0), LN_2.hi, EXP2_TAIL[0], EXP2_TAIL[1], EXP2_TAIL[2], EXP2_TAIL[3],
        /* 13 */ below(708.0), EXP_PER, EXP_STEP, EXP_STEP_LO, EXP_TAIL[0], EXP_TAIL[1], EXP_TAIL[2], EXP_TAIL[3],
        /* 21 */ below(6150.0), GAIN_PER, GAIN_STEP, GAIN_STEP_LO, GAIN_RATE,
        /* 26 */ GAIN_TAIL[0], GAIN_TAIL[1], GAIN_TAIL[2], GAIN_TAIL[3],
        /* 30 */ -60.0, below(52.0), LN_2.lo,
        /* 33 */ EXP2M1_TAIL[0], EXP2M1_TAIL[1], EXP2M1_TAIL[2], EXP2M1_TAIL[3], EXP2M1_TAIL[4],
        /* 38: added to the bits of a positive normal number, they stay below the next, signed */
        raw(0x7FF0_0000_0000_0000), raw(0xFFDF_FFFF_FFFF_FFFF),
        /* 40 */ raw(FIRST_MANTISSA), raw(0xFFF0_0000_0000_0000), raw(0x4330_0000_0000_0800), 4_503_599_627_372_544.0,
        /* 44 */ LOG2_E.hi, LOG2_E.lo,
        /* 46 */ LOG2_TAIL[0], LOG2_TAIL[1], LOG2_TAIL[2], LOG2_TAIL[3], LOG2_TAIL[4], LOG2_TAIL[5], LOG2_TAIL[6],
        /* 53 */ DECIBELS, DECIBELS_LO,
        /* 55: the same for the numbers from 2^-53 to 2^52 */ raw(0x4360_0000_0000_0000), raw(0x868F_FFFF_FFFF_FFFF),
        /* 57 */ EXPM1_TAIL[0], EXPM1_TAIL[1], EXPM1_TAIL[2], EXPM1_TAIL[3], EXPM1_TAIL[4], 22.0,
        /* 63 */ SINE_TAIL[0], SINE_TAIL[1], SINE_TAIL[2], COSINE_TAIL[0], COSINE_TAIL[1], COSINE_TAIL[2],
        /* 69 */ 0.5, SHIFT_TURNS, -1.0,
    ]),
    powers: POWERS,
    logarithms: LOGARITHMS,
    turns: TURNS,
};
