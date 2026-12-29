// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The file of what the screen shows where: the order of the lanes, and the places of the nodes. Nothing of the sound depends
//! on it, so that the changes of the other files are those of the music alone.

use std::fmt::{self, Write as _};

use mutos_graph::{Id, Real, Table};

use crate::kept::{Keeper, Kept, Read, Unknown, attributes};
use crate::reader::{Filling, Reader, Whole};
use crate::values::{Decimal, real};
use crate::words::{Fault, Gathered, Page, Stop, Words, Wrong, id};

/// What the file of the canvas holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CanvasFile {
    /// The lanes, from the uppermost down.
    pub lanes: Vec<Id>,
    /// The places of nodes: how far to the right and how far down. One without a place gets one on the screen.
    pub places: Table<Id, [Real; 2]>,
    /// What this version does not know.
    pub kept: Kept,
}

/// The place at which the file is being read.
#[derive(Default)]
struct Place {
    lanes: Option<Vec<Id>>,
    places: Gathered<Id, [Real; 2]>,
    filling: Option<Filling<()>>,
    keeper: Keeper,
}

impl Reader for Place {
    type Target = ();

    const KINDS: &[&str] = &["lanes", "place"];

    fn keeper(&mut self) -> &mut Keeper {
        &mut self.keeper
    }

    fn filling(&mut self) -> &mut Option<Filling<()>> {
        &mut self.filling
    }

    fn level(&self, _: &str) -> Option<usize> {
        Some(0)
    }

    fn known(&mut self, line: usize, kind: &str, mut words: Words<'_>) -> Result<(), Stop> {
        let at = (line, words);
        if kind == "place" {
            let (id, place) = (words.read(id)?, [words.read(real)?, words.read(real)?]);
            let unknown = attributes(words, |_, _| Ok(false))?;
            self.keeper.thing(0, at, ("place", id), unknown)?;
            return Ok(self.places.push(id, line, place)?);
        }
        let mut lanes = Vec::new();
        while let Some(word) = words.try_next()? {
            lanes.try_reserve(1)?;
            lanes.push(id(word)?);
        }
        let unknown = attributes(words, |_, _| Ok(false))?;
        if self.lanes.replace(lanes).is_some() {
            return Err(Fault::Twice.into());
        }
        Ok(self.keeper.told(0, at, (None, kind), unknown)?)
    }

    fn filled(&mut self, _: (usize, Words<'_>), (): (), _: Whole, _: Unknown) -> Result<(), Stop> {
        Ok(())
    }
}

impl CanvasFile {
    /// Reads the file.
    ///
    /// # Errors
    ///
    /// Where something is told twice, or the file is not whole.
    pub fn read(text: &str) -> Result<Read<Self>, Wrong> {
        let mut place = Place::default();
        place.read_all(text, "canvas")?;
        let end = |stop: Stop| stop.at(text.lines().count());
        let (lanes, places) = (place.lanes.unwrap_or_default(), place.places.take().map_err(end)?);
        let read = place.keeper.finish(|kept| Self { lanes, places, kept });
        read.map_err(|fault| end(fault.into()))
    }

    /// Writes the file: of the same contents always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn write(&self) -> Result<String, fmt::Error> {
        Writer { kept: &self.kept }.file(&self.lanes, &self.places)
    }
}

/// How the order of the lanes and the places of nodes are written: with what this version does not know of them.
pub(crate) struct Writer<'a> {
    pub(crate) kept: &'a Kept,
}

impl Writer<'_> {
    pub(crate) fn file(&self, lanes: &[Id], places: &Table<Id, [Real; 2]>) -> Result<String, fmt::Error> {
        let mut page = Page::new("canvas")?;
        self.kept.head(&mut page)?;
        if !lanes.is_empty() || self.kept.has(None, "lanes")? {
            self.order(&mut page, lanes)?;
        }
        for (id, place) in places.entries() {
            self.place(&mut page, *id, *place)?;
        }
        self.kept.within(&mut page, 0, None, "")?;
        Ok(page.finish())
    }

    /// The lanes, from the uppermost down.
    pub(crate) fn order(&self, page: &mut Page, lanes: &[Id]) -> fmt::Result {
        page.write_str("lanes")?;
        lanes.iter().try_for_each(|id| write!(page, " #{id}"))?;
        self.kept.whole(page, 0, None, "lanes")
    }

    pub(crate) fn place(&self, page: &mut Page, id: Id, [right, down]: [Real; 2]) -> fmt::Result {
        self.kept.before(page, 0, id)?;
        write!(page, "place #{id} {} {}", Decimal(right.get()), Decimal(down.get()))?;
        self.kept.whole(page, 0, Some(id), "place")
    }
}
