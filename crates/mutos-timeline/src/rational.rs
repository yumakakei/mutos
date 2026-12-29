// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Rational numbers, in which the timeline holds its positions (docs/DESIGN.md §4).
//!
//! The numerator and the denominator have 63 bits each. A number then needs no allocation, and two of them are compared,
//! added and multiplied exactly in 128 bits. A result that has room is exact. In place of one that has none stands the
//! nearest fraction that has, by the continued fraction of the exact result: within 10⁻¹⁶ of it at a thousand, far less
//! than a sample. Only what is larger than every number here has no result.

use std::cmp::Ordering;
use std::fmt;

use mutos_graph::{Fraction, Value};
use mutos_math::dd::DoubleDouble;

#[cfg(kani)]
mod proofs;

/// The largest numerator and denominator, 2⁶³ − 1.
const LIMIT: u64 = i64::MAX.unsigned_abs();

/// A rational number in lowest terms, from −(2⁶³ − 1) to 2⁶³ − 1, whose denominator is at most 2⁶³ − 1.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rational {
    numerator: i64,
    denominator: i64,
}

impl Rational {
    /// 0.
    pub const ZERO: Self = Self {
        numerator: 0,
        denominator: 1,
    };

    /// 1.
    pub const ONE: Self = Self {
        numerator: 1,
        denominator: 1,
    };

    /// The least number, −(2⁶³ − 1).
    pub(crate) const LEAST: Self = Self {
        numerator: -i64::MAX,
        denominator: 1,
    };

    /// The quotient of two integers; none where the divisor is 0, or the quotient beyond the range.
    #[must_use]
    pub fn new(numerator: i64, denominator: i64) -> Option<Self> {
        Self::quotient(
            (numerator < 0) != (denominator < 0),
            u128::from(numerator.unsigned_abs()),
            u128::from(denominator.unsigned_abs()),
        )
    }

    /// The number of a value, exactly but for a binary64 that has no fraction here, in whose place the nearest one stands. None of
    /// a value that is no finite number, or beyond the range.
    #[must_use]
    pub fn of_value(value: &Value) -> Option<Self> {
        match value {
            Value::Whole(whole) => Self::new(*whole, 1),
            Value::Fraction(fraction) => Some((*fraction).into()),
            Value::Number(number) => Self::nearest(DoubleDouble::from_f64(number.get())),
            _ => None,
        }
    }

    /// The numerator in lowest terms, with the sign.
    #[must_use]
    pub const fn numerator(self) -> i64 {
        self.numerator
    }

    /// The denominator in lowest terms, at least 1.
    #[must_use]
    pub const fn denominator(self) -> i64 {
        self.denominator
    }

    /// The number nearest to a quotient, or none where the divisor is 0 or the quotient beyond the range.
    fn quotient(negative: bool, numerator: u128, denominator: u128) -> Option<Self> {
        let (numerator, denominator) = nearest(numerator, denominator, LIMIT)?;
        let numerator = i64::try_from(numerator).ok()?;
        Some(Self {
            numerator: if negative { -numerator } else { numerator },
            denominator: i64::try_from(denominator).ok()?,
        })
    }

    /// The number nearest to a quotient of integers, whose divisor is above 0.
    fn of(numerator: i128, denominator: i128) -> Option<Self> {
        Self::quotient(numerator < 0, numerator.unsigned_abs(), denominator.unsigned_abs())
    }

    fn wide(self) -> (i128, i128) {
        (i128::from(self.numerator), i128::from(self.denominator))
    }

    /// The sum: exact, or the nearest number; none beyond the range.
    #[must_use]
    pub fn checked_add(self, other: Self) -> Option<Self> {
        let ((a, b), (c, d)) = (self.wide(), other.wide());
        Self::of(a * d + c * b, b * d)
    }

