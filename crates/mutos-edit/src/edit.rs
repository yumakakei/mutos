// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The edits: which entries of which table, and what comes to stand there.

use std::mem::swap;

use mutos_graph::{
    By, Constant, Definition, Digest, Entrance, Id, Name, Network, Node, Output, Parameter, Real, Role, Setting, Sink,
    Slot, Source, Table,
};
use mutos_timeline::{
    Beats, ChannelControl, Choice, Clip, Content, ControlPoint, Fade, Guide, Lane, Layer, Mark, Medium, Note, Notes,
    Points, Position, Row, Scale, Seconds, Statement, Steps, Take,
};

use crate::project::{Project, Refused};
use crate::work::Work;

/// What entries of one table come to hold, in the order of their keys: something, or nothing, where the entry goes. Where
/// that has been done, they have what stood there before.
#[derive(Clone, Debug, PartialEq)]
pub struct Changes<K, V>(pub(crate) Vec<(K, Option<V>)>);

impl<K: Ord, V> Changes<K, V> {
    /// That of one entry.
    #[must_use]
    pub fn one(key: K, value: Option<V>) -> Self {
        Self(vec![(key, value)])
    }

    /// Those of these entries, in whatever order they come; none where one of them comes twice.
    #[must_use]
    pub fn new(mut entries: Vec<(K, Option<V>)>) -> Option<Self> {
        entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        entries.is_sorted_by(|(a, _), (b, _)| a < b).then_some(Self(entries))
    }

    /// The entries.
    #[must_use]
    pub fn entries(&self) -> &[(K, Option<V>)] {
        &self.0
    }
}

/// A change of a project: of any entries of one table, or of something that is always there, such as the name of a lane.
///
/// An edit that has been made holds what stood there before.
#[derive(Debug, PartialEq)]
pub enum Edit {
    /// Nodes of the network of a definition, or of the uppermost one.
    Nodes(Option<Id>, Changes<Id, Node>),
    /// The rows of a node, in their order.
    NodeRows(Option<Id>, Id, Vec<Id>),
    /// What parameters and inputs of a node are set to.
    Settings(Option<Id>, Id, Changes<Slot, Setting>),
    /// The guides by which a node goes, or those by which nothing in it goes any more.
    NodeGoesBy(Option<Id>, Id, Changes<Role, By>),
    /// Edges, by the ports into which they lead.
    Edges(Option<Id>, Changes<Sink, Source>),
    /// Definitions of subgraphs.
    Definitions(Changes<Id, Definition>),
    /// Input ports of a definition.
    Inputs(Id, Changes<Name, Entrance>),
    /// Output ports of a definition.
    Outputs(Id, Changes<Name, Output>),
    /// Parameters of a definition.
    Parameters(Id, Changes<Name, Parameter>),
    /// Scales.
    Scales(Changes<Id, Scale>),
    /// Lists of other values.
    Steps(Changes<Id, Steps>),
    /// Rows.
    Rows(Changes<Id, Row>),
    /// Forms of rows that the music has.
    Statements(Changes<Id, Statement>),
    /// Guides.
    Guides(Changes<Id, Guide>),
    /// The guides by which the lanes go that do not tell it.
    GoesBy(Changes<Role, Id>),
    /// The order of the lanes on the screen.
    Order(Vec<Id>),
    /// Lanes.
    Lanes(Changes<Id, Lane>),
    /// The name of a lane, and its icon.
    LaneName(Id, String, Option<Name>),
    /// The guides by which a lane goes, or that it goes by none.
    LaneGoesBy(Id, Changes<Role, Option<Id>>),
    /// Layers of a lane of notes.
    Layers(Id, Changes<Id, Layer>),
    /// The layers that are heard from some beats on.
    LayerChoices(Id, Changes<Beats, Id>),
    /// Notes of a layer of a lane.
    Notes(Id, Id, Changes<Id, Note>),
    /// Controls of a layer of a lane.
    LayerControls(Id, Id, Changes<ChannelControl, Points>),
    /// Points of a control of a layer of a lane.
    LayerPoints(Id, Id, ChannelControl, Changes<Beats, ControlPoint>),
    /// Points of a lane of values.
    Points(Id, Changes<Beats, ControlPoint>),
    /// Clips of a lane.
    Clips(Id, Changes<Id, Clip>),
    /// The place, the ends, the level and the fades of a clip of a lane.
    Frame(Id, Id, Frame),
    /// Takes of a clip of a lane.
    Takes(Id, Id, Changes<Id, Take>),
    /// The takes that are heard from some seconds of a clip on.
    TakeChoices(Id, Id, Changes<Seconds, Choice>),
    /// What a clip has for lanes of values.
    ClipControls(Id, Id, Changes<Id, Points<Seconds>>),
    /// Points of the level of a clip, or of what it has for a lane of values.
    ClipPoints(Id, Id, Option<Id>, Changes<Seconds, ControlPoint>),
    /// Marks of a lane.
    Marks(Id, Changes<Id, Mark>),
    /// What the user calls nodes, rows and definitions.
    Names(Changes<Id, String>),
    /// Where nodes stand on the screen.
    Places(Changes<Id, [Real; 2]>),
    /// Settings of the project.
    Project(Changes<Name, Constant>),
    /// Media, by the digests of their files.
    Media(Changes<Digest, Medium>),
    /// States of plugins, by theirs.
    States(Changes<Digest, ()>),
    /// What is told of the work.
    Work(Work),
}

