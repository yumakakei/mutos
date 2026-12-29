// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Steps, and how they are undone and made again (docs/DESIGN.md §3.6).

use std::collections::{TryReserveError, VecDeque};

use mutos_graph::Kinds;

use crate::edit::{Changes, Edit};
use crate::project::{Project, Refused};
use crate::scope::Scope;

/// What the user does at once.
#[derive(Debug, PartialEq)]
pub struct Step {
    /// What it is called, as in a menu that offers to undo it.
    pub name: String,
    /// Its edits, in the order in which they are made.
    pub edits: Vec<Edit>,
    /// Which movement it belongs to, as the drag of a knob, all of whose steps are one for the history.
    pub movement: Option<u64>,
}

/// How much the history may hold. Without a limit, it holds all that memory allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// How many steps can be undone at most.
    pub steps: Option<usize>,
}

/// The steps that can be undone, and those that have been undone and can be made again.
///
/// To undo a step and to make it again takes no memory, and so it never fails.
#[derive(Debug, Default, PartialEq)]
pub struct History {
    /// How much it may hold.
    pub limits: Limits,
    /// All of them, the oldest first.
    steps: VecDeque<Step>,
    /// How many of them are made. The others have been undone.
    made: usize,
}

/// Something to do with two changes of the same table, the second of which came later.
trait Pair {
    fn changes<K: Ord, V>(&mut self, own: &mut Changes<K, V>, later: &mut Changes<K, V>);
}

/// Makes room in the first for what the second has beside it, or tells that there is no memory for that.
struct Room(Result<(), TryReserveError>);

impl Pair for Room {
    fn changes<K: Ord, V>(&mut self, own: &mut Changes<K, V>, later: &mut Changes<K, V>) {
        let is_new = |(key, _): &&(K, Option<V>)| !own.has(key);
        let new = later.0.iter().filter(is_new).count();
        if self.0.is_ok() {
            self.0 = own.0.try_reserve(new);
        }
    }
}

/// Takes the second into the first, which has room for it. Of an entry that both change, what stood there first is all that
/// is needed to undo them, and what stands there at last is in the table.
struct Join;

impl Pair for Join {
    fn changes<K: Ord, V>(&mut self, own: &mut Changes<K, V>, later: &mut Changes<K, V>) {
        later.0.retain(|(key, _)| !own.has(key));
        if !later.0.is_empty() {
            own.0.append(&mut later.0);
            own.0.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        }
    }
}

impl<K: Ord, V> Changes<K, V> {
    pub(crate) fn has(&self, key: &K) -> bool {
        self.0.binary_search_by(|(own, _)| own.cmp(key)).is_ok()
    }
}

