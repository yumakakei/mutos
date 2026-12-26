// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Cubic Bézier curves over a segment (docs/DESIGN.md §4.2): with t from 0 to 1, x(t) is the part of the segment that has
//! passed, and the value there comes by the same t from four values. Tempi and controls follow them.

use mutos_math::dd::DoubleDouble;

use crate::Rational;

/// A handle of a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    /// Where it stands, as a part of the segment: 0 at its first point, 1 at the next.
    pub at: f64,
    /// Its value.
    pub value: f64,
}

pub(crate) const ZERO: DoubleDouble = DoubleDouble::from_f64(0.0);
pub(crate) const ONE: DoubleDouble = DoubleDouble::from_f64(1.0);

/// 2ᵏ for k from −1022 to 1023, for constants.
pub(crate) const fn power(k: i64) -> f64 {
    f64::from_bits((1023 + k).unsigned_abs() << 52)
}

/// A place on a curve: its parameter t, and 1 − t, which keeps its digits near the end of the curve as t does near the
/// beginning.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    pub(crate) t: DoubleDouble,
    pub(crate) rest: DoubleDouble,
}

impl Place {
    pub(crate) fn new(t: DoubleDouble) -> Self {
        Self { t, rest: ONE - t }
    }

    /// That of a number between two others on the straight way from the one to the other. What has passed and what is left
    /// each come from the fractions, so that either keeps its digits, however near the number lies to an end.
    pub(crate) fn between(from: Rational, at: Rational, to: Rational) -> Self {
        let whole = to.minus(from);
        let [t, rest] = [at.minus(from), to.minus(at)].map(|part| {
            let part = part / whole;
            // The quotient may be rounded to more than all of it.
            if below(part, ONE) { part } else { ONE }
        });
        Self { t, rest }
    }
}

/// The value of a cubic Bézier curve with these four at a place.
pub(crate) fn cubic([first, second, third, last]: [DoubleDouble; 4], Place { t, rest }: Place) -> DoubleDouble {
    let before = rest * rest * (rest * first + (t * second).mul_f64(3.0));
    let after = t * t * ((rest * third).mul_f64(3.0) + t * last);
    before + after
}

/// x′(t)/3 = a(1 − t)² + 2b(1 − t)t + ct² of a curve that does not run back, in a form without a term below 0.
#[derive(Clone, Copy, Debug)]
enum Speed {
    /// The three terms, where b is not below 0.
    Terms([DoubleDouble; 3]),
    /// Where it is, (p(1 − t) − qt)² + e(1 − t)t with p² = a, q² = c and e = 2(pq + b), which is not below 0 if and only
    /// if the curve does not run back.
    Square([DoubleDouble; 3]),
}

/// Whether one double-double is below another.
pub(crate) fn below(a: DoubleDouble, b: DoubleDouble) -> bool {
    a.hi < b.hi || (a.hi.total_cmp(&b.hi).is_eq() && a.lo < b.lo)
}

/// Half the sum of two numbers, and half their difference.
pub(crate) fn halves(a: DoubleDouble, b: DoubleDouble) -> (DoubleDouble, DoubleDouble) {
    ((a + b).scaled(-1), (b - a).scaled(-1))
}

impl Speed {
    /// That of a curve whose handles stand at two parts of its segment; none where the curve runs back.
    fn new(at: [f64; 2]) -> Option<Self> {
        // Where the curve does not run back, the first handle stands from 0 to 4/3 and the second from −1/3 to 1: much
        // further out, the squares below would overflow.
        if !at.iter().all(|at| at.abs() <= 2.0) {
            return None;
        }
        let [first, second] = at.map(DoubleDouble::from_f64);
        let terms = [first, second - first, ONE - second];
        let [start, middle, end] = terms;
        if start.hi < 0.0 || end.hi < 0.0 {
            return None;
        }
        if middle.hi >= 0.0 {
            return Some(Self::Terms(terms));
        }
        let [p, q] = [start, end].map(DoubleDouble::sqrt);
        let e = (p * q + middle).scaled(1);
        // Where the curve stands upright at one point, this is 0 but for the rounding.
        if e.hi < -power(-100) * (1.0 - middle.hi) {
            return None;
        }
        Some(Self::Square([p, q, if e.hi < 0.0 { ZERO } else { e }]))
    }
}

/// How far a curve has come, by the parameter t.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Across {
    /// Where its handles stand.
    at: [f64; 2],
    speed: Speed,
}

impl Across {
    /// That of a curve whose handles stand at two parts of its segment; none where the curve runs back, so that it has
    /// several values at one place.
    pub(crate) fn new(at: [f64; 2]) -> Option<Self> {
        let speed = Speed::new(at)?;
        Some(Self { at, speed })
    }

    /// The part of the segment that has passed at a place of the curve.
    pub(crate) fn part(&self, Place { t, rest }: Place) -> DoubleDouble {
        t * (rest * (rest.mul_f64(self.at[0]) + t.mul_f64(self.at[1])).mul_f64(3.0) + t * t)
    }

    /// The derivative of that.
    pub(crate) fn speed(&self, Place { t, rest }: Place) -> DoubleDouble {
        let third = match self.speed {
            Speed::Terms([a, b, c]) => rest * (rest * a + (t * b).scaled(1)) + t * t * c,
            Speed::Square([p, q, e]) => {
                let root = rest * p - t * q;
                root * root + rest * t * e
            }
        };
        third.mul_f64(3.0)
    }

    /// The parameter at which a part of the segment has passed, to within 2⁻¹⁰⁰ of the segment, between two that are given
    /// with the parts that have passed there.
    pub(crate) fn parameter(&self, part: DoubleDouble, between: [(DoubleDouble, DoubleDouble); 2]) -> DoubleDouble {
        let ends = between.map(|(t, passed)| (t, passed - part));
        zero_between(ends, power(-100), |t| {
            let place = Place::new(t);
            (self.part(place) - part, self.speed(place))
        })
    }
}

/// Where a function that does not fall is 0 between two places, each given with the function's value there: by Newton's
/// method from where a straight line between the two would be 0, and by halves where a step of it would leave the interval or
/// come on too slowly. The function gives its value and its slope; the search ends where the value is within `enough` of 0,
/// or no number lies between the ends any more.
pub(crate) fn zero_between(
    [(mut low, at_low), (mut high, at_high)]: [(DoubleDouble, DoubleDouble); 2],
    enough: f64,
    function: impl Fn(DoubleDouble) -> (DoubleDouble, DoubleDouble),
) -> DoubleDouble {
    /// More than the halves that a double-double has room for, twice.
    const STEPS: usize = 240;
    if at_low.hi >= -enough {
        return low;
    }
    if at_high.hi <= enough {
        return high;
    }
    let mut last = (high - low).hi;
    let mut t = low + (high - low).mul_f64(at_low.hi / (at_low.hi - at_high.hi));
    for _ in 0..STEPS {
        let (value, slope) = function(t);
        if value.hi.abs() <= enough {
            break;
        }
        if value.hi > 0.0 {
            high = t;
        } else {
            low = t;
        }
        let step = value / slope;
        let next = t - step;
        let newton = below(low, next) && below(next, high) && 2.0 * step.hi.abs() <= last;
        let (next, step) = if newton {
            (next, step.hi.abs())
        } else {
            let (middle, half) = halves(low, high);
            (middle, half.hi)
        };
        if !(below(low, next) && below(next, high)) {
            break;
        }
        (t, last) = (next, step);
    }
    t
}
