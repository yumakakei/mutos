// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The project that edits change, and how a step of several of them is made as a whole or not at all.

use std::collections::{HashMap, HashSet, TryReserveError};
use std::fmt;

use mutos_graph::{
    Constant, Constants, Digest, Graph, Id, Interface, Kind, Kinds, Name, Network, Node, Real, Role, Sink, Source,
    Table, Weight,
};
use mutos_timeline::{Lane, Medium, Part, Timeline};

use crate::edit::Edit;
use crate::numbers::{Numbers, Space};
use crate::scope::Scope;
use crate::settings::names;
use crate::work::Work;

/// What edits change of a project.
#[derive(Debug, PartialEq)]
pub struct Project {
    /// The graph.
    pub graph: Graph,
    /// The timeline.
    pub timeline: Timeline,
    /// What the user calls nodes, rows and definitions.
    pub names: Table<Id, String>,
    /// Where nodes stand on the screen: how far to the right and how far down.
    pub places: Table<Id, [Real; 2]>,
    /// The settings of the project.
    pub settings: Table<Name, Constant>,
    /// The media that it has, by the digests of their files. One may be there that nothing uses.
    pub media: Table<Digest, Medium>,
    /// The states of plugins that it has, by theirs.
    pub states: Table<Digest, ()>,
    /// What is told of the work.
    pub work: Work,
    /// The number that the next thing gets. None that has been given is given again, whatever is undone or deleted.
    pub next: Id,
    /// The numbers of things of which the files tell and that this version does not know, or whose files are missing. What
    /// refers to one of them is unknown, and not wrong.
    pub beyond: Table<Id, ()>,
}

impl Default for Project {
    fn default() -> Self {
        Self {
            graph: Graph::default(),
            timeline: Timeline::default(),
            names: Table::EMPTY,
            places: Table::EMPTY,
            settings: Table::EMPTY,
            media: Table::EMPTY,
            states: Table::EMPTY,
            work: Work::default(),
            next: Id::FIRST,
            beyond: Table::EMPTY,
        }
    }
}

/// Why a step is not made. The project is as it was before then, and so are the edits.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// There is nothing of this number in which the entry could stand.
    Nothing(Id),
    /// The lane of this number is of a sort that has no such entry.
    Sort(Id),
    /// Something new has a number that has been given before, or one step gives it twice.
    Number(Id),
    /// It would leave a name for something of this number that the graph does not have, or one that says nothing.
    Name(Id),
    /// The node of this number would have the name of a kind that is none, but that of a lane or a subgraph.
    Kind(Id),
    /// An edge would come from an input of this name of the uppermost network, or lead to such an output. That has no ports.
    Port(Name),
    /// The medium of this digest would be a sound that does not go on in time.
    Medium(Digest),
    /// What would stand at this place of what is told of the work has the name that the moment has at which it was begun.
    Entry(usize),
    /// It would leave something wrong.
    Problems(Vec<Problem>),
    /// There is no memory for it.
    Memory,
}

/// Something that is wrong or unknown, or that a step would leave so. [`Project::weight`] tells which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// In the graph.
    Graph(mutos_graph::Problem),
    /// In the timeline.
    Timeline(mutos_timeline::Problem),
    /// The lane of this number is heard and has no node in the uppermost network, or the node of a lane has none that is heard.
    Lane(Id),
    /// Something in the graph and something in the timeline have this number, and are no lane and its node.
    Number(Id),
    /// The project tells what its setting of this name is, and it cannot be that.
    Setting(Name),
    /// The project has a setting of this name, which this version does not know.
    UnknownSetting(Name),
    /// The setting of this name is something that this version cannot read, or a choice that it does not know.
    UnknownValue(Name),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nothing(id) => write!(f, "there is no {id} any more"),
            Self::Sort(id) => write!(f, "the lane {id} is of another sort"),
            Self::Number(id) => write!(f, "the number {id} has been given before"),
            Self::Name(id) => write!(f, "the name of {id} says nothing, or there is no {id}"),
            Self::Kind(id) => write!(f, "the kind of the node {id} is that of a lane or a subgraph"),
            Self::Port(name) => write!(f, "the uppermost network has no port {name}"),
            Self::Medium(own) => write!(f, "the sound {own:?} does not go on in time"),
            Self::Entry(at) => write!(f, "what is told of the work at {at} has the name of something else"),
            Self::Problems(problems) => write!(f, "{} things would be wrong", problems.len()),
            Self::Memory => write!(f, "there is no memory for it"),
        }
    }
}