impl Edit {
    /// Does something with the changes of this edit and of a later one, if they are of the same table, and tells whether they
    /// are, or of the same thing that is in none.
    fn pair(&mut self, next: &mut Self, pair: &mut impl Pair) -> bool {
        match (self, next) {
            (Self::Nodes(a, own), Self::Nodes(x, its)) if a == x => pair.changes(own, its),
            (Self::Settings(a, b, own), Self::Settings(x, y, its)) if a == x && b == y => pair.changes(own, its),
            (Self::NodeGoesBy(a, b, own), Self::NodeGoesBy(x, y, its)) if a == x && b == y => pair.changes(own, its),
            (Self::Edges(a, own), Self::Edges(x, its)) if a == x => pair.changes(own, its),
            (Self::Definitions(own), Self::Definitions(its)) => pair.changes(own, its),
            (Self::Inputs(a, own), Self::Inputs(x, its)) if a == x => pair.changes(own, its),
            (Self::Outputs(a, own), Self::Outputs(x, its)) if a == x => pair.changes(own, its),
            (Self::Parameters(a, own), Self::Parameters(x, its)) if a == x => pair.changes(own, its),
            (Self::Scales(own), Self::Scales(its)) => pair.changes(own, its),
            (Self::Steps(own), Self::Steps(its)) => pair.changes(own, its),
            (Self::Rows(own), Self::Rows(its)) => pair.changes(own, its),
            (Self::Statements(own), Self::Statements(its)) => pair.changes(own, its),
            (Self::Guides(own), Self::Guides(its)) => pair.changes(own, its),
            (Self::GoesBy(own), Self::GoesBy(its)) => pair.changes(own, its),
            (Self::Lanes(own), Self::Lanes(its)) => pair.changes(own, its),
            (Self::LaneGoesBy(a, own), Self::LaneGoesBy(x, its)) if a == x => pair.changes(own, its),
            (Self::Layers(a, own), Self::Layers(x, its)) if a == x => pair.changes(own, its),
            (Self::LayerChoices(a, own), Self::LayerChoices(x, its)) if a == x => pair.changes(own, its),
            (Self::Notes(a, b, own), Self::Notes(x, y, its)) if a == x && b == y => pair.changes(own, its),
            (Self::LayerControls(a, b, own), Self::LayerControls(x, y, its)) if a == x && b == y => {
                pair.changes(own, its);
            }
            (Self::LayerPoints(lane, layer, control, own), Self::LayerPoints(a, b, c, its))
                if (&*lane, &*layer, &*control) == (&*a, &*b, &*c) =>
            {
                pair.changes(own, its);
            }
            (Self::Points(a, own), Self::Points(x, its)) if a == x => pair.changes(own, its),
            (Self::Clips(a, own), Self::Clips(x, its)) if a == x => pair.changes(own, its),
            (Self::Takes(a, b, own), Self::Takes(x, y, its)) if a == x && b == y => pair.changes(own, its),
            (Self::TakeChoices(a, b, own), Self::TakeChoices(x, y, its)) if a == x && b == y => pair.changes(own, its),
            (Self::ClipControls(a, b, own), Self::ClipControls(x, y, its)) if a == x && b == y => {
                pair.changes(own, its);
            }
            (Self::ClipPoints(lane, clip, of, own), Self::ClipPoints(a, b, c, its))
                if (&*lane, &*clip, &*of) == (&*a, &*b, &*c) =>
            {
                pair.changes(own, its);
            }
            (Self::Marks(a, own), Self::Marks(x, its)) if a == x => pair.changes(own, its),
            (Self::Names(own), Self::Names(its)) => pair.changes(own, its),
            (Self::Places(own), Self::Places(its)) => pair.changes(own, its),
            (Self::Project(own), Self::Project(its)) => pair.changes(own, its),
            (Self::Media(own), Self::Media(its)) => pair.changes(own, its),
            (Self::States(own), Self::States(its)) => pair.changes(own, its),
            (Self::NodeRows(a, b, _), Self::NodeRows(x, y, _)) => return (a, b) == (x, y),
            (Self::Frame(a, b, _), Self::Frame(x, y, _)) => return (a, b) == (x, y),
            (Self::LaneName(a, ..), Self::LaneName(x, ..)) => return a == x,
            (Self::Order(_), Self::Order(_)) | (Self::Work(_), Self::Work(_)) => {}
            _ => return false,
        }
        true
    }
}

impl Step {
    /// Takes a later step of the same movement in, if its edits change the same tables, one after the other. Whether it is
    /// part of this one now.
    fn join(&mut self, later: &mut Self) -> bool {
        let is_same = self.movement.is_some() && self.movement == later.movement;
        if !is_same || self.edits.len() != later.edits.len() {
            return false;
        }
        let mut room = Room(Ok(()));
        if !Self::pairs(&mut self.edits, &mut later.edits, &mut room) || room.0.is_err() {
            return false;
        }
        Self::pairs(&mut self.edits, &mut later.edits, &mut Join)
    }

    fn pairs(own: &mut [Edit], later: &mut [Edit], pair: &mut impl Pair) -> bool {
        own.iter_mut().zip(later).all(|(own, later)| own.pair(later, pair))
    }
}

impl History {
    /// Makes a step, which can then be undone. What had been undone before cannot be made again any more.
    ///
    /// Where there is no memory for it, the history gives up what it holds: first what had been undone, and then the oldest steps.
    ///
    /// # Errors
    ///
    /// Where [`Project::apply`] refuses it.
    pub fn make(&mut self, project: &mut Project, step: Step, kinds: &dyn Kinds) -> Result<Scope, Refused> {
        self.make_by(project, step, |project, edits| project.apply(edits, kinds))
    }

    /// Makes a step as it has been made before, in another copy of the project or before the project was lost.
    ///
    /// # Errors
    ///
    /// Where [`Project::follow`] refuses it.
    pub fn follow(&mut self, project: &mut Project, step: Step) -> Result<Scope, Refused> {
        self.make_by(project, step, Project::follow)
    }

