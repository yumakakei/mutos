// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Fractions as values: a third of a beat, or the rate of a sound that goes with a film at 24000/1001 pictures a second, neither of
//! which is a binary64.

use std::fmt;

/// A quotient of two whole numbers that is none itself, in lowest terms.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fraction {
    numerator: i64,
    denominator: i64,
}

impl Fraction {
    /// The quotient of two whole numbers. None where it is a whole number, the divisor is 0, or one of the two is −2⁶³ still in
    /// lowest terms.
    #[must_use]
    pub fn new(numerator: i64, denominator: i64) -> Option<Self> {
        let (mut a, mut b) = (numerator.unsigned_abs(), denominator.unsigned_abs());
        while b > 0 {
            (a, b) = (b, a % b);
        }
        let [n, d] = [numerator, denominator].map(|x| i64::try_from(x.unsigned_abs().checked_div(a)?).ok());
        let (n, d) = (n?, d?);
        let is_negative = (numerator < 0) != (denominator < 0);
        (d > 1).then_some(Self {
            numerator: if is_negative { -n } else { n },
            denominator: d,
        })
    }

    /// The numerator, with the sign.
    #[must_use]
    pub const fn numerator(self) -> i64 {
        self.numerator
    }

    /// The denominator, at least 2.
    #[must_use]
    pub const fn denominator(self) -> i64 {
        self.denominator
    }

    /// The nearest binary64. Half-way between two of them lies only a numerator of more than 53 digits over a power of two: of the
    /// two, this gives the one whose last digit is 0.
    #[must_use]
    pub fn to_f64(self) -> f64 {
        let (n, d) = (
            u128::from(self.numerator.unsigned_abs()),
            u128::from(self.denominator.unsigned_abs()),
        );
        // At least 63 digits of the quotient before the point, and in the last of them whether anything follows.
        let up = n.leading_zeros() - 1;
        let scaled = n << up;
        let quotient = (scaled / d) | u128::from(scaled % d > 0);
        // All but 53 of them are rounded away: up where more than a half goes, or half and the last digit left is 1.
        let beyond = 128 - quotient.leading_zeros() - 53;
        let (whole, rest, half) = (quotient >> beyond, quotient & ((1 << beyond) - 1), 1 << (beyond - 1));
        let whole = whole + u128::from(rest > half || (rest == half && whole % 2 == 1));
        let [high, low] =
            [whole >> 32, whole & 0xFFFF_FFFF].map(|half| u32::try_from(half).map_or(f64::NAN, f64::from));
        let size = (high * 4_294_967_296.0 + low) * power(i64::from(beyond) - i64::from(up));
        if self.numerator < 0 { -size } else { size }
    }
}

/// 2ᵏ, as far as it is a normal number.
fn power(k: i64) -> f64 {
    f64::from_bits(u64::try_from(1023 + k).map_or(0, |exponent| exponent << 52))
}

impl fmt::Debug for Fraction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.numerator, self.denominator)
    }
}

#[cfg(test)]
mod tests {
    use super::Fraction;

    #[test]
    fn a_quotient_is_in_lowest_terms_and_no_whole_number() {
        let told = |n, d| Fraction::new(n, d).map(|own| (own.numerator(), own.denominator()));
        assert_eq!(told(2, 6), Some((1, 3)));
        assert_eq!(told(48_000_000, 1001), Some((48_000_000, 1001)));
        for (n, d) in [(3, -6), (-3, 6), (-1, 2)] {
            assert_eq!(told(n, d), Some((-1, 2)));
        }
        assert_eq!(told(i64::MIN, -6), Some((1 << 62, 3)));
        for (n, d) in [
            (6, 3),
            (0, 5),
            (1, 0),
            (0, 0),
            (1, i64::MIN),
            (i64::MIN, 3),
            (i64::MIN, 1),
        ] {
            assert_eq!(told(n, d), None, "{n}/{d}");
        }
    }

    /// The nearest binary64 by long division: digit by digit, until 53 have come, and then by what is left.
    fn by_digits(n: i64, d: i64) -> f64 {
        let (size, d) = (u128::from(n.unsigned_abs()), u128::from(d.unsigned_abs()));
        let (mut rest, mut below) = (size, 0);
        let mut unit = d;
        while unit <= rest / 2 {
            unit *= 2;
            below += 1;
        }
        while unit > rest {
            rest *= 2;
            below -= 1;
        }
        let (mut digits, mut left) = (0_u64, 53);
        while left > 0 {
            digits *= 2;
            if rest >= unit {
                digits += 1;
                rest -= unit;
            }
            rest *= 2;
            left -= 1;
        }
        let is_up = rest > unit || (rest == unit && digits % 2 == 1);
        let digits = digits + u64::from(is_up);
        // 53 digits, or 2⁵³, are a binary64, by their leading 32 and the others.
        let parts = [digits >> 32, digits & 0xFFFF_FFFF].map(|part| f64::from(u32::try_from(part).expect("32 bits")));
        let found = (parts[0] * 2.0_f64.powi(32) + parts[1]) * 2.0_f64.powi(below - 52);
        if n < 0 { -found } else { found }
    }

    #[test]
    fn the_nearest_binary64_is_that_of_a_long_division() {
        let most = i64::MAX;
        let mut fractions = vec![
            (1, 3),
            (-2, 3),
            (1, most),
            (most, 2),
            (most, most - 1),
            (most - 2, most),
        ];
        // Half-way between two numbers of 53 digits, and right beside that.
        for n in [
            (1 << 54) + 1,
            (1 << 54) + 3,
            (1 << 62) - (1 << 8) - 1,
            (1 << 62) + (1 << 9) + 1,
        ] {
            fractions.extend([(n, 2), (n, 4), (n, 3), (n, 1 << 61)]);
        }
        let mut state = 1_u64;
        let mut next = || {
            state = state
                .wrapping_mul(0x5851_F42D_4C95_7F2D)
                .wrapping_add(0x1405_7B7E_F767_814F);
            (state >> (state >> 58)).cast_signed()
        };
        fractions.extend((0..200_000).map(|_| (next(), next())));
        // Right above and right below what lies half-way: by less than 2⁻⁹ of the way from one number to the next.
        for _ in 0..1000 {
            let (d, odd) = ((1 << 61) | next() >> 2, (1 << 53) | next() >> 10 | 1);
            let n = i64::try_from((i128::from(d) * i128::from(odd)) >> 54).expect("a number below d");
            fractions.extend([(n, d), (n + 1, d)]);
        }
        let mut looked = 0;
        for (n, d) in fractions {
            let Some(own) = Fraction::new(n, d) else { continue };
            let expected = by_digits(own.numerator(), own.denominator());
            assert_eq!(own.to_f64().to_bits(), expected.to_bits(), "{own:?}");
            looked += 1;
        }
        assert!(looked > 100_000, "{looked}");
    }
}