impl std::error::Error for Refused {}

impl From<TryReserveError> for Refused {
    fn from(_: TryReserveError) -> Self {
        Self::Memory
    }
}

/// The kinds of nodes in a project ([`Project::kinds`]).
pub struct ProjectKinds<'a> {
    timeline: &'a Timeline,
    others: &'a dyn Kinds,
}

impl fmt::Debug for ProjectKinds<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectKinds").finish_non_exhaustive()
    }
}

impl Kinds for ProjectKinds<'_> {
    fn interface(&self, id: Id, node: &Node, set: Constants<'_>) -> Result<Option<Interface>, TryReserveError> {
        if node.kind != Kind::Lane {
            return self.others.interface(id, node, set);
        }
        // What a lane gives that is not there, nobody knows. That it is not, is told of the lane and not of each edge.
        let Some(output) = self.timeline.lanes.get(&id).and_then(Lane::output) else {
            return Ok(None);
        };
        let mut outputs = Table::EMPTY;
        if let Ok(name) = Name::new("out") {
            outputs.insert(name.into(), output)?;
        }
        Ok(Some(Interface {
            outputs,
            ..Interface::default()
        }))
    }

    fn serves(&self, guide: Id, role: &Role) -> bool {
        self.timeline.serves(role, guide)
    }
}

impl Project {
    /// The kinds of nodes that the project's graph has to be looked at with: those of lanes by what the lanes give, and all others
    /// as they are told here. They know the guides of its timeline.
    #[must_use]
    pub const fn kinds<'a>(&'a self, others: &'a dyn Kinds) -> ProjectKinds<'a> {
        ProjectKinds {
            timeline: &self.timeline,
            others,
        }
    }

    /// Looks whether all of the project is right and known. [`Self::rest`] tells what can be computed where it is not.
    ///
    /// # Errors
    ///
    /// Where something is wrong or unknown, all of it that can be told at once, or where there is no memory to look at it.
    pub fn check(&self, kinds: &dyn Kinds) -> Result<(), Refused> {
        let wrong = self.wrong(kinds)?;
        if wrong.is_empty() {
            Ok(())
        } else {
            Err(refused_by(wrong))
        }
    }

    /// Moves the next number behind all that there are, as those may be larger that someone has written into the files by hand.
    ///
    /// # Errors
    ///
    /// Where no number is larger than one of them, or there is no memory to look at them.
    pub fn pass_numbers(&mut self) -> Result<(), Refused> {
        if let Some(last) = Numbers::of(self)?.last()
            && last >= self.next
        {
            self.next = last.next().ok_or(Refused::Number(last))?;
        }
        Ok(())
    }

    fn check_graph(&self, kinds: &dyn Kinds) -> Result<(), Refused> {
        match self.graph.check(&self.kinds(kinds)) {
            Ok(_) => Ok(()),
            Err(mutos_graph::Refusal::Memory(_)) => Err(Refused::Memory),
            Err(mutos_graph::Refusal::Problems(problems)) => Err(refused(problems, Problem::Graph)),
        }
    }

    fn check_timeline(&self) -> Result<(), Refused> {
        self.timeline.check().map(|_| ()).map_err(of_timeline)
    }

    /// The lanes that are heard and have no node, and the nodes of lanes that have none which is heard, by their numbers.
    pub(crate) fn unpaired(&self) -> Result<Vec<Id>, TryReserveError> {
        let lanes = self.timeline.lanes.entries().iter().map(|(id, _)| *id);
        let nodes = self.graph.network.nodes.entries().iter();
        let nodes = nodes.filter(|(_, node)| node.kind == Kind::Lane).map(|(id, _)| *id);
        self.unpaired_among(lanes.chain(nodes))
    }

