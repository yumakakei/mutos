// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The numbers that things have. Those of the graph and those of the timeline are looked at apart, as a lane and its node have
//! the same one.

use std::collections::TryReserveError;

use mutos_graph::{Definition, Graph, Id, Kind, Network, Node};
use mutos_timeline::{Clip, Content, Lane, Layer, Timeline};

use crate::edit::{Changes, Edit};
use crate::project::Project;

/// Where something has its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Space {
    Graph,
    Timeline,
}

type Found = Result<(), TryReserveError>;

fn put(all: &mut Vec<Id>, ids: impl Iterator<Item = Id>) -> Found {
    for id in ids {
        all.try_reserve(1)?;
        all.push(id);
    }
    Ok(())
}

fn of_node(all: &mut Vec<Id>, node: &Node) -> Found {
    put(all, node.rows.iter().copied())
}

fn of_network(all: &mut Vec<Id>, network: &Network) -> Found {
    for (id, node) in network.nodes.entries() {
        put(all, std::iter::once(*id))?;
        of_node(all, node)?;
    }
    Ok(())
}

fn of_definition(all: &mut Vec<Id>, definition: &Definition) -> Found {
    of_network(all, &definition.network)
}

fn of_layer(all: &mut Vec<Id>, layer: &Layer) -> Found {
    put(all, layer.notes.entries().iter().map(|(id, _)| *id))
}

fn of_clip(all: &mut Vec<Id>, clip: &Clip) -> Found {
    put(all, clip.takes.entries().iter().map(|(id, _)| *id))
}

fn of_lane(all: &mut Vec<Id>, lane: &Lane) -> Found {
    match &lane.content {
        Content::Notes(notes) => {
            for (id, layer) in notes.layers.entries() {
                put(all, std::iter::once(*id))?;
                of_layer(all, layer)?;
            }
            Ok(())
        }
        Content::Control(_) => Ok(()),
        Content::Audio(audio) => {
            for (id, clip) in audio.clips.entries() {
                put(all, std::iter::once(*id))?;
                of_clip(all, clip)?;
            }
            Ok(())
        }
        Content::Marks(marks) => put(all, marks.entries().iter().map(|(id, _)| *id)),
    }
}

impl Edit {
    /// Where the things have their numbers that it changes.
    pub(crate) const fn space(&self) -> Space {
        match self {
            Self::Nodes(..) | Self::NodeRows(..) | Self::Definitions(..) => Space::Graph,
            _ => Space::Timeline,
        }
    }

    /// The numbers of all that it holds, and those of what lies in that.
    pub(crate) fn numbers(&self, all: &mut Vec<Id>) -> Found {
        match self {
            Self::Nodes(_, nodes) => of_each(all, nodes, of_node),
            Self::NodeRows(_, _, rows) => put(all, rows.iter().copied()),
            Self::Definitions(definitions) => of_each(all, definitions, of_definition),
            Self::Scales(scales) => of_each(all, scales, |_, _| Ok(())),
            Self::Steps(steps) => of_each(all, steps, |_, _| Ok(())),
            Self::Rows(rows) => of_each(all, rows, |_, _| Ok(())),
            Self::Statements(statements) => of_each(all, statements, |_, _| Ok(())),
            Self::Guides(guides) => of_each(all, guides, |_, _| Ok(())),
            Self::Lanes(lanes) => of_each(all, lanes, of_lane),
            Self::Layers(_, layers) => of_each(all, layers, of_layer),
            Self::Notes(_, _, notes) => of_each(all, notes, |_, _| Ok(())),
            Self::Clips(_, clips) => of_each(all, clips, of_clip),
            Self::Takes(_, _, takes) => of_each(all, takes, |_, _| Ok(())),
            Self::Marks(_, marks) => of_each(all, marks, |_, _| Ok(())),
            _ => Ok(()),
        }
    }
}

/// The numbers of the things that changes hold, and of what lies in each of them.
fn of_each<T>(all: &mut Vec<Id>, changes: &Changes<Id, T>, within: impl Fn(&mut Vec<Id>, &T) -> Found) -> Found {
    let there = changes
        .entries()
        .iter()
        .filter_map(|(id, thing)| Some((id, thing.as_ref()?)));
    for (id, thing) in there {
        put(all, std::iter::once(*id))?;
        within(all, thing)?;
    }
    Ok(())
}

