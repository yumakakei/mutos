// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A project that someone works on. Whatever is done to it goes through here, and is kept until it is saved.

use std::fmt;

use mutos_edit::{History, Refused, Scope, Step};
use mutos_graph::{Digest, Kinds};
use mutos_project::folder::{self, Folder, Last, Saved, Unsaved};
use mutos_project::journal::{About, Imprint, Key};
use mutos_project::{Document, File, Manifest, Written};

use crate::keeper::{Commit, Committed, Keeper, Settings, State, clear};
use crate::media::{Source, Unread};
use crate::recovery::Recovered;
use crate::shelf::Shelf;

/// A project that someone works on.
///
/// What is done is written into a journal right after it has been done, and not before: something that makes MUTOS crash is not in
/// the journal then, and does not do so each time that the work is taken up again. Where the journal cannot be written, the work
/// goes on all the same, and [`Self::trouble`] tells that it is not kept.
#[derive(Debug)]
pub struct Work<S: Shelf> {
    document: Document,
    history: History,
    keeper: Keeper<S>,
    base: Base,
    /// What else may stand in the folder where the power fails, as saves could not tell whether they came to their end.
    standing: Vec<Imprint>,
}

/// Why a work is not saved. It is kept as before then.
#[derive(Debug, PartialEq, Eq)]
pub enum NotSaved<F, S> {
    /// For what [`folder::save_from`] tells.
    Folder(Unsaved<F>),
    /// The folder does not have the medium or state of this digest, and it cannot be read from where it should be. Where no reason is
    /// told, it is not there, or broken. The user can save the project without it.
    Medium(Digest, Option<Unread<F, S>>),
}

/// What comes of a save, where a folder tells these errors and a shelf those.
pub type Ending<F, S> = Result<Saved<F>, NotSaved<F, S>>;

/// The project in the folder, as it was read or saved last.
#[derive(Debug, Default)]
pub struct Base {
    /// Where the folder is, as the user is told of it.
    pub place: Option<String>,
    /// By what the project there is known again.
    pub imprint: Option<Imprint>,
    /// Its manifest.
    pub manifest: Option<Manifest>,
    /// Whether that is the one of the save before the last, as the last one is not whole ([`folder::Opened::is_from_old`]).
    pub is_from_old: bool,
}

impl<S: Shelf> Work<S> {
    /// Someone begins to work on a project, which has been read from a folder or is a new one. Whatever is on the shelf goes: nothing
    /// of it is left to recover.
    ///
    /// # Errors
    ///
    /// Where that stays there.
    pub fn new(document: Document, base: Base, mut shelf: S, key: Key, settings: Settings) -> Result<Self, S::Error> {
        clear(&mut shelf)?;
        Ok(Self {
            document,
            history: History::default(),
            keeper: Keeper::new(shelf, key, settings, 0),
            base,
            standing: Vec::new(),
        })
    }

    /// Someone goes on with a work that has come to no end, on whose shelf it lies. It is not saved yet. What had been kept of it
    /// stays there until it is, so that it can be taken up once more where this comes to no end either. `base` is what stands in
    /// the folder now, or nothing where that has become another project.
    ///
    /// This waits until the whole work is on the medium in a journal of its own. If someone had waited in vain for the one before
    /// it, the system may still give what that has, though it is not on the medium, and never tell so again.
    pub fn resume(recovered: Recovered, base: Base, shelf: S, key: Key, settings: Settings) -> Self {
        let last = recovered.last;
        let mut work = Self {
            document: recovered.document,
            history: recovered.history,
            keeper: Keeper::new(shelf, key, settings, last),
            base,
            standing: Vec::new(),
        };
        work.renew();
        work.commit_now();
        work
    }

    /// The project.
    #[must_use]
    pub const fn document(&self) -> &Document {
        &self.document
    }

    /// What can be undone, and made again.
    #[must_use]
    pub const fn history(&self) -> &History {
        &self.history
    }

    /// How much of that may be held from now on.
    pub const fn limits(&mut self) -> &mut mutos_edit::Limits {
        &mut self.history.limits
    }

    /// Why what is done may be lost where MUTOS ends now or the power fails, as no journal could be written, or none has come to the
    /// medium. The user is told so, until one is there again.
    pub const fn trouble(&self) -> Option<&S::Error> {
        self.keeper.trouble.as_ref()
    }

    /// Whether something has been done since the project was saved, which is not saved yet.
    pub const fn is_unsaved(&self) -> bool {
        !matches!(self.keeper.state, State::Idle)
    }

