// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What lies between two points of a control, reckoned from the definitions in double-double, by other ways than the crate's:
//! turns by their angle, a swell by the amplitude of the level that came out, a curve by halves. What each of these errs by is
//! bounded here, and what is left is what the crate promises (docs/ALGORITHMS.md §2.21).

use mutos_graph::{Real, Space, Value};
use mutos_math::dd::DoubleDouble;
use mutos_math::elementary::{cos_sin_2pi_dd, exp2_dd, log2_dd};
use mutos_timeline::{
    Beats, ControlFault, ControlPoint, Fault, Handle, MapError, Points, Rational, Shape, TempoMap, TempoPoint, Way,
};

const ZERO: DoubleDouble = DoubleDouble::from_f64(0.0);
const ONE: DoubleDouble = DoubleDouble::from_f64(1.0);

/// 2π.
const TURN: DoubleDouble = DoubleDouble {
    hi: std::f64::consts::TAU,
    lo: 2.449_293_598_294_706_4e-16,
};

/// 2ᵏ, and 0 far below the least number.
fn power(k: i32) -> f64 {
    2.0_f64.powi(k)
}

/// What the crate promises beside the rounding, of the largest of the numbers between which a value lies.
fn promised() -> f64 {
    power(-88)
}

/// What the reckoning here errs by, of the same: it takes fewer than 2⁸ steps in double-double, each of which errs by at most
/// 2⁻¹⁰¹ of numbers that are no more than 4 times as large ([`log2_dd`] by the most).
fn own() -> f64 {
    power(-91)
}

fn wide(x: f64) -> DoubleDouble {
    DoubleDouble::from_f64(x)
}

/// ⌊log₂ |x|⌋, and −1074 for 0.
fn exponent(x: f64) -> i32 {
    let biased = i32::try_from((x.to_bits() >> 52) & 0x7FF).expect("11 bits");
    if biased > 0 {
        biased - 1023
    } else {
        // What is left of a number below the normal ones is an integer times the least.
        let integer = x.abs().to_bits();
        -1011 - i32::try_from(integer.leading_zeros()).expect("a count of bits").min(63)
    }
}

/// Half a unit in the last place of a number, over 2ᵏ, and a whole one of the least numbers, whose half is none.
fn half_unit(x: f64, k: i32) -> f64 {
    power((exponent(x) - 53).max(-1074) - k)
}

fn largest(numbers: &[f64]) -> f64 {
    numbers.iter().fold(0.0, |largest, number| largest.max(number.abs()))
}

fn reals<const N: usize>(numbers: &[Real; N]) -> [f64; N] {
    numbers.map(Real::get)
}

fn dot<const N: usize>(a: &[DoubleDouble; N], b: &[DoubleDouble; N]) -> DoubleDouble {
    a.iter().zip(b).fold(ZERO, |sum, (a, b)| sum + *a * *b)
}

/// The direction of an arrow, of length 1, and its length over 2ᵏ; none where it has no length.
fn unit<const N: usize>(arrow: [f64; N], k: i32) -> Option<([DoubleDouble; N], DoubleDouble)> {
    let own = exponent(largest(&arrow));
    if largest(&arrow) <= 0.0 {
        return None;
    }
    let over = arrow.map(|part| wide(part).scaled(-own));
    let size = dot(&over, &over).sqrt();
    // An arrow far below the other one of a turn has no length beside it.
    Some((over.map(|part| part / size), size.scaled((own - k).max(-1000))))
}

/// The square of the length of the sum of two directions, by which opposite ones are known; none where one is no direction.
fn apart<const N: usize>(from: [f64; N], to: [f64; N]) -> Option<f64> {
    let (a, b) = (unit(from, 0)?.0, unit(to, 0)?.0);
    let sum: [DoubleDouble; N] = std::array::from_fn(|at| a[at] + b[at]);
    Some(dot(&sum, &sum).to_f64())
}

