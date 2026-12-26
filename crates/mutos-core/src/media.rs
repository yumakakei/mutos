// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Where a save gets the media and states that its folder does not have yet: from the shelf, or from the folder where the project has
//! been before.

use std::borrow::Cow;
use std::fmt;

use mutos_graph::Digest;
use mutos_hash::sha512;
use mutos_project::Manifest;
use mutos_project::folder::{Folder, Media, medium};

use crate::keeper::name_of_medium;
use crate::shelf::Shelf;

/// Why a medium cannot be read.
#[derive(Debug, PartialEq, Eq)]
pub enum Unread<F, S> {
    /// The shelf tells this.
    Shelf(S),
    /// The folder where the project has been before does.
    Folder(F),
}

/// Both of these places.
pub(crate) struct Source<'a, F: Folder, S: Shelf> {
    shelf: &'a mut S,
    /// The names of the files on the shelf, in order.
    names: Vec<String>,
    /// The folder where the project has been before, if it goes into another one, and the project.
    before: Option<(&'a mut F, &'a Manifest)>,
    /// Those that the user gives up.
    without: &'a [Digest],
    /// Why the one that was asked for last cannot be read.
    pub(crate) why: Option<Unread<F::Error, S::Error>>,
}

impl<'a, F: Folder, S: Shelf> Source<'a, F, S> {
    pub(crate) fn new(shelf: &'a mut S, before: Option<(&'a mut F, &'a Manifest)>, without: &'a [Digest]) -> Self {
        // Where no one can tell what is on the shelf, a project that needs nothing from there is saved nonetheless.
        let (mut names, why) = match shelf.names() {
            Ok(names) => (names, None),
            Err(error) => (Vec::new(), Some(Unread::Shelf(error))),
        };
        names.sort_unstable();
        Self {
            shelf,
            names,
            before,
            without,
            why,
        }
    }

    /// The name of one that is on the shelf; none where it is not there.
    fn on_shelf(&self, own: Digest) -> Result<Option<String>, fmt::Error> {
        let name = name_of_medium(own)?;
        Ok(self.names.binary_search(&name).is_ok().then_some(name))
    }

    /// Those on the shelf that a project has, which has been saved.
    pub(crate) fn saved(&self, now: &Manifest) -> Result<Vec<Digest>, fmt::Error> {
        let media = now.media.entries().iter().map(|(own, _)| *own);
        let states = now.states.entries().iter().map(|(own, ())| *own);
        let mut saved = Vec::new();
        for own in media.chain(states).filter(|own| !self.without.contains(own)) {
            if self.on_shelf(own)?.is_some() {
                saved.try_reserve(1).map_err(|_| fmt::Error)?;
                saved.push(own);
            }
        }
        Ok(saved)
    }
}

impl<F: Folder, S: Shelf> Media for Source<'_, F, S> {
    fn has(&mut self, own: Digest) -> Result<bool, fmt::Error> {
        // Whether the other folder has it shows when it is read.
        Ok(!self.without.contains(&own) && (self.before.is_some() || self.on_shelf(own)?.is_some()))
    }

    fn read(&mut self, own: Digest) -> Result<Option<Cow<'_, [u8]>>, fmt::Error> {
        self.why = None;
        if let Some(name) = self.on_shelf(own)? {
            match self.shelf.read(&name) {
                Ok(Some(bytes)) if sha512(&bytes) == own.0 => return Ok(Some(bytes.into())),
                Ok(_) => {}
                Err(error) => self.why = Some(Unread::Shelf(error)),
            }
        }
        if let Some((folder, project)) = &mut self.before {
            match medium(*folder, project, own) {
                Ok(Some(bytes)) => return Ok(Some(bytes.into())),
                Ok(None) => {}
                Err(error) => self.why = Some(Unread::Folder(error)),
            }
        }
        Ok(None)
    }

    fn does_without(&self, own: Digest) -> bool {
        self.without.contains(&own)
    }
}