    /// Makes a step, as [`History::make`] does.
    ///
    /// # Errors
    ///
    /// Where that refuses it.
    pub fn make(&mut self, step: Step, kinds: &dyn Kinds) -> Result<Scope, Refused> {
        let (before, told) = (self.before(), self.document.told(&step));
        let scope = self.history.make(&mut self.document.project, step, kinds)?;
        self.keep(before, told);
        Ok(scope)
    }

    /// Undoes the last step and tells what that concerns; none where there is no step.
    pub fn undo(&mut self) -> Option<Scope> {
        let (before, told) = (self.before(), self.document.told_undone(&self.history));
        let scope = self.history.undo(&mut self.document.project)?;
        self.keep(before, told.map(Option::unwrap_or_default));
        Some(scope)
    }

    /// Makes the step again that was undone last, and tells what that concerns; none where there is no such step.
    pub fn redo(&mut self) -> Option<Scope> {
        let (before, told) = (self.before(), self.document.told_redone(&self.history));
        let scope = self.history.redo(&mut self.document.project)?;
        self.keep(before, told.map(Option::unwrap_or_default));
        Some(scope)
    }

    /// Keeps a medium or the state of a plugin, which a step is to bring into the project, and tells by which digest it goes there.
    ///
    /// # Errors
    ///
    /// Where it cannot be kept.
    pub fn medium(&mut self, bytes: &[u8]) -> Result<Digest, S::Error> {
        self.keeper.medium(bytes)
    }

    /// The project before something is done with which a journal begins.
    fn before(&self) -> Option<Result<Written, fmt::Error>> {
        matches!(self.keeper.state, State::Idle).then(|| self.document.write())
    }

    /// Keeps something that has been done, of which `told` tells.
    fn keep(&mut self, before: Option<Result<Written, fmt::Error>>, told: Result<String, fmt::Error>) {
        let about = About {
            place: self.base.place.as_deref(),
            based: self.base.imprint,
            standing: &self.standing,
            is_changed: false,
        };
        let keeper = &mut self.keeper;
        let begun = match before {
            Some(before) => before
                .map_err(S::Error::from)
                .and_then(|before| keeper.begin(&before, &about)),
            None => Ok(()),
        };
        let told = told.map_err(S::Error::from);
        let kept = begun.and(told).and_then(|told| keeper.add(told.as_bytes()));
        if kept.is_err() {
            self.renew();
        } else if self.keeper.is_long() && self.begin().is_err() {
            // The long one still has all.
            self.keeper.put_off();
        }
    }

    /// Begins a journal anew, or tells that what is done is not kept.
    fn renew(&mut self) {
        if let Err(error) = self.begin() {
            self.keeper.lose(error);
        }
    }

    /// Begins a journal with the project as it is now.
    fn begin(&mut self) -> Result<(), S::Error> {
        let about = About {
            place: self.base.place.as_deref(),
            based: self.base.imprint,
            standing: &self.standing,
            is_changed: true,
        };
        self.keeper.begin(&self.document.write()?, &about)
    }

    /// What is to be waited for, so that all that has been done until now is on the medium, and is not lost where the power fails;
    /// none where it is there already. Whoever holds the work asks for this from time to time, once a second if the user has not
    /// set another time (docs/DESIGN.md §11.11), waits on another thread, and tells the work what has come of it by
    /// [`Self::committed`] before asking again. Where what is done could not be kept, this tries it anew.
    pub fn commit(&mut self) -> Option<Commit<S::Wait>> {
        if !matches!(self.keeper.state, State::Lost)
            && let Ok(commit) = self.keeper.commit()
        {
            return commit;
        }
        self.renew();
        self.keeper.commit().unwrap_or_else(|error| {
            self.keeper.lose(error);
            None
        })
    }

    /// Learns what has come of a [`Commit`]. Where that has failed, no one knows what the journal has on the medium. So a new one
    /// begins, unless it was new itself. Then [`Self::trouble`] tells of that, and the next commit tries it anew.
    pub fn committed(&mut self, done: Committed<S::Error>) {
        if let Err(error) = self.keeper.committed(done) {
            if self.keeper.is_new() {
                self.keeper.lose(error);
            } else {
                self.renew();
            }
        }
    }

    /// Does all of that at once, and waits here.
    pub fn commit_now(&mut self) {
        // A journal that has failed may have made way for a new one.
        for _ in 0..2 {
            let Some(commit) = self.commit() else { return };
            self.committed(commit.wait());
        }
    }

