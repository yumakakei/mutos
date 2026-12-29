// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Controls (docs/DESIGN.md §3.1, §3.3): points over the beats, or over the seconds of a clip, each with a value of one
//! space, and how each goes on to the next. What lies between two values, the space decides.

use mutos_graph::{Real, Space, Table, Value};
use mutos_math::dd::DoubleDouble;
use mutos_math::elementary::{exp2_dd, log2_dd, rounded};

use crate::bezier::{Across, Handle, ONE, Place, ZERO, below, cubic, power};
use crate::{Beats, Rational};

/// The points of a control, over beats or over seconds. Of which space their values are, tells what they belong to.
///
/// Before the first point the control has the value of that, and after the last one the value of this. Without a point it
/// says nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct Points<T = Beats>(pub Table<T, ControlPoint>);

impl<T> Default for Points<T> {
    fn default() -> Self {
        Self(Table::EMPTY)
    }
}

/// A point of a control.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlPoint {
    /// The value from there on.
    pub value: Value,
    /// How it goes on to the next point.
    pub way: Way,
}

/// How the value of a control goes on from a point to the next. The value that it reaches there is its own: the next point
/// may have another one from there on.
#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    /// It stays as it is.
    Hold,
    /// It goes straight, as the space has it: numbers and levels by equal differences, those of a logarithmic space by equal
    /// factors, an angle the shorter way round, a place along a straight line, an orientation by the smallest turn. Of two
    /// ways round as short, an angle takes that on which it grows.
    Straight {
        /// The value that it reaches.
        to: Value,
    },
    /// It follows a cubic Bézier curve, as a tempo can: a number, a level or an angle, and in a logarithmic space its
    /// logarithm. An angle follows as a number does, so that a curve from 0 to 720 leads round twice.
    Curve {
        /// The two handles, which draw the curve towards them.
        handles: [Handle; 2],
        /// The value that it reaches.
        to: Value,
    },
    /// It goes round the listener: the direction of a place turns evenly, by the smallest turn, while the distance changes
    /// evenly.
    Around {
        /// The value that it reaches.
        to: Value,
    },
    /// A level goes as its amplitude does: evenly, or along a cubic Bézier curve of amplitudes. So it can come from silence
    /// and go there, which has no way in decibels.
    Swell {
        /// The two handles, if it is a curve, whose values are levels in decibels too.
        handles: Option<[Handle; 2]>,
        /// The level that it reaches.
        to: Value,
    },
}

/// What is wrong with a point of a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ControlFault {
    /// A value of it is none of the space, or a handle stands nowhere.
    Value,
    /// Values of the space do not go on in this way: nothing lies between two choices, only a place goes round the listener,
    /// and only a level has an amplitude.
    Way,
    /// It would come from silence, or go there, by equal differences in decibels, of which there would be infinitely many. As
    /// a swell it can.
    Silence,
    /// The curve runs back in time, so that there would be several values at one beat.
    Backwards,
    /// A number, or that of a handle, is not from 0 to 1, as those of the controllers of MIDI are.
    Range,
    /// The way round the listener begins or ends at the listener, or leads to the opposite direction, to within 2⁻⁴⁵ of a
    /// radian, so that no turn is the smallest.
    Direction,
}

impl<T: Copy + Ord + Into<Rational>> Points<T> {
    /// Tells of each point with a fault where it is and what it is.
    pub fn faults<'a>(&'a self, space: &'a Space) -> impl Iterator<Item = (T, ControlFault)> + 'a {
        self.faults_by(move |point| point.fault(space))
    }

