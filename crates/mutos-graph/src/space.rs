// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Value spaces (docs/DESIGN.md §3.1): what the values of a control are, and with that what lies between two of them. The
//! space is part of the type of a control edge. One space is changed into another by a node, and never silently.

use std::num::NonZeroUsize;
use std::sync::Arc;

use crate::{Curve, Digest, Id, Layout, Name, Numbers, Real};

/// What a number counts. It belongs to the space, so that a time does not drive a frequency, and a screen can tell it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Unit {
    /// Nothing: a factor, a ratio, a part of a whole.
    One,
    /// Hertz.
    Hertz,
    /// Seconds.
    Seconds,
    /// Beats, each a quarter note.
    Beats,
    /// Beats a minute.
    BeatsPerMinute,
    /// Semitones of twelve to the octave.
    Semitones,
    /// Metres.
    Metres,
    /// Samples, at whatever rate.
    Samples,
    /// Something else, which a plugin or a user names so: newtons, or decibels an octave. By the name of one of those above it
    /// is another unit than that; [`Unit::of`] gives the right one for any name.
    Other(Name),
}

/// The names of the units.
const UNITS: [(Unit, &str); 7] = [
    (Unit::Hertz, "Hz"),
    (Unit::Seconds, "s"),
    (Unit::Beats, "beats"),
    (Unit::BeatsPerMinute, "bpm"),
    (Unit::Semitones, "semitones"),
    (Unit::Metres, "m"),
    (Unit::Samples, "samples"),
];

impl Unit {
    /// The unit that has a name.
    #[must_use]
    pub fn of(name: Name) -> Self {
        let own = UNITS.iter().find(|(_, own)| *own == name.as_str());
        own.map_or_else(|| Self::Other(name), |(unit, _)| unit.clone())
    }

    /// Its name, as files and screens have it: `Hz`, `beats`, or that of another. None where a number counts nothing.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Other(name) => Some(name.as_str()),
            _ => UNITS.iter().find(|(unit, _)| unit == self).map(|(_, name)| *name),
        }
    }
}

/// A value space.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Space {
    /// Numbers that change by differences.
    Linear(Unit),
    /// Numbers above 0 that change by factors, as frequencies do to the ear.
    Logarithmic(Unit),
    /// Levels in decibels, −∞ being silence.
    Decibels,
    /// Whole numbers, between which nothing lies.
    Whole(Unit),
    /// Off and on.
    Switch,
    /// One of several choices, which go by these names.
    Choice(Arc<Vec<Name>>),
    /// Angles in degrees, which go round: from 359 to 1 the way leads through 0.
    Angle,
    /// Places in metres from the listener: to the right, to the front and up.
    Position,
    /// Orientations, as quaternions with the real part first.
    Orientation,
}

/// A value of a control or of a parameter.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Value {
    /// A number, a level or an angle.
    Number(Real),
    /// A whole number.
    Whole(i64),
    /// Off or on.
    Switch(bool),
    /// One of several choices.
    Choice(Name),
    /// A place.
    Position([Real; 3]),
    /// An orientation: that of the quaternion of length 1 in the same direction.
    Orientation([Real; 4]),
}

impl Space {
    /// Whether a value is one of the space.
    #[must_use]
    pub fn holds(&self, value: &Value) -> bool {
        let finite = |numbers: &[Real]| numbers.iter().all(|number| number.get().is_finite());
        match (self, value) {
            (Self::Linear(_) | Self::Angle, Value::Number(number)) => finite(&[*number]),
            (Self::Logarithmic(_), Value::Number(number)) => finite(&[*number]) && number.get() > 0.0,
            (Self::Decibels, Value::Number(level)) => level.get() < f64::INFINITY,
            (Self::Whole(_), Value::Whole(_)) | (Self::Switch, Value::Switch(_)) => true,
            (Self::Choice(choices), Value::Choice(name)) => choices.contains(name),
            (Self::Position, Value::Position(place)) => finite(place),
            (Self::Orientation, Value::Orientation(parts)) => {
                finite(parts) && parts.iter().any(|part| part.get().abs() > 0.0)
            }
            _ => false,
        }
    }

