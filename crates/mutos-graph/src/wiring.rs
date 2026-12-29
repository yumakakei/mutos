// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The second part of the check: whether signals go round for ever, how many nodes there are once the subgraphs are
//! expanded, and by which ways a signal gets through a definition (docs/DESIGN.md §3.4).
//!
//! Nothing is expanded for it. A network is looked at as if each instance in it were as many small nodes as it has output
//! ports, each fed by the input ports from which a signal gets to that output. Signals of the expanded graph go round if and
//! only if they do so in one of the networks looked at in this way: take the innermost network that has the whole of a
//! circle, and the part of the circle in each of its instances is a way from one of the instance's inputs to one of its
//! outputs.

use std::collections::TryReserveError;

use crate::problem::What;
use crate::table::{filled, push};
use crate::{
    Constant, Definition, Entrance, Id, Kind, Name, Network, Node, Output, Setting, Sink, Slot, Source, Table, Value,
};

/// What the wiring of a network comes to.
#[derive(Debug, Default)]
pub(crate) struct Wiring<'a> {
    /// Of each node, by its place in the table: where it lies in the expansion.
    pub(crate) parts: Vec<Part>,
    /// How many nodes there are in the expansion.
    pub(crate) size: usize,
    /// Of each node, its first station.
    first: Vec<usize>,
    /// The stations, each after all from which something comes to it. A station is a node that is no instance, or an output
    /// port of an instance.
    pub(crate) order: Vec<usize>,
    /// Of each station that is a port of an instance, where its signal begins.
    origins: Vec<Origin<'a>>,
    /// Of each output port of the definition, by its place in the table, the input ports from which a signal gets there.
    reach: Vec<Vec<usize>>,
    /// Of each output port of the definition, where its signal begins.
    pub(crate) gives: Vec<Origin<'a>>,
}

/// Where a node lies in the expansion of its network: the nodes that are no instances come first, in the order of the table,
/// and then what the instances are made of, one after the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// At this place.
    Node(usize),
    /// From this place on, by the definition at this place of its table.
    Instance { definition: usize, from: usize },
}

/// Where a signal begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin<'a> {
    /// Nowhere, as no edge leads there.
    Nothing,
    /// At a control input of an instance, which has this value, as nothing comes there.
    Constant(&'a Value),
    /// In the value that each instance of the definition sets for its structural parameter of this name.
    Outward(&'a Name),
    /// At the definition's input port of this place in the table.
    Input(usize),
    /// At a port of the node at this place of the expansion.
    Node { at: usize, slot: &'a Slot },
}

/// A network with what is known of the definitions of its instances.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wired<'a, 'w> {
    pub(crate) network: &'a Network,
    /// The input ports of the definition whose network it is, if it is one's.
    pub(crate) inputs: &'a Table<Name, Entrance>,
    pub(crate) definitions: &'a Table<Id, Definition>,
    /// The wirings of the definitions, by their places in the table: those of the instances are done.
    pub(crate) wirings: &'w [Wiring<'a>],
}

/// What a station is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Station {
    /// The node at this place of the network's table, which is no instance.
    Node(usize),
    /// An output port of the instance at a place of the table: of which definition, and at which place of its table.
    Port {
        node: usize,
        definition: usize,
        output: usize,
    },
}