    /// The same, by another rule for a point.
    pub(crate) fn faults_by<'a>(
        &'a self,
        fault: impl Fn(&ControlPoint) -> Option<ControlFault> + 'a,
    ) -> impl Iterator<Item = (T, ControlFault)> + 'a {
        let entries = self.0.entries().iter();
        entries.filter_map(move |(at, point)| Some((*at, fault(point)?)))
    }

    /// The value at a place; none where there is no point. A point with a fault holds its value up to the next. Of others:
    ///
    /// - A number, and each axis of a place on a straight way, is within half a unit in its last place and 2⁻⁸⁸ of the
    ///   largest of those between which it lies, and of itself; on a curve, it is that of a place within 2⁻¹⁰⁰ of the segment
    ///   from there. A level that goes as its amplitude does is as near to that of an amplitude within 2⁻⁹⁸ of the largest
    ///   one from what the way has there.
    /// - A place on a way round the listener and an orientation are within 2⁻⁵² of their size and the least number. What would
    ///   be beyond the largest number is that number.
    #[must_use]
    pub fn value_at(&self, space: &Space, at: T) -> Option<Value> {
        let points = self.0.entries();
        let after = points.partition_point(|(point, _)| *point <= at);
        let (from, point) = points.get(after.saturating_sub(1))?;
        let point = point.settled(space);
        let next = points.get(after);
        let next = next.filter(|_| *from < at && point.fault(space).is_none());
        Some(next.map_or_else(
            || point.value.clone(),
            |(next, _)| {
                let [from, at, next] = [*from, at, *next].map(Into::into);
                point.value_after(space, Place::between(from, at, next))
            },
        ))
    }
}

impl ControlPoint {
    /// The same with its values as those of the space, wherever they can be meant for some ([`Space::settle`]).
    #[must_use]
    pub fn settled(&self, space: &Space) -> Self {
        let mut settled = self.clone();
        let to = match &mut settled.way {
            Way::Hold => None,
            Way::Straight { to } | Way::Curve { to, .. } | Way::Swell { to, .. } | Way::Around { to } => Some(to),
        };
        for value in [Some(&mut settled.value), to].into_iter().flatten() {
            let told = std::mem::replace(value, Value::Switch(false));
            *value = space.settle(told);
        }
        settled
    }

