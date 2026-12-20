// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! Double-double arithmetic: a number held as the unevaluated sum `hi + lo` of two binary64, `hi`
//! the sum rounded to nearest and `lo` what that rounding left, about 106 bits in all. Plans use it
//! where binary64 would round too much while they are made (the twiddles of the FFT, `fft`), and
//! the tests use it for references that binary64 can be measured against.
//!
//! The algorithms are those of Joldes, Muller and Popescu, "Tight and Rigorous Error Bounds for
//! Basic Building Blocks of Double-Word Arithmetic", *ACM Transactions on Mathematical Software*
//! 44(2), 2017, each with the relative error that they prove, u = 2⁻⁵³: the sum of two
//! double-doubles within 3u²/(1 − 4u) (`+`, their Algorithm 6), the product of two within 4u²
//! (`*`, Algorithm 12), the product by a binary64 within 2u²
//! ([`DoubleDouble::mul_f64`], Algorithm 9), and the quotient by one within 3u²
//! ([`DoubleDouble::div_f64`], Algorithm 15). They hold as long as nothing overflows or underflows.

use std::ops::{Add, Mul, Neg, Sub};

use crate::eft::{fast_two_sum, two_product, two_sum};

/// A double-double: the number `hi + lo`, with `hi` that sum rounded to nearest.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DoubleDouble {
    /// The number rounded to binary64.
    pub hi: f64,
    /// What the rounding left, at most half a unit in the last place of `hi`.
    pub lo: f64,
}

/// π/4 as a double-double: 0x3FE921FB54442D18 + 0x3C81A62633145C07.
pub const QUARTER_PI: DoubleDouble = DoubleDouble {
    hi: f64::from_bits(0x3FE9_21FB_5444_2D18),
    lo: f64::from_bits(0x3C81_A626_3314_5C07),
};

impl DoubleDouble {
    /// The double-double of one binary64, exactly.
    #[must_use]
    pub const fn from_f64(x: f64) -> Self {
        Self { hi: x, lo: 0.0 }
    }

    /// The quotient `numerator/denominator` of two integers below 2⁵³, which binary64 holds
    /// exactly, within 3u² of itself.
    ///
    /// # Panics
    ///
    /// If either integer is 2⁵³ or more, or the denominator is 0.
    #[must_use]
    pub fn ratio(numerator: u64, denominator: u64) -> Self {
        assert!(denominator > 0, "a ratio with a denominator");
        Self::from_f64(exact_f64(numerator)).div_f64(exact_f64(denominator))
    }

    /// The number rounded to binary64: `hi`, as `hi` is the sum rounded to nearest.
    #[must_use]
    pub const fn to_f64(self) -> f64 {
        self.hi
    }

    /// self·y, within 2u² of itself (Joldes, Muller and Popescu's Algorithm 9).
    #[must_use]
    pub fn mul_f64(self, y: f64) -> Self {
        let (product, error) = two_product(self.hi, y);
        let (hi, lo) = fast_two_sum(product, self.lo.mul_add(y, error));
        Self { hi, lo }
    }

    /// self/y, within 3u² of itself (Joldes, Muller and Popescu's Algorithm 15).
    #[must_use]
    pub fn div_f64(self, y: f64) -> Self {
        let quotient = self.hi / y;
        let (product, error) = two_product(quotient, y);
        let rest = ((self.hi - product) - error) + self.lo;
        let (hi, lo) = fast_two_sum(quotient, rest / y);
        Self { hi, lo }
    }
}

/// `n` as a binary64, exactly.
///
/// # Panics
///
/// If `n` is 2⁵³ or more, beyond the integers that binary64 holds all of.
#[must_use]
pub fn exact_f64(n: u64) -> f64 {
    assert!(n < 1 << 53, "an integer below 2^53");
    let high = u32::try_from(n >> 32).expect("the high half of a 64-bit integer");
    let low = u32::try_from(n & 0xFFFF_FFFF).expect("the low half of a 64-bit integer");
    // Both halves are exact, the product by 2³² too, and so is their sum, below 2⁵³.
    f64::from(high).mul_add(4_294_967_296.0, f64::from(low))
}

impl Neg for DoubleDouble {
    type Output = Self;

    /// −self, exactly.
    fn neg(self) -> Self {
        Self {
            hi: -self.hi,
            lo: -self.lo,
        }
    }
}

impl Add for DoubleDouble {
    type Output = Self;

    /// self + other, within 3u²/(1 − 4u) of itself (Joldes, Muller and Popescu's Algorithm 6).
    fn add(self, other: Self) -> Self {
        let (sum_hi, sum_lo) = two_sum(self.hi, other.hi);
        let (tail_hi, tail_lo) = two_sum(self.lo, other.lo);
        let (hi, lo) = fast_two_sum(sum_hi, sum_lo + tail_hi);
        let (hi, lo) = fast_two_sum(hi, tail_lo + lo);
        Self { hi, lo }
    }
}

impl Sub for DoubleDouble {
    type Output = Self;

    /// self − other, as the sum of self and −other.
    fn sub(self, other: Self) -> Self {
        self + -other
    }
}

impl Mul for DoubleDouble {
    type Output = Self;

    /// self·other, within 4u² of itself (Joldes, Muller and Popescu's Algorithm 12).
    fn mul(self, other: Self) -> Self {
        let (product, error) = two_product(self.hi, other.hi);
        let tails = self.lo * other.lo;
        let tails = self.hi.mul_add(other.lo, tails);
        let tails = self.lo.mul_add(other.hi, tails);
        let (hi, lo) = fast_two_sum(product, error + tails);
        Self { hi, lo }
    }
}
