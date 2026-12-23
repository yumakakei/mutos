// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels for x86-64-v4 on vectors of 256 bits. AVX-512 has 32 registers of them, which leaves many for
//! coefficients: most processors read no more vectors in a cycle than they multiply, and the samples have to be read as
//! well. And its masks put what they read into some lanes alone. Where vectors of 512 bits do no more arithmetic in a
//! cycle than those of 256, or the data fill only one of these, they take the least time.

use super::{paths, stages};

butterflies!(of_32_registers: ymm of 32);

/// The kernels of the complex transform's stages.
pub static STAGES: stages::Kernels = stages::Kernels {
    firsts: &[FIRST],
    later: of_32_registers::LATER,
    least: 32,
};

/// The first of these stages, which also serves transforms too short for vectors of 512 bits.
pub const FIRST: stages::First = of_32_registers::FIRST;

allpasses!(two_signals: pairs_vl);

/// The kernels of the two paths of an elliptic halfband for two signals side by side.
pub static PATHS: paths::Kernels = two_signals::KERNELS;