/// The direction where a part of the smallest turn from one to another has been made, by the angle between the two; and what
/// this may err by: the plane of the turn is known the less, the nearer they are to opposite ones.
fn turned<const N: usize>(
    a: &[DoubleDouble; N],
    b: &[DoubleDouble; N],
    part: DoubleDouble,
) -> ([DoubleDouble; N], f64) {
    let cosine = dot(a, b);
    let across: [DoubleDouble; N] = std::array::from_fn(|at| b[at] - cosine * a[at]);
    let sine = dot(&across, &across).sqrt();
    if sine.hi < power(-95) {
        return (*a, power(-90));
    }
    // The angle in turns: that of binary64, and what it lacks, whose sine it is as nearly as it is small.
    let near = sine.hi.atan2(cosine.hi) / std::f64::consts::TAU;
    let (its_cosine, its_sine) = cos_sin_2pi_dd(wide(near));
    let angle = wide(near) + (sine * its_cosine - cosine * its_sine) / TURN;
    let (cosine_of_part, sine_of_part) = cos_sin_2pi_dd(angle * part);
    let place = std::array::from_fn(|at| a[at] * cosine_of_part + across[at] / sine * sine_of_part);
    let errs = if cosine.hi > 0.0 {
        own()
    } else {
        own() + power(-98) / sine.hi
    };
    (place, errs)
}

/// Whether a curve whose handles stand at these parts runs back, as a tempo of the same curve does.
fn runs_back(handles: [Handle; 2]) -> bool {
    // Beyond the numbers that a tempo takes, the curve goes to one side by far more than it can come back.
    if handles.iter().any(|handle| handle.at.abs() > 1e100) {
        return true;
    }
    let handles = handles.map(|handle| Handle { value: 1.0, ..handle });
    let points = [Shape::Curve { handles, to: 1.0 }, Shape::Hold].into_iter().zip(0..);
    let points: Vec<TempoPoint> = points
        .map(|(shape, at)| TempoPoint {
            at: Beats(Rational::from(at)),
            tempo: 1.0,
            shape,
        })
        .collect();
    match TempoMap::new(&points) {
        Ok(_) => false,
        Err(MapError::Tempo(0, Fault::Backwards)) => true,
        other => panic!("{other:?} of {handles:?}"),
    }
}

/// A value as what it is meant for in a space: a whole number or a fraction as the nearest binary64 where that has numbers of any
/// size, and what is written as a word as what the space has by that word.
pub fn meant(space: &Space, value: &Value) -> Value {
    let word = match value {
        Value::Switch(true) => "on",
        Value::Switch(false) => "off",
        Value::Number(number) if number.get() == f64::INFINITY => "inf",
        Value::Choice(name) => name.as_str(),
        _ => "",
    };
    let meant = match (space, value) {
        (Space::Linear(_) | Space::Logarithmic(_) | Space::Decibels | Space::Angle, Value::Whole(whole)) => {
            let nearest = whole.to_string().parse().ok().and_then(Real::new);
            nearest.map(Value::Number)
        }
        (Space::Linear(_) | Space::Logarithmic(_) | Space::Decibels | Space::Angle, Value::Fraction(fraction)) => {
            // Those of the tests have few digits, so that both parts are binary64 numbers, and one division rounds once.
            let parts = [fraction.numerator(), fraction.denominator()];
            let [numerator, denominator] = parts.map(|part| f64::from(i32::try_from(part).expect("few digits")));
            Real::new(numerator / denominator).map(Value::Number)
        }
        (Space::Switch, _) => ["off", "on"]
            .iter()
            .position(|own| *own == word)
            .map(|on| Value::Switch(on == 1)),
        (Space::Choice(choices), _) => {
            let own = choices.iter().find(|choice| choice.as_str() == word);
            own.map(|choice| Value::Choice(choice.clone()))
        }
        _ => None,
    };
    meant.unwrap_or_else(|| value.clone())
}

fn meant_point(space: &Space, point: &ControlPoint) -> ControlPoint {
    let to = |to: &Value| meant(space, to);
    let way = match &point.way {
        Way::Hold => Way::Hold,
        Way::Straight { to: end } => Way::Straight { to: to(end) },
        Way::Around { to: end } => Way::Around { to: to(end) },
        Way::Curve { handles, to: end } => Way::Curve {
            handles: *handles,
            to: to(end),
        },
        Way::Swell { handles, to: end } => Way::Swell {
            handles: *handles,
            to: to(end),
        },
    };
    let value = meant(space, &point.value);
    ControlPoint { value, way }
}

