// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Controls: what lies between two points, and the factors of fades, against mpmath (`scripts/control_references.py`); what
//! a control says at its points, before them and after them; and which points have a fault.

use std::sync::Arc;

use mutos_graph::{Name, Real, Space, Unit, Value};
use mutos_math::db_to_gain;
use mutos_math::dd::DoubleDouble;
use mutos_timeline::{Beats, ControlFault, ControlPoint, Fade, FadeShape, Handle, Points, Rational, Seconds, Way};

const LINEAR: Space = Space::Linear(Unit::One);
const HERTZ: Space = Space::Logarithmic(Unit::Hertz);

fn r(numerator: i64, denominator: i64) -> Rational {
    Rational::new(numerator, denominator).expect("a rational number")
}

fn real(x: f64) -> Real {
    Real::new(x).expect("a number")
}

fn number(x: f64) -> Value {
    Value::Number(real(x))
}

fn place(numbers: &[f64]) -> Value {
    Value::Position([0, 1, 2].map(|at| real(numbers[at])))
}

fn orientation(numbers: &[f64]) -> Value {
    Value::Orientation([0, 1, 2, 3].map(|at| real(numbers[at])))
}

/// The points of a control that goes on in a way from one value, and has another at the second point.
fn points(value: Value, way: Way, length: Rational, next: Value) -> Points {
    let mut points = Points::default();
    let next = ControlPoint {
        value: next,
        way: Way::Hold,
    };
    for (at, point) in [(Rational::ZERO, ControlPoint { value, way }), (length, next)] {
        points.0.insert(Beats(at), point).expect("memory for a point");
    }
    points
}

/// A line of the references.
struct Reference {
    /// The space, or `fade`, and the way.
    names: [String; 2],
    /// The numbers from which and to which it goes, and those of the handles.
    numbers: Vec<f64>,
    /// The part of the way.
    part: Rational,
    /// The exact value there.
    exact: Vec<DoubleDouble>,
}

/// More than the way of each reference is long.
const LENGTH: i32 = 3;

impl Reference {
    fn read(line: &str) -> Self {
        let parts: Vec<&str> = line.split(" : ").collect();
        let bits = |word: &str| f64::from_bits(u64::from_str_radix(word, 16).expect("a binary64 in hexadecimal"));
        let words: Vec<&str> = parts[0].split(' ').collect();
        let (p, q) = parts[1].split_once('/').expect("a fraction");
        let exact: Vec<f64> = parts[2].split(' ').map(bits).collect();
        let (exact, _) = exact.as_chunks();
        let exact = exact.iter().map(|&[hi, lo]| DoubleDouble { hi, lo });
        Self {
            names: [words[0], words[1]].map(str::to_owned),
            numbers: words[2..].iter().map(|word| bits(word)).collect(),
            part: r(p.parse().expect("an integer"), q.parse().expect("an integer")),
            exact: exact.collect(),
        }
    }

    fn handles(&self, from: usize) -> [Handle; 2] {
        [from, from + 2].map(|at| Handle {
            at: self.numbers[at],
            value: self.numbers[at + 1],
        })
    }