    /// Whether all values of another space are values of this one and mean the same: of the space itself, and of choices that
    /// are among its own. So a kind of node may offer more choices in a later version, and what drove it still does.
    #[must_use]
    pub fn takes(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Choice(own), Self::Choice(others)) => others.iter().all(|name| own.contains(name)),
            _ => self == other,
        }
    }
}

/// What a structural parameter is set to, one that no edge drives, as a change of it changes the node's memory, its delay or
/// its ports (docs/DESIGN.md §3.2).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Constant {
    /// A value.
    Value(Value),
    /// A channel layout, such as the one into which a node changes another.
    Layout(Layout),
    /// A value space, such as the one in which a node computes.
    Space(Space),
    /// Rows of numbers, such as the coefficients of a filter.
    Numbers(Numbers),
    /// A curve that is drawn, such as the law of a pan control.
    Curve(Curve),
    /// A file of the project, told by what is in it, such as an impulse response.
    Medium(Digest),
    /// Another thing of the project, such as the tempo to which a delay keeps.
    Thing(Id),
    /// Words, which are shown and mean nothing else.
    Text(Arc<String>),
}

/// What a structural parameter can be set to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Domain {
    /// The values of a space.
    Values(Space),
    /// Any layout.
    Layouts,
    /// Any space.
    Spaces,
    /// Rows of numbers: each of so many, or of any number of them.
    Numbers(Option<NonZeroUsize>),
    /// Any curve.
    Curves,
    /// Any file.
    Media,
    /// Any thing, whether there is one of that number or not.
    Things,
    /// Any words.
    Texts,
}

impl Domain {
    /// Whether a constant is one of the domain.
    #[must_use]
    pub fn holds(&self, constant: &Constant) -> bool {
        match (self, constant) {
            (Self::Values(space), Constant::Value(value)) => space.holds(value),
            (Self::Numbers(columns), Constant::Numbers(numbers)) => {
                columns.is_none_or(|columns| columns == numbers.columns())
            }
            (Self::Layouts, Constant::Layout(_))
            | (Self::Spaces, Constant::Space(_))
            | (Self::Curves, Constant::Curve(_))
            | (Self::Media, Constant::Medium(_))
            | (Self::Things, Constant::Thing(_))
            | (Self::Texts, Constant::Text(_)) => true,
            _ => false,
        }
    }

    /// Whether all constants of another domain are of this one and mean the same.
    #[must_use]
    pub fn takes(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Values(own), Self::Values(other)) => own.takes(other),
            (Self::Numbers(None), Self::Numbers(_)) => true,
            _ => self == other,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;
    use std::sync::Arc;

    use super::{Constant, Domain, Space, Unit, Value};
    use crate::{Curve, CurvePoint, Digest, Id, Layout, Line, Name, Numbers, Real, Table};

    fn real(x: f64) -> Real {
        Real::new(x).expect("a number")
    }

    fn name(text: &str) -> Name {
        Name::new(text).expect("a name")
    }

    #[test]
    fn a_space_holds_the_values_for_which_it_has_a_meaning() {
        let number = |x| Value::Number(real(x));
        let (hertz, seconds) = (Space::Logarithmic(Unit::Hertz), Space::Linear(Unit::Seconds));
        let choices = Space::Choice(Arc::new(vec![name("low-pass"), name("high-pass")]));
        for (space, value, held) in [
            (&hertz, number(440.0), true),
            (&hertz, number(0.0), false),
            (&hertz, number(-1.0), false),
            (&hertz, number(f64::INFINITY), false),
            (&seconds, number(-3.5), true),
            (&seconds, number(f64::NEG_INFINITY), false),
            (&seconds, Value::Whole(3), false),
            (&Space::Decibels, number(f64::NEG_INFINITY), true),
            (&Space::Decibels, number(f64::INFINITY), false),
            (&Space::Angle, number(725.0), true),
            (&Space::Whole(Unit::Samples), Value::Whole(-7), true),
            (&Space::Whole(Unit::Samples), number(1.0), false),
            (&Space::Switch, Value::Switch(true), true),
            (&choices, Value::Choice(name("high-pass")), true),
            (&choices, Value::Choice(name("band-pass")), false),
            (&Space::Position, Value::Position([1.0, -2.0, 0.0].map(real)), true),
            (
                &Space::Position,
                Value::Position([1.0, f64::INFINITY, 0.0].map(real)),
                false,
            ),
            (
                &Space::Orientation,
                Value::Orientation([0.0, 0.0, -2.0, 0.0].map(real)),
                true,
            ),
            (&Space::Orientation, Value::Orientation([0.0; 4].map(real)), false),
        ] {
            assert_eq!(space.holds(&value), held, "{value:?} in {space:?}");
        }
        assert_ne!(
            hertz,
            Space::Logarithmic(Unit::Seconds),
            "the unit belongs to the space"
        );
    }