/// The faults that a point has, in no order; none where that cannot be told, as a direction is all but opposite to another.
pub fn faults(space: &Space, point: &ControlPoint) -> Option<Vec<ControlFault>> {
    let point = &meant_point(space, point);
    let mut faults = Vec::new();
    let mut values = vec![point.value.clone()];
    let is_number = matches!(
        space,
        Space::Linear(_) | Space::Logarithmic(_) | Space::Decibels | Space::Angle
    );
    let mut silent_ends = false;
    let mut curve = |handles: &[Handle; 2], silence: bool, values: &mut Vec<Value>| {
        for handle in handles {
            match Real::new(handle.value) {
                Some(value) if silence || handle.value.is_finite() => values.push(Value::Number(value)),
                _ => faults.push(ControlFault::Value),
            }
            if !handle.at.is_finite() {
                faults.push(ControlFault::Value);
            }
        }
        if faults.is_empty() && runs_back(*handles) {
            faults.push(ControlFault::Backwards);
        }
    };
    let known = match &point.way {
        Way::Hold => {
            silent_ends = true;
            true
        }
        Way::Straight { to } => {
            values.push(to.clone());
            is_number || matches!(space, Space::Position | Space::Orientation)
        }
        Way::Curve { handles, to } => {
            values.push(to.clone());
            curve(handles, false, &mut values);
            is_number
        }
        Way::Swell { handles, to } => {
            values.push(to.clone());
            silent_ends = true;
            if let Some(handles) = handles {
                curve(handles, true, &mut values);
            }
            matches!(space, Space::Decibels)
        }
        Way::Around { to } => {
            values.push(to.clone());
            if let (Value::Position(from), Value::Position(to)) = (&point.value, to) {
                // 2⁻⁴⁵, squared, within which two directions count as opposite.
                let limit = power(-90);
                match apart(reals(from), reals(to)) {
                    Some(sum) if (sum - limit).abs() < limit * power(-40) => return None,
                    Some(sum) if sum > limit => {}
                    _ => faults.push(ControlFault::Direction),
                }
            }
            matches!(space, Space::Position)
        }
    };
    if !known {
        faults.push(ControlFault::Way);
    }
    if !values.iter().all(|value| space.holds(value)) {
        faults.push(ControlFault::Value);
    }
    let silent = |value: &Value| matches!(value, Value::Number(level) if level.get().is_infinite());
    if !silent_ends && values.iter().take(2).any(silent) {
        faults.push(ControlFault::Silence);
    }
    Some(faults)
}

/// Whether all numbers of a point, those of its handles among them, lie from 0 to 1.
pub fn is_share(space: &Space, point: &ControlPoint) -> bool {
    let point = &meant_point(space, point);
    let lies = |number: f64| (0.0..=1.0).contains(&number);
    let is_one = |value: &Value| !matches!(value, Value::Number(number) if !lies(number.get()));
    let way = match &point.way {
        Way::Straight { to } | Way::Around { to } | Way::Swell { handles: None, to } => is_one(to),
        Way::Curve { handles, to }
        | Way::Swell {
            handles: Some(handles),
            to,
        } => is_one(to) && handles.iter().all(|handle| lies(handle.value)),
        _ => true,
    };
    way && is_one(&point.value)
}

/// De Casteljau's way to a value of a curve.
fn bezier(mut values: [DoubleDouble; 4], t: DoubleDouble) -> DoubleDouble {
    for last in (1..4).rev() {
        for at in 0..last {
            values[at] = (ONE - t) * values[at] + t * values[at + 1];
        }
    }
    values[0]
}