    /// Those among these numbers.
    fn unpaired_among(&self, ids: impl Iterator<Item = Id>) -> Result<Vec<Id>, TryReserveError> {
        let mut wrong = Vec::new();
        for id in ids {
            let is_heard = self.timeline.lanes.get(&id).is_some_and(|lane| lane.output().is_some());
            let node = self.graph.network.nodes.get(&id);
            if is_heard != node.is_some_and(|node| node.kind == Kind::Lane) {
                wrong.try_reserve(1)?;
                wrong.push(id);
            }
        }
        // The lane and the node may both be among those that are looked at.
        wrong.sort_unstable();
        wrong.dedup();
        Ok(wrong)
    }

    /// Whether each lane that is heard has its node, and each node of a lane its lane.
    fn check_pairs(&self, ids: impl Iterator<Item = Id>) -> Result<(), Refused> {
        let wrong = self.unpaired_among(ids)?;
        if wrong.is_empty() {
            Ok(())
        } else {
            Err(refused(wrong, Problem::Lane))
        }
    }

    /// Looks at what edits that have been made can have made wrong, where all was right before.
    fn check_after(&self, edits: &[Edit], kinds: &dyn Kinds) -> Result<(), Refused> {
        if edits.iter().any(Edit::concerns_graph) {
            self.check_graph(kinds)?;
            self.check_pairs(edits.iter().flat_map(Edit::lanes_and_nodes))?;
        }
        for edit in edits {
            if let Edit::Project(settings) = edit {
                let wrong = self.wrong_settings(names(settings.entries()))?;
                if !wrong.is_empty() {
                    return Err(Refused::Problems(wrong));
                }
            }
        }
        let look = |lane, part: &Part| self.timeline.check_part(lane, part).map_err(of_timeline);
        if edits.iter().any(Edit::concerns_other_lanes) {
            return self.check_timeline();
        }
        edits.iter().try_for_each(|edit| edit.check_parts(look))
    }

    /// Makes all edits of a step, one after the other, each of which gets what stood there before. It tells what they
    /// concern.
    ///
    /// Something new has a number from [`Self::next`] on. What one edit takes away, a later one of the step can put back
    /// elsewhere with its number.
    ///
    /// Where something is wrong with the project already, as it may be with one whose files someone has edited by hand, a step
    /// may leave something wrong too: what is wrong is put right one after the other, and that may bring to light more of it.
    /// But it leaves nothing that weighs more than all that was there before. So where a later version has written something
    /// that this one does not know, a step can leave that, but nothing wrong; and no step makes signals go round for ever, or
    /// gives a number twice, where none did.
    ///
    /// # Errors
    ///
    /// Where an edit cannot be made, or something would be wrong that weighs more. Then none is made.
    pub fn apply(&mut self, edits: &mut [Edit], kinds: &dyn Kinds) -> Result<Scope, Refused> {
        let mut scope = Scope::default();
        let next = match self.make(edits, &mut scope) {
            Ok(next) => next,
            Err((count, refused)) => {
                self.take_back(&mut edits[..count]);
                return Err(refused);
            }
        };
        if let Err(refused) = self.check_after(edits, kinds) {
            let after = self.wrong(kinds);
            self.take_back(edits);
            let (Refused::Problems(_), after, before) = (&refused, after?, self.wrong(kinds)?) else {
                return Err(refused);
            };
            let weighs = |problems: &[(Weight, Problem)]| problems.iter().map(|(weight, _)| *weight).max();
            let before = weighs(&before);
            if weighs(&after) > before {
                let mut heavy = after;
                heavy.retain(|(weight, _)| Some(*weight) > before);
                return Err(refused_by(heavy));
            }
            self.make_again(edits);
        }
        self.next = next;
        Ok(scope)
    }