    /// What MUTOS says there.
    fn value(&self) -> Vec<f64> {
        let numbers = &self.numbers;
        let half = numbers.len() / 2;
        let after = r(LENGTH.into(), 7).checked_mul(self.part).expect("a small number");
        let length = r(LENGTH.into(), 7);
        let [space, way] = self.names.each_ref().map(String::as_str);
        let (space, value, to) = match space {
            "fade" => {
                let shape = match way {
                    "straight" => FadeShape::Straight,
                    "power" => FadeShape::EqualPower,
                    _ => FadeShape::Curve(self.handles(0)),
                };
                let length = Seconds(length);
                return vec![Fade { length, shape }.factor(Seconds(after))];
            }
            "position" => (Space::Position, place(numbers), place(&numbers[half..])),
            "orientation" => (Space::Orientation, orientation(numbers), orientation(&numbers[half..])),
            _ => {
                let space = match space {
                    "linear" => LINEAR,
                    "decibels" => Space::Decibels,
                    "logarithmic" => HERTZ,
                    _ => Space::Angle,
                };
                (space, number(numbers[0]), number(numbers[numbers.len() - 1]))
            }
        };
        let way = match way {
            "curve" => Way::Curve {
                handles: self.handles(1),
                to,
            },
            "around" => Way::Around { to },
            "swell" => Way::Swell {
                handles: (numbers.len() > 2).then(|| self.handles(1)),
                to,
            },
            _ => Way::Straight { to },
        };
        let points = points(value.clone(), way, length, value);
        assert_eq!(points.faults(&space).next(), None, "{points:?}");
        match points.value_at(&space, Beats(after)).expect("a value") {
            Value::Number(number) => vec![number.get()],
            Value::Position(place) => place.map(Real::get).to_vec(),
            Value::Orientation(parts) => parts.map(Real::get).to_vec(),
            other => panic!("{other:?}"),
        }
    }
}

/// By how many decibels a level is off whose amplitude is so by 2⁻⁹⁸ of the largest one, and by the 2⁻¹⁰⁰ of the way at a
/// place of a curve: 20/ln 10, which is less than 9, for each part of the amplitude itself.
fn by_amplitude(reference: &Reference) -> f64 {
    let of_values = |at: &usize| *at == 0 || *at + 1 == reference.numbers.len() || at.is_multiple_of(2);
    let levels = (0..reference.numbers.len())
        .filter(of_values)
        .map(|at| reference.numbers[at]);
    let most = levels.fold(f64::NEG_INFINITY, f64::max);
    let far = most - reference.exact[0].hi;
    // Three times the largest amplitude is the most by which one changes over a whole way.
    let off = 2.0_f64.powi(-98) + 3.0 * 2.0_f64.powi(-100);
    if far.is_finite() {
        9.0 * off * db_to_gain(far)
    } else {
        0.0
    }
}

#[test]
fn what_lies_between_two_points_is_exact() {
    let finite = |x: &&f64| x.is_finite();
    let largest = |numbers: &[f64]| numbers.iter().filter(finite).fold(0.0_f64, |size, x| size.max(x.abs()));
    let (mut worst, mut count) = (0.0_f64, 0);
    let lines = include_str!("data/control.txt").lines();
    for line in lines.filter(|line| !line.starts_with('#')) {
        let reference = Reference::read(line);
        let got = reference.value();
        assert_eq!(got.len(), reference.exact.len());
        // Where a direction turns, its own size counts, and elsewhere the values between which it lies.
        let slack = match reference.names.each_ref().map(String::as_str) {
            ["orientation", _] | [_, "around"] => largest(&got) * 2.0_f64.powi(-52),
            ["fade", _] => largest(&reference.numbers).max(1.0) * 2.0_f64.powi(-88),
            [_, "swell"] => {
                by_amplitude(&reference) + largest(&got).max(largest(&reference.numbers)) * 2.0_f64.powi(-88)
            }
            _ => largest(&reference.numbers) * 2.0_f64.powi(-88),
        };
        for (got, exact) in got.iter().zip(&reference.exact) {
            if !exact.hi.is_finite() {
                assert_eq!(real(*got), real(exact.hi), "{line}");
                continue;
            }
            let off = (DoubleDouble::from_f64(*got) - *exact).hi.abs();
            let up = got.abs().next_up() - got.abs();
            let unit = if up.is_finite() {
                up
            } else {
                f64::MAX - f64::MAX.next_down()
            };
            // Half of the least number is none, and so one of these is off by it, and the reference by as much.
            let allowed = (unit / 2.0).max(f64::from_bits(1)) + slack;
            assert!(
                off <= allowed,
                "{got:e} is {off:e} from {:e}, where {allowed:e} is allowed: {line}",
                exact.hi
            );
            worst = worst.max(off / allowed);
        }
        count += 1;
    }
    println!("{count} values; at most {worst} of what is allowed");
}

