// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What edits concern: which nodes may give something else, and which part of which lanes sounds otherwise. What has been
//! computed before of the rest still holds (docs/DESIGN.md §5.2).

use std::cmp::{max, min};
use std::collections::TryReserveError;

use mutos_graph::{Constant, Digest, Id, Network, Role, Setting, Sink, Slot, Table};
use mutos_timeline::{Beats, Clip, Content, ControlPoint, Guide, Lane, Note, Points, Position, Seconds};

use crate::edit::{Changes, Edit};
use crate::project::Project;
use crate::settings::{ProjectSetting, names};

/// From where to where something is, both ends told; without an end, up to the end of all.
type Range<T> = (T, Option<T>);

/// A part of a lane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent {
    /// From which beat to which.
    pub beats: Option<(Beats, Option<Beats>)>,
    /// From which second to which. Both parts count, as which beat falls on which second, the tempo tells.
    pub seconds: Option<(Seconds, Option<Seconds>)>,
}

/// What a step concerns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// These parts of the project.
    These(Parts),
    /// All of it, as a setting of the project has changed by which everything is computed. Or perhaps all, as there was no memory to
    /// tell which parts.
    All,
}

/// Parts of a project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// The nodes that are others, by their kind, their rows, the guides by which they go or the edges into them, and the definitions
    /// of which that holds. What comes after them is concerned too, and is not told here.
    pub nodes: Table<Id, ()>,
    /// What else nodes are set to, by the parameter or the input. Another value of an input of a control changes nothing but that,
    /// whereas another structural parameter may change the ports of the node, its memory and its delay.
    pub settings: Table<(Id, Slot), ()>,
    /// The guides that are others, or that tell of a scale that is another one. The nodes that go by them are concerned, which the
    /// graph tells ([`mutos_graph::Expansion::guide`]).
    pub guides: Table<Id, ()>,
    /// For what those lanes and nodes go by another guide of which nothing else tells it.
    pub roles: Table<Role, ()>,
    /// The parts of lanes that are others. None stands for a whole lane.
    pub lanes: Table<Id, Option<Extent>>,
}

fn joined<T: Ord + Copy>(one: Option<Range<T>>, other: Option<Range<T>>) -> Option<Range<T>> {
    let (Some((from, to)), Some((other_from, other_to))) = (one, other) else {
        return one.or(other);
    };
    let to = to.zip(other_to).map(|(to, other)| max(to, other));
    Some((min(from, other_from), to))
}

impl Extent {
    fn joined(self, other: Self) -> Self {
        Self {
            beats: joined(self.beats, other.beats),
            seconds: joined(self.seconds, other.seconds),
        }
    }

    const fn beats(from: Beats, to: Option<Beats>) -> Self {
        let (beats, seconds) = (Some((from, to)), None);
        Self { beats, seconds }
    }

    /// Where a note is heard, up to the release of its key. A note that is played by seconds is somewhere near its beat: all
    /// from there on counts.
    fn of_note(note: &Note) -> Self {
        match note.played {
            None => {
                let end = note.at.checked_add(note.length);
                // One that ends before it begins is wrong, and yet there.
                Self::beats(
                    end.map_or(note.at, |end| min(note.at, end)),
                    end.map(|end| max(note.at, end)),
                )
            }
            Some(_) => Self::beats(Beats::LEAST, None),
        }
    }

    /// Where a point holds: from the one before it, which leads to it, up to the next one.
    fn of_point(points: &Points, at: Beats) -> Self {
        let entries = points.0.entries();
        let before = entries.partition_point(|(place, _)| *place < at);
        let from = before.checked_sub(1).map_or(Beats::LEAST, |before| entries[before].0);
        let to = entries[before..]
            .iter()
            .map(|(place, _)| *place)
            .find(|place| *place > at);
        Self::beats(from, to)
    }

    /// Where a clip lies.
    fn of_clip(clip: &Clip) -> Self {
        let own = |second: Seconds| second.checked_sub(clip.anchor);
        match clip.at {
            // How many beats the clip lasts, the tempo tells.
            Position::Beat(_) => Self::beats(Beats::LEAST, None),
            Position::Second(at) => {
                let place = |second| own(second).and_then(|own| at.checked_add(own));
                // Likewise.
                let (first, last) = (min(clip.from, clip.to), max(clip.from, clip.to));
                let from = place(first).unwrap_or(Seconds::LEAST);
                let (beats, seconds) = (None, Some((from, place(last))));
                Self { beats, seconds }
            }
        }
    }
}

impl Default for Scope {
    fn default() -> Self {
        Self::These(Parts::default())
    }
}

impl Scope {
    /// Joins what edits concern, as the project stands: that is asked before they are made and after it.
    pub(crate) fn add(&mut self, project: &Project, edits: &[Edit]) {
        let is_all = |edit: &Edit| match edit {
            Edit::Project(settings) => {
                let mut settings = names(settings.entries()).filter_map(ProjectSetting::of);
                settings.any(ProjectSetting::is_heard)
            }
            _ => false,
        };
        if let Self::These(parts) = self
            && edits
                .iter()
                .any(|edit| is_all(edit) || parts.add(project, edit).is_err())
        {
            *self = Self::All;
        }
    }
}

