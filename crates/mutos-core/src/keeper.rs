// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! How the recovery journal is written (docs/DESIGN.md §11.11): when one begins, what is added to it, and in which order the files
//! of a work go once it is saved.

use std::fmt;

use mutos_graph::Digest;
use mutos_hash::sha512;
use mutos_project::Written;
use mutos_project::journal::{About, GIVEN_UP, Imprint, Journal, Key, of_saving, of_whole};

use crate::shelf::{Shelf, Wait};

/// How the journal is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// How many bytes a journal may have beside the project with which it begins. One that has more makes way for a new one, as a
    /// recovery follows every step in it.
    pub most: u64,
}

impl Default for Settings {
    /// 16 MiB: tens of thousands of steps, which are followed in a few seconds.
    fn default() -> Self {
        Self { most: 1 << 24 }
    }
}

/// How the name of a journal ends, behind its number.
const JOURNAL: &str = ".journal";

/// The name of the journal of this number. The one with the greatest number counts.
pub(crate) fn name_of(number: u64) -> Result<String, fmt::Error> {
    named(format_args!("{number}{JOURNAL}"))
}

/// The number of the journal of a name; none where it is that of something else.
pub(crate) fn number_of(name: &str) -> Option<u64> {
    let number = name.strip_suffix(JOURNAL)?;
    let is_plain = number.bytes().all(|byte| byte.is_ascii_digit()) && !number.starts_with('0');
    number.parse().ok().filter(|_| is_plain)
}

/// How the name of a medium or a state begins, before its digest.
const MEDIUM: &str = "sha512-";

/// The name of a file with a medium or a state.
pub(crate) fn name_of_medium(own: Digest) -> Result<String, fmt::Error> {
    named(format_args!("{MEDIUM}{own:?}"))
}

fn named(name: fmt::Arguments<'_>) -> Result<String, fmt::Error> {
    // All of them are shorter than that.
    let mut text = String::new();
    text.try_reserve_exact(160).map_err(|_| fmt::Error)?;
    fmt::write(&mut text, name)?;
    Ok(text)
}

/// A journal to which something can be added.
#[derive(Debug)]
pub(crate) struct Open {
    number: u64,
    name: String,
    journal: Journal,
    /// How many bytes it has beside the project with which it begins, and with how many it is long.
    added: u64,
    most: u64,
    /// How many of its entries are on the medium for certain.
    certain: u64,
}

/// What is to be waited for, so that all that had been done when it was asked for is on the medium. That can be done on another
/// thread, while the work goes on. The work is to be told what has come of it.
#[derive(Debug)]
#[must_use = "nothing is on the medium for certain before someone has waited"]
pub struct Commit<W> {
    wait: W,
    /// The number of the journal, and how many entries it had.
    of: u64,
    entries: u64,
}

impl<W: Wait> Commit<W> {
    /// Waits.
    pub fn wait(self) -> Committed<W::Error> {
        let Self { wait, of, entries } = self;
        let result = wait.wait();
        Committed { result, of, entries }
    }
}

/// What has come of a [`Commit`].
#[derive(Debug)]
#[must_use = "the work does not know of it before it is told"]
pub struct Committed<E> {
    result: Result<(), E>,
    of: u64,
    entries: u64,
}

impl<E> Committed<E> {
    /// Whether all is on the medium that had been done when this was asked for.
    #[must_use]
    pub const fn is_certain(&self) -> bool {
        self.result.is_ok()
    }
}

/// Whether what is done is kept.
#[derive(Debug)]
pub(crate) enum State {
    /// Nothing has been done since the project was saved. A journal begins with the next thing.
    Idle,
    /// It is, in this journal.
    Kept(Open),
    /// It is not. The next commit tries it anew.
    Lost,
}

/// What keeps a work.
#[derive(Debug)]
pub(crate) struct Keeper<S: Shelf> {
    pub(crate) shelf: S,
    key: Key,
    settings: Settings,
    pub(crate) state: State,
    /// Why what is done may be lost. Only once a journal is on the medium again, it is not.
    pub(crate) trouble: Option<S::Error>,
    /// The number of the last journal that has been begun.
    last: u64,
    /// That of the last which is on the medium for certain, if there is one.
    sure: Option<u64>,
    /// Of the others that have been begun after it, the first that may be there still.
    others: u64,
    /// The one for which someone waits.
    asked: Option<u64>,
}

