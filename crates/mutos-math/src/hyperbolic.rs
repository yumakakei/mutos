// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The hyperbolic functions of signals: tanh x, and ln cosh x, whose derivative it is, as antiderivative antialiasing
//! takes them (docs/ALGORITHMS.md §2.4).
//!
//! Both rest on eˣ − 1 as a double-double, which loses nothing where x is small: tanh x = n/(n + 2) with n = e²ˣ − 1, and
//! ln cosh x = ln(1 + c), c = cosh x − 1 = n²/(2(n + 1)) with n = eˣ − 1.

#![expect(clippy::inline_always, reason = "loops over these are to run in vectors")]

use crate::dd::LN_2;
use crate::eft::{fast_two_sum, two_product};
use crate::exponential::expm1_parts;
use crate::logarithm::log2p1_parts;
use crate::quotient;

/// From here on tanh x rounds to 1, and ln cosh x is x − ln 2 within 2⁻⁶³, in units in whose last place what binary64
/// leaves of ln 2 is below 0.007.
const FAR: f64 = 22.0;

/// tanh x.
#[inline]
#[must_use]
pub fn tanh(x: f64) -> f64 {
    let a = up_to_far(x.abs());
    let (n, n_lo) = expm1_parts(a + a);
    let larger = if n > 2.0 { n } else { 2.0 };
    let smaller = if n < 2.0 { n } else { 2.0 };
    let (d, d_lo) = fast_two_sum(larger, smaller);
    let (hi, lo) = quotient((n, n_lo), (d, d_lo + n_lo));
    (hi + lo).copysign(x)
}

/// ln cosh x.
#[inline]
#[must_use]
pub fn ln_cosh(x: f64) -> f64 {
    let (c, c_lo) = cosh_less_one(x);
    ln_cosh_of(x, ln_of_one_more(c, c_lo))
}

/// The smaller of a number and [`FAR`], and NaN for NaN.
#[inline(always)]
fn up_to_far(a: f64) -> f64 {
    if a > FAR { FAR } else { a }
}

/// cosh x − 1 as two parts, the second some 2⁻⁵³ of the first, up to x = [`FAR`] in size, and there from it on.
#[inline(always)]
pub(crate) fn cosh_less_one(x: f64) -> (f64, f64) {
    let (n, n_lo) = expm1_parts(up_to_far(x.abs()));
    // 1 is a multiple of the last place of the sum, so that the difference is exact though n may be the larger.
    let (d, d_lo) = fast_two_sum(1.0, n);
    let (m, m_lo) = two_product(n, n);
    let twice = n + n;
    quotient((m, twice.mul_add(n_lo, m_lo)), (d + d, 2.0 * (d_lo + n_lo)))
}

/// ln(1 + c) of the two parts of [`cosh_less_one`].
#[inline(always)]
pub(crate) fn ln_of_one_more(c: f64, c_lo: f64) -> f64 {
    let (hi, lo) = log2p1_parts(c, Some(c_lo));
    let (p, p_lo) = two_product(hi, LN_2.hi);
    p + lo.mul_add(LN_2.hi, hi.mul_add(LN_2.lo, p_lo))
}

/// ln cosh x from [`ln_of_one_more`], which it is up to [`FAR`].
#[inline(always)]
pub(crate) fn ln_cosh_of(x: f64, near: f64) -> f64 {
    let a = x.abs();
    let far = a - LN_2.hi;
    if a > FAR { far } else { near }
}
