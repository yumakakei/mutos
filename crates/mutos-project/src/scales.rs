// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The file of the scales of a project (docs/DESIGN.md §4.5): notes above a root, which serve as keys, scales, chords and
//! tunings; lists of other values; and the rows that put either into an order.

use std::fmt::{self, Write as _};

use mutos_graph::{Id, Real, Table};
use mutos_timeline::{About, Degree, Row, Scale, Steps};

use crate::kept::{Keeper, Kept, Read, Unknown, attributes, once};
use crate::music::{Above, Listed, interval, list};
use crate::reader::{Filling, Reader, Whole};
use crate::values::{Decimal, Kind, Told, real, space, value};
use crate::words::{Fault, Gathered, Numbering, Page, Quoted, Stop, Words, Wrong, id, text, whole};

/// What the file of the scales holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScalesFile {
    /// The scales.
    pub scales: Table<Id, Scale>,
    /// The lists of other values.
    pub steps: Table<Id, Steps>,
    /// The rows.
    pub rows: Table<Id, Row>,
    /// What this version does not know.
    pub kept: Kept,
}

/// A thing whose lines are being read.
enum Open {
    Scale(Scale),
    Steps(Steps),
}

/// The place at which the file is being read.
#[derive(Default)]
struct Place {
    numbers: Numbering,
    open: Option<(Id, usize, Open)>,
    scales: Gathered<Id, Scale>,
    steps: Gathered<Id, Steps>,
    rows: Gathered<Id, Row>,
    filling: Option<Filling<()>>,
    keeper: Keeper,
}

/// How often all of a scale repeats: 12 semitones, if it does not tell; `none` where it does not.
fn period(word: &str) -> Result<Option<Real>, Fault> {
    if word == "none" { Ok(None) } else { real(word).map(Some) }
}

impl Place {
    fn end_thing(&mut self) -> Result<(), Fault> {
        match self.open.take() {
            None => {}
            Some((id, line, Open::Scale(scale))) => self.scales.push(id, line, scale)?,
            Some((id, line, Open::Steps(steps))) => self.steps.push(id, line, steps)?,
        }
        Ok(())
    }

    /// A thing with a number, and what is known of its attributes: its name, and of a scale its period and what there is to say
    /// of it.
    fn thing(&mut self, kind: &'static str, at: (usize, Words<'_>), mut words: Words<'_>) -> Result<(), Stop> {
        let own = self.numbers.read(&mut words)?;
        let (of, order) = match kind {
            "steps" => (Some(words.read(space)?), None),
            "row" => (None, Some((words.read(id)?, words.read(|word| list(word, whole))?))),
            _ => (None, None),
        };
        let (mut called, mut repeats) = (None, None);
        let (mut also, mut source, mut note) = (None, None, None);
        let is_scale = kind == "scale";
        let unknown = attributes(words, |attribute, value| match attribute {
            "name" => once(&mut called, text(value)?),
            "period" if is_scale => once(&mut repeats, period(value)?),
            "also" if is_scale => once(&mut also, text(value)?),
            "source" if is_scale => once(&mut source, text(value)?),
            "note" if is_scale => once(&mut note, text(value)?),
            _ => Ok(false),
        })?;
        self.keeper.thing(0, at, (kind, own), unknown)?;
        let (line, name) = (at.0, called.unwrap_or_default());
        match (of, order) {
            (Some(space), _) => {
                let values = Vec::new();
                self.open = Some((own, line, Open::Steps(Steps { name, space, values })));
            }
            (_, Some((of, order))) => self.rows.push(own, line, Row { name, of, order })?,
            _ => {
                let scale = Scale {
                    name,
                    about: About {
                        also: also.unwrap_or_default(),
                        source: source.unwrap_or_default(),
                        note: note.unwrap_or_default(),
                    },
                    period: repeats.unwrap_or_else(|| Real::new(12.0)),
                    ..Scale::default()
                };
                self.open = Some((own, line, Open::Scale(scale)));
            }
        }
        Ok(())
    }

    fn degree(&mut self, kind: &str, at: (usize, Words<'_>), mut words: Words<'_>) -> Result<(), Stop> {
        let height = words.read(real)?;
        let written = words.try_next()?.map(interval).transpose()?;
        let mut name = None;
        let unknown = attributes(words, |attribute, value| match attribute {
            "name" => once(&mut name, text(value)?),
            _ => Ok(false),
        })?;
        let Some((own, _, Open::Scale(scale))) = &mut self.open else {
            return Err(Fault::Place.into());
        };
        let notes = if kind == "up" { &mut scale.up } else { &mut scale.down };
        let told = format_args!("{kind} {}", notes.len());
        self.keeper.told(1, at, (Some(*own), told), unknown)?;
        notes.try_reserve(1)?;
        notes.push(Degree { height, written, name });
        Ok(())
    }

    fn value(&mut self, at: (usize, Words<'_>), mut words: Words<'_>) -> Result<(), Stop> {
        let value = words.read(value)?;
        let unknown = attributes(words, |_, _| Ok(false))?;
        let Some((own, _, Open::Steps(steps))) = &mut self.open else {
            return Err(Fault::Place.into());
        };
        let told = format_args!("value {}", steps.values.len());
        self.keeper.told(1, at, (Some(*own), told), unknown)?;
        steps.values.try_reserve(1)?;
        steps.values.push(value);
        Ok(())
    }
}

impl Reader for Place {
    type Target = ();

    const KINDS: &[&str] = &["scale", "steps", "row", "up", "down", "value"];

    fn keeper(&mut self) -> &mut Keeper {
        &mut self.keeper
    }

    fn filling(&mut self) -> &mut Option<Filling<()>> {
        &mut self.filling
    }

    fn level(&self, kind: &str) -> Option<usize> {
        let open = self.open.as_ref().map(|(.., open)| open);
        match (kind, open) {
            ("scale" | "steps" | "row", _) => Some(0),
            ("up" | "down", Some(Open::Scale(_))) | ("value", Some(Open::Steps(_))) => Some(1),
            _ => None,
        }
    }

    fn known(&mut self, line: usize, kind: &str, words: Words<'_>) -> Result<(), Stop> {
        let at = (line, words);
        let kind = match kind {
            "scale" => "scale",
            "steps" => "steps",
            "row" => "row",
            "value" => return self.value(at, words),
            _ => return self.degree(kind, at, words),
        };
        self.end_thing()?;
        self.thing(kind, at, words)
    }

    fn filled(&mut self, _: (usize, Words<'_>), (): (), _: Whole, _: Unknown) -> Result<(), Stop> {
        Ok(())
    }
}

impl ScalesFile {
    /// Reads the file.
    ///
    /// # Errors
    ///
    /// Where a line stands in nothing, a number comes twice, or the file is not whole. That the scales are right, this does
    /// not tell: `Timeline::check` does.
    pub fn read(text: &str) -> Result<Read<Self>, Wrong> {
        Self::read_with(text, &mut Numbering::default())
    }

    /// Reads the file as someone may have written it by hand: things without a number get one.
    ///
    /// # Errors
    ///
    /// Likewise.
    pub fn read_with(text: &str, numbers: &mut Numbering) -> Result<Read<Self>, Wrong> {
        let mut place = Place {
            numbers: *numbers,
            ..Place::default()
        };
        place.read_all(text, "scales")?;
        let given = place.numbers;
        let mut end = || {
            place.end_thing()?;
            let (scales, steps, rows) = (place.scales.take()?, place.steps.take()?, place.rows.take()?);
            let keeper = std::mem::take(&mut place.keeper);
            let read = keeper.finish(|kept| Self {
                scales,
                steps,
                rows,
                kept,
            });
            Ok(read?)
        };
        let read = end().map_err(|stop: Stop| stop.at(text.lines().count()))?;
        *numbers = given;
        Ok(read)
    }

    /// Writes the file: of the same contents always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn write(&self) -> Result<String, fmt::Error> {
        Writer { kept: &self.kept }.file(&self.scales, &self.steps, &self.rows)
    }
}

/// How scales, lists of values and rows are written: with what this version does not know of them.
pub(crate) struct Writer<'a> {
    pub(crate) kept: &'a Kept,
}