impl<S: Shelf> Keeper<S> {
    /// One that goes on behind all journals up to this number, which stay until the work is saved or given up.
    pub(crate) const fn new(shelf: S, key: Key, settings: Settings, last: u64) -> Self {
        Self {
            shelf,
            key,
            settings,
            state: State::Idle,
            trouble: None,
            last,
            sure: None,
            others: last.saturating_add(1),
            asked: None,
        }
    }

    /// Whether the journal has become so long that a new one should take its place.
    pub(crate) fn is_long(&self) -> bool {
        matches!(&self.state, State::Kept(open) if open.added > open.most)
    }

    /// Goes on with a journal though it is long, as no new one can begin now.
    pub(crate) const fn put_off(&mut self) {
        if let State::Kept(open) = &mut self.state {
            open.most = open.added.saturating_add(self.settings.most);
        }
    }

    /// Whether nothing of the journal is on the medium for certain.
    pub(crate) const fn is_new(&self) -> bool {
        matches!(&self.state, State::Kept(open) if open.certain == 0)
    }

    /// What is done is not kept from now on.
    pub(crate) fn lose(&mut self, why: S::Error) {
        (self.state, self.trouble) = (State::Lost, Some(why));
    }

    /// Begins a journal with the whole project. The last one that is on the medium stays until this one is there too.
    pub(crate) fn begin(&mut self, now: &Written, about: &About<'_>) -> Result<(), S::Error> {
        // No number comes a second time: a file that has been taken away may be back where the power fails.
        self.last = self.last.saturating_add(1);
        let number = self.last;
        let name = name_of(number)?;
        let journal = match self.write(&name, now, about) {
            Ok(journal) => journal,
            Err(error) => {
                // Without its end it counts for nothing, but it takes room.
                _ = self.shelf.remove(&name);
                return Err(error);
            }
        };
        self.state = State::Kept(Open {
            number,
            name,
            journal,
            added: 0,
            most: self.settings.most,
            certain: 0,
        });
        // One that is not on the medium for certain is of no use any more, unless someone waits for it right now.
        for other in self.others..number {
            if self.asked != Some(other) {
                self.discard(other);
            }
        }
        let is_there = |other: &u64| (self.others..number).contains(other);
        self.others = self.asked.filter(is_there).unwrap_or(number);
        Ok(())
    }

    /// Takes a journal away. Where it stays, that does no harm, as a later one counts.
    fn discard(&mut self, number: u64) {
        if let Ok(name) = name_of(number) {
            _ = self.shelf.remove(&name);
        }
    }

    fn write(&mut self, name: &str, now: &Written, about: &About<'_>) -> Result<Journal, S::Error> {
        let (mut journal, begins) = Journal::begin(self.key.clone(), self.shelf.random()?);
        let whole = journal.entry(&of_whole(now, about)?)?;
        self.shelf.create(name)?;
        self.shelf.add(name, &begins)?;
        self.shelf.add(name, &whole)?;
        Ok(journal)
    }

    /// Adds something that has been done, if there is a journal that has all before it.
    pub(crate) fn add(&mut self, contents: &[u8]) -> Result<(), S::Error> {
        if let State::Kept(open) = &mut self.state {
            let entry = open.journal.entry(contents)?;
            self.shelf.add(&open.name, &entry)?;
            open.added = open
                .added
                .saturating_add(u64::try_from(entry.len()).unwrap_or(u64::MAX));
        }
        Ok(())
    }

    /// What is to be waited for, so that all that has been added is on the medium; none where it is.
    pub(crate) fn commit(&mut self) -> Result<Option<Commit<S::Wait>>, S::Error> {
        let State::Kept(open) = &self.state else {
            return Ok(None);
        };
        let (of, entries) = (open.number, open.journal.entries());
        if open.certain == entries {
            return Ok(None);
        }
        let wait = self.shelf.commit(&open.name)?;
        self.asked = Some(of);
        Ok(Some(Commit { wait, of, entries }))
    }