/// Whether anything in a lane sounds otherwise by another guide for a role.
const fn is_heard(role: &Role) -> bool {
    matches!(role, Role::Tempo | Role::Tuning)
}

impl Parts {
    fn node(&mut self, id: Id) -> Result<(), TryReserveError> {
        self.nodes.insert(id, ()).map(|_| ())
    }

    /// Joins a part of a lane to what there is of it.
    fn part(&mut self, lane: Id, extent: Extent) -> Result<(), TryReserveError> {
        let joined = match self.lanes.get(&lane) {
            Some(None) => return Ok(()),
            Some(Some(old)) => old.joined(extent),
            None => extent,
        };
        self.lanes.insert(lane, Some(joined)).map(|_| ())
    }

    fn whole(&mut self, lane: Id) -> Result<(), TryReserveError> {
        self.lanes.insert(lane, None).map(|_| ())
    }

    /// All lanes that go by a guide for something that is heard.
    fn by(&mut self, project: &Project, is_one: impl Fn(&Lane) -> bool) -> Result<(), TryReserveError> {
        let lanes = project.timeline.lanes.entries().iter();
        lanes
            .filter(|(_, lane)| is_one(lane))
            .try_for_each(|(id, _)| self.whole(*id))
    }

    /// Joins what an edit of guides concerns, or of which one lanes and nodes go by, or of scales, of which guides tell.
    fn guided(&mut self, project: &Project, edit: &Edit) -> Result<(), TryReserveError> {
        let timeline = &project.timeline;
        match edit {
            Edit::Guides(guides) => {
                let mut all = guides.entries().iter();
                all.try_for_each(|(id, _)| self.guides.insert(*id, ()).map(|_| ()))?;
                self.by(project, |lane| {
                    let own = [Role::Tempo, Role::Tuning].map(|role| timeline.guide(Some(lane), &role));
                    own.iter()
                        .flatten()
                        .any(|own| guides.entries().iter().any(|(id, _)| id == own))
                })
            }
            Edit::GoesBy(guides) => {
                let roles = || guides.entries().iter().map(|(role, _)| role);
                roles().try_for_each(|role| self.roles.insert(role.clone(), ()).map(|_| ()))?;
                self.by(project, |lane| {
                    roles().any(|role| is_heard(role) && lane.goes_by.get(role).is_none())
                })
            }
            // The scale of a tuning tells how high its notes sound.
            Edit::Scales(scales) => {
                let is_one = |guide: &Guide| scales.entries().iter().any(|(id, _)| guide.tells_of(*id));
                let guides = timeline.guides.entries().iter();
                let mut guides = guides.filter(|(_, guide)| is_one(guide));
                guides.try_for_each(|(id, _)| self.guides.insert(*id, ()).map(|_| ()))?;
                self.by(project, |lane| {
                    let guide = timeline.guide(Some(lane), &Role::Tuning);
                    guide.and_then(|id| timeline.guides.get(&id)).is_some_and(is_one)
                })
            }
            _ => Ok(()),
        }
    }