    /// The difference, likewise.
    #[must_use]
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.checked_add(-other)
    }

    /// The product, likewise.
    #[must_use]
    pub fn checked_mul(self, other: Self) -> Option<Self> {
        let ((a, b), (c, d)) = (self.wide(), other.wide());
        Self::of(a * c, b * d)
    }

    /// The quotient, likewise, and none where the divisor is 0.
    #[must_use]
    pub fn checked_div(self, other: Self) -> Option<Self> {
        let ((a, b), (c, d)) = (self.wide(), other.wide());
        Self::quotient((a < 0) != (c < 0), (a * d).unsigned_abs(), (b * c).unsigned_abs())
    }

    /// The number nearest to a double-double, or none where it is not finite or beyond the range. Digits below 2⁻¹²⁶ do not
    /// count.
    ///
    /// A simple fraction comes back from a double-double that rounding has moved a little: with a denominator q, from
    /// anywhere nearer than 2⁻⁶⁴/q, as every other number here lies at least 2⁻⁶³/q away from it.
    #[must_use]
    pub fn nearest(x: DoubleDouble) -> Option<Self> {
        // In units of 2⁻ᵏ, of which the leading part takes up to 125 bits.
        let k = (124 - exponent(x.hi)).clamp(0, 126);
        let units = units(x, k)?;
        Self::quotient(units < 0, units.unsigned_abs(), 1 << k)
    }

    /// How often a length above 0 goes into the number, rounded down, and what is left, from 0 up to that length: the
    /// first exactly, the second exact or the nearest number.
    ///
    /// None where the length is not above 0, or it goes into the number more than 2⁶³ − 1 times.
    #[must_use]
    pub fn divided(self, length: Self) -> Option<(i64, Self)> {
        if length <= Self::ZERO {
            return None;
        }
        let ((a, b), (c, d)) = (self.wide(), length.wide());
        // (a/b)/(c/d) = ad/(bc), and a/b − n·c/d = (ad − n·bc)/(bd).
        let (whole, rest) = ((a * d).div_euclid(b * c), (a * d).rem_euclid(b * c));
        Some((i64::try_from(whole).ok()?, Self::of(rest, b * d)?))
    }

    /// The integer nearest to the product, the larger one of two as near, exactly, and what the product has beyond it, from
    /// −1/2 up to 1/2, within a unit in its last place; none where the integer is beyond the range.
    pub(crate) fn rounded_product(self, other: Self) -> Option<(i64, f64)> {
        let ((a, b), (c, d)) = (self.wide(), other.wide());
        let (product, of) = (a * c, b * d);
        let (whole, rest) = (product.div_euclid(of), product.rem_euclid(of));
        let (whole, rest) = if rest >= of - rest {
            (whole + 1, rest - of)
        } else {
            (whole, rest)
        };
        Some((i64::try_from(whole).ok()?, quotient(rest, of).to_f64()))
    }

    /// The number as a double-double, within 2⁻¹⁰² of itself.
    #[must_use]
    pub fn to_double_double(self) -> DoubleDouble {
        self.minus(Self::ZERO)
    }

    /// The difference as a double-double, within 2⁻¹⁰² of itself, however close the two numbers are.
    #[must_use]
    pub fn minus(self, other: Self) -> DoubleDouble {
        let ((a, b), (c, d)) = (self.wide(), other.wide());
        quotient(a * d - c * b, b * d)
    }
}

impl From<Fraction> for Rational {
    /// The same number: a fraction is in lowest terms, and both of its parts have 63 bits.
    fn from(fraction: Fraction) -> Self {
        let (numerator, denominator) = (fraction.numerator(), fraction.denominator());
        Self { numerator, denominator }
    }
}

/// The integer nearest to a double-double, the larger one of two as near, and what the number has beyond it, from −1/2 to
/// 1/2 and within 2⁻⁵⁴; none where the number is not finite, or the integer has no 64 bits.
pub(crate) fn rounded(x: DoubleDouble) -> Option<(i64, f64)> {
    /// The digits behind the binary point that count.
    const DIGITS: i32 = 62;
    let units = units(x, DIGITS)?;
    let whole = (units + (1 << (DIGITS - 1))) >> DIGITS;
    let rest = quotient(units - (whole << DIGITS), 1 << DIGITS);
    Some((i64::try_from(whole).ok()?, rest.to_f64()))
}