    /// Makes edits as they have been made before, in another copy of the project or before the project was lost. Whether anything
    /// is wrong then is not looked at, as it was so there. What comes back may have a number that has been given before.
    ///
    /// # Errors
    ///
    /// Where an edit cannot be made, as in another project, or where the files could not tell what it leaves. Then none is made.
    pub fn follow(&mut self, edits: &mut [Edit]) -> Result<Scope, Refused> {
        let mut new = Vec::new();
        for edit in &*edits {
            let mut own = Vec::new();
            edit.numbers(&mut own)?;
            new.try_reserve(own.len())?;
            new.extend(own.into_iter().map(|id| (edit.space(), id)));
        }
        new.sort_unstable();
        new.dedup();
        let last = new.iter().map(|(_, id)| *id).max().filter(|last| *last >= self.next);
        let next = last.map_or(Ok(self.next), |last| last.next().ok_or(Refused::Number(last)))?;
        // How often something has each of these numbers already. In files that someone has written it may be more than once.
        let count = |project: &Self, (space, id): &(Space, Id)| project.count(*space, *id);
        let mut before = Vec::new();
        before.try_reserve_exact(new.len())?;
        before.extend(
            new.iter()
                .map(|new| if new.1 < self.next { count(self, new) } else { 0 }),
        );
        let mut scope = Scope::default();
        for at in 0..edits.len() {
            let own = &mut edits[at..=at];
            scope.add(self, own);
            if let Err(refused) = own.iter_mut().try_for_each(|edit| self.exchange(edit)) {
                self.take_back(&mut edits[..at]);
                return Err(refused);
            }
            scope.add(self, own);
        }
        let mut twice = new
            .iter()
            .zip(before)
            .filter(|(new, before)| count(self, new) > (*before).max(1));
        let followed = twice.next().map_or(Ok(()), |((_, id), _)| Err(Refused::Number(*id)));
        if let Err(refused) = followed.and_then(|()| self.check_telling(edits)) {
            self.take_back(edits);
            return Err(refused);
        }
        self.next = next;
        Ok(scope)
    }

    /// Makes the edits up to the first that cannot be made, and tells how many have been made then, or which number is the next
    /// one afterwards.
    fn make(&mut self, edits: &mut [Edit], scope: &mut Scope) -> Result<Id, (usize, Refused)> {
        // How often each number has been taken away and not been put back: where someone has given it twice by hand, more than
        // once.
        let mut free = [HashMap::new(), HashMap::new()];
        let mut given = [HashSet::new(), HashSet::new()];
        let mut next = self.next;
        for (count, edit) in edits.iter_mut().enumerate() {
            let at = |refused| (count, refused);
            let space = edit.space();
            let mut new = Vec::new();
            edit.numbers(&mut new).map_err(|error| at(error.into()))?;
            scope.add(self, std::slice::from_ref(edit));
            self.exchange(edit).map_err(at)?;
            // From here on this edit counts among those that are made.
            let at = |refused| (count + 1, refused);
            let mut old = Vec::new();
            edit.numbers(&mut old).map_err(|error| at(error.into()))?;
            scope.add(self, std::slice::from_ref(edit));
            let (free, given) = match space {
                Space::Graph => (&mut free[0], &mut given[0]),
                Space::Timeline => (&mut free[1], &mut given[1]),
            };
            free.try_reserve(old.len()).map_err(|error| at(error.into()))?;
            for id in old {
                *free.entry(id).or_insert(0_usize) += 1;
            }
            given.try_reserve(new.len()).map_err(|error| at(error.into()))?;
            for id in new {
                let is_back = free.get_mut(&id).is_some_and(|count| {
                    let is_free = *count > 0;
                    *count -= usize::from(is_free);
                    is_free
                });
                if !is_back && (id < self.next || !given.insert(id)) {
                    return Err(at(Refused::Number(id)));
                }
                if id >= next {
                    next = id.next().ok_or(at(Refused::Number(id)))?;
                }
            }
        }
        // Of what is new, only a lane and its node can have the same number.
        let nodes = &self.graph.network.nodes;
        let is_pair = |id: &Id| {
            let is_lane = nodes.get(id).is_some_and(|node| node.kind == Kind::Lane);
            is_lane && self.timeline.lanes.get(id).is_some()
        };
        let both = given[0].intersection(&given[1]).find(|id| !is_pair(id));
        let made = both.map_or(Ok(()), |id| Err(Refused::Number(*id)));
        let made = made.and_then(|()| self.check_telling(edits));
        made.map_or_else(|refused| Err((edits.len(), refused)), |()| Ok(next))
    }

