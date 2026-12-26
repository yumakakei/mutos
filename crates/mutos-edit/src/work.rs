// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a project tells of the work: its title, its authors, when it was begun, and whatever else someone writes of it.

use std::fmt;

use mutos_graph::Name;

/// What a project tells of the work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// When the project was made.
    pub created: Option<Moment>,
    /// All else, in the order in which it is told.
    pub entries: Vec<Entry>,
}

/// Something told of a work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// What it is: `title`, `author`, `text`, or any other name. There may be several of one.
    pub name: Name,
    /// What it says.
    pub text: String,
    /// What someone did who is named: `composer`, `words`, or in any other words.
    pub role: Option<String>,
    /// The language of it, by the tag that BCP 47 has for that: `ja`, `en-GB`.
    pub language: Option<Name>,
    /// Attributes that MUTOS does not know, as they stand in the file: those of a later version, or of a user.
    pub more: String,
    /// Lines that stand below it there, each with its end.
    pub below: String,
}

impl Entry {
    /// An entry without a role and a language.
    #[must_use]
    pub const fn new(name: Name, text: String) -> Self {
        Self {
            name,
            text,
            role: None,
            language: None,
            more: String::new(),
            below: String::new(),
        }
    }

    /// Whether it can be told: `created` is the name of the moment at which the work was begun, and of nothing else.
    #[must_use]
    pub fn is_one(&self) -> bool {
        self.name.as_str() != "created"
    }
}

/// A second of the universal time, of the years from 0 to 9999, by how many of them lie between it and the beginning of 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment(i64);

const DAY: i64 = 86_400;

/// The days from the first of March of the year 0 to the first of January of 1970.
const TO_1970: i64 = 719_468;

/// The days before the first of a month, March being the first of them.
const fn before(month: i64) -> i64 {
    (153 * month + 2) / 5
}

/// A year, a month and a day, or an hour, a minute and a second.
type Three = [i64; 3];

impl Moment {
    /// The moment so many seconds after the beginning of 1970, or before it.
    #[must_use]
    pub fn new(seconds: i64) -> Option<Self> {
        (-62_167_219_200..=253_402_300_799)
            .contains(&seconds)
            .then_some(Self(seconds))
    }

    /// The seconds since the beginning of 1970.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.0
    }

    /// The moment of a date and a time of day; none where there is no such day or time.
    #[must_use]
    pub fn at(date: Three, time: Three) -> Option<Self> {
        let ([year, month, day], [hour, minute, second]) = (date, time);
        let is_near = |number: i64| (0..10_000).contains(&number);
        if !date.into_iter().chain(time).all(is_near) || !(1..=12).contains(&month) {
            return None;
        }
        // Years that begin in March have the odd day at their end.
        let year = if month < 3 { year - 1 } else { year };
        let days = 365 * year + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
        let days = days + before((month + 9) % 12) + day - 1 - TO_1970;
        let moment = Self::new(days * DAY + 3600 * hour + 60 * minute + second)?;
        // A day that its month does not have is one of another month, and so on.
        (moment.date_and_time() == (date, time)).then_some(moment)
    }

    /// Its date, and its time of day.
    #[must_use]
    pub fn date_and_time(self) -> (Three, Three) {
        let (days, second) = (self.0.div_euclid(DAY) + TO_1970, self.0.rem_euclid(DAY));
        // Of 400 years, which have 146097 days, the year and the day of it.
        let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
        let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
        let day = day - (365 * year + year / 4 - year / 100);
        let month = (5 * day + 2) / 153;
        let day = day - before(month) + 1;
        let year = year + 400 * era + i64::from(month > 9);
        let month = (month + 2) % 12 + 1;
        ([year, month, day], [second / 3600, second / 60 % 60, second % 60])
    }
}

/// As `1999-12-31T23:59:59Z`.
impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ([year, month, day], [hour, minute, second]) = self.date_and_time();
        write!(f, "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
    }
}