/// The quotient of two integers, the second above 0, within 2⁻¹⁰² of itself.
fn quotient(numerator: i128, denominator: i128) -> DoubleDouble {
    let size = leading(numerator.unsigned_abs()) / leading(denominator.unsigned_abs());
    if numerator < 0 { -size } else { size }
}

/// An integer as a double-double: its leading 106 bits.
fn leading(n: u128) -> DoubleDouble {
    let beyond = 128_u32.saturating_sub(n.leading_zeros()).saturating_sub(106);
    DoubleDouble::from_u128(n >> beyond).scaled(i32::try_from(beyond).unwrap_or(0))
}

/// The exponent of the leading bit of a binary64, −1022 for those below the normal numbers and 1024 for the infinities and
/// NaN.
fn exponent(x: f64) -> i32 {
    i32::try_from((x.to_bits() >> 52) & 0x7FF).map_or(1024, |biased| biased.max(1) - 1023)
}

/// A double-double in units of 2⁻ᵏ, each of its parts rounded towards 0; none where a part has 2¹²⁶ of them or more, or is
/// not finite.
fn units(x: DoubleDouble, k: i32) -> Option<i128> {
    let part = |x: f64| {
        if x == 0.0 {
            return Some(0);
        }
        // x is ±whole·2^(exponent − 52).
        let digits = x.abs().to_bits() & ((1 << 52) - 1);
        let whole = i128::from(if x.is_normal() { digits | 1 << 52 } else { digits });
        let size = match exponent(x) - 52 + k {
            74.. => return None,
            shift @ 0..=73 => whole << shift,
            shift => whole.checked_shr(shift.unsigned_abs()).unwrap_or(0),
        };
        Some(if x < 0.0 { -size } else { size })
    };
    Some(part(x.hi)? + part(x.lo)?)
}

/// The fraction nearest to p/q among those whose numerator and denominator are at most `limit`, in lowest terms; of two as
/// near, the one of the smaller denominator. None where q is 0 or p/q above the limit.
///
/// The convergents of a continued fraction, and the fractions between one and the one after the next, are the nearest that
/// their size allows. Where the next convergent would be too large, no fraction within the limit lies between the last one
/// and the largest of those on the way to the next, as any between two such neighbours has at least the sum of their
/// numerators and that of their denominators: one of these two is the nearest.
fn nearest(p: u128, q: u128, limit: u64) -> Option<(u64, u64)> {
    let limit = u128::from(limit);
    if q == 0 {
        return None;
    }
    // Most fractions are of 64 bits, and have room in lowest terms.
    if let (Ok(p), Ok(q)) = (u64::try_from(p), u64::try_from(q)) {
        let common = greatest_common_divisor(p, q);
        let (p, q) = (p / common, q / common);
        if u128::from(p.max(q)) <= limit {
            return Some((p, q));
        }
    }
    if p.div_ceil(q) > limit {
        return None;
    }
    let mut search = Search {
        before: [0, 1],
        last: [1, 0],
        rest: p,
        unit: q,
    };
    while search.unit != 0 {
        search.step(limit);
    }
    let [numerator, denominator] = search.last.map(|part| u64::try_from(part).ok());
    Some((numerator?, denominator?))
}

/// The largest integer that divides both, the second of which is not 0.
const fn greatest_common_divisor(mut p: u64, mut q: u64) -> u64 {
    while p != 0 {
        (p, q) = (q % p, p);
    }
    q
}

/// The way to the nearest fraction: the last two convergents, each with its numerator and its denominator, and what is left
/// of the continued fraction as the quotient of `rest` and `unit`, which is 0 at the end.
#[derive(Clone, Copy, Debug)]
struct Search {
    before: [u128; 2],
    last: [u128; 2],
    rest: u128,
    unit: u128,
}

impl Search {
    /// Goes on by one term of the continued fraction.
    fn step(&mut self, limit: u128) {
        self.take(self.rest / self.unit, self.rest % self.unit, limit);
    }

