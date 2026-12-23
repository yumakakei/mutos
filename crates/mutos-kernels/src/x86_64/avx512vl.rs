// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for x86-64-v4 on vectors of 256 bits. AVX-512 has 32 registers of them, which leaves many for the
//! coefficients of the recursive filters: most processors read no more vectors in a cycle than they multiply, and
//! the samples have to be read as well. Where vectors of 512 bits do no more arithmetic in a cycle than those
//! of 256, or the sections of a cascade fill only one of these, they take the least time.

use super::{paths, several, stages};

butterflies!(of_32_registers: ymm of 32);

/// The kernels of the complex transform's stages.
pub static STAGES: stages::Kernels = stages::Kernels {
    firsts: &[FIRST],
    later: of_32_registers::LATER,
    least: 32,
};

/// The first of these stages, which also serves transforms too short for vectors of 512 bits.
pub const FIRST: stages::First = of_32_registers::FIRST;

allpasses!(two_signals: pairs_vl true);

/// The kernels of the two paths of an elliptic halfband for two signals side by side.
pub static PATHS: paths::Kernels = two_signals::KERNELS;

/// A module of the kernels of the recursive filters for several signals side by side, by what tells of small states: the
/// kinds of vectors for two signals and for four ([`halves_vl`] and [`whole_vl`], or [`halves_bits`] and
/// [`whole_bits`]), and whether by least magnitudes.
macro_rules! several_signals {
    ($module:ident: $halves:ident $whole:ident $least:literal) => {
        pub mod $module {
            use core::arch::naked_asm;

            use super::super::avx2::several;
            use super::super::several as signals;
            use crate::iir::Structure;

            /// The kernels of a structure's sections for two signals side by side, two sections a vector, or for four, one
            /// section a vector; none for more sections than go into four vectors.
            pub fn signals(structure: Structure, signals: usize) -> Option<signals::Kernels> {
                let kernel = |run, vectors, [lag, period]: [usize; 2]| {
                    Some(signals::Kernel {
                        run,
                        rows: several(vectors, signals),
                        lag,
                        period,
                        least: $least,
                        merged: false,
                    })
                };
                Some(match (structure, signals) {
                    (Structure::DirectI, 2) => [
                        kernel(direct_1_of_2, 1, [4, 6]),
                        kernel(direct_2_of_2, 1, [4, 6]),
                        kernel(direct_3_of_2, 2, [4, 12]),
                        kernel(direct_4_of_2, 2, [4, 12]),
                        kernel(direct_5_of_2, 3, [2, 12]),
                        kernel(direct_6_of_2, 3, [2, 12]),
                        kernel(direct_7_of_2, 4, [2, 16]),
                        kernel(direct_8_of_2, 4, [2, 16]),
                    ],
                    (Structure::DirectI, 4) => [
                        kernel(direct_1_of_4, 1, [4, 6]),
                        kernel(direct_2_of_4, 2, [4, 12]),
                        kernel(direct_3_of_4, 3, [2, 12]),
                        kernel(direct_4_of_4, 4, [2, 16]),
                        None,
                        None,
                        None,
                        None,
                    ],
                    (Structure::TransposedII, 2) => [
                        kernel(transposed_1_of_2, 1, [2, 4]),
                        kernel(transposed_2_of_2, 1, [2, 4]),
                        kernel(transposed_3_of_2, 2, [2, 4]),
                        kernel(transposed_4_of_2, 2, [2, 4]),
                        kernel(transposed_5_of_2, 3, [1, 3]),
                        kernel(transposed_6_of_2, 3, [1, 3]),
                        kernel(transposed_7_of_2, 4, [1, 3]),
                        kernel(transposed_8_of_2, 4, [1, 3]),
                    ],
                    (Structure::TransposedII, 4) => [
                        kernel(transposed_1_of_4, 1, [2, 4]),
                        kernel(transposed_2_of_4, 2, [2, 4]),
                        kernel(transposed_3_of_4, 3, [1, 6]),
                        kernel(transposed_4_of_4, 4, [1, 6]),
                        None,
                        None,
                        None,
                        None,
                    ],
                    (Structure::StateVariable, 2) => [
                        kernel(variable_1_of_2, 1, [2, 2]),
                        kernel(variable_2_of_2, 1, [2, 2]),
                        kernel(variable_3_of_2, 2, [2, 2]),
                        kernel(variable_4_of_2, 2, [2, 2]),
                        kernel(variable_5_of_2, 3, [1, 1]),
                        kernel(variable_6_of_2, 3, [1, 1]),
                        kernel(variable_7_of_2, 4, [1, 1]),
                        kernel(variable_8_of_2, 4, [1, 1]),
                    ],
                    (Structure::StateVariable, 4) => [
                        kernel(variable_1_of_4, 1, [2, 2]),
                        kernel(variable_2_of_4, 2, [2, 2]),
                        kernel(variable_3_of_4, 3, [1, 2]),
                        kernel(variable_4_of_4, 4, [1, 2]),
                        None,
                        None,
                        None,
                        None,
                    ],
                    _ => return None,
                })
            }

            // The kernels by their sections and signals, each with the outputs of its last section and the vector where this lies;
            // the samples of four signals come for two steps at once.
            direct_in_1!($halves r32 ones: direct_1_of_2 low 0 (1), direct_2_of_2 high 0 (1 1));
            direct_in_2!($halves r32 ones: direct_3_of_2 high 0 (1 1 1), direct_4_of_2 high 1 (1 1 1 1));
            direct_in_3!($halves r32 ones: direct_5_of_2 high 1 (1 1 1 1 1), direct_6_of_2 high 2 (1 1 1 1 1 1));
            direct_in_4!($halves r32 ones: direct_7_of_2 high 2 (1 1 1 1 1 1 1), direct_8_of_2 high 3 (1 1 1 1 1 1 1 1));
            direct_in_1!($whole r32 pairs: direct_1_of_4 all 0 (1));
            direct_in_2!($whole r32 pairs: direct_2_of_4 all 1 (1 1));
            direct_in_3!($whole r32 pairs: direct_3_of_4 all 2 (1 1 1));
            direct_in_4!($whole r32 pairs: direct_4_of_4 all 3 (1 1 1 1));
            transposed_in_1!($halves r32 ones: transposed_1_of_2 low 0 (1), transposed_2_of_2 high 0 (1 1));
            transposed_in_2!($halves r32 ones: transposed_3_of_2 high 0 (1 1 1), transposed_4_of_2 high 1 (1 1 1 1));
            transposed_in_3!($halves r32 ones: transposed_5_of_2 high 1 (1 1 1 1 1), transposed_6_of_2 high 2 (1 1 1 1 1 1));
            transposed_in_4!(
                $halves r32 ones:
                transposed_7_of_2 high 2 (1 1 1 1 1 1 1),
                transposed_8_of_2 high 3 (1 1 1 1 1 1 1 1)
            );
            transposed_in_1!($whole r32 pairs: transposed_1_of_4 all 0 (1));
            transposed_in_2!($whole r32 pairs: transposed_2_of_4 all 1 (1 1));
            transposed_in_3!($whole r32 pairs: transposed_3_of_4 all 2 (1 1 1));
            transposed_in_4!($whole r32 pairs: transposed_4_of_4 all 3 (1 1 1 1));
            variable_in_1!($halves r32 ones: variable_1_of_2 low 0 (1), variable_2_of_2 high 0 (1 1));
            variable_in_2!($halves r32 ones: variable_3_of_2 high 0 (1 1 1), variable_4_of_2 high 1 (1 1 1 1));
            variable_in_3!($halves r32 ones: variable_5_of_2 high 1 (1 1 1 1 1), variable_6_of_2 high 2 (1 1 1 1 1 1));
            variable_in_4!($halves r32 ones: variable_7_of_2 high 2 (1 1 1 1 1 1 1), variable_8_of_2 high 3 (1 1 1 1 1 1 1 1));
            variable_in_1!($whole r32 pairs: variable_1_of_4 all 0 (1));
            variable_in_2!($whole r32 pairs: variable_2_of_4 all 1 (1 1));
            variable_in_3!($whole r32 pairs: variable_3_of_4 all 2 (1 1 1));
            variable_in_4!($whole r32 pairs: variable_4_of_4 all 3 (1 1 1 1));
        }
    };
}
several_signals!(ranges: halves_vl whole_vl true);
several_signals!(integers: halves_bits whole_bits false);