    /// Its numbers, if it has any: its value, those of the handles, and that to which it leads.
    pub(crate) fn numbers(&self) -> impl Iterator<Item = f64> + '_ {
        let (handles, to) = match &self.way {
            Way::Hold => (None, None),
            Way::Straight { to } | Way::Around { to } => (None, Some(to)),
            Way::Curve { handles, to } => (Some(handles), Some(to)),
            Way::Swell { handles, to } => (handles.as_ref(), Some(to)),
        };
        let numbers = [Some(&self.value), to]
            .into_iter()
            .flatten()
            .filter_map(|value| match value {
                Value::Number(number) => Some(number.get()),
                _ => None,
            });
        numbers.chain(handles.into_iter().flatten().map(|handle| handle.value))
    }

    pub(crate) fn fault(&self, space: &Space) -> Option<ControlFault> {
        let is_number = matches!(
            space,
            Space::Linear(_) | Space::Logarithmic(_) | Space::Decibels | Space::Angle
        );
        let ends = match &self.way {
            Way::Hold => [&self.value, &self.value],
            Way::Straight { to } | Way::Curve { to, .. } | Way::Around { to } | Way::Swell { to, .. } => {
                [&self.value, to]
            }
        };
        if !ends.iter().all(|value| space.admits(value)) {
            return Some(ControlFault::Value);
        }
        let silent = |value: &Value| matches!(value, Value::Number(level) if level.get().is_infinite());
        match &self.way {
            Way::Hold => None,
            Way::Straight { .. } if is_number || matches!(space, Space::Position | Space::Orientation) => {
                ends.into_iter().any(silent).then_some(ControlFault::Silence)
            }
            Way::Curve { handles, .. } if is_number => {
                if ends.into_iter().any(silent) {
                    return Some(ControlFault::Silence);
                }
                let value = |handle: &Handle| Real::finite(handle.value).map(Value::Number);
                let is_value = |handle: &Handle| value(handle).is_some_and(|value| space.holds(&value));
                if !handles.iter().all(|handle| handle.at.is_finite() && is_value(handle)) {
                    return Some(ControlFault::Value);
                }
                Across::new(handles.map(|handle| handle.at))
                    .is_none()
                    .then_some(ControlFault::Backwards)
            }
            Way::Around { .. } if matches!(space, Space::Position) => match ends {
                [Value::Position(from), Value::Position(to)] => {
                    Turn::new(from, to).is_none().then_some(ControlFault::Direction)
                }
                _ => Some(ControlFault::Value),
            },
            Way::Swell { handles, .. } if matches!(space, Space::Decibels) => {
                let handles = handles.as_ref()?;
                let is_level = |handle: &Handle| handle.at.is_finite() && handle.value < f64::INFINITY;
                if !handles.iter().all(is_level) {
                    return Some(ControlFault::Value);
                }
                Across::new(handles.map(|handle| handle.at))
                    .is_none()
                    .then_some(ControlFault::Backwards)
            }
            _ => Some(ControlFault::Way),
        }
    }

    /// The value at a place of the way to the next point.
    fn value_after(&self, space: &Space, place: Place) -> Value {
        let part = place.t;
        let value = match (&self.value, &self.way) {
            (Value::Number(from), Way::Straight { to: Value::Number(to) }) => {
                let ends = [from.get(), to.get()];
                if matches!(space, Space::Angle) {
                    turned(ends, part)
                } else {
                    let scale = Scale::of(space, &ends);
                    let [first, last] = ends.map(|value| scale.put(value));
                    scale.take(place.rest * first + place.t * last, &ends)
                }
            }
            (
                Value::Number(from),
                Way::Curve {
                    handles,
                    to: Value::Number(to),
                },
            ) => curved(space, [from.get(), to.get()], *handles, part),
            (
                Value::Number(from),
                Way::Swell {
                    handles,
                    to: Value::Number(to),
                },
            ) => match handles {
                None => swell([from.get(), to.get()], |[from, to]| place.rest * from + place.t * to),
                Some(handles) => Across::new(handles.map(|handle| handle.at)).and_then(|across| {
                    let place = Place::new(across.parameter(part, [(ZERO, ZERO), (ONE, ONE)]));
                    let levels = [from.get(), handles[0].value, handles[1].value, to.get()];
                    swell(levels, |amplitudes| cubic(amplitudes, place))
                }),
            },
            (
                Value::Position(from),
                Way::Straight {
                    to: Value::Position(to),
                },
            ) => {
                let [from, to] = [from, to].map(|place| place.map(Real::get));
                let k = common_exponent(from.iter().chain(&to));
                let [from, to] = [from, to].map(|place| place.map(|axis| over(axis, k)));
                numbers([0, 1, 2].map(|axis| place.rest * from[axis] + place.t * to[axis]), k).map(Value::Position)
            }
            (
                Value::Position(from),
                Way::Around {
                    to: Value::Position(to),
                },
            ) => Turn::new(from, to).and_then(|turn| {
                let ([near, far], k) = (turn.sizes, turn.exponent);
                let distance = place.rest * near + place.t * far;
                numbers(turn.at(part).map(|axis| axis * distance), k).map(Value::Position)
            }),
            (
                Value::Orientation(from),
                Way::Straight {
                    to: Value::Orientation(to),
                },
            ) => {
                // A quaternion and its negative are the same orientation, and the nearer one the smaller turn.
                let turn = Turn::new(from, to).filter(|turn| !turn.is_wide());
                let turn = turn.or_else(|| Turn::new(from, &to.map(|part| Real::new(-part.get()).unwrap_or(part))));
                turn.and_then(|turn| numbers(turn.at(part), 0).map(Value::Orientation))
            }
            _ => None,
        };
        value.unwrap_or_else(|| self.value.clone())
    }
}

/// The scale on which the numbers of a space change evenly.
#[derive(Clone, Copy)]
enum Scale {
    /// Their own, over 2ᵏ, so that nothing overflows.
    Plain(i32),
    /// That of their logarithms.
    Logarithms,
}

impl Scale {
    fn of(space: &Space, numbers: &[f64]) -> Self {
        match space {
            Space::Logarithmic(_) => Self::Logarithms,
            _ => Self::Plain(common_exponent(numbers)),
        }
    }

    /// A number on the scale.
    fn put(self, value: f64) -> DoubleDouble {
        match self {
            Self::Plain(k) => over(value, k),
            Self::Logarithms => {
                let k = exponent(value);
                DoubleDouble::from_f64(f64::from(k)) + log2_dd(over(value, k))
            }
        }
    }

