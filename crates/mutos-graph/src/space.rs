// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Value spaces (docs/DESIGN.md §3.1): what the values of a control are, and with that what lies between two of them. The
//! space is part of the type of a control edge. One space is changed into another by a node, and never silently.

use std::sync::Arc;

use crate::{Layout, Name, Real};

/// What a number counts. It belongs to the space, so that a time does not drive a frequency, and a screen can tell it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
}

impl Domain {
    /// Whether a constant is one of the domain.
    #[must_use]
    pub fn holds(&self, constant: &Constant) -> bool {
        match (self, constant) {
            (Self::Values(space), Constant::Value(value)) => space.holds(value),
            (Self::Layouts, Constant::Layout(_)) | (Self::Spaces, Constant::Space(_)) => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Constant, Domain, Space, Unit, Value};
    use crate::{Layout, Name, Real};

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
    }
}
