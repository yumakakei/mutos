// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Exact sums of binary64 numbers, held as nonoverlapping expansions (Shewchuk, "Adaptive Precision
//! Floating-Point Arithmetic and Fast Robust Geometric Predicates", *Discrete & Computational
//! Geometry* 18, 1997, §2): the references against which the tests measure the sums of the kernels.

use mutos_kernels::eft::two_sum;

/// A sum of binary64 numbers held exactly, as long as no step of it overflows: binary64 parts whose
/// sum it is, each nonzero, in order of increasing magnitude, and none overlapping the next.
#[derive(Debug, Clone, Default)]
pub struct Exact {
    /// The parts, the least first.
    parts: Vec<f64>,
}

impl Exact {
    /// The exact sum of `numbers`.
    #[must_use]
    pub fn of(numbers: impl IntoIterator<Item = f64>) -> Self {
        let mut sum = Self::default();
        for number in numbers {
            sum.add(number);
        }
        sum
    }

    /// Adds `x` exactly: Shewchuk's GROW-EXPANSION, which leaves out the parts that are zero, so
    /// that the parts stay nonoverlapping and in order.
    pub fn add(&mut self, x: f64) {
        let mut carried = x;
        let parts = std::mem::take(&mut self.parts);
        for part in parts {
            let (sum, error) = two_sum(carried, part);
            carried = sum;
            if error != 0.0 {
                self.parts.push(error);
            }
        }
        if carried != 0.0 {
            self.parts.push(carried);
        }
    }

    /// The sum rounded to binary64, as the parts added from the least to the greatest round it:
    /// within a few units of rounding of the sum, relatively, which is all that the tests need of
    /// it.
    #[must_use]
    pub fn approximate(&self) -> f64 {
        self.parts.iter().fold(0.0, |sum, part| sum + part)
    }
}