    /// The number at a place of the scale, which lies among these.
    fn take(self, place: DoubleDouble, among: &[f64]) -> Option<Value> {
        /// What lifts the least of all numbers to where the power is exact.
        const LIFT: i32 = 1000;
        let value = match self {
            Self::Plain(k) => rounded(place, k),
            Self::Logarithms if place.hi < -900.0 => {
                rounded(exp2_dd(place + DoubleDouble::from_f64(f64::from(LIFT))), -LIFT)
            }
            Self::Logarithms => exp2_dd(place).hi,
        };
        let least = among.iter().copied().fold(f64::INFINITY, f64::min);
        let most = among.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        Real::finite(value.max(least).min(most)).map(Value::Number)
    }
}

/// The number where a part of the way from one to another is behind it along a curve; none where that runs back.
pub(crate) fn curved(space: &Space, [from, to]: [f64; 2], handles: [Handle; 2], part: DoubleDouble) -> Option<Value> {
    let [first, second] = handles.map(|handle| handle.value);
    let values = [from, first, second, to];
    let scale = Scale::of(space, &values);
    let across = Across::new(handles.map(|handle| handle.at))?;
    let t = across.parameter(part, [(ZERO, ZERO), (ONE, ONE)]);
    scale.take(cubic(values.map(|value| scale.put(value)), Place::new(t)), &values)
}

/// The level of the amplitude that `mixed` makes of those of these levels, which it adds up with weights that sum to 1.
fn swell<const N: usize>(levels: [f64; N], mixed: impl FnOnce([DoubleDouble; N]) -> DoubleDouble) -> Option<Value> {
    /// log₂ 10 over 20: an amplitude of 2ˣ has x over this in decibels.
    const OCTAVES: DoubleDouble = DoubleDouble {
        hi: f64::from_bits(0x3FC5_42A5_A12E_1C5B),
        lo: f64::from_bits(0xBC63_3E2B_B36C_D142),
    };
    let most = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let least = levels.iter().copied().fold(f64::INFINITY, f64::min);
    // Over the largest of them, none is above 1, and nothing is left of one that is 2²⁰ decibels below it. Halves of both are
    // compared, as the levels themselves may be further apart than any number is large.
    let amplitude = |level: f64| {
        if most / 2.0 - level / 2.0 < power(19) {
            exp2_dd((DoubleDouble::from_f64(level) - DoubleDouble::from_f64(most)) * OCTAVES)
        } else {
            ZERO
        }
    };
    let mixed = mixed(levels.map(amplitude));
    let level = if mixed.hi > 0.0 {
        (DoubleDouble::from_f64(most) + log2_dd(mixed) / OCTAVES).to_f64()
    } else {
        f64::NEG_INFINITY
    };
    Real::new(level.max(least).min(most)).map(Value::Number)
}

/// The angle where a part of the shorter way from one to another is behind it.
fn turned([from, to]: [f64; 2], part: DoubleDouble) -> Option<Value> {
    const ROUND: DoubleDouble = DoubleDouble::from_f64(360.0);
    const HALF: DoubleDouble = DoubleDouble::from_f64(180.0);
    // What is left of each by whole rounds is exact, and so is the difference, within two rounds of 0.
    let mut way = DoubleDouble::from_f64(to % 360.0) - DoubleDouble::from_f64(from % 360.0);
    while below(HALF, way) {
        way = way - ROUND;
    }
    while !below(-HALF, way) {
        way = way + ROUND;
    }
    let k = common_exponent(&[from, way.hi]);
    Real::finite(rounded(over(from, k) + part * way.scaled(-k), k)).map(Value::Number)
}

/// ⌊log₂ x⌋ of a number above 0.
fn exponent(x: f64) -> i32 {
    const LIFT: i32 = 100;
    let (x, lifted) = if x < f64::MIN_POSITIVE {
        (x * power(LIFT.into()), LIFT)
    } else {
        (x, 0)
    };
    i32::try_from(x.to_bits() >> 52).map_or(0, |biased| biased - 1023 - lifted)
}

/// That of the largest size among these; 0 where all are 0.
fn common_exponent<'a>(numbers: impl IntoIterator<Item = &'a f64>) -> i32 {
    let largest = numbers
        .into_iter()
        .fold(0.0_f64, |largest, number| largest.max(number.abs()));
    if largest > 0.0 { exponent(largest) } else { 0 }
}