/// Two parameters of a curve between which that lies at which a part of its way has passed, to within what is promised of the
/// place and what is lost here, by halves.
fn parameters([first, second]: [Handle; 2], part: DoubleDouble) -> [DoubleDouble; 2] {
    let places = [ZERO, wide(first.at), wide(second.at), ONE];
    // The place is promised to within 2⁻¹⁰⁰ of the segment. The part and the curve are known here to within less than that.
    [-1.0, 1.0].map(|side| {
        let sought = part + wide(side * power(-98));
        let (mut low, mut high) = (ZERO, ONE);
        for _ in 0..110 {
            let middle = (low + high).scaled(-1);
            if (bezier(places, middle) - sought).hi < 0.0 {
                low = middle;
            } else {
                high = middle;
            }
        }
        if side < 0.0 { low } else { high }
    })
}

/// What a check of a value gives where it is off by more than is allowed.
fn told(off: f64, allowed: f64) {
    assert!(off <= allowed, "off by {off:e}, not {allowed:e}");
}

/// An integer: each half of 64 bits exactly, and the sum of the two rounded once.
pub fn whole(n: i128) -> DoubleDouble {
    let size = n.unsigned_abs();
    let [high, low] = [size >> 64, size & u128::from(u64::MAX)].map(DoubleDouble::from_u128);
    let size = high.scaled(64) + low;
    if n < 0 { -size } else { size }
}

/// The parts of the way from one fraction to the last that have passed at the second and that are left there. The difference
/// of two of them is an exact integer over the product of their denominators, and so each part is known to within what a few
/// steps in double-double err by of itself, however small it is.
pub fn parts([from, at, next]: [Rational; 3]) -> [DoubleDouble; 2] {
    let numerator = |one: Rational, other: Rational| {
        let [(p, q), (r, s)] = [one, other].map(|x| (i128::from(x.numerator()), i128::from(x.denominator())));
        whole(p * s - r * q)
    };
    let under = |x: Rational| whole(x.denominator().into());
    let way = numerator(next, from) * under(at);
    let passed = numerator(at, from) * under(next) / way;
    [passed, numerator(next, at) * under(from) / way]
}

/// Looks whether a value that a control without a fault has where these parts of the way from a point to the next have passed
/// and are left ([`parts`]) is what comes of the definition, to within what the crate promises.
pub fn is_between(space: &Space, point: &ControlPoint, parts: [DoubleDouble; 2], got: &Value) {
    let [part, left] = parts;
    let point = &meant_point(space, point);
    match (&point.value, &point.way, got) {
        (value, Way::Hold, got) => assert_eq!(value, got),
        (Value::Number(from), Way::Straight { to: Value::Number(to) }, Value::Number(got)) => {
            let [from, to, got] = [from, to, got].map(|number| number.get());
            match space {
                Space::Logarithmic(_) => {
                    let [low, high] = [from, to].map(logarithm);
                    power_is(got, left * low + part * high, from.max(to), 0.0);
                }
                Space::Angle => angle(from, to, part, got),
                _ => straight([from, to], exponent(largest(&[from, to])), parts, got),
            }
        }
        (Value::Number(from), Way::Curve { handles, to }, Value::Number(got)) => {
            let Value::Number(to) = to else {
                panic!("a number goes to {to:?}");
            };
            let numbers = [from.get(), handles[0].value, handles[1].value, to.get()];
            curve(space, numbers, parameters(*handles, part), got.get());
        }
        (Value::Number(from), Way::Swell { handles, to }, Value::Number(got)) => {
            let Value::Number(to) = to else {
                panic!("a level goes to {to:?}");
            };
            let ends = [from.get(), to.get()];
            match handles {
                None => {
                    let line = |[from, to]: [DoubleDouble; 2], _| left * from + part * to;
                    swell(ends, [part, part], line, got.get());
                }
                Some(handles) => {
                    let levels = [ends[0], handles[0].value, handles[1].value, ends[1]];
                    swell(levels, parameters(*handles, part), bezier, got.get());
                }
            }
        }
        (Value::Position(from), Way::Straight { to }, Value::Position(got)) => {
            let Value::Position(to) = to else {
                panic!("a place goes to {to:?}");
            };
            // Each axis as a number, but for the largest of all by which it is reckoned.
            let [from, to, got] = [from, to, got].map(reals);
            let k = exponent(largest(&from).max(largest(&to)));
            for ((from, to), got) in from.into_iter().zip(to).zip(got) {
                straight([from, to], k, parts, got);
            }
        }
        (Value::Position(from), Way::Around { to }, Value::Position(got)) => {
            let Value::Position(to) = to else {
                panic!("a place goes to {to:?}");
            };
            around_the_listener([from, to, got].map(reals), parts);
        }
        (Value::Orientation(from), Way::Straight { to }, Value::Orientation(got)) => {
            let Value::Orientation(to) = to else {
                panic!("an orientation goes to {to:?}");
            };
            orientation([from, to, got].map(reals), part);
        }
        other => panic!("{other:?}"),
    }
}