    /// Saves the project in its folder, from which it was read or in which it was saved last, as [`folder::save_from`] does. Then
    /// nothing of the work is kept any more. `over` tells which files the user gives up that something else has changed, and `without`
    /// which media that cannot be read.
    ///
    /// # Errors
    ///
    /// Where that does not save it, or where a medium cannot be read.
    pub fn save<F: Folder>(&mut self, folder: &mut F, over: &[File], without: &[Digest]) -> Ending<F::Error, S::Error> {
        let failed = |error: fmt::Error| NotSaved::Folder(Unsaved::Failed(F::Error::from(error)));
        let now = self.document.write().map_err(failed)?;
        let imprint = now.imprint().map_err(failed)?;
        // MUTOS may end in the midst of this. Whoever takes the work up again knows by this what the folder has then. Where it cannot
        // be told, not even in a new journal, the project is saved nonetheless.
        let is_told = self.saving(imprint) || {
            self.renew();
            self.saving(imprint)
        };
        let last = match (&self.base.manifest, self.base.is_from_old) {
            (None, _) => Last::Nothing,
            (Some(manifest), false) => Last::Manifest(manifest),
            (Some(manifest), true) => Last::Broken(manifest),
        };
        let mut media = Source::<F, S>::new(&mut self.keeper.shelf, None, without);
        let saved = folder::save_from(folder, last, &now, &mut media, over);
        let (why, on_shelf) = (media.why.take(), media.saved(&now.manifest));
        let is_unsure = matches!(saved, Err(Unsaved::Unsure(_)));
        if saved.is_ok() || is_unsure {
            (self.base.manifest, self.base.is_from_old) = (Some(now.manifest), false);
        }
        // Without memory for it, the work would be recovered apart from the project in the folder.
        if is_unsure && self.standing.try_reserve(1).is_ok() {
            self.standing.push(imprint);
        }
        if saved.is_ok() {
            self.base.imprint = Some(imprint);
            self.standing.clear();
            // What stays there tells itself that it is saved.
            _ = self.keeper.end(on_shelf.unwrap_or_default().into_iter());
        } else if !is_told {
            self.renew();
        }
        saved.map_err(|unsaved| not_saved(unsaved, why))
    }

    /// Saves the project in another folder, in which there is none yet, and goes on there, or one that is new in its first folder.
    /// `place` is where that is, as the user is told of it. The folder where the project has been before, if there is one, has the
    /// media and states that are not on the shelf. It stays as it is.
    ///
    /// # Errors
    ///
    /// Where that does not save it. The work goes on where it has been then.
    pub fn save_elsewhere<F: Folder>(
        &mut self,
        before: Option<&mut F>,
        folder: &mut F,
        place: Option<String>,
        without: &[Digest],
    ) -> Ending<F::Error, S::Error> {
        let failed = |error: fmt::Error| NotSaved::Folder(Unsaved::Failed(F::Error::from(error)));
        let now = self.document.write().map_err(failed)?;
        let imprint = now.imprint().map_err(failed)?;
        let before = before.map(|before| (before, &now.manifest));
        let mut media = Source::new(&mut self.keeper.shelf, before, without);
        // The journal does not tell of this one. If MUTOS ends in the midst of it, the work is as unsaved as it was before.
        let saved = folder::save_from(folder, Last::Nothing, &now, &mut media, &[]);
        let (why, on_shelf) = (media.why.take(), media.saved(&now.manifest));
        if saved.is_ok() {
            self.base = Base {
                place,
                imprint: Some(imprint),
                manifest: Some(now.manifest),
                is_from_old: false,
            };
            self.standing.clear();
            _ = self.keeper.end(on_shelf.unwrap_or_default().into_iter());
        }
        saved.map_err(|unsaved| not_saved(unsaved, why))
    }

    /// Tells that a save is about to make this project of that in the folder. False where it cannot be told.
    fn saving(&mut self, project: Imprint) -> bool {
        !matches!(self.keeper.state, State::Lost) && self.keeper.saving(project).is_ok()
    }

    /// Ends the work. What is not saved is given up. The shelf has nothing on it any more.
    ///
    /// # Errors
    ///
    /// Where something stays there. Where that is the journal, the work may be offered to be recovered.
    pub fn close(mut self) -> Result<S, S::Error> {
        // Where this cannot be told, the journal may go all the same.
        _ = self.keeper.give_up();
        clear(&mut self.keeper.shelf)?;
        Ok(self.keeper.shelf)
    }
}

fn not_saved<F, S>(unsaved: Unsaved<F>, why: Option<Unread<F, S>>) -> NotSaved<F, S> {
    match unsaved {
        Unsaved::Medium(own) => NotSaved::Medium(own, why),
        unsaved => NotSaved::Folder(unsaved),
    }
}
