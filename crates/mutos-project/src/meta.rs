// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The file that tells of the work: its title, its authors, when it was begun, and whatever else someone writes of it.

use std::fmt::{self, Write as _};

use mutos_graph::Name;

use crate::kept::{Keeper, Kept, Read, Unknown, attributes, once};
use crate::reader::{Filling, Reader, Whole};
use crate::values::name;
use crate::words::{Fault, Page, Quoted, Stop, Words, Wrong, text, written};

/// What a project tells of the work.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetaFile {
    /// When the project was made.
    pub created: Option<Moment>,
    /// All else, in the order in which it is told.
    pub entries: Vec<Entry>,
    /// What this version does not know.
    pub kept: Kept,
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
    /// Attributes that this version does not know, as they stand.
    more: Option<String>,
}

impl Entry {
    /// An entry without a role and a language.
    #[must_use]
    pub const fn new(name: Name, text: String) -> Self {
        let (role, language, more) = (None, None, None);
        Self {
            name,
            text,
            role,
            language,
            more,
        }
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

    /// The moment of `2026-12-25T03:00:00Z`.
    fn read(word: &str) -> Result<Self, Fault> {
        let is_form = word.len() == 20
            && word.bytes().zip("0000-00-00T00:00:00Z".bytes()).all(|(byte, form)| {
                if form == b'0' {
                    byte.is_ascii_digit()
                } else {
                    byte == form
                }
            });
        if !is_form {
            return Err(Fault::Word);
        }
        let number = |from: usize, digits: usize| word[from..][..digits].parse::<i64>().map_err(|_| Fault::Number);
        let (year, month, day) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
        let (hour, minute, second) = (number(11, 2)?, number(14, 2)?, number(17, 2)?);
        if !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 59 {
            return Err(Fault::Number);
        }
        // Years that begin in March have the odd day at their end.
        let year = if month < 3 { year - 1 } else { year };
        let days = 365 * year + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
        let days = days + before((month + 9) % 12) + day - 1 - TO_1970;
        let moment = Self(days * DAY + 3600 * hour + 60 * minute + second);
        // A day that its month does not have is one of the next month.
        if written(moment)? == word {
            Ok(moment)
        } else {
            Err(Fault::Number)
        }
    }
}

impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (days, second) = (self.0.div_euclid(DAY) + TO_1970, self.0.rem_euclid(DAY));
        // Of 400 years, which have 146097 days, the year and the day of it.
        let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
        let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
        let day = day - (365 * year + year / 4 - year / 100);
        let month = (5 * day + 2) / 153;
        let day = day - before(month) + 1;
        let year = year + 400 * era + i64::from(month > 9);
        let month = (month + 2) % 12 + 1;
        let (hour, minute, second) = (second / 3600, second / 60 % 60, second % 60);
        write!(f, "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
    }
}

/// The place at which the file is being read.
#[derive(Default)]
struct Place {
    created: Option<Moment>,
    entries: Vec<Entry>,
    filling: Option<Filling<()>>,
    keeper: Keeper,
}

impl Reader for Place {
    type Target = ();

    const KINDS: &[&str] = &["created"];

    fn keeper(&mut self) -> &mut Keeper {
        &mut self.keeper
    }

    fn filling(&mut self) -> &mut Option<Filling<()>> {
        &mut self.filling
    }

    fn level(&self, _: &str) -> Option<usize> {
        Some(0)
    }

    /// Whatever has a name and says something, is told of the work. Where there is no memory for the name, that is found when
    /// the line is read.
    fn is_known(kind: &str, mut words: Words<'_>) -> bool {
        let is_name = !matches!(name(kind), Err(Fault::Word));
        Self::KINDS.contains(&kind) || (is_name && words.next().is_ok_and(|word| word.starts_with('"')))
    }