    /// Joins what an edit concerns, as the project stands.
    fn add(&mut self, project: &Project, edit: &Edit) -> Result<(), TryReserveError> {
        let timeline = &project.timeline;
        let content = |lane: &Id| timeline.lanes.get(lane).map(|lane| &lane.content);
        let layer = |lane: &Id, id: &Id| match content(lane) {
            Some(Content::Notes(notes)) => notes.layers.get(id),
            _ => None,
        };
        let clip = |lane: &Id, id: &Id| match content(lane) {
            Some(Content::Audio(audio)) => audio.clips.get(id),
            _ => None,
        };
        match edit {
            Edit::Nodes(_, nodes) => nodes.entries().iter().try_for_each(|(id, _)| self.node(*id)),
            Edit::NodeRows(_, id, _)
            | Edit::NodeGoesBy(_, id, _)
            | Edit::Inputs(id, _)
            | Edit::Outputs(id, _)
            | Edit::Parameters(id, _) => self.node(*id),
            Edit::Edges(of, edges) => edges.entries().iter().try_for_each(|(sink, _)| match (sink, of) {
                (Sink::Node(id, _), _) | (Sink::Output(_), Some(id)) => self.node(*id),
                (Sink::Output(_), None) => Ok(()),
            }),
            Edit::Definitions(definitions) => {
                let mut definitions = definitions.entries().iter();
                definitions.try_for_each(|(id, _)| self.node(*id))
            }
            Edit::Settings(_, id, settings) => {
                let mut settings = settings.entries().iter();
                settings.try_for_each(|(slot, _)| self.settings.insert((*id, slot.clone()), ()).map(|_| ()))
            }
            Edit::Guides(_) | Edit::GoesBy(_) | Edit::Scales(_) => self.guided(project, edit),
            Edit::Lanes(lanes) => lanes.entries().iter().try_for_each(|(id, _)| self.whole(*id)),
            Edit::LaneGoesBy(id, guides) => {
                let is_one = guides.entries().iter().any(|(role, _)| is_heard(role));
                if is_one { self.whole(*id) } else { Ok(()) }
            }
            Edit::Layers(id, _) => self.whole(*id),
            Edit::LayerChoices(lane, layers) => {
                let first = layers.entries().first();
                first.map_or(Ok(()), |(at, _)| self.part(*lane, Extent::beats(*at, None)))
            }
            Edit::Notes(lane, id, notes) => {
                let Some(layer) = layer(lane, id) else { return Ok(()) };
                let there = notes.entries().iter().filter_map(|(id, _)| layer.notes.get(id));
                let extent = there.map(Extent::of_note).reduce(Extent::joined);
                extent.map_or(Ok(()), |extent| self.part(*lane, extent))
            }
            Edit::LayerControls(lane, ..) => self.whole(*lane),
            Edit::LayerPoints(lane, id, control, changes) => {
                let points = layer(lane, id).and_then(|layer| layer.controls.get(control));
                points.map_or(Ok(()), |points| self.points(*lane, points, changes))
            }
            Edit::Points(lane, changes) => match content(lane) {
                Some(Content::Control(control)) => self.points(*lane, &control.points, changes),
                _ => Ok(()),
            },
            Edit::Clips(lane, clips) => {
                let mut there = clips.entries().iter().filter_map(|(id, _)| clip(lane, id));
                there.try_for_each(|clip| self.clip(*lane, clip))
            }
            // A clip that moves takes the values with it that it has for other lanes.
            Edit::Frame(lane, id, _) => clip(lane, id).map_or(Ok(()), |clip| self.clip(*lane, clip)),
            Edit::Takes(lane, id, _) | Edit::TakeChoices(lane, id, _) | Edit::ClipPoints(lane, id, None, _) => {
                clip(lane, id).map_or(Ok(()), |clip| self.part(*lane, Extent::of_clip(clip)))
            }
            Edit::ClipControls(_, _, others) => others.entries().iter().try_for_each(|(other, _)| self.whole(*other)),
            Edit::ClipPoints(_, _, Some(other), _) => self.whole(*other),
            Edit::Media(media) => self.media(project, |own| media.has(own)),
            // A plugin has its state among its settings, as others have media there.
            Edit::States(states) => self.media(project, |own| states.has(own)),
            Edit::Project(..)
            | Edit::Steps(..)
            | Edit::Rows(..)
            | Edit::Statements(..)
            | Edit::Order(_)
            | Edit::LaneName(..)
            | Edit::Marks(..)
            | Edit::Names(..)
            | Edit::Places(..)
            | Edit::Work(_) => Ok(()),
        }
    }

    /// All that uses one of these media.
    fn media(&mut self, project: &Project, is_one: impl Fn(&Digest) -> bool) -> Result<(), TryReserveError> {
        self.by(project, |lane| {
            let Content::Audio(audio) = &lane.content else {
                return false;
            };
            let mut takes = audio.clips.entries().iter().flat_map(|(_, clip)| clip.takes.entries());
            takes.any(|(_, take)| is_one(&take.medium))
        })?;
        let is_set = |constant: &Constant| matches!(constant, Constant::Medium(own) if is_one(own));
        let mut network = |network: &Network| {
            let nodes = network.nodes.entries().iter().filter(|(_, node)| {
                let mut settings = node.settings.entries().iter();
                settings.any(|(_, setting)| matches!(setting, Setting::Constant(constant) if is_set(constant)))
            });
            nodes.map(|(id, _)| *id).try_for_each(|id| self.node(id))
        };
        network(&project.graph.network)?;
        let definitions = project.graph.definitions.entries();
        definitions
            .iter()
            .try_for_each(|(_, definition)| network(&definition.network))?;
        let mut definitions = definitions.iter().filter(|(_, definition)| {
            let mut parameters = definition.parameters.entries().iter();
            parameters.any(|(_, parameter)| is_set(&parameter.default))
        });
        definitions.try_for_each(|(id, _)| self.node(*id))
    }

    /// A clip with all that it has for other lanes.
    fn clip(&mut self, lane: Id, clip: &Clip) -> Result<(), TryReserveError> {
        self.part(lane, Extent::of_clip(clip))?;
        let mut others = clip.controls.entries().iter();
        others.try_for_each(|(other, _)| self.whole(*other))
    }

    /// Points of a lane, from the one before the first of them to the one behind the last.
    fn points(
        &mut self,
        lane: Id,
        points: &Points,
        changes: &Changes<Beats, ControlPoint>,
    ) -> Result<(), TryReserveError> {
        let ends = [changes.entries().first(), changes.entries().last()];
        let extents = ends.into_iter().flatten().map(|(at, _)| Extent::of_point(points, *at));
        extents
            .reduce(Extent::joined)
            .map_or(Ok(()), |extent| self.part(lane, extent))
    }
}
