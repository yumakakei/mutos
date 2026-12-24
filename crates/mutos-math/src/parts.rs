// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the functions of signals are made of: the steps that several of them take.

#![expect(clippy::inline_always, reason = "loops over the functions are to run in vectors")]

/// A table that begins at a cache line.
#[derive(Debug)]
#[repr(C, align(64))]
pub struct Table<T>(pub T);

/// 2⁵² + 2⁵¹, between whose neighbours lies 1: a number below 2⁵¹ in size added to it is rounded to the nearest whole
/// one, a tie to the even one, which stands in the lowest bits of the sum.
pub const SHIFT: f64 = 6_755_399_441_055_744.0;

/// The same for numbers in steps of 1/128.
pub const SHIFT_STEPS: f64 = SHIFT / 128.0;

/// The row of a table of 128 that the lowest bits of a number tell.
#[inline(always)]
pub fn row(n: u64) -> usize {
    usize::try_from(n & 127).unwrap_or(0)
}

/// c₀ + c₁x + c₂x² + ⋯ by Horner's scheme in fused steps.
#[inline(always)]
pub fn horner<const N: usize>(coefficients: &[f64; N], x: f64) -> f64 {
    let Some((&last, others)) = coefficients.split_last() else {
        return 0.0;
    };
    others.iter().rev().fold(last, |sum, &c| sum.mul_add(x, c))
}

/// a + bc as the rounded sum s and what its rounding left, itself rounded: s + (a − s + bc). a − s is exact where the
/// sum is from a/2 to 2a, or a is 0, or its last place is no finer than 2⁻⁵³ of a − s; every sum here is one of these.
#[inline(always)]
pub fn fused_sum(a: f64, b: f64, c: f64) -> (f64, f64) {
    let sum = b.mul_add(c, a);
    (sum, b.mul_add(c, a - sum))
}

/// The quotient of two numbers in two parts, as a rounded one and what is left, itself rounded. The products of what is
/// left and the divisor's second part are left out: this has to be about u of the first, and the dividend's need not be.
#[inline(always)]
pub fn quotient((n, n_lo): (f64, f64), (d, d_lo): (f64, f64)) -> (f64, f64) {
    let inverse = 1.0 / d;
    let q = n * inverse;
    let rest = q.mul_add(-d_lo, q.mul_add(-d, n) + n_lo);
    (q, rest * inverse)
}