impl<'a> Wired<'a, '_> {
    /// The station from which an edge comes; none where it comes from the definition's own inputs.
    fn station(&self, wiring: &Wiring<'a>, source: &Source) -> Option<usize> {
        let Source::Node(id, slot) = source else {
            return None;
        };
        let node = self.network.nodes.position(id)?;
        let port = match wiring.parts[node] {
            Part::Node(_) => 0,
            Part::Instance { definition, .. } => self.outputs(definition).position(&slot.name)?,
        };
        Some(wiring.first[node] + port)
    }

    fn outputs(&self, definition: usize) -> &'a Table<Name, Output> {
        &self.definitions.entries()[definition].1.outputs
    }

    /// How many ports there are by which something can come to a station. Of a node, only those that have an edge count.
    pub(crate) fn ports(&self, station: Station) -> usize {
        match station {
            Station::Node(node) => self.network.edges_into(self.network.nodes.entries()[node].0).len(),
            Station::Port { definition, output, .. } => self.wirings[definition].reach[output].len(),
        }
    }

    /// The edge into one of these ports, counted from 0, if there is one.
    pub(crate) fn edge(&self, station: Station, port: usize) -> Option<&'a (Sink, Source)> {
        let nodes = self.network.nodes.entries();
        match station {
            Station::Node(node) => self.network.edges_into(nodes[node].0).get(port),
            Station::Port {
                node,
                definition,
                output,
            } => {
                let input = *self.wirings[definition].reach[output].get(port)?;
                let name = &self.definitions.entries()[definition].1.inputs.entries()[input].0;
                self.network.edge_into(nodes[node].0, name)
            }
        }
    }

    /// Where the signal of an edge begins.
    pub(crate) fn origin(&self, wiring: &Wiring<'a>, source: &'a Source) -> Origin<'a> {
        let (id, slot) = match source {
            Source::Input(name) => return self.inputs.position(name).map_or(Origin::Nothing, Origin::Input),
            Source::Node(id, slot) => (id, slot),
        };
        match self.network.nodes.position(id).map(|node| wiring.parts[node]) {
            Some(Part::Node(at)) => Origin::Node { at, slot },
            _ => self
                .station(wiring, source)
                .map_or(Origin::Nothing, |station| wiring.origins[station]),
        }
    }

    /// Where what an instance gets at an input port begins: along the edge that leads there, or, where nothing comes to a
    /// control input, in the value that it has at the instance.
    pub(crate) fn entered(&self, wiring: &Wiring<'a>, node: usize, definition: usize, input: usize) -> Origin<'a> {
        let (id, node) = &self.network.nodes.entries()[node];
        let (name, entrance) = &self.definitions.entries()[definition].1.inputs.entries()[input];
        let edge = self.network.edge_into(*id, name);
        let origin = edge.map_or(Origin::Nothing, |(_, source)| self.origin(wiring, source));
        match (origin, entrance) {
            (Origin::Nothing, Entrance::Control { default, .. }) => {
                set_to(node, name).unwrap_or(Origin::Constant(default))
            }
            (origin, _) => origin,
        }
    }

    /// Where the value begins that an instance has for a structural parameter of its definition.
    fn outward(&self, node: usize, definition: usize, name: &Name) -> Origin<'a> {
        let node = &self.network.nodes.entries()[node].1;
        let parameter = self.definitions.entries()[definition].1.parameters.get(name);
        let default = || match &parameter?.default {
            Constant::Value(value) => Some(Origin::Constant(value)),
            _ => None,
        };
        set_to(node, name).or_else(default).unwrap_or(Origin::Nothing)
    }

    /// The wiring of the network, whose definition gives these outputs, or what is wrong with it.
    pub(crate) fn wiring(&self, outputs: &Table<Name, Output>) -> Result<Result<Wiring<'a>, What>, TryReserveError> {
        let mut wiring = Wiring::default();
        let Some(stations) = self.arrange(&mut wiring)? else {
            return Ok(Err(What::Size));
        };
        if let Some(circle) = self.put_in_order(&mut wiring, stations)? {
            return Ok(Err(What::Circle(circle)));
        }
        wiring.origins = filled(Origin::Nothing, stations)?;
        for at in 0..stations {
            let station = wiring.order[at];
            let Station::Port {
                node,
                definition,
                output,
            } = wiring.station(station)
            else {
                continue;
            };
            let Part::Instance { from, .. } = wiring.parts[node] else {
                continue;
            };
            wiring.origins[station] = match self.wirings[definition].gives[output] {
                Origin::Node { at, slot } => Origin::Node { at: from + at, slot },
                Origin::Input(input) => self.entered(&wiring, node, definition, input),
                Origin::Outward(name) => self.outward(node, definition, name),
                origin => origin,
            };
        }
        wiring.gives.try_reserve_exact(outputs.len())?;
        for (name, _) in outputs.entries() {
            let source = self.network.edges.get(&Sink::Output(name.clone()));
            let origin = source.map_or(Origin::Nothing, |source| self.origin(&wiring, source));
            wiring.gives.push(origin);
        }
        wiring.reach = self.reach(&wiring, stations, outputs)?;
        Ok(Ok(wiring))
    }

    /// Gives each node its place in the expansion and its stations, and tells how many of these there are; none where the
    /// nodes of the expansion cannot be counted.
    fn arrange(&self, wiring: &mut Wiring<'a>) -> Result<Option<usize>, TryReserveError> {
        let nodes = self.network.nodes.entries();
        let instance_of = |node: &Node| match node.kind {
            Kind::Subgraph(id) => self.definitions.position(&id),
            _ => None,
        };
        wiring.first.try_reserve_exact(nodes.len())?;
        let ports = nodes
            .iter()
            .map(|(_, node)| instance_of(node).map_or(1, |at| self.outputs(at).len()));
        let Some(stations) = lay_out(0, ports, |first| wiring.first.push(first)) else {
            return Ok(None);
        };
        // The nodes that are no instances come first in the expansion.
        wiring.parts.try_reserve_exact(nodes.len())?;
        let mut own = 0;
        for (_, node) in nodes {
            let part = match instance_of(node) {
                None => Part::Node(own),
                Some(definition) => Part::Instance { definition, from: 0 },
            };
            own += usize::from(matches!(part, Part::Node(_)));
            wiring.parts.push(part);
        }
        let mut instances = wiring.parts.iter_mut().filter_map(|part| match part {
            Part::Instance { from, .. } => Some(from),
            Part::Node(_) => None,
        });
        let sizes = nodes
            .iter()
            .filter_map(|(_, node)| Some(self.wirings[instance_of(node)?].size));
        let end = lay_out(own, sizes, |place| {
            if let Some(from) = instances.next() {
                *from = place;
            }
        });
        let Some(size) = end else {
            return Ok(None);
        };
        wiring.size = size;
        Ok(Some(stations))
    }

    /// Puts the stations in order, or gives the nodes of a circle.
    fn put_in_order(&self, wiring: &mut Wiring<'a>, stations: usize) -> Result<Option<Vec<Id>>, TryReserveError> {
        #[derive(Clone, Copy, PartialEq)]
        enum State {
            New,
            Open,
            Done,
        }
        let mut states = filled(State::New, stations)?;
        wiring.order.try_reserve_exact(stations)?;
        // A station, that from which something comes to it, and so on, each with the port at which it stands.
        let mut open: Vec<(usize, usize)> = Vec::new();
        for first in 0..stations {
            if states[first] == State::New {
                states[first] = State::Open;
                push(&mut open, (first, 0))?;
            }
            while let Some((station, port)) = open.last_mut() {
                let told = wiring.station(*station);
                if *port == self.ports(told) {
                    states[*station] = State::Done;
                    wiring.order.push(*station);
                    open.pop();
                    continue;
                }
                let edge = self.edge(told, *port);
                *port += 1;
                let Some(before) = edge.and_then(|(_, source)| self.station(wiring, source)) else {
                    continue;
                };
                match states[before] {
                    State::Done => {}
                    State::New => {
                        states[before] = State::Open;
                        push(&mut open, (before, 0))?;
                    }
                    State::Open => {
                        let from = open.iter().position(|(station, _)| *station == before).unwrap_or(0);
                        let mut circle = Vec::new();
                        circle.try_reserve_exact(open.len() - from)?;
                        circle.extend(open[from..].iter().rev().map(|(station, _)| {
                            let (Station::Node(node) | Station::Port { node, .. }) = wiring.station(*station);
                            self.network.nodes.entries()[node].0
                        }));
                        return Ok(Some(circle));
                    }
                }
            }
        }
        Ok(None)
    }

    /// The input ports from which a signal gets to each of the outputs, found for 64 input ports at a time.
    fn reach(
        &self,
        wiring: &Wiring<'a>,
        stations: usize,
        outputs: &Table<Name, Output>,
    ) -> Result<Vec<Vec<usize>>, TryReserveError> {
        let mut reach = Vec::new();
        reach.try_reserve_exact(outputs.len())?;
        reach.extend(outputs.entries().iter().map(|_| Vec::new()));
        let mut marks = filled(0_u64, stations)?;
        for from in (0..self.inputs.len()).step_by(64) {
            let mark = |marks: &[u64], source: &Source| match source {
                Source::Input(name) => {
                    let input = self.inputs.position(name).and_then(|input| input.checked_sub(from));
                    input.filter(|input| *input < 64).map_or(0, |input| 1 << input)
                }
                Source::Node(..) => self.station(wiring, source).map_or(0, |station| marks[station]),
            };
            for station in &wiring.order {
                let told = wiring.station(*station);
                let edges = (0..self.ports(told)).filter_map(|port| self.edge(told, port));
                marks[*station] = edges.fold(0, |all, (_, source)| all | mark(&marks, source));
            }
            for ((name, _), inputs) in outputs.entries().iter().zip(&mut reach) {
                let source = self.network.edges.get(&Sink::Output(name.clone()));
                let mut marks = source.map_or(0, |source| mark(&marks, source));
                while marks != 0 {
                    let input = usize::try_from(marks.trailing_zeros()).expect("a number below 64");
                    push(inputs, from + input)?;
                    marks &= marks - 1;
                }
            }
        }
        Ok(reach)
    }
}