    fn make_by(
        &mut self,
        project: &mut Project,
        mut step: Step,
        by: impl Fn(&mut Project, &mut [Edit]) -> Result<Scope, Refused>,
    ) -> Result<Scope, Refused> {
        let scope = loop {
            // The step takes the place of one that had been undone, if there is any.
            let more = usize::from(self.made == self.steps.len());
            let room = self.steps.try_reserve(more).map_err(Refused::from);
            match room.and_then(|()| by(project, &mut step.edits)) {
                Err(Refused::Memory) if self.forget() => {}
                made => break made?,
            }
        };
        self.steps.truncate(self.made);
        if !self.steps.back_mut().is_some_and(|last| last.join(&mut step)) {
            self.steps.push_back(step);
        }
        while self.limits.steps.is_some_and(|most| self.steps.len() > most) {
            self.steps.pop_front();
        }
        self.made = self.steps.len();
        Ok(scope)
    }

    /// Gives up the steps that had been undone, or else the oldest one. False where there is none.
    fn forget(&mut self) -> bool {
        if self.made < self.steps.len() {
            self.steps.truncate(self.made);
            return true;
        }
        self.made = self.made.saturating_sub(1);
        self.steps.pop_front().is_some()
    }

    /// The name of the step that would be undone next.
    #[must_use]
    pub fn next_to_undo(&self) -> Option<&str> {
        let last = self.made.checked_sub(1)?;
        self.steps.get(last).map(|step| step.name.as_str())
    }

    /// The name of the step that would be made again next.
    #[must_use]
    pub fn next_to_redo(&self) -> Option<&str> {
        self.steps.get(self.made).map(|step| step.name.as_str())
    }

    /// The edits by which the last step would be undone, in the order in which they are made then; none where there is no step.
    #[must_use]
    pub fn undoing(&self) -> Option<impl Iterator<Item = &Edit>> {
        let step = self.steps.get(self.made.checked_sub(1)?)?;
        Some(step.edits.iter().rev())
    }

    /// Those by which the step would be made again that was undone last; none where there is no such step.
    #[must_use]
    pub fn redoing(&self) -> Option<impl Iterator<Item = &Edit>> {
        self.steps.get(self.made).map(|step| step.edits.iter())
    }

    /// Undoes a step by the edits by which it has been undone before, in another copy of the project or before the project was
    /// lost. Where it is not the last one of this history, as it was made before that began, all that this has is given up, as
    /// it does not fit to what is there then.
    ///
    /// # Errors
    ///
    /// Where [`Project::follow`] refuses the edits.
    pub fn undo_by(&mut self, project: &mut Project, edits: Vec<Edit>) -> Result<Scope, Refused> {
        let is_last = self.undoing().is_some_and(|own| own.eq(&edits));
        let undone = if is_last { self.undo(project) } else { None };
        undone.map_or_else(|| self.beside(project, edits), Ok)
    }

    /// The same of a step that was undone and is made again.
    ///
    /// # Errors
    ///
    /// Likewise.
    pub fn redo_by(&mut self, project: &mut Project, edits: Vec<Edit>) -> Result<Scope, Refused> {
        let is_next = self.redoing().is_some_and(|own| own.eq(&edits));
        let redone = if is_next { self.redo(project) } else { None };
        redone.map_or_else(|| self.beside(project, edits), Ok)
    }

    /// Makes edits of which this history knows nothing.
    fn beside(&mut self, project: &mut Project, mut edits: Vec<Edit>) -> Result<Scope, Refused> {
        let scope = project.follow(&mut edits)?;
        self.steps.clear();
        self.made = 0;
        Ok(scope)
    }

    /// Undoes the last step and tells what that concerns; none where there is no step.
    pub fn undo(&mut self, project: &mut Project) -> Option<Scope> {
        let step = self.steps.get_mut(self.made.checked_sub(1)?)?;
        self.made -= 1;
        let mut scope = Scope::default();
        scope.add(project, &step.edits);
        project.take_back(&mut step.edits);
        scope.add(project, &step.edits);
        Some(scope)
    }

    /// Makes the step again that was undone last, and tells what that concerns; none where there is no such step.
    pub fn redo(&mut self, project: &mut Project) -> Option<Scope> {
        let step = self.steps.get_mut(self.made)?;
        self.made += 1;
        let mut scope = Scope::default();
        scope.add(project, &step.edits);
        project.make_again(&mut step.edits);
        scope.add(project, &step.edits);
        Some(scope)
    }
}