    /// Looks whether the files can tell what edits have made. They cannot have any of this, whoever writes them by hand, so that
    /// it is refused even where something is wrong with the project.
    fn check_telling(&self, edits: &[Edit]) -> Result<(), Refused> {
        for edit in edits {
            match edit {
                Edit::Nodes(of, nodes) => {
                    let network = match of {
                        Some(id) => self.graph.definitions.get(id).map(|definition| &definition.network),
                        None => Some(&self.graph.network),
                    };
                    let mut changed = nodes.entries().iter().map(|(id, _)| id);
                    let wrong = changed.find(|id| network.and_then(|own| own.nodes.get(id)).is_some_and(is_misnamed));
                    if let Some(id) = wrong {
                        return Err(Refused::Kind(*id));
                    }
                }
                Edit::Definitions(definitions) => {
                    let changed = definitions
                        .entries()
                        .iter()
                        .filter_map(|(id, _)| self.graph.definitions.get(id));
                    let mut nodes = changed.flat_map(|definition| definition.network.nodes.entries());
                    if let Some((id, _)) = nodes.find(|(_, node)| is_misnamed(node)) {
                        return Err(Refused::Kind(*id));
                    }
                }
                Edit::Edges(None, edges) => {
                    let Network { edges: own, .. } = &self.graph.network;
                    for (sink, _) in edges.entries() {
                        match (sink, own.get(sink)) {
                            (Sink::Output(name), Some(_)) | (_, Some(Source::Input(name))) => {
                                return Err(Refused::Port(name.clone()));
                            }
                            _ => {}
                        }
                    }
                }
                Edit::Media(media) => {
                    let sound = |own| self.media.get(own).and_then(|medium| medium.sound);
                    let mut changed = media.entries().iter().map(|(own, _)| own);
                    if let Some(own) = changed.find(|own| sound(own).is_some_and(|sound| !sound.is_one())) {
                        return Err(Refused::Medium(*own));
                    }
                }
                Edit::Work(_) => {
                    if let Some(at) = self.work.entries.iter().position(|entry| !entry.is_one()) {
                        return Err(Refused::Entry(at));
                    }
                }
                _ => {}
            }
        }
        // A name stands with the thing that has it.
        let can_part = |edit: &Edit| {
            matches!(
                edit,
                Edit::Names(_) | Edit::Nodes(..) | Edit::NodeRows(..) | Edit::Definitions(_)
            )
        };
        if self.names.is_empty() || !edits.iter().any(can_part) {
            return Ok(());
        }
        let things = Numbers::of_graph(&self.graph)?;
        let mut names = self.names.entries().iter();
        let lost = names.find(|(id, name)| name.is_empty() || things.binary_search(id).is_err());
        lost.map_or(Ok(()), |(id, _)| Err(Refused::Name(*id)))
    }

    /// Takes edits back that have been made, the last one first.
    pub(crate) fn take_back(&mut self, edits: &mut [Edit]) {
        for edit in edits.iter_mut().rev() {
            // What stood there was there before, so that there is room for it, and that in which it stood is there again.
            let made = self.exchange(edit);
            debug_assert!(made.is_ok(), "{made:?}");
        }
    }

    /// Makes edits again that have been taken back.
    pub(crate) fn make_again(&mut self, edits: &mut [Edit]) {
        for edit in edits {
            let made = self.exchange(edit);
            debug_assert!(made.is_ok(), "{made:?}");
        }
    }
}

/// Whether the kind of a node has a name that stands for something else in a file.
fn is_misnamed(node: &Node) -> bool {
    matches!(&node.kind, Kind::BuiltIn(name) if ["lane", "subgraph"].contains(&name.as_str()))
}

