// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The shapes in which a value goes from one point of a lane to the next, and how long a tempo of such a shape takes
//! (docs/DESIGN.md §4.2, docs/ALGORITHMS.md §2.20).
//!
//! A curve is a cubic Bézier: with t from 0 to 1, x(t) is the part of the segment that has passed and y(t) the value there.
//! Where y is a tempo in beats a minute, the segment of n beats takes 60·n·∫ x′(t)/y(t) dt seconds. No closed form of that
//! serves every curve. So the curve is cut into pieces short enough beside the distance to the zeros of y in the complex
//! plane, and each is integrated by the rule of Gauss and Legendre of 24 nodes, in double-double: what the rule leaves out
//! is below 2⁻⁸⁸ of the time, whatever the curve.

use std::fmt;

use mutos_math::dd::DoubleDouble;

use crate::nodes::NODES;

/// A handle of a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    /// Where it stands, as a part of the segment: 0 at its first point, 1 at the next.
    pub at: f64,
    /// Its value.
    pub value: f64,
}

/// How a value goes from one point to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// It stays as it is, and the next point changes it at once.
    Hold,
    /// It goes in a straight line.
    Line {
        /// The value that it reaches at the next point, which may have another from there on.
        to: f64,
    },
    /// It goes along a cubic Bézier curve, by which any other can be drawn as closely as wanted with more points.
    Curve {
        /// The two handles, which draw the curve towards them.
        handles: [Handle; 2],
        /// The value that it reaches at the next point.
        to: f64,
    },
}

impl Shape {
    /// The curve of a tempo that changes evenly in time, as a body slowed by a constant force: its square is a straight
    /// line over the beats.
    #[must_use]
    pub fn even_in_time(from: f64, to: f64) -> Self {
        let first = 2.0 * from / (3.0 * (from + to));
        Self::between(from, to, [first, first + 1.0 / 3.0])
    }

    /// The curve of a tempo that slows as a body braked by a constant power, which runners who stop and final ritardandi
    /// have in common (Friberg and Sundberg 1999): its cube is a straight line over the beats.
    #[must_use]
    pub fn even_in_power(from: f64, to: f64) -> Self {
        // The handles stand at a²/(a² + ab + b²) and (a² + ab)/(a² + ab + b²), a and b the two tempi, here over the larger.
        let (a, b) = if from < to { (from / to, 1.0) } else { (1.0, to / from) };
        let sum = a * a + a * b + b * b;
        Self::between(from, to, [a * a / sum, (a * a + a * b) / sum])
    }

    /// The curve whose value is a straight line over its parameter.
    fn between(from: f64, to: f64, at: [f64; 2]) -> Self {
        let third = (to - from) / 3.0;
        Self::Curve {
            handles: [
                Handle {
                    at: at[0],
                    value: from + third,
                },
                Handle {
                    at: at[1],
                    value: to - third,
                },
            ],
            to,
        }
    }
}

/// What keeps a shape from being the course of a tempo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A number of it is not finite, or a tempo is not above 0, or one is beyond 2⁻⁴⁰⁰ and 2⁴⁰⁰, between which the
    /// arithmetic keeps its digits.
    Value,
    /// The curve runs back in time, so that a beat would have several tempi.
    Backwards,
    /// The curve comes down to 0, or so close that no digits of its tempo are left: the segment would take for ever.
    Stops,
    /// There is no memory for its pieces.
    Memory,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Value => "is not a number within the range of tempi",
            Self::Backwards => "runs back in time",
            Self::Stops => "comes to a stop",
            Self::Memory => "has no room in memory",
        })
    }
}

const ZERO: DoubleDouble = DoubleDouble::from_f64(0.0);
const ONE: DoubleDouble = DoubleDouble::from_f64(1.0);

/// 2ᵏ for k from −1022 to 1023, for constants.
const fn power(k: i64) -> f64 {
    f64::from_bits((1023 + k).unsigned_abs() << 52)
}