/// A number over 2ᵏ.
fn over(number: f64, k: i32) -> DoubleDouble {
    DoubleDouble::from_f64(number).scaled(-k)
}

/// These times 2ᵏ, each rounded, and none beyond the largest number that there is.
fn numbers<const N: usize>(values: [DoubleDouble; N], k: i32) -> Option<[Real; N]> {
    let mut numbers = [Real::finite(0.0)?; N];
    for (number, value) in numbers.iter_mut().zip(values) {
        *number = Real::finite(rounded(value, k).clamp(-f64::MAX, f64::MAX))?;
    }
    Some(numbers)
}

/// The smallest turn from one direction to another.
struct Turn<const N: usize> {
    /// The two directions, of length 1.
    directions: [[DoubleDouble; N]; 2],
    /// The lengths of what was given, over 2ᵏ.
    sizes: [DoubleDouble; 2],
    /// k.
    exponent: i32,
}

/// An arrow of length 1, the length over 2ᵏ of the one whose direction it has, and k.
type Direction<const N: usize> = ([DoubleDouble; N], DoubleDouble, i32);

/// The direction of an arrow; none where it has no length.
fn direction<const N: usize>(arrow: [DoubleDouble; N]) -> Option<Direction<N>> {
    let largest = arrow.iter().fold(0.0_f64, |largest, part| largest.max(part.hi.abs()));
    if largest > 0.0 {
        let k = exponent(largest);
        let parts = arrow.map(|part| part.scaled(-k));
        let size = parts.iter().fold(ZERO, |sum, part| sum + *part * *part).sqrt();
        Some((parts.map(|part| part / size), size, k))
    } else {
        None
    }
}

impl<const N: usize> Turn<N> {
    /// That between two arrows; none where one has no length, or they point in opposite directions.
    fn new(from: &[Real; N], to: &[Real; N]) -> Option<Self> {
        let [from, to] = [from, to].map(|arrow| direction(arrow.map(|part| DoubleDouble::from_f64(part.get()))));
        let ((from, near, j), (to, far, k)) = (from?, to?);
        let exponent = j.max(k);
        // Beside the longer arrow, one of 2⁻²⁰⁰⁰ of its length has none.
        let shift = |k: i32| (k - exponent).max(-2000);
        let turn = Self {
            directions: [from, to],
            sizes: [near.scaled(shift(j)), far.scaled(shift(k))],
            exponent,
        };
        // The sum of opposite ones is nothing but their rounding, which is within 2⁻⁵⁵ of one that is large enough.
        let between = turn.sum([ONE, ONE]).iter().fold(ZERO, |sum, part| sum + *part * *part);
        (between.hi > power(-90)).then_some(turn)
    }

    /// Whether it is more than a quarter of a round.
    fn is_wide(&self) -> bool {
        let [from, to] = &self.directions;
        from.iter().zip(to).fold(ZERO, |sum, (from, to)| sum + *from * *to).hi < 0.0
    }

    /// So much of the one and so much of the other.
    fn sum(&self, [one, other]: [DoubleDouble; 2]) -> [DoubleDouble; N] {
        let [from, to] = &self.directions;
        std::array::from_fn(|at| from[at] * one + to[at] * other)
    }

    /// The direction where a part of the turn has been made: halves of it are found, and halves of these, up to where the
    /// arc and a straight line differ no more.
    fn at(mut self, part: DoubleDouble) -> [DoubleDouble; N] {
        /// The square of 2⁻³⁶ of a turn is far below what a binary64 tells.
        const HALVES: u32 = 36;
        let (mut from, mut width) = (ZERO, ONE);
        for _ in 0..HALVES {
            width = width.scaled(-1);
            let Some((middle, ..)) = direction(self.sum([ONE, ONE])) else {
                break;
            };
            let end = usize::from(below(part, from + width));
            self.directions[end] = middle;
            if end == 0 {
                from = from + width;
            }
        }
        let rest = (part - from) / width;
        let sum = self.sum([ONE - rest, rest]);
        direction(sum).map_or(sum, |(direction, ..)| direction)
    }
}