/// A place whose direction turns evenly, and whose distance goes evenly.
fn around_the_listener([from, to, got]: [[f64; 3]; 3], [part, left]: [DoubleDouble; 2]) {
    let k = exponent(largest(&from).max(largest(&to)));
    let [(a, near), (b, far)] = [from, to].map(|place| unit(place, k).expect("a direction"));
    let (direction, errs) = turned(&a, &b, part);
    let distance = left * near + part * far;
    let most = wide(f64::MAX).scaled(-k).hi;
    let off = direction.iter().zip(got).map(|(axis, got)| {
        // What would be beyond the largest number is that number.
        let expected = (*axis * distance).hi.clamp(-most, most);
        let exact = if expected.abs() < most {
            *axis * distance
        } else {
            wide(expected)
        };
        wide(got).scaled(-k) - exact
    });
    let off = off.fold(ZERO, |sum, off| sum + off * off).sqrt().hi;
    told(off, (power(-52) + errs) * distance.hi + power(-1074 - k));
}

fn orientation([from, to, got]: [[f64; 4]; 3], part: DoubleDouble) {
    let [a, b] = [from, to].map(|parts| unit(parts, 0).expect("an orientation").0);
    // A quaternion and its negative are the same orientation. Of half a turn, either way is as short.
    let cosine = dot(&a, &b).hi;
    let ways = [(1.0, cosine > -power(-90)), (-1.0, cosine < power(-90))];
    let off = ways.into_iter().filter(|(_, is_short)| *is_short).map(|(sign, _)| {
        let (expected, _) = turned(&a, &b.map(|part| part.mul_f64(sign)), part);
        let off: [DoubleDouble; 4] = std::array::from_fn(|at| wide(got[at]) - expected[at]);
        dot(&off, &off).sqrt().hi
    });
    told(off.fold(f64::INFINITY, f64::min), power(-52) + own());
}

/// A number on a curve, between two parameters of it.
fn curve(space: &Space, numbers: [f64; 4], [low, high]: [DoubleDouble; 2], got: f64) {
    let middle = (low + high).scaled(-1);
    let most = largest(&numbers);
    if matches!(space, Space::Logarithmic(_)) {
        let values = numbers.map(logarithm);
        power_is(got, bezier(values, middle), most, steepest(&values) * (high - low).hi);
    } else {
        let k = exponent(most);
        let values = numbers.map(|number| wide(number).scaled(-k));
        let off = (wide(got).scaled(-k) - bezier(values, middle)).hi.abs();
        let rounding = half_unit(got, k) + 2.0 * (promised() + own());
        told(off, rounding + steepest(&values) * (high - low).hi);
    }
}

/// The most that a cubic curve of these values changes for each part of its parameter.
fn steepest<const N: usize>(values: &[DoubleDouble; N]) -> f64 {
    let steps = values.windows(2).map(|pair| (pair[1] - pair[0]).hi.abs());
    // What is left out of the steps by rounding is far below what the parameter is off by, as it is multiplied by that.
    3.0 * steps.fold(0.0, f64::max) * (1.0 + power(-50))
}

/// A number on a straight way, reckoned over 2ᵏ.
fn straight(ends: [f64; 2], k: i32, [part, left]: [DoubleDouble; 2], got: f64) {
    let [from, to] = ends.map(|end| wide(end).scaled(-k));
    let off = (wide(got).scaled(-k) - (left * from + part * to)).hi.abs();
    told(off, half_unit(got, k) + 2.0 * (promised() + own()));
}

