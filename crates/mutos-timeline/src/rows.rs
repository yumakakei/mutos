// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Rows (docs/DESIGN.md §4.5): an order of the notes of a scale, or of other values, and the forms in which music takes it.
//!
//! A row of the twelve notes is a list of numbers from 0 to 11, and its forms are what counting round twelve makes of them. The
//! same holds for any other count: for a row of the 24 quarter tones, for one of five notes, and for durations, levels and ways
//! to play that are put into an order as the notes are.

use std::num::NonZeroU32;

use mutos_graph::{Id, Space, Value};

/// Values that a row may put into an order: durations, levels, ways to play.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Steps {
    /// What the list is called.
    pub name: String,
    /// What the values are.
    pub space: Space,
    /// The values, at least one, which count from 0.
    pub values: Vec<Value>,
}

/// A row.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Row {
    /// What it is called.
    pub name: String,
    /// The number of the [`Scale`](crate::Scale) whose notes it puts into an order, or of the [`Steps`].
    pub of: Id,
    /// Which of them come one after the other, each told by its place there, counted from 0. A row may leave some out, and have
    /// others more than once.
    pub order: Vec<u32>,
}

/// A form of a row: its numbers times one and plus another, counted round, and the way in which they are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Form {
    /// What each number is multiplied by: 1, or −1 where the row is turned upside down. Of twelve notes, 5 and 7 lead from
    /// semitones to fourths and fifths.
    pub times: i32,
    /// What is added to it then: by how many notes the row is transposed.
    pub plus: i32,
    /// With which of its numbers the row begins, going round, counted from 0.
    pub first: u32,
    /// Whether it is read from its end to its beginning.
    pub backwards: bool,
}

/// A form of a row as the music has it at one place, to which its notes belong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Statement {
    /// The number of the row.
    pub row: Id,
    /// The form.
    pub form: Form,
}

/// Where a note belongs in a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Member {
    /// The number of the statement.
    pub statement: Id,
    /// Which of its numbers the note stands for, counted from 0.
    pub at: u32,
}

/// What is wrong with a row, or with the values of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum RowFault {
    /// It has no number, or the list no value.
    Empty,
    /// There is no scale and no list of the number that it tells.
    Unknown,
    /// The number at this place of it is that of no note of the scale and of no value of the list.
    Number(usize),
}

impl Default for Form {
    fn default() -> Self {
        Self::PRIME
    }
}

impl Form {
    /// The row as it is told.
    pub const PRIME: Self = Self {
        times: 1,
        plus: 0,
        first: 0,
        backwards: false,
    };

    /// The row upside down, from its first number on.
    #[must_use]
    pub const fn inversion() -> Self {
        Self {
            times: -1,
            ..Self::PRIME
        }
    }

    /// The same, so many notes higher.
    #[must_use]
    pub const fn plus(self, plus: i32) -> Self {
        Self { plus, ..self }
    }

    /// The same, read from its end.
    #[must_use]
    pub const fn retrograde(self) -> Self {
        Self {
            backwards: !self.backwards,
            ..self
        }
    }

    /// The number that a row has at a place in this form, where so many are counted round; none beyond its end.
    #[must_use]
    pub fn number(self, order: &[u32], among: NonZeroU32, at: usize) -> Option<u32> {
        let last = order.len().checked_sub(1)?;
        let place = if self.backwards { last.checked_sub(at)? } else { at };
        let first = usize::try_from(self.first).ok()? % order.len();
        // Neither is as large as the row is long, which is less than half of what a usize holds.
        let place = (place <= last).then(|| (place + first) % order.len())?;
        // A product of 31 bits and 32, and the sum with one of 31, have room.
        let number = i64::from(self.times) * i64::from(order[place]) + i64::from(self.plus);
        u32::try_from(number.rem_euclid(among.get().into())).ok()
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::Form;

    const TWELVE: NonZeroU32 = NonZeroU32::MIN.saturating_add(11);

    /// The numbers of a row in a form.
    fn read(form: Form, order: &[u32], among: NonZeroU32) -> Vec<u32> {
        (0..=order.len())
            .map_while(|at| form.number(order, among, at))
            .collect()
    }

    /// The row of Webern's Symphony op. 21, whose second half is the first one backwards, six semitones away.
    const WEBERN: [u32; 12] = [9, 6, 7, 8, 4, 5, 11, 10, 2, 1, 0, 3];

    #[test]
    fn the_four_forms_are_what_counting_round_twelve_makes_of_them() {
        assert_eq!(read(Form::PRIME, &WEBERN, TWELVE), WEBERN);
        assert_eq!(
            read(Form::PRIME.plus(4), &WEBERN, TWELVE),
            [1, 10, 11, 0, 8, 9, 3, 2, 6, 5, 4, 7]
        );
        assert_eq!(
            read(Form::inversion().plus(18), &WEBERN, TWELVE),
            [9, 0, 11, 10, 2, 1, 7, 8, 4, 5, 6, 3]
        );
        assert_eq!(
            read(Form::PRIME.retrograde(), &WEBERN, TWELVE),
            [3, 0, 1, 2, 10, 11, 5, 4, 8, 7, 6, 9]
        );
        // As the row is made, it is its own retrograde, a tritone away.
        assert_eq!(read(Form::PRIME.plus(6).retrograde(), &WEBERN, TWELVE), WEBERN);
        // Backwards twice, and upside down twice, is the row itself.
        assert_eq!(Form::PRIME.retrograde().retrograde(), Form::PRIME);
        let down = read(Form::inversion(), &WEBERN, TWELVE);
        assert_eq!(read(Form::inversion(), &down, TWELVE), WEBERN);
    }

    #[test]
    fn rows_go_round_and_need_not_have_twelve_numbers() {
        // Five notes, from the third on, forwards and backwards.
        let (five, seven) = ([0, 1, 4, 3, 2], NonZeroU32::MIN.saturating_add(6));
        let turned = Form {
            first: 2,
            ..Form::PRIME
        };
        assert_eq!(read(turned, &five, seven), [4, 3, 2, 0, 1]);
        assert_eq!(read(turned.retrograde(), &five, seven), [1, 0, 2, 3, 4]);
        assert_eq!(read(Form::inversion(), &five, seven), [0, 6, 3, 4, 5]);
        let fifths = Form {
            times: 7,
            ..Form::PRIME
        };
        let chromatic: Vec<u32> = (0..12).collect();
        assert_eq!(read(fifths, &chromatic, TWELVE), [0, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5]);
        // Any numbers have a place.
        let any = Form {
            times: i32::MIN,
            plus: i32::MIN,
            first: u32::MAX,
            backwards: true,
        };
        assert_eq!(read(any, &[u32::MAX, 0], NonZeroU32::MAX).len(), 2);
        assert_eq!(any.number(&[], TWELVE, 0), None);
    }
}