/// The largest value of a tempo, and one over the smallest. A straight line from the one to the other has doubled its tempo
/// after 2⁻⁸⁰⁰ of its way, a number whose 106 digits lie above binary64's subnormal numbers.
const LARGEST: f64 = power(400);

/// A tempo below this part of the terms that it is the sum of has too few digits left.
const LOST: f64 = power(-64);

/// A place on a curve: its parameter t, and 1 − t, which keeps its digits near the end of the curve as t does near the
/// beginning.
#[derive(Clone, Copy)]
struct Place {
    t: DoubleDouble,
    rest: DoubleDouble,
}

impl Place {
    fn new(t: DoubleDouble) -> Self {
        Self { t, rest: ONE - t }
    }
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

/// The lines of a shape: how far it has come and its value, both by the parameter t.
#[derive(Clone, Copy, Debug)]
enum Lines {
    /// t itself, and the value from the first to the second.
    Straight([f64; 2]),
    /// The places of the two handles, the speed, and the four values.
    Cubic {
        at: [f64; 2],
        speed: Speed,
        values: [f64; 4],
    },
}

/// Whether one double-double is below another.
fn below(a: DoubleDouble, b: DoubleDouble) -> bool {
    a.hi < b.hi || (a.hi.total_cmp(&b.hi).is_eq() && a.lo < b.lo)
}

/// Half the sum of two numbers, and half their difference.
fn halves(a: DoubleDouble, b: DoubleDouble) -> (DoubleDouble, DoubleDouble) {
    ((a + b).scaled(-1), (b - a).scaled(-1))
}

impl Lines {
    /// The lines of a tempo from a value on; none where it holds.
    fn new(from: f64, shape: Shape) -> Result<Option<Self>, Fault> {
        let tempo = |value: f64| {
            if (1.0 / LARGEST..=LARGEST).contains(&value) {
                Ok(value)
            } else {
                Err(Fault::Value)
            }
        };
        let from = tempo(from)?;
        match shape {
            Shape::Hold => Ok(None),
            Shape::Line { to } if to.total_cmp(&from).is_eq() => Ok(None),
            Shape::Line { to } => Ok(Some(Self::Straight([from, tempo(to)?]))),
            Shape::Curve { handles, to } => {
                let to = tempo(to)?;
                let [first, second] = handles;
                let finite = |x: f64| x.abs() <= LARGEST;
                if ![first.at, second.at, first.value, second.value].into_iter().all(finite) {
                    return Err(Fault::Value);
                }
                Ok(Some(Self::Cubic {
                    at: [first.at, second.at],
                    speed: Speed::new(first.at, second.at)?,
                    values: [from, first.value, second.value, to],
                }))
            }
        }
    }

    /// How far the shape has come at a place, from 0 to 1.
    fn across(&self, place: Place) -> DoubleDouble {
        let Place { t, rest } = place;
        match self {
            Self::Straight(_) => t,
            Self::Cubic { at, .. } => {
                let inner = rest * (rest.mul_f64(at[0]) + t.mul_f64(at[1])).mul_f64(3.0) + t * t;
                t * inner
            }
        }
    }

    /// The derivative of that.
    fn speed(&self, place: Place) -> DoubleDouble {
        let Place { t, rest } = place;
        match self {
            Self::Straight(_) => ONE,
            Self::Cubic { speed, .. } => match speed {
                Speed::Terms([a, b, c]) => rest * (rest * *a + (t * *b).scaled(1)) + t * t * *c,
                Speed::Square([p, q, e]) => {
                    let root = rest * *p - t * *q;
                    root * root + rest * t * *e
                }
            }
            .mul_f64(3.0),
        }
    }