/// An angle on the shorter way round, the one on which it grows where both are as long.
fn angle(from: f64, to: f64, part: DoubleDouble, got: f64) {
    // Remainders are exact, and so is their difference in double-double.
    let way = wide(to % 360.0) - wide(from % 360.0);
    let turns = [-720.0, -360.0, 0.0, 360.0, 720.0].map(|turn| way + wide(turn));
    let is_short = |way: &DoubleDouble| (*way - wide(180.0)).hi <= 0.0 && (*way + wide(180.0)).hi > 0.0;
    let way = turns.into_iter().find(is_short).expect("a way of at most half a round");
    let k = exponent(from.abs().max(360.0));
    let off = (wide(got).scaled(-k) - (wide(from).scaled(-k) + part * way.scaled(-k)))
        .hi
        .abs();
    told(off, half_unit(got, k) + 2.0 * (promised() + own()));
}

/// The binary logarithm of a number above 0.
fn logarithm(x: f64) -> DoubleDouble {
    let k = exponent(x);
    wide(f64::from(k)) + log2_dd(wide(x).scaled(-k))
}

/// Looks whether a number is 2 to a power that is known to within `errs`, the largest number between which it lies given.
fn power_is(got: f64, expected: DoubleDouble, most: f64, errs: f64) {
    // Over the largest one, so that nothing overflows.
    let k = exponent(most);
    let expected = exp2_dd(expected - wide(f64::from(k)));
    let off = (wide(got).scaled(-k) - expected).hi.abs();
    // The logarithms have 11 bits before their point. 2^δ − 1 is less than δ for a δ from 0 to 1.
    let errs = (errs + power(11) * own()).min(1.0);
    told(off, half_unit(got, k) + 2.0 * promised() + expected.hi * errs);
}

/// Looks whether a level is that of an amplitude which comes of those of others: by going back from it to its amplitude.
fn swell<const N: usize>(
    levels: [f64; N],
    [low, high]: [DoubleDouble; 2],
    mixed: impl Fn([DoubleDouble; N], DoubleDouble) -> DoubleDouble,
    got: f64,
) {
    /// What the crate promises of an amplitude, over the largest one. The amplitudes here err by less too: 2ˣ is known to
    /// within 40 units of 2⁻¹⁰⁶ for an x known to within 50 of its own, as x·2ˣ is above −0.54, and mixing takes 60 more.
    const AMPLITUDE: i32 = -98;
    // log₂ 10 over 20.
    let octaves = log2_dd(wide(10.0)).div_f64(20.0);
    let most = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let amplitude = |level: f64| {
        // Nothing is left of a level that is 2²⁰ decibels below another.
        if level.is_finite() && most / 2.0 - level / 2.0 < power(19) {
            exp2_dd((wide(level) - wide(most)) * octaves)
        } else {
            ZERO
        }
    };
    let amplitudes = levels.map(amplitude);
    let expected = mixed(amplitudes, (low + high).scaled(-1));
    let got_of = amplitude(got);
    // What is promised of the level in decibels, of itself and of the largest, as a part of its amplitude: log₂ 10 ln 2/20 is
    // less than 1/8.
    let size = if got.is_finite() {
        got.abs().max(most.abs())
    } else {
        0.0
    };
    let level = half_unit(got, 0) + size * promised();
    let steep = steepest(&amplitudes) * (high - low).hi;
    let larger = got_of.hi.max(expected.hi);
    let allowed = larger * (level / 8.0).min(1.0) + steep + 2.0 * power(AMPLITUDE);
    told((got_of - expected).hi.abs(), allowed);
}

/// A point of a control, and where it stands.
type Entry<T> = (T, ControlPoint);

/// The point of a control whose value goes on at a place, and the one after it, found by going through all of them.
pub fn around<T: Copy + Ord>(points: &Points<T>, at: T) -> Option<(&Entry<T>, Option<&Entry<T>>)> {
    let entries = points.0.entries();
    let last = entries.iter().filter(|entry| entry.0 <= at).last();
    let next = entries.iter().find(|entry| entry.0 > at);
    Some((last.or(next)?, next))
}