#[test]
fn a_control_has_the_values_of_its_points() {
    let way = Way::Straight { to: number(4.0) };
    let line = points(number(2.0), way, r(3, 1), number(-1.0));
    let at = |points: &Points, numerator, denominator| points.value_at(&LINEAR, Beats(r(numerator, denominator)));
    for (numerator, denominator, value) in [(-5, 1, 2.0), (0, 1, 2.0), (3, 2, 3.0), (3, 1, -1.0), (400, 1, -1.0)] {
        assert_eq!(
            at(&line, numerator, denominator),
            Some(number(value)),
            "{numerator}/{denominator}"
        );
    }
    // Just before the point, it has all but reached the end of its way.
    let Some(Value::Number(last)) = at(&line, 2_999_999_999, 1_000_000_000) else {
        panic!("a number");
    };
    assert!((last.get() - 4.0).abs() < 1e-8);
    assert_eq!(at(&Points::default(), 0, 1), None);
    // What does not go on in between stays until the next point.
    let on = points(Value::Switch(true), Way::Hold, r(1, 1), Value::Switch(false));
    let at = |numerator| on.value_at(&Space::Switch, Beats(r(numerator, 2)));
    assert_eq!([at(1), at(2)], [true, false].map(|on| Some(Value::Switch(on))));
}

#[test]
fn a_fade_goes_from_nothing_to_the_whole() {
    let fade = |shape, length| Fade {
        length: Seconds(r(length, 10)),
        shape,
    };
    for shape in [FadeShape::Straight, FadeShape::EqualPower] {
        let factors = [-1, 0, 5, 9].map(|tenths| real(fade(shape, 5).factor(Seconds(r(tenths, 10)))));
        assert_eq!(factors, [0.0, 0.0, 1.0, 1.0].map(real), "{shape:?}");
        let factors = [-1, 0, 1].map(|tenths| real(fade(shape, 0).factor(Seconds(r(tenths, 10)))));
        assert_eq!(factors[1..], [1.0; 2].map(real), "{shape:?}");
    }
}

#[test]
fn a_place_beyond_the_largest_number_is_cut_off() {
    let most = f64::MAX;
    let to = place(&[most, -most, 0.0]);
    let points = points(place(&[most, most, 0.0]), Way::Around { to }, r(1, 1), place(&[0.0; 3]));
    // Half the way round, all of the distance, which is √2 times that number, lies in one axis.
    match points.value_at(&Space::Position, Beats(r(1, 2))) {
        Some(Value::Position([right, front, up])) => {
            assert_eq!([right, up], [most, 0.0].map(real));
            assert!(front.get().abs() < most * 2.0_f64.powi(-52), "{front:?}");
        }
        other => panic!("{other:?}"),
    }
}

/// Which fault the first point of a control has.
fn fault(space: &Space, value: Value, way: Way) -> Option<ControlFault> {
    let points = points(value.clone(), way, r(1, 1), value);
    let mut faults = points.faults(space);
    // The second point has a value alone.
    let first = faults.next().map(|(at, fault)| {
        assert_eq!(at, Beats::ZERO);
        fault
    });
    assert!(faults.all(|(_, fault)| fault == ControlFault::Value));
    first
}

fn curve([x1, y1, x2, y2, to]: [f64; 5]) -> Way {
    Way::Curve {
        handles: [(x1, y1), (x2, y2)].map(|(at, value)| Handle { at, value }),
        to: number(to),
    }
}

fn straight(to: f64) -> Way {
    Way::Straight { to: number(to) }
}