/// What of a clip is not in a table.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// Where it stands.
    pub at: Position,
    /// Which of its seconds stands there.
    pub anchor: Seconds,
    /// The second from which it is heard.
    pub from: Seconds,
    /// The second up to which it is heard.
    pub to: Seconds,
    /// Its level.
    pub level: Real,
    /// How it begins, and how it ends.
    pub fades: [Fade; 2],
}

impl Frame {
    /// That of a clip.
    #[must_use]
    pub const fn of(clip: &Clip) -> Self {
        Self {
            at: clip.at,
            anchor: clip.anchor,
            from: clip.from,
            to: clip.to,
            level: clip.level,
            fades: [clip.fade_in, clip.fade_out],
        }
    }

    fn exchange(&mut self, clip: &mut Clip) {
        swap(&mut self.at, &mut clip.at);
        swap(&mut self.anchor, &mut clip.anchor);
        swap(&mut self.from, &mut clip.from);
        swap(&mut self.to, &mut clip.to);
        swap(&mut self.level, &mut clip.level);
        let [begins, ends] = &mut self.fades;
        swap(begins, &mut clip.fade_in);
        swap(ends, &mut clip.fade_out);
    }
}

/// Exchanges what a table has with what it comes to have. Where there is no memory for it, neither is changed.
fn exchange<K: Ord + Clone, V>(table: &mut Table<K, V>, changes: &mut Changes<K, V>) -> Result<(), Refused> {
    Ok(table.exchange(&mut changes.0)?)
}

impl Project {
    fn network(&mut self, of: Option<Id>) -> Result<&mut Network, Refused> {
        match of {
            None => Ok(&mut self.graph.network),
            Some(id) => Ok(&mut self.definition(id)?.network),
        }
    }

    fn definition(&mut self, id: Id) -> Result<&mut Definition, Refused> {
        self.graph.definitions.get_mut(&id).ok_or(Refused::Nothing(id))
    }

    fn node(&mut self, of: Option<Id>, id: Id) -> Result<&mut Node, Refused> {
        self.network(of)?.nodes.get_mut(&id).ok_or(Refused::Nothing(id))
    }

    fn lane(&mut self, id: Id) -> Result<&mut Lane, Refused> {
        self.timeline.lanes.get_mut(&id).ok_or(Refused::Nothing(id))
    }

    fn notes(&mut self, lane: Id) -> Result<&mut Notes, Refused> {
        match &mut self.lane(lane)?.content {
            Content::Notes(notes) => Ok(notes),
            _ => Err(Refused::Sort(lane)),
        }
    }

    fn layer(&mut self, lane: Id, id: Id) -> Result<&mut Layer, Refused> {
        self.notes(lane)?.layers.get_mut(&id).ok_or(Refused::Nothing(id))
    }

    fn clips(&mut self, lane: Id) -> Result<&mut Table<Id, Clip>, Refused> {
        match &mut self.lane(lane)?.content {
            Content::Audio(audio) => Ok(&mut audio.clips),
            _ => Err(Refused::Sort(lane)),
        }
    }

    fn clip(&mut self, lane: Id, id: Id) -> Result<&mut Clip, Refused> {
        self.clips(lane)?.get_mut(&id).ok_or(Refused::Nothing(id))
    }