    /// Goes on to the next convergent by a term `whole`, after which `next` is left; where that convergent has no room within
    /// the limit, to the nearest fraction, which is the end.
    fn take(&mut self, whole: u128, next: u128, limit: u128) {
        let Self { before, last, unit, .. } = *self;
        let on = |times: u128| [0, 1].map(|part| times * last[part] + before[part]);
        // How often the last convergent may be added to the one before it within the limit.
        let most = [0, 1]
            .into_iter()
            .filter_map(|part| (limit - before[part]).checked_div(last[part]))
            .min()
            .unwrap_or(0);
        if whole <= most {
            *self = Self {
                before: last,
                last: on(whole),
                rest: unit,
                unit: next,
            };
            return;
        }
        // With t = whole + next/unit, h/k the last convergent and k′ the denominator of the one before it, h/k lies
        // 1/(k(tk + k′)) from p/q, and the fraction on the way (t − most)/((most·k + k′)(tk + k′)): this one is nearer
        // where t < 2·most + k′/k, and k′/k is at most 1.
        let nearer = match whole.cmp(&(2 * most)) {
            Ordering::Less => true,
            Ordering::Greater => false,
            Ordering::Equal => product(next, last[1]) < product(unit, before[1]),
        };
        if nearer {
            self.last = on(most);
        }
        self.unit = 0;
    }
}

/// x·y, y below 2⁶⁴, as its bits from the 64th on and those below.
fn product(x: u128, y: u128) -> (u128, u128) {
    const LOW: u128 = (1 << 64) - 1;
    let low = (x & LOW) * y;
    ((x >> 64) * y + (low >> 64), low & LOW)
}

impl From<i32> for Rational {
    fn from(n: i32) -> Self {
        Self {
            numerator: i64::from(n),
            denominator: 1,
        }
    }
}

impl std::ops::Neg for Rational {
    type Output = Self;

    fn neg(self) -> Self {
        Self {
            numerator: -self.numerator,
            denominator: self.denominator,
        }
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Self) -> Ordering {
        let ((a, b), (c, d)) = (self.wide(), other.wide());
        (a * d).cmp(&(c * b))
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Debug for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.numerator, self.denominator)
    }
}

#[cfg(test)]
mod tests {
    use super::{LIMIT, Rational, nearest, product};

    fn r(numerator: i64, denominator: i64) -> Rational {
        Rational::new(numerator, denominator).expect("a rational number")
    }

    /// Every fraction p/q of small numbers, with small limits: the nearest of all that the limit allows, found by looking at
    /// each of these.
    #[test]
    fn the_nearest_fraction_is_the_nearest_of_all() {
        for limit in 1..=9_u64 {
            for q in 1..=70_u64 {
                for p in 0..=70_u64 {
                    let found = nearest(u128::from(p), u128::from(q), limit);
                    if p > limit * q {
                        assert_eq!(found, None, "{p}/{q} with the limit {limit}");
                        continue;
                    }
                    // |p/q − h/k| = |pk − hq|/(qk), compared crosswise.
                    let off = |(h, k): (u64, u64)| (p * k).abs_diff(h * q);
                    let best = (1..=limit)
                        .flat_map(|k| (0..=limit).map(move |h| (h, k)))
                        .reduce(|best, next| {
                            if off(next) * best.1 < off(best) * next.1 {
                                next
                            } else {
                                best
                            }
                        });
                    let best = best.expect("some fraction");
                    let found = found.expect("p/q is within the limit");
                    assert_eq!(
                        off(found) * best.1,
                        off(best) * found.1,
                        "{p}/{q} with the limit {limit}: {found:?}, not {best:?}"
                    );
                    assert!(
                        found.1 <= best.1,
                        "{found:?} has the smaller denominator of two as near"
                    );
                }
            }
        }
    }