#[test]
fn faults_of_numbers_are_told() {
    let silence = f64::NEG_INFINITY;
    for (space, value, way, expected) in [
        (LINEAR, 1.0, Way::Hold, None),
        (HERTZ, 0.0, Way::Hold, Some(ControlFault::Value)),
        (HERTZ, 20.0, straight(-20.0), Some(ControlFault::Value)),
        (
            HERTZ,
            20.0,
            curve([0.3, 50.0, 0.6, 0.0, 90.0]),
            Some(ControlFault::Value),
        ),
        (HERTZ, 20.0, curve([0.3, 50.0, 0.6, 1.0, 90.0]), None),
        (
            LINEAR,
            1.0,
            curve([f64::NAN, 1.0, 0.6, 1.0, 1.0]),
            Some(ControlFault::Value),
        ),
        (
            LINEAR,
            1.0,
            curve([0.3, f64::INFINITY, 0.6, 1.0, 1.0]),
            Some(ControlFault::Value),
        ),
        // The first handle may stand beyond the next point, up to 4/3 of the way.
        (LINEAR, 1.0, curve([1.3, 1.0, 0.66, 1.0, 1.0]), None),
        (
            LINEAR,
            1.0,
            curve([f64::MAX, 1.0, -f64::MAX, 1.0, 1.0]),
            Some(ControlFault::Backwards),
        ),
        (LINEAR, 1.0, curve([1.0, 1.0, 0.0, 1.0, 1.0]), None),
        (
            LINEAR,
            1.0,
            curve([1.1, 1.0, 0.0, 1.0, 1.0]),
            Some(ControlFault::Backwards),
        ),
        (Space::Decibels, silence, Way::Hold, None),
        (Space::Decibels, silence, straight(0.0), Some(ControlFault::Silence)),
        (Space::Decibels, 0.0, straight(silence), Some(ControlFault::Silence)),
        (
            Space::Decibels,
            silence,
            curve([0.0, 0.0, 1.0, 0.0, -90.0]),
            Some(ControlFault::Silence),
        ),
        (Space::Decibels, 0.0, curve([0.0, 0.0, 1.0, 0.0, -90.0]), None),
        (LINEAR, 1.0, Way::Around { to: number(2.0) }, Some(ControlFault::Way)),
    ] {
        assert_eq!(fault(&space, number(value), way.clone()), expected, "{value} {way:?}");
    }
}

#[test]
fn faults_of_other_values_are_told() {
    let name = |text| Name::new(text).expect("a name");
    let choices = Space::Choice(Arc::new(vec![name("low"), name("high")]));
    let choice = |text| Value::Choice(name(text));
    let far = || place(&[1.0, 2.0, -3.0]);
    let around = |to: [f64; 3]| Way::Around { to: place(&to) };
    let front = || orientation(&[1.0, 0.0, 0.0, 0.0]);
    let straight = |to| Way::Straight { to };
    for (space, value, way, expected) in [
        (LINEAR, Value::Switch(true), Way::Hold, Some(ControlFault::Value)),
        (choices.clone(), choice("low"), Way::Hold, None),
        (choices.clone(), choice("middle"), Way::Hold, Some(ControlFault::Value)),
        (
            choices,
            choice("low"),
            straight(choice("high")),
            Some(ControlFault::Way),
        ),
        (
            Space::Switch,
            Value::Switch(false),
            straight(Value::Switch(true)),
            Some(ControlFault::Way),
        ),
        (
            Space::Whole(Unit::One),
            Value::Whole(1),
            straight(Value::Whole(9)),
            Some(ControlFault::Way),
        ),
        (Space::Position, far(), straight(place(&[0.0; 3])), None),
        (Space::Position, far(), around([-3.0, 0.0, 0.0]), None),
        (Space::Position, far(), around([0.0; 3]), Some(ControlFault::Direction)),
        (
            Space::Position,
            far(),
            around([-3.0, -6.0, 9.0]),
            Some(ControlFault::Direction),
        ),
        (Space::Position, far(), around([-3.0, -6.0, 9.1]), None),
        // Half a round is as long on either side, whichever of the two signs is taken.
        (
            Space::Orientation,
            front(),
            straight(orientation(&[0.0, 0.0, -1.0, 0.0])),
            None,
        ),
        (
            Space::Orientation,
            front(),
            straight(orientation(&[-1.0, 0.0, 0.0, 0.0])),
            None,
        ),
        (
            Space::Orientation,
            front(),
            around([1.0, 0.0, 0.0]),
            Some(ControlFault::Value),
        ),
    ] {
        assert_eq!(fault(&space, value.clone(), way.clone()), expected, "{value:?} {way:?}");
    }
}