    /// The value at a place.
    fn value(&self, place: Place) -> DoubleDouble {
        let Place { t, rest } = place;
        match self {
            Self::Straight([from, to]) => rest.mul_f64(*from) + t.mul_f64(*to),
            Self::Cubic {
                values: [a, b, c, d], ..
            } => {
                let before = rest * rest * (rest.mul_f64(*a) + t.mul_f64(*b).mul_f64(3.0));
                let after = t * t * (rest.mul_f64(*c).mul_f64(3.0) + t.mul_f64(*d));
                before + after
            }
        }
    }

    /// Whether the value lies within half of itself all over the disc about the middle of a piece in which the ellipse lies
    /// that the bound of the quadrature speaks of: that of the foci at the ends of the piece whose half axes add up to four
    /// times its half length, of which the longer has 17/8. An error where too few digits of the value are left.
    fn is_even(&self, from: DoubleDouble, to: DoubleDouble) -> Result<bool, Fault> {
        let (middle, half) = halves(from, to);
        let place = Place::new(middle);
        let (s, t) = (place.rest.hi, place.t.hi);
        let value = self.value(place).hi;
        // The first three terms of the value's Taylor series there, and what they are the sums of, by which their rounding
        // errors are held.
        let (terms, sizes) = match self {
            Self::Straight([from, to]) => ([to - from, 0.0, 0.0], [from + to, 0.0, 0.0]),
            Self::Cubic { values, .. } => {
                let slopes = |values: [f64; 4], sign: f64| {
                    let steps = [0, 1, 2].map(|k| values[k + 1] + sign * values[k]);
                    let turns = [0, 1].map(|k| steps[k + 1] + sign * steps[k]);
                    [
                        3.0 * (s * s * steps[0] + 2.0 * s * t * steps[1] + t * t * steps[2]),
                        3.0 * (s * turns[0] + t * turns[1]),
                        turns[1] + sign * turns[0],
                    ]
                };
                let sizes = values.map(f64::abs);
                let size = s * s * (s * sizes[0] + 3.0 * t * sizes[1]) + t * t * (3.0 * s * sizes[2] + t * sizes[3]);
                if value <= LOST * size {
                    return Err(Fault::Stops);
                }
                (slopes(*values, -1.0), slopes(sizes, 1.0))
            }
        };
        let reach = half.hi * 2.125;
        let change = terms
            .iter()
            .zip(sizes)
            .rev()
            .fold(0.0, |sum, (term, size)| (sum + term.abs() + size * power(-48)) * reach);
        Ok(change <= value * 0.499)
    }