/// Where the value begins to which an input or a structural parameter of an instance is set; none where it is set to none.
fn set_to<'a>(node: &'a Node, name: &Name) -> Option<Origin<'a>> {
    match node.settings.get(&name.clone().into())? {
        Setting::Constant(Constant::Value(value)) => Some(Origin::Constant(value)),
        Setting::Constant(_) => None,
        Setting::Outward(name) => Some(Origin::Outward(name)),
    }
}

/// Lays things of these sizes one after the other, from a place on: tells where each begins, and gives the place after the
/// last one. None where that is more than can be counted.
pub(crate) fn lay_out(from: usize, sizes: impl Iterator<Item = usize>, mut tell: impl FnMut(usize)) -> Option<usize> {
    let mut place = from;
    for size in sizes {
        tell(place);
        place = place.checked_add(size)?;
    }
    Some(place)
}

impl Wiring<'_> {
    /// What a station is.
    pub(crate) fn station(&self, station: usize) -> Station {
        let node = self.first.partition_point(|first| *first <= station) - 1;
        match self.parts[node] {
            Part::Node(_) => Station::Node(node),
            Part::Instance { definition, .. } => Station::Port {
                node,
                definition,
                output: station - self.first[node],
            },
        }
    }

    /// Whether a signal gets from an input port of the definition to an output port, by their places in the tables.
    pub(crate) fn reaches(&self, input: usize, output: usize) -> bool {
        self.reach[output].binary_search(&input).is_ok()
    }
}
