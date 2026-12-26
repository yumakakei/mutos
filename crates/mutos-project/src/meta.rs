// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The file that tells of the work: its title, its authors, when it was begun, and whatever else someone writes of it.

use std::fmt::{self, Write as _};

use mutos_edit::{Entry, Moment, Work};

use crate::kept::{Keeper, Kept, Read, Unknown, attributes, once};
use crate::reader::{Filling, Reader, Whole};
use crate::values::name;
use crate::words::{Fault, Page, Quoted, Stop, Words, Wrong, text};

/// What the file holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetaFile {
    /// What it tells of the work.
    pub work: Work,
    /// What this version does not know, but for what stands with the entries.
    pub kept: Kept,
}

/// The moment of `2026-12-25T03:00:00Z`.
fn moment(word: &str) -> Result<Moment, Fault> {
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
    let date = [number(0, 4)?, number(5, 2)?, number(8, 2)?];
    let time = [number(11, 2)?, number(14, 2)?, number(17, 2)?];
    Moment::at(date, time).ok_or(Fault::Number)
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
            let created = words.read(moment)?;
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
        let end = |what: Fault| Stop::Here(what).at(text.lines().count());
        let mut place = Place::default();
        place.read_all(text, "meta")?;
        let (created, entries) = (place.created, place.entries);
        let work = Work { created, entries };
        let mut read = place.keeper.finish(|kept| Self { work, kept }).map_err(end)?;
        // What stands below an entry goes with it as well.
        let Self { work, kept } = &mut read.file;
        for (at, entry) in work.entries.iter_mut().enumerate() {
            entry.below = kept
                .take(format_args!("entry {at}"))
                .map_err(|error| end(error.into()))?;
        }
        Ok(read)
    }

    /// Writes the file: of the same contents always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn write(&self) -> Result<String, fmt::Error> {
        Writer { kept: &self.kept }.file(&self.work)
    }
}

/// How the file is written: with what this version does not know of it.
pub(crate) struct Writer<'a> {
    pub(crate) kept: &'a Kept,
}

impl Writer<'_> {
    pub(crate) fn file(&self, work: &Work) -> Result<String, fmt::Error> {
        let mut page = Page::new("meta")?;
        self.kept.head(&mut page)?;
        self.work(&mut page, work)?;
        self.kept.within(&mut page, 0, None, "")?;
        Ok(page.finish())
    }

    pub(crate) fn work(&self, page: &mut Page, work: &Work) -> fmt::Result {
        // What would be read as something else is left out: such an entry, or what stands with one.
        for entry in work.entries.iter().filter(|entry| entry.is_one()) {
            let is_plain = entry.more.is_empty() && entry.below.is_empty();
            told(page, entry, is_plain || comes_back(entry)?)?;
        }
        let Some(created) = work.created else {
            return Ok(());
        };
        write!(page, "created {created}")?;
        self.kept.whole(page, 0, None, "created")
    }
}

/// The lines of an entry, with what this version does not know of it or without.
fn told(page: &mut Page, entry: &Entry, with_all: bool) -> fmt::Result {
    write!(page, "{} {}", entry.name, Quoted(&entry.text))?;
    let role = entry.role.as_ref();
    role.map_or(Ok(()), |role| write!(page, " role={}", Quoted(role)))?;
    let language = entry.language.as_ref();
    language.map_or(Ok(()), |language| write!(page, " lang={language}"))?;
    if with_all && !entry.more.is_empty() {
        write!(page, " {}", entry.more)?;
    }
    page.write_str("\n")?;
    let mut below = entry.below.lines().filter(|_| with_all);
    below.try_for_each(|line| writeln!(page, "  {line}"))
}

/// Whether what stands with an entry is read as nothing else, as it always is where it was read from a file.
fn comes_back(entry: &Entry) -> Result<bool, fmt::Error> {
    let mut page = Page::new("meta")?;
    told(&mut page, entry, true)?;
    match MetaFile::read(&page.finish()) {
        Ok(read) => Ok(read.file.kept == Kept::default() && read.file.work.entries.iter().eq([entry])),
        Err(Wrong {
            what: Fault::Memory, ..
        }) => Err(fmt::Error),
        Err(_) => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use mutos_edit::Moment;

    use super::moment;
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
            assert_eq!(moment(word).map(Moment::seconds), Ok(seconds), "{word}");
        }
        // Every day of 800 years, each a day after the last one.
        let mut last = String::new();
        for day in -146_097..146_097 {
            let begun = Moment::new(day * 86_400).expect("a moment");
            let word = begun.to_string();
            assert!(word > last && moment(&word) == Ok(begun), "{word} after {last}");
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
            assert_eq!(moment(wrong), Err(Fault::Number), "{wrong}");
        }
        for wrong in [
            "",
            "2026-01-01",
            "2026-01-01 00:00:00Z",
            "2026-01-01T00:00:00",
            "+026-01-01T00:00:00Z",
            "２026-01-01T00:00Z",
        ] {
            assert_eq!(moment(wrong), Err(Fault::Word), "{wrong}");
        }
        assert_eq!(Moment::new(i64::MAX), None);
    }
}