    /// Learns what has come of that. An error is one of the journal to which something is added now.
    pub(crate) fn committed(&mut self, done: Committed<S::Error>) -> Result<(), S::Error> {
        let Committed { result, of, entries } = done;
        self.asked = self.asked.filter(|asked| *asked != of);
        let certain = match &mut self.state {
            State::Kept(open) if open.number == of => Some(&mut open.certain),
            _ => None,
        };
        match (result, certain) {
            (Err(error), Some(_)) => return Err(error),
            // Nothing is added to that one any more, and the one after it has all that it has.
            (Err(_), None) => return Ok(()),
            (Ok(()), Some(certain)) => {
                *certain = entries.max(*certain);
                self.trouble = None;
            }
            (Ok(()), None) => {}
        }
        // By now it may have made way for one that is on the medium, or for the project itself.
        if of >= self.others {
            for other in self.others..of {
                self.discard(other);
            }
            self.others = of.saturating_add(1);
            if let Some(sure) = self.sure.replace(of) {
                self.discard(sure);
            }
        }
        Ok(())
    }

    /// Waits until all that has been added is on the medium.
    fn settle(&mut self) -> Result<(), S::Error> {
        match self.commit()? {
            Some(commit) => self.committed(commit.wait()),
            None => Ok(()),
        }
    }

    /// Tells that a save is about to make this project of that in the folder, and waits until that is on the medium.
    pub(crate) fn saving(&mut self, now: Imprint) -> Result<(), S::Error> {
        self.add(&of_saving(now)?)?;
        self.settle()
    }

    /// Tells that nothing of what has been done counts any more, likewise.
    pub(crate) fn give_up(&mut self) -> Result<(), S::Error> {
        self.add(GIVEN_UP)?;
        self.settle()
    }

    /// Keeps a medium or a state, and tells by which digest it goes. It is on the medium before anything tells of it.
    pub(crate) fn medium(&mut self, bytes: &[u8]) -> Result<Digest, S::Error> {
        let own = Digest(sha512(bytes));
        // By its own name it is whole, whatever comes in between.
        let part = named(format_args!("{MEDIUM}{own:?}.part"))?;
        self.shelf.create(&part)?;
        self.shelf.add(&part, bytes)?;
        self.shelf.commit(&part)?.wait()?;
        self.shelf.rename(&part, &name_of_medium(own)?)?;
        self.shelf.settle()?;
        Ok(own)
    }

    /// Takes the journals away, as what they tell of is saved or given up, and those media that the project in the folder has now.
    /// Others stay, as a step that has been undone may bring them back.
    pub(crate) fn end(&mut self, mut saved: impl Iterator<Item = Digest>) -> Result<(), S::Error> {
        (self.state, self.trouble) = (State::Idle, None);
        end_journals(&mut self.shelf)?;
        (self.sure, self.others) = (None, self.last.saturating_add(1));
        saved.try_for_each(|own| self.shelf.remove(&name_of_medium(own)?))
    }
}

/// Takes all journals of a shelf away, one after the other in the order of their numbers, each for good before the next one goes. The last
/// that is whole tells that nothing is left to recover, and none before it may outlive it. Which one that is, no one looks here.
fn end_journals<S: Shelf>(shelf: &mut S) -> Result<(), S::Error> {
    // One that was taken away right before MUTOS ended may still be on the medium. Were it back, it might count for more than one that
    // has begun since.
    shelf.settle()?;
    for name in journals(shelf)? {
        shelf.remove(&name)?;
        shelf.settle()?;
    }
    Ok(())
}

/// The journals on a shelf in the order of their numbers, whether they are whole or not. That takes no memory beside what the shelf needs,
/// so that a work can end where there is none left.
pub(crate) fn journals<S: Shelf>(shelf: &mut S) -> Result<Vec<String>, S::Error> {
    let mut names = shelf.names()?;
    names.retain(|name| number_of(name).is_some());
    names.sort_unstable_by_key(|name| number_of(name));
    Ok(names)
}

/// Takes the files of a shelf away on which nothing is left to recover. What has none of the names that MUTOS gives there stays.
///
/// # Errors
///
/// Where some of them cannot be taken away. This can be called once more.
pub fn clear<S: Shelf>(shelf: &mut S) -> Result<(), S::Error> {
    end_journals(shelf)?;
    let names = shelf.names()?;
    let mut media = names.iter().filter(|name| name.starts_with(MEDIUM));
    media.try_for_each(|name| shelf.remove(name))
}