    /// Makes an edit, which gets what stood there before. Where that in which the entries stand is not there, or there is no
    /// memory for them, neither the project nor the edit is changed.
    pub(crate) fn exchange(&mut self, edit: &mut Edit) -> Result<(), Refused> {
        match edit {
            Edit::Nodes(of, nodes) => exchange(&mut self.network(*of)?.nodes, nodes),
            Edit::NodeRows(of, id, rows) => {
                swap(rows, &mut self.node(*of, *id)?.rows);
                Ok(())
            }
            Edit::Settings(of, id, settings) => exchange(&mut self.node(*of, *id)?.settings, settings),
            Edit::NodeGoesBy(of, id, guides) => exchange(&mut self.node(*of, *id)?.goes_by, guides),
            Edit::Edges(of, edges) => exchange(&mut self.network(*of)?.edges, edges),
            Edit::Definitions(definitions) => exchange(&mut self.graph.definitions, definitions),
            Edit::Inputs(id, inputs) => exchange(&mut self.definition(*id)?.inputs, inputs),
            Edit::Outputs(id, outputs) => exchange(&mut self.definition(*id)?.outputs, outputs),
            Edit::Parameters(id, parameters) => exchange(&mut self.definition(*id)?.parameters, parameters),
            Edit::Scales(scales) => exchange(&mut self.timeline.scales, scales),
            Edit::Steps(steps) => exchange(&mut self.timeline.steps, steps),
            Edit::Rows(rows) => exchange(&mut self.timeline.rows, rows),
            Edit::Statements(statements) => exchange(&mut self.timeline.statements, statements),
            Edit::Guides(guides) => exchange(&mut self.timeline.guides, guides),
            Edit::GoesBy(guides) => exchange(&mut self.timeline.goes_by, guides),
            Edit::Order(order) => {
                swap(order, &mut self.timeline.order);
                Ok(())
            }
            Edit::Lanes(lanes) => exchange(&mut self.timeline.lanes, lanes),
            Edit::LaneName(id, name, icon) => {
                let lane = self.lane(*id)?;
                swap(name, &mut lane.name);
                swap(icon, &mut lane.icon);
                Ok(())
            }
            Edit::LaneGoesBy(id, guides) => exchange(&mut self.lane(*id)?.goes_by, guides),
            Edit::Layers(lane, layers) => exchange(&mut self.notes(*lane)?.layers, layers),
            Edit::LayerChoices(lane, layers) => exchange(&mut self.notes(*lane)?.chosen, layers),
            Edit::Notes(lane, layer, notes) => exchange(&mut self.layer(*lane, *layer)?.notes, notes),
            Edit::LayerControls(lane, layer, controls) => exchange(&mut self.layer(*lane, *layer)?.controls, controls),
            Edit::LayerPoints(lane, layer, control, points) => {
                let table = self.layer(*lane, *layer)?.controls.get_mut(control);
                exchange(&mut table.ok_or(Refused::Nothing(*layer))?.0, points)
            }
            Edit::Points(lane, points) => match &mut self.lane(*lane)?.content {
                Content::Control(control) => exchange(&mut control.points.0, points),
                _ => Err(Refused::Sort(*lane)),
            },
            Edit::Clips(lane, clips) => exchange(self.clips(*lane)?, clips),
            Edit::Frame(lane, id, frame) => {
                frame.exchange(self.clip(*lane, *id)?);
                Ok(())
            }
            Edit::Takes(lane, clip, takes) => exchange(&mut self.clip(*lane, *clip)?.takes, takes),
            Edit::TakeChoices(lane, clip, takes) => exchange(&mut self.clip(*lane, *clip)?.chosen, takes),
            Edit::ClipControls(lane, clip, points) => exchange(&mut self.clip(*lane, *clip)?.controls, points),
            Edit::ClipPoints(lane, id, of, points) => {
                let clip = self.clip(*lane, *id)?;
                let table = match of {
                    None => &mut clip.levels,
                    Some(of) => clip.controls.get_mut(of).ok_or(Refused::Nothing(*id))?,
                };
                exchange(&mut table.0, points)
            }
            Edit::Marks(lane, marks) => match &mut self.lane(*lane)?.content {
                Content::Marks(table) => exchange(table, marks),
                _ => Err(Refused::Sort(*lane)),
            },
            Edit::Names(names) => exchange(&mut self.names, names),
            Edit::Places(places) => exchange(&mut self.places, places),
            Edit::Project(settings) => exchange(&mut self.settings, settings),
            Edit::Media(media) => exchange(&mut self.media, media),
            Edit::States(states) => exchange(&mut self.states, states),
            Edit::Work(work) => {
                swap(work, &mut self.work);
                Ok(())
            }
        }
    }
}