    #[test]
    fn results_that_fit_are_exact() {
        assert_eq!(r(1, 3).checked_add(r(1, 6)), Some(r(1, 2)));
        assert_eq!(r(1, 3).checked_sub(r(1, 3)), Some(Rational::ZERO));
        assert_eq!(r(-2, 3).checked_mul(r(9, 4)), Some(r(-3, 2)));
        assert_eq!(r(-2, 3).checked_div(r(-4, 9)), Some(r(3, 2)));
        assert_eq!((r(6, -4).numerator(), r(6, -4).denominator()), (-3, 2));
        assert_eq!(r(i64::MIN, 2), r(-(1 << 62), 1));
        assert_eq!(r(i64::MAX, i64::MAX), Rational::ONE);
        assert_eq!(
            r(i64::MAX, 1).checked_sub(r(i64::MAX - 1, 1)),
            Some(Rational::ONE),
            "large numbers cancel exactly"
        );
    }

    #[test]
    fn what_has_no_result_has_none() {
        assert_eq!(Rational::new(1, 0), None);
        assert_eq!(Rational::new(i64::MIN, 1), None);
        assert_eq!(r(i64::MAX, 1).checked_add(Rational::ONE), None);
        assert_eq!(Rational::ONE.checked_div(Rational::ZERO), None);
        assert_eq!(Rational::ONE.divided(Rational::ZERO), None);
        assert_eq!(Rational::ONE.divided(-Rational::ONE), None);
    }

    /// Sums of fractions with large denominators that have nothing in common lie as close as the next fractions allow.
    #[test]
    fn results_that_do_not_fit_are_the_nearest() {
        let (a, b) = (r(1, 4_294_967_291), r(1, 4_294_967_279 * 3));
        let sum = a.checked_add(b).expect("a small sum");
        // 1/a + 1/b = (a + b)/(ab), whose denominator has more than 63 bits.
        let exact = 1.0 / 4_294_967_291.0 + 1.0 / (4_294_967_279.0 * 3.0);
        assert!((sum.to_double_double().to_f64() - exact).abs() < 1e-24, "{sum:?}");
        assert!(sum.denominator() > 1 << 61, "{sum:?} takes the room there is");
        // The smallest numbers round to 0 or to the smallest that there is.
        let least = r(1, i64::MAX);
        assert_eq!(least.checked_mul(r(1, 3)), Some(Rational::ZERO));
        assert_eq!(least.checked_mul(r(2, 3)), Some(least));
        assert_eq!(
            least.checked_mul(r(1, 2)),
            Some(Rational::ZERO),
            "of two as near, the simpler"
        );
    }

    #[test]
    fn lengths_go_into_numbers_rounded_down() {
        assert_eq!(r(7, 2).divided(Rational::ONE), Some((3, r(1, 2))));
        assert_eq!(r(-1, 3).divided(r(3, 4)), Some((-1, r(5, 12))));
        assert_eq!(r(9, 4).divided(r(3, 4)), Some((3, Rational::ZERO)));
        assert_eq!(r(i64::MAX, 1).divided(r(1, 2)), None);
    }

    #[test]
    fn numbers_are_ordered_and_become_double_doubles() {
        assert!(r(1, 3) < r(34, 100) && r(-1, 3) > r(-34, 100) && r(0, 5) == Rational::ZERO);
        assert!(r(i64::MAX - 1, i64::MAX) < Rational::ONE);
        let third = r(1, 3).to_double_double();
        assert!((third.hi - 1.0 / 3.0).abs() < 1e-17 && third.lo != 0.0);
        // Two numbers next to one another: their difference keeps all its digits.
        let next = r(i64::MAX - 1, i64::MAX).minus(Rational::ONE);
        assert!((next.to_f64() * 9_223_372_036_854_775_807.0 + 1.0).abs() < 1e-15);
    }

    #[test]
    fn products_of_three_words_carry() {
        // (2¹²⁷ + 5)·2⁶³ = 2¹⁹⁰ + 2·2⁶⁴ + 2⁶³.
        assert_eq!(product((1 << 127) | 5, 1 << 63), ((1 << 126) + 2, 1 << 63));
        assert_eq!(product(u128::MAX, u128::from(LIMIT)).1, (1 << 63) + 1);
    }
}