    /// The time from one place to another, in minutes for each beat of the segment: ∫ x′/y dt, by one rule, which serves a
    /// piece that [`Lines::is_even`] took and every part of one.
    fn time(&self, from: DoubleDouble, to: DoubleDouble) -> DoubleDouble {
        let (middle, half) = halves(from, to);
        let place = Place::new(middle);
        let sum = NODES.iter().fold(ZERO, |sum, node| {
            let [x, x_lo, weight, weight_lo] = node.map(f64::from_bits);
            let off = half * DoubleDouble { hi: x, lo: x_lo };
            let pair = [off, -off].map(|off| {
                let place = Place {
                    t: place.t + off,
                    rest: place.rest - off,
                };
                self.speed(place) / self.value(place)
            });
            let weight = DoubleDouble {
                hi: weight,
                lo: weight_lo,
            };
            sum + weight * (pair[0] + pair[1])
        });
        sum * half
    }
}

impl Speed {
    /// That of a curve whose handles stand at two parts of its segment, if it does not run back.
    fn new(first: f64, second: f64) -> Result<Self, Fault> {
        let [first, second] = [first, second].map(DoubleDouble::from_f64);
        let terms = [first, second - first, ONE - second];
        let [start, middle, end] = terms;
        if start.hi < 0.0 || end.hi < 0.0 {
            return Err(Fault::Backwards);
        }
        if middle.hi >= 0.0 {
            return Ok(Self::Terms(terms));
        }
        let [p, q] = [start, end].map(DoubleDouble::sqrt);
        let e = (p * q + middle).scaled(1);
        // Where the curve stands upright at one point, this is 0 but for the rounding.
        if e.hi < -power(-100) * (1.0 - middle.hi) {
            return Err(Fault::Backwards);
        }
        Ok(Self::Square([p, q, if e.hi < 0.0 { ZERO } else { e }]))
    }
}

/// Where a function that does not fall is 0 between two places, each given with the function's value there: by Newton's
/// method from where a straight line between the two would be 0, and by halves where a step of it would leave the interval or
/// come on too slowly. The function gives its value and its slope; the search ends where the value is within `enough` of 0,
/// or no number lies between the ends any more.
fn zero_between(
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

/// A piece of a course: where it begins, by the parameter, by the part of the segment and by the time.
#[derive(Clone, Copy, Debug)]
struct Piece {
    t: DoubleDouble,
    across: DoubleDouble,
    time: DoubleDouble,
}

/// A shape of a tempo, made ready to tell the time at each part of its segment, and the part at each time. Times are in
/// minutes for each beat of the segment.
#[derive(Clone, Debug)]
pub struct Course {
    lines: Lines,
    /// The pieces in their order, and the end of the last.
    pieces: Vec<Piece>,
}

impl Course {
    /// The course of a tempo from a value on; none where it holds.
    pub fn new(from: f64, shape: Shape) -> Result<Option<Self>, Fault> {
        let Some(lines) = Lines::new(from, shape)? else {
            return Ok(None);
        };
        let mut pieces = Vec::new();
        let mut push = |piece| {
            pieces.try_reserve(1).map_err(|_| Fault::Memory)?;
            pieces.push(piece);
            Ok(())
        };
        let mut here = Piece {
            t: ZERO,
            across: ZERO,
            time: ZERO,
        };
        push(here)?;
        // The ends of the pieces to come, the nearest last: halves of halves, no more than the exponents of binary64 allow.
        let mut ends = vec![ONE];
        while let Some(&end) = ends.last() {
            if lines.is_even(here.t, end)? {
                here = Piece {
                    t: end,
                    across: lines.across(Place::new(end)),
                    time: here.time + lines.time(here.t, end),
                };
                push(here)?;
                ends.pop();
                continue;
            }
            let (middle, _) = halves(here.t, end);
            if !(below(here.t, middle) && below(middle, end)) {
                return Err(Fault::Stops);
            }
            ends.try_reserve(1).map_err(|_| Fault::Memory)?;
            ends.push(middle);
        }
        Ok(Some(Self { lines, pieces }))
    }

    /// The time of the whole segment.
    pub fn time(&self) -> DoubleDouble {
        self.pieces.last().map_or(ZERO, |end| end.time)
    }

    /// The piece in which a number lies that `of` tells of each piece's beginning, and its end.
    fn piece(&self, number: DoubleDouble, of: impl Fn(&Piece) -> DoubleDouble) -> (Piece, Piece) {
        let after = self.pieces.partition_point(|piece| !below(number, of(piece)));
        let after = after.clamp(1, self.pieces.len() - 1);
        (self.pieces[after - 1], self.pieces[after])
    }

    /// The parameter at a part of the segment, from 0 to 1.
    fn parameter(&self, across: DoubleDouble) -> (Piece, DoubleDouble) {
        let (from, to) = self.piece(across, |piece| piece.across);
        let t = match self.lines {
            Lines::Straight(_) => across,
            Lines::Cubic { .. } => {
                let ends = [from, to].map(|end| (end.t, end.across - across));
                zero_between(ends, power(-100), |t| {
                    let place = Place::new(t);
                    (self.lines.across(place) - across, self.lines.speed(place))
                })
            }
        };
        (from, t)
    }

    /// The time at a part of the segment, from 0 to 1.
    pub fn time_at(&self, across: DoubleDouble) -> DoubleDouble {
        let (from, t) = self.parameter(across);
        from.time + self.lines.time(from.t, t)
    }

    /// The part of the segment at a time, from 0 to that of the whole.
    pub fn across_at(&self, time: DoubleDouble) -> DoubleDouble {
        let (from, to) = self.piece(time, |piece| piece.time);
        let ends = [from, to].map(|end| (end.t, end.time - time));
        let t = zero_between(ends, to.time.hi * power(-98), |t| {
            let place = Place::new(t);
            (
                from.time + self.lines.time(from.t, t) - time,
                self.lines.speed(place) / self.lines.value(place),
            )
        });
        self.lines.across(Place::new(t))
    }

    /// The tempo at a part of the segment, from 0 to 1.
    pub fn value_at(&self, across: DoubleDouble) -> f64 {
        self.lines.value(Place::new(self.parameter(across).1)).hi
    }
}

#[cfg(test)]
mod tests {
    use super::{Course, Handle, Lines, Place, Shape, halves};

    /// The bound of what the quadrature leaves out (docs/ALGORITHMS.md §2.20) rests on this: on the circle around the middle
    /// of a piece with 17/8 of its half length, and so within it, the tempo is within half of itself of that in the middle.
    #[test]
    fn pieces_are_short_beside_the_way_to_a_stop() {
        let curve = |x: [f64; 2], y: [f64; 2], to| {
            let [first, second] = [0, 1].map(|k| Handle { at: x[k], value: y[k] });
            let handles = [first, second];
            Shape::Curve { handles, to }
        };
        for (from, shape) in [
            (120.0, Shape::Line { to: 20.0 }),
            (120.0, Shape::even_in_time(120.0, 60.0)),
            (60.0, Shape::even_in_power(60.0, 200.0)),
            (100.0, curve([0.2, 0.7], [-33.3, -33.3], 100.0)),
            (100.0, curve([1.0, 0.0], [500.0, 3.0], 50.0)),
            (30.0, curve([0.9, 0.8], [1e4, 1e-3], 700.0)),
        ] {
            let course = Course::new(from, shape).expect("a tempo").expect("one that changes");
            let values = match course.lines {
                Lines::Straight([from, to]) => [from, from + (to - from) / 3.0, to - (to - from) / 3.0, to],
                Lines::Cubic { values, .. } => values,
            };
            let mut nearest = 0.0_f64;
            for ends in course.pieces.windows(2) {
                let (middle, half) = halves(ends[0].t, ends[1].t);
                let tempo = course.lines.value(Place::new(middle)).to_f64();
                let (middle, radius) = (middle.to_f64(), half.to_f64() * 17.0 / 8.0);
                for step in 0..64 {
                    let (sine, cosine) = (std::f64::consts::TAU * f64::from(step) / 64.0).sin_cos();
                    let place = (middle + radius * cosine, radius * sine);
                    let there = bezier(values, place);
                    nearest = nearest.max((there.0 - tempo).hypot(there.1) / tempo);
                }
            }
            assert!(nearest <= 0.5, "{shape:?} differs by {nearest} of itself on a piece");
            assert!(
                course.pieces.len() == 2 || nearest > 0.1,
                "{shape:?} is cut up needlessly"
            );
        }
    }

    /// The value of a cubic Bézier at a complex number, by de Casteljau's algorithm.
    fn bezier(values: [f64; 4], place: (f64, f64)) -> (f64, f64) {
        let mut row = values.map(|value| (value, 0.0));
        for last in (1..4).rev() {
            for k in 0..last {
                let (from, to) = (row[k], row[k + 1]);
                let step = (to.0 - from.0, to.1 - from.1);
                row[k].0 = from.0 + step.0 * place.0 - step.1 * place.1;
                row[k].1 = from.1 + step.0 * place.1 + step.1 * place.0;
            }
        }
        row[0]
    }
}