/// The same of these, whatever they weigh.
pub(crate) fn refused_by(problems: Vec<(Weight, Problem)>) -> Refused {
    let mut all = Vec::new();
    if all.try_reserve_exact(problems.len()).is_err() {
        return Refused::Memory;
    }
    all.extend(problems.into_iter().map(|(_, problem)| problem));
    Refused::Problems(all)
}

fn refused<T>(problems: Vec<T>, each: fn(T) -> Problem) -> Refused {
    let mut all = Vec::new();
    if all.try_reserve_exact(problems.len()).is_err() {
        return Refused::Memory;
    }
    all.extend(problems.into_iter().map(each));
    Refused::Problems(all)
}

fn of_timeline(refusal: mutos_timeline::Refusal) -> Refused {
    match refusal {
        mutos_timeline::Refusal::Memory => Refused::Memory,
        mutos_timeline::Refusal::Problems(problems) => refused(problems, Problem::Timeline),
    }
}

impl Edit {
    /// Whether what it changes can make something wrong in the graph.
    const fn concerns_graph(&self) -> bool {
        matches!(
            self,
            Self::Nodes(..)
                | Self::NodeRows(..)
                | Self::Settings(..)
                | Self::NodeGoesBy(..)
                | Self::Edges(..)
                | Self::Definitions(..)
                | Self::Inputs(..)
                | Self::Outputs(..)
                | Self::Parameters(..)
                | Self::Lanes(..)
                // Nodes go by them too.
                | Self::Guides(..)
        )
    }

    /// The numbers of lanes that come or go, or of nodes that may be those of some.
    fn lanes_and_nodes(&self) -> impl Iterator<Item = Id> {
        let nodes = match self {
            Self::Nodes(None, nodes) => nodes.entries(),
            _ => &[],
        };
        let lanes = match self {
            Self::Lanes(lanes) => lanes.entries(),
            _ => &[],
        };
        nodes.iter().map(|(id, _)| *id).chain(lanes.iter().map(|(id, _)| *id))
    }

    /// Whether it changes something in the timeline of which others tell.
    const fn concerns_other_lanes(&self) -> bool {
        matches!(
            self,
            Self::Scales(..)
                | Self::Steps(..)
                | Self::Rows(..)
                | Self::Statements(..)
                | Self::Guides(..)
                | Self::GoesBy(..)
                | Self::Order(..)
                | Self::Lanes(..)
                | Self::LaneGoesBy(..)
                | Self::Layers(..)
                | Self::LayerChoices(..)
        )
    }

    /// Looks at each part of a lane that it changes, of which nothing else tells, until one is wrong.
    fn check_parts(&self, look: impl Fn(Id, &Part) -> Result<(), Refused>) -> Result<(), Refused> {
        match self {
            Self::Notes(lane, layer, notes) => {
                let mut notes = notes.entries().iter();
                notes.try_for_each(|(id, _)| look(*lane, &Part::Note(*layer, *id)))
            }
            Self::LayerControls(lane, layer, controls) => {
                let mut controls = controls.entries().iter();
                controls.try_for_each(|(control, _)| look(*lane, &Part::Control(*layer, control.clone())))
            }
            Self::LayerPoints(lane, layer, control, _) => look(*lane, &Part::Control(*layer, control.clone())),
            Self::Points(lane, points) => {
                let mut points = points.entries().iter();
                points.try_for_each(|(at, _)| look(*lane, &Part::Point(*at)))
            }
            Self::Clips(lane, clips) => {
                let mut clips = clips.entries().iter();
                clips.try_for_each(|(id, _)| look(*lane, &Part::Clip(*id)))
            }
            Self::Frame(lane, id, _)
            | Self::Takes(lane, id, _)
            | Self::TakeChoices(lane, id, _)
            | Self::ClipControls(lane, id, _)
            | Self::ClipPoints(lane, id, ..) => look(*lane, &Part::Clip(*id)),
            Self::Marks(lane, marks) => {
                let mut marks = marks.entries().iter();
                marks.try_for_each(|(id, _)| look(*lane, &Part::Mark(*id)))
            }
            _ => Ok(()),
        }
    }
}