impl Project {
    /// How many things have this number, in the graph or in the timeline.
    pub(crate) fn count(&self, space: Space, id: Id) -> usize {
        let one = usize::from;
        match space {
            Space::Graph => {
                let definitions = self.graph.definitions.entries().iter();
                let networks = definitions.map(|(_, definition)| &definition.network);
                let of = |network: &Network| {
                    let rows = network.nodes.entries().iter().flat_map(|(_, node)| &node.rows);
                    one(network.nodes.get(&id).is_some()) + rows.filter(|row| **row == id).count()
                };
                let own = one(self.graph.definitions.get(&id).is_some()) + of(&self.graph.network);
                own + networks.map(of).sum::<usize>()
            }
            Space::Timeline => {
                let all = &self.timeline;
                let own = [
                    all.scales.get(&id).is_some(),
                    all.steps.get(&id).is_some(),
                    all.rows.get(&id).is_some(),
                    all.statements.get(&id).is_some(),
                    all.guides.get(&id).is_some(),
                    all.lanes.get(&id).is_some(),
                ];
                let within = all.lanes.entries().iter().map(|(_, lane)| match &lane.content {
                    Content::Notes(notes) => {
                        let layers = notes.layers.entries().iter();
                        let notes_of = layers.map(|(_, layer)| one(layer.notes.get(&id).is_some()));
                        one(notes.layers.get(&id).is_some()) + notes_of.sum::<usize>()
                    }
                    Content::Control(_) => 0,
                    Content::Audio(audio) => {
                        let clips = audio.clips.entries().iter();
                        let takes = clips.map(|(_, clip)| one(clip.takes.get(&id).is_some()));
                        one(audio.clips.get(&id).is_some()) + takes.sum::<usize>()
                    }
                    Content::Marks(marks) => one(marks.get(&id).is_some()),
                });
                own.into_iter().map(one).sum::<usize>() + within.sum::<usize>()
            }
        }
    }
}

/// All numbers of a project, in order.
pub(crate) struct Numbers {
    graph: Vec<Id>,
    timeline: Vec<Id>,
    /// Those that a lane and its node have both.
    pairs: Vec<Id>,
}

impl Numbers {
    /// Those of the graph, in order.
    pub(crate) fn of_graph(graph: &Graph) -> Result<Vec<Id>, TryReserveError> {
        let mut all = Vec::new();
        of_network(&mut all, &graph.network)?;
        for (id, definition) in graph.definitions.entries() {
            put(&mut all, std::iter::once(*id))?;
            of_definition(&mut all, definition)?;
        }
        all.sort_unstable();
        Ok(all)
    }

    pub(crate) fn of(project: &Project) -> Result<Self, TryReserveError> {
        let graph = Self::of_graph(&project.graph)?;
        let (mut all, mut pairs) = (Vec::new(), Vec::new());
        let Timeline {
            scales,
            steps,
            rows,
            statements,
            guides,
            lanes,
            ..
        } = &project.timeline;
        put(&mut all, scales.entries().iter().map(|(id, _)| *id))?;
        put(&mut all, steps.entries().iter().map(|(id, _)| *id))?;
        put(&mut all, rows.entries().iter().map(|(id, _)| *id))?;
        put(&mut all, statements.entries().iter().map(|(id, _)| *id))?;
        put(&mut all, guides.entries().iter().map(|(id, _)| *id))?;
        for (id, lane) in lanes.entries() {
            put(&mut all, std::iter::once(*id))?;
            of_lane(&mut all, lane)?;
            let node = project.graph.network.nodes.get(id);
            put(
                &mut pairs,
                node.filter(|node| node.kind == Kind::Lane).map(|_| *id).into_iter(),
            )?;
        }
        all.sort_unstable();
        let timeline = all;
        Ok(Self { graph, timeline, pairs })
    }

    /// The numbers that something in the graph and something in the timeline have both, as only a lane and its node may. Of
    /// those that come twice in one of the two, the check of that tells.
    pub(crate) fn shared(&self) -> impl Iterator<Item = Id> + '_ {
        let graph = self.graph.chunk_by(|a, b| a == b).map(|same| same[0]);
        graph.filter(|id| self.timeline.binary_search(id).is_ok() && self.pairs.binary_search(id).is_err())
    }

    /// The largest one, if there is any.
    pub(crate) fn last(&self) -> Option<Id> {
        self.graph.last().max(self.timeline.last()).copied()
    }
}
