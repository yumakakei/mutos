// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The settings of a project (docs/DESIGN.md §11.2), such as its sample rate: constants by their names. Which there are, those
//! know that use them.

use std::fmt::{self, Write as _};
use std::sync::Arc;

use mutos_graph::{Constant, Name, Table};

use crate::kept::{Keeper, Kept, Read, Unknown, attributes};
use crate::reader::{Filling, Reader, Told, Whole, told_by};
use crate::values::{Below, Fixed, name};
use crate::words::{Gathered, Page, Stop, Words, Wrong};

/// What the file of the settings holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsFile {
    /// The settings.
    pub settings: Table<Name, Constant>,
    /// What this version does not know.
    pub kept: Kept,
}

/// The place at which the file is being read.
#[derive(Default)]
struct Place {
    settings: Gathered<Name, Constant>,
    filling: Option<Filling<Name>>,
    keeper: Keeper,
}

impl Place {
    fn set(&mut self, at: (usize, Words<'_>), name: Name, constant: Constant, unknown: Unknown) -> Result<(), Stop> {
        self.keeper.told(0, at, (None, format_args!("set {name}")), unknown)?;
        Ok(self.settings.push(name, at.0, constant)?)
    }
}

impl Reader for Place {
    type Target = Name;

    const KINDS: &[&str] = &["set"];

    fn keeper(&mut self) -> &mut Keeper {
        &mut self.keeper
    }

    fn filling(&mut self) -> &mut Option<Filling<Name>> {
        &mut self.filling
    }

    fn level(&self, _: &str) -> Option<usize> {
        Some(0)
    }

    fn known(&mut self, line: usize, _: &str, mut words: Words<'_>) -> Result<(), Stop> {
        let at = (line, words);
        let (name, (first, constant)) = (words.read(name)?, told_by(&mut words)?);
        let unknown = attributes(words, |_, _| Ok(false))?;
        match constant {
            Told::Whole(constant) => self.set(at, name, constant, unknown),
            Told::Below(parts) => {
                self.filling = Some(Filling::new(name, at, (first, parts), unknown)?);
                Ok(())
            }
        }
    }

    fn filled(&mut self, at: (usize, Words<'_>), name: Name, whole: Whole, unknown: Unknown) -> Result<(), Stop> {
        match whole {
            Whole::Constant(constant) => self.set(at, name, constant, unknown),
            Whole::Unknown(text) => self.set(at, name, Constant::Unknown(Arc::new(text)), unknown),
            Whole::Metre(_) => Ok(()),
        }
    }
}

impl SettingsFile {
    /// Reads the file.
    ///
    /// # Errors
    ///
    /// Where a setting is told twice, or the file is not whole.
    pub fn read(text: &str) -> Result<Read<Self>, Wrong> {
        let mut place = Place::default();
        place.read_all(text, "settings")?;
        let end = |stop: Stop| stop.at(text.lines().count());
        let settings = place.settings.take().map_err(end)?;
        let read = place.keeper.finish(|kept| Self { settings, kept });
        read.map_err(|fault| end(fault.into()))
    }

    /// Writes the file: of the same contents always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn write(&self) -> Result<String, fmt::Error> {
        Writer { kept: &self.kept }.file(&self.settings)
    }
}

/// How the settings of a project are written: with what this version does not know of them.
pub(crate) struct Writer<'a> {
    pub(crate) kept: &'a Kept,
}

impl Writer<'_> {
    pub(crate) fn file(&self, settings: &Table<Name, Constant>) -> Result<String, fmt::Error> {
        let mut page = Page::new("settings")?;
        self.kept.head(&mut page)?;
        for (name, constant) in settings.entries() {
            self.setting(&mut page, name, constant)?;
        }
        self.kept.within(&mut page, 0, None, "")?;
        Ok(page.finish())
    }

    pub(crate) fn setting(&self, page: &mut Page, name: &Name, constant: &Constant) -> fmt::Result {
        let told = format_args!("set {name}");
        write!(page, "set {name} {}", Fixed(constant))?;
        self.kept.end(page, None, told)?;
        Below(constant, self.kept, None, told).write(page, 1)?;
        self.kept.within(page, 1, None, told)
    }
}
