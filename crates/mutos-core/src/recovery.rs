// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! How a work is taken up again that has come to no end (docs/DESIGN.md §11.11): from the last journal on its shelf, up to the last
//! entry of it that is whole.

use mutos_edit::History;
use mutos_project::journal::{End, Entries, Entry, Imprint, Key};
use mutos_project::{Document, Fault, Heard, Unread};

use crate::keeper::{journals, number_of};
use crate::shelf::{Shelf, Wait};

/// A work that has come to no end.
#[derive(Debug)]
pub struct Recovered {
    /// The project as it was right after the last thing that is known to have been done.
    pub document: Document,
    /// What can be undone of that, and made again.
    pub history: History,
    /// Where the project's folder is, if it has one.
    pub place: Option<String>,
    /// How many things have been done since the journal began.
    pub deeds: usize,
    /// Whether something had been done before that already.
    pub is_changed: bool,
    /// What stands behind the last of them.
    pub end: End,
    /// Whether MUTOS has written it, and no one else. Where the key is lost, no one can tell, and it is to be opened as a project
    /// of someone else is (docs/DESIGN.md §11.7).
    pub is_proven: bool,
    /// What stood in the folder when the journal began, and what else may have.
    based: Option<Imprint>,
    standing: Vec<Imprint>,
    /// What saves were about to make of that, each with how many things had been done before it.
    savings: Vec<(Imprint, usize)>,
    is_given_up: bool,
    /// The greatest number that a journal has on the shelf, be it this one or one that is not whole.
    pub(crate) last: u64,
}

/// How a work stands to the project in the folder where it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    /// All of it has been saved or given up. There is nothing to recover.
    Done,
    /// The folder has the project to which it was done. It goes on there, and is not saved yet.
    Unsaved,
    /// The folder has something else now, or nothing. What is recovered is another project than that, so that neither of the two is
    /// lost.
    Apart,
}

impl Recovered {
    /// How it stands to what is in the folder now, or to nothing where there is no project.
    #[must_use]
    pub fn stand(&self, folder: Option<&Imprint>) -> Stand {
        // Of a save that has come to its end, the manifest tells, whatever a hand has changed in the other files since.
        let is_saved = |(saved, before): &(Imprint, usize)| {
            *before == self.deeds && folder.is_some_and(|folder| folder.manifest == saved.manifest)
        };
        let is_nothing = self.deeds == 0 && !self.is_changed;
        if self.is_given_up || is_nothing || self.savings.last().is_some_and(is_saved) {
            return Stand::Done;
        }
        let known = self.savings.iter().map(|(saved, _)| saved).chain(&self.standing);
        let known = known.map(Some).chain([self.based.as_ref()]);
        let mut known = known.map(|known| known.map(|known| known.fingerprint));
        if known.any(|known| known == folder.map(|folder| folder.fingerprint)) {
            Stand::Unsaved
        } else {
            Stand::Apart
        }
    }
}

/// What a shelf has kept of a work; none where it has no journal that is one. Whatever comes of it, the journal is there until the
/// work is saved or given up, and can be read once more.
///
/// MUTOS may have ended before it had waited for the last of it to be on the medium. So this waits for that, as the power may fail while
/// the user is asked. Only with [`crate::Work::resume`] is it certain to be there.
///
/// # Errors
///
/// Where the shelf cannot be read, or there is no memory for the work.
pub fn recover<S: Shelf>(shelf: &mut S, key: Option<&Key>) -> Result<Option<Recovered>, S::Error> {
    let journals = journals(shelf)?;
    let last = journals.last().and_then(|name| number_of(name)).unwrap_or(0);
    // The last one may not have come to its beginning. Then the one before it is still there.
    for name in journals.into_iter().rev() {
        let Some(bytes) = shelf.read(&name)? else { continue };
        if let Some(recovered) = read(&bytes, key, last)? {
            // Where that fails, the work is there now nonetheless, and the next journal tells of the trouble.
            _ = shelf.commit(&name).and_then(Wait::wait);
            return Ok(Some(recovered));
        }
    }
    Ok(None)
}

/// Why nothing more can be read.
enum Stop {
    /// There is no memory for it.
    Memory,
    /// It tells nothing that fits here.
    Unfit,
}

impl From<Fault> for Stop {
    fn from(fault: Fault) -> Self {
        if fault == Fault::Memory {
            Self::Memory
        } else {
            Self::Unfit
        }
    }
}

/// The work of which a journal tells; none where it does not even have its beginning.
fn read(bytes: &[u8], key: Option<&Key>, last: u64) -> Result<Option<Recovered>, std::fmt::Error> {
    let Some(mut entries) = Entries::new(bytes, key) else {
        return Ok(None);
    };
    let begun = entries.next().map(|first| begin(first, last, key.is_some()));
    let mut recovered = match begun {
        Some(Ok(recovered)) => recovered,
        Some(Err(Stop::Memory)) => return Err(std::fmt::Error),
        Some(Err(Stop::Unfit)) | None => return Ok(None),
    };
    for contents in entries.by_ref() {
        match recovered.follow(contents) {
            Ok(()) => {}
            Err(Stop::Memory) => return Err(std::fmt::Error),
            Err(Stop::Unfit) => {
                // MUTOS writes none of these. Of a later version they may be.
                recovered.end = End::Broken;
                return Ok(Some(recovered));
            }
        }
    }
    recovered.end = entries.end();
    Ok(Some(recovered))
}

fn begin(first: &[u8], last: u64, is_proven: bool) -> Result<Recovered, Stop> {
    let Entry::Whole(whole) = Entry::read(first)? else {
        return Err(Stop::Unfit);
    };
    let document = match Document::read(whole.manifest, whole.texts) {
        Ok(found) => found.document,
        Err(Unread::Memory) => return Err(Stop::Memory),
        Err(_) => return Err(Stop::Unfit),
    };
    Ok(Recovered {
        document,
        history: History::default(),
        place: whole.place,
        deeds: 0,
        is_changed: whole.is_changed,
        end: End::Whole,
        is_proven,
        based: whole.based,
        standing: whole.standing,
        savings: Vec::new(),
        is_given_up: false,
        last,
    })
}

impl Recovered {
    fn follow(&mut self, contents: &[u8]) -> Result<(), Stop> {
        match Entry::read(contents)? {
            Entry::Deed(told) => {
                let heard = Heard::read(told).map_err(|wrong| wrong.what)?;
                heard
                    .follow(&mut self.document, &mut self.history)
                    .map_err(|refused| match refused {
                        mutos_edit::Refused::Memory => Stop::Memory,
                        _ => Stop::Unfit,
                    })?;
                self.deeds += 1;
                self.is_given_up = false;
            }
            Entry::Saving(saved) => {
                self.savings.try_reserve(1).map_err(|_| Stop::Memory)?;
                self.savings.push((saved, self.deeds));
            }
            Entry::GivenUp => self.is_given_up = true,
            Entry::Whole(_) => return Err(Stop::Unfit),
        }
        Ok(())
    }
}