    fn known(&mut self, line: usize, kind: &str, mut words: Words<'_>) -> Result<(), Stop> {
        let at = (line, words);
        if kind == "created" {
            let created = words.read(Moment::read)?;
            let unknown = attributes(words, |_, _| Ok(false))?;
            once(&mut self.created, created)?;
            return Ok(self.keeper.told(0, at, (None, kind), unknown)?);
        }
        let mut entry = Entry::new(name(kind)?, words.read(text)?);
        let unknown = attributes(words, |attribute, value| match attribute {
            "role" => once(&mut entry.role, text(value)?),
            "lang" => once(&mut entry.language, name(value)?),
            _ => Ok(false),
        })?;
        let told = format_args!("entry {}", self.entries.len());
        // What is not known goes with the entry, wherever that is put.
        entry.more = self.keeper.entry(0, at, told, unknown)?;
        self.entries.try_reserve(1)?;
        self.entries.push(entry);
        Ok(())
    }

    fn filled(&mut self, _: (usize, Words<'_>), (): (), _: Whole, _: Unknown) -> Result<(), Stop> {
        Ok(())
    }
}

impl MetaFile {
    /// Reads the file.
    ///
    /// # Errors
    ///
    /// Where the moment is told twice, or the file is not whole.
    pub fn read(text: &str) -> Result<Read<Self>, Wrong> {
        let mut place = Place::default();
        place.read_all(text, "meta")?;
        let (created, entries) = (place.created, place.entries);
        let read = place.keeper.finish(|kept| Self { created, entries, kept });
        read.map_err(|what| Stop::Here(what).at(text.lines().count()))
    }

    /// Writes the file: of the same contents always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn write(&self) -> Result<String, fmt::Error> {
        let mut page = Page::new("meta")?;
        self.kept.head(&mut page)?;
        for (at, entry) in self.entries.iter().enumerate() {
            write!(page, "{} {}", entry.name, Quoted(&entry.text))?;
            let role = entry.role.as_ref();
            role.map_or(Ok(()), |role| write!(page, " role={}", Quoted(role)))?;
            let language = entry.language.as_ref();
            language.map_or(Ok(()), |language| write!(page, " lang={language}"))?;
            let more = entry.more.as_ref();
            more.map_or(Ok(()), |more| write!(page, " {more}"))?;
            page.write_str("\n")?;
            self.kept.within(&mut page, 1, None, format_args!("entry {at}"))?;
        }
        if let Some(created) = self.created {
            write!(page, "created {created}")?;
            self.kept.whole(&mut page, 0, None, "created")?;
        }
        self.kept.within(&mut page, 0, None, "")?;
        Ok(page.finish())
    }
}

#[cfg(test)]
mod tests {
    use super::Moment;
    use crate::words::Fault;

    #[test]
    fn moments_come_back_from_their_dates() {
        for (word, seconds) in [
            ("1970-01-01T00:00:00Z", 0),
            ("2000-02-29T23:59:59Z", 951_868_799),
            ("2026-12-25T03:00:00Z", 1_798_167_600),
            ("0000-01-01T00:00:00Z", -62_167_219_200),
            ("9999-12-31T23:59:59Z", 253_402_300_799),
        ] {
            assert_eq!(Moment::read(word).map(Moment::seconds), Ok(seconds), "{word}");
        }
        // Every day of 800 years, each a day after the last one.
        let mut last = String::new();
        for day in -146_097..146_097 {
            let moment = Moment::new(day * 86_400).expect("a moment");
            let word = moment.to_string();
            assert!(word > last && Moment::read(&word) == Ok(moment), "{word} after {last}");
            last = word;
        }
        for wrong in [
            "2026-02-29T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-00-01T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-01-00T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:00:60Z",
        ] {
            assert_eq!(Moment::read(wrong), Err(Fault::Number), "{wrong}");
        }
        for wrong in [
            "",
            "2026-01-01",
            "2026-01-01 00:00:00Z",
            "2026-01-01T00:00:00",
            "+026-01-01T00:00:00Z",
            "２026-01-01T00:00Z",
        ] {
            assert_eq!(Moment::read(wrong), Err(Fault::Word), "{wrong}");
        }
        assert_eq!(Moment::new(i64::MAX), None);
    }
}