impl Writer<'_> {
    pub(crate) fn file(
        &self,
        scales: &Table<Id, Scale>,
        steps: &Table<Id, Steps>,
        rows: &Table<Id, Row>,
    ) -> Result<String, fmt::Error> {
        let mut page = Page::new("scales")?;
        self.kept.head(&mut page)?;
        for (id, scale) in scales.entries() {
            self.scale(&mut page, *id, scale)?;
        }
        for (id, steps) in steps.entries() {
            self.steps(&mut page, *id, steps)?;
        }
        for (id, row) in rows.entries() {
            self.row(&mut page, *id, row)?;
        }
        self.kept.within(&mut page, 0, None, "")?;
        Ok(page.finish())
    }

    pub(crate) fn scale(&self, page: &mut Page, id: Id, scale: &Scale) -> fmt::Result {
        self.kept.before(page, 0, id)?;
        write!(page, "scale #{id}")?;
        named(page, &scale.name)?;
        match scale.period {
            period if period == Real::new(12.0) => Ok(()),
            Some(period) => write!(page, " period={}", Decimal(period.get())),
            None => page.write_str(" period=none"),
        }?;
        let About { also, source, note } = &scale.about;
        for (attribute, says) in [("also", also), ("source", source), ("note", note)] {
            if !says.is_empty() {
                write!(page, " {attribute}={}", Quoted(says))?;
            }
        }
        self.kept.end(page, Some(id), "scale")?;
        for (kind, notes) in [("up", &scale.up), ("down", &scale.down)] {
            for (at, degree) in notes.iter().enumerate() {
                write!(page, "  {kind} {}", Decimal(degree.height.get()))?;
                let written = degree.written.as_ref();
                written.map_or(Ok(()), |written| write!(page, " {}", Above(written)))?;
                let name = degree.name.as_ref();
                name.map_or(Ok(()), |name| write!(page, " name={}", Quoted(name)))?;
                self.kept.whole(page, 1, Some(id), format_args!("{kind} {at}"))?;
            }
        }
        self.kept.within(page, 1, Some(id), "scale")
    }

    pub(crate) fn steps(&self, page: &mut Page, id: Id, steps: &Steps) -> fmt::Result {
        self.kept.before(page, 0, id)?;
        write!(page, "steps #{id} {}", Kind(&steps.space))?;
        named(page, &steps.name)?;
        self.kept.end(page, Some(id), "steps")?;
        for (at, value) in steps.values.iter().enumerate() {
            write!(page, "  value {}", Told(value))?;
            self.kept.whole(page, 1, Some(id), format_args!("value {at}"))?;
        }
        self.kept.within(page, 1, Some(id), "steps")
    }

    pub(crate) fn row(&self, page: &mut Page, id: Id, row: &Row) -> fmt::Result {
        self.kept.before(page, 0, id)?;
        write!(page, "row #{id} #{} {}", row.of, Listed(&row.order))?;
        named(page, &row.name)?;
        self.kept.whole(page, 0, Some(id), "row")
    }
}

/// The name of a thing, if it has one.
pub(crate) fn named(page: &mut Page, name: &str) -> fmt::Result {
    if name.is_empty() {
        Ok(())
    } else {
        write!(page, " name={}", Quoted(name))
    }
}