    #[test]
    fn a_structural_parameter_takes_what_its_domain_holds() {
        let stereo = Constant::Layout(Layout::named("stereo").expect("a layout with a name"));
        let order = Constant::Value(Value::Whole(4));
        let orders = Domain::Values(Space::Whole(Unit::One));
        assert!(orders.holds(&order) && !orders.holds(&stereo));
        assert!(Domain::Layouts.holds(&stereo) && !Domain::Layouts.holds(&order));
        assert!(Domain::Spaces.holds(&Constant::Space(Space::Decibels)) && !Domain::Spaces.holds(&stereo));
        // One of each other sort, and the domain that holds it alone.
        let three = NonZeroUsize::MIN.saturating_add(2);
        let numbers = Numbers::new(three, vec![Real::ZERO; 6]).expect("two rows");
        let mut points = Table::default();
        let (value, line) = (Real::ZERO, Line::Level);
        points
            .insert(value, CurvePoint { value, line })
            .expect("memory for a point");
        let sorts = [
            (Domain::Numbers(None), Constant::Numbers(numbers.clone())),
            (Domain::Curves, Constant::Curve(Curve::new(points).expect("a curve"))),
            (Domain::Media, Constant::Medium(Digest([7; 64]))),
            (Domain::Things, Constant::Thing(Id::FIRST)),
            (Domain::Texts, Constant::Text(Arc::new("音".to_owned()))),
            (Domain::Layouts, stereo),
        ];
        for (at, (domain, _)) in sorts.iter().enumerate() {
            for (other, (_, constant)) in sorts.iter().enumerate() {
                assert_eq!(domain.holds(constant), at == other, "{constant:?} in {domain:?}");
            }
        }
        let numbers = Constant::Numbers(numbers);
        assert!(Domain::Numbers(Some(three)).holds(&numbers));
        assert!(!Domain::Numbers(Some(NonZeroUsize::MIN)).holds(&numbers));
    }

    #[test]
    fn a_domain_takes_what_lies_within_it() {
        let choices = |names: &[&str]| Space::Choice(Arc::new(names.iter().copied().map(name).collect()));
        let (few, more) = (choices(&["low", "high"]), choices(&["high", "band", "low"]));
        assert!(more.takes(&few) && !few.takes(&more) && few.takes(&few));
        let (hertz, newtons) = (Space::Linear(Unit::of(name("Hz"))), Space::Linear(Unit::of(name("N"))));
        assert_eq!(hertz, Space::Linear(Unit::Hertz));
        assert_eq!(
            [&Unit::One, &Unit::Samples, &Unit::of(name("N"))].map(Unit::name),
            [None, Some("samples"), Some("N")]
        );
        assert!(newtons.takes(&newtons) && !newtons.takes(&hertz) && !more.takes(&hertz));
        let values = |space: &Space| Domain::Values(space.clone());
        assert!(values(&more).takes(&values(&few)) && !values(&few).takes(&values(&more)));
        let (any, pairs) = (
            Domain::Numbers(None),
            Domain::Numbers(Some(NonZeroUsize::MIN.saturating_add(1))),
        );
        assert!(any.takes(&pairs) && !pairs.takes(&any) && pairs.takes(&pairs));
        assert!(Domain::Curves.takes(&Domain::Curves) && !Domain::Curves.takes(&Domain::Media));
    }
}
