// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a graph comes to, found by going through every instance of every definition and along every edge, without any of the
//! short cuts of the crate: the reference against which the tests hold it. It takes a time in proportion to the graph
//! expanded, and recurses in it.

use std::collections::{BTreeMap, BTreeSet};

use mutos_graph::{
    Constant, Definition, Domain, Entrance, Graph, Id, Input, Interface, Kind, Layout, Name, Network, Node, Output,
    Setting, Sink, Slot, Source, Space, Takes, Type, Value,
};

use super::kinds;

/// Where a network lies: the instances by which one gets there, from the outermost in.
pub type Path = Vec<Id>;

/// A port of the graph expanded.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Port {
    /// An input port of a node that is no instance.
    Into(Path, Id, Slot),
    /// An output port of one.
    OutOf(Path, Id, Slot),
    /// An input port of the instance at a path.
    Entrance(Path, Name),
    /// An output port of it.
    Exit(Path, Name),
}

/// Whether every value of the one space is one of the other: of the same, or of choices that are all among the other's.
fn is_among(given: &Space, taken: &Space) -> bool {
    let names = |space: &Space| match space {
        Space::Choice(names) => Some(names.iter().cloned().collect::<BTreeSet<Name>>()),
        _ => None,
    };
    match (names(given), names(taken)) {
        (Some(given), Some(taken)) => given.is_subset(&taken),
        _ => given == taken,
    }
}

/// The type of a port, and the layouts that it can have by itself.
type Told = (Type, Option<Vec<Layout>>);

/// The layouts found so far of nodes that are no instances. Many ways may lead to one node, more than could all be gone.
pub type Known = BTreeMap<(Path, Id), Option<Layout>>;

/// What an input port is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Given {
    Nothing,
    Constant(Value),
    Node(Path, Id, Slot),
}

/// The graph as seen from its uppermost network, or from a definition by itself.
#[derive(Clone, Copy, Debug)]
pub struct Plain<'a> {
    pub graph: &'a Graph,
    pub root: Option<Id>,
}

impl<'a> Plain<'a> {
    fn definition(&self, id: Id) -> &'a Definition {
        self.graph.definitions.get(&id).expect("a definition that is there")
    }

    /// The definition whose network lies at a path.
    pub fn own(&self, path: &[Id]) -> Option<&'a Definition> {
        let mut own = self.root.map(|id| self.definition(id));
        for id in path {
            let network = own.map_or(&self.graph.network, |own| &own.network);
            let Some(Kind::Subgraph(inner)) = network.nodes.get(id).map(|node| node.kind.clone()) else {
                panic!("{id} is no instance");
            };
            own = Some(self.definition(inner));
        }
        own
    }

    pub fn network(&self, path: &[Id]) -> &'a Network {
        self.own(path).map_or(&self.graph.network, |own| &own.network)
    }

    /// What the structural parameters of the definition at a path are set to there.
    fn set(&self, path: &[Id]) -> BTreeMap<Name, Constant> {
        let Some(own) = self.own(path) else {
            return BTreeMap::new();
        };
        let defaults = own
            .parameters
            .entries()
            .iter()
            .map(|(name, parameter)| (name.clone(), parameter.default.clone()));
        let mut set: BTreeMap<Name, Constant> = defaults.collect();
        let Some((id, outer)) = path.split_last() else {
            return set;
        };
        let node = self.network(outer).nodes.get(id).expect("the instance");
        let around = self.set(outer);
        for (name, value) in &mut set {
            let domain = &own.parameters.get(name).expect("the parameter").domain;
            let setting = node.settings.get(&name.clone().into());
            if let Some(setting) = setting.filter(|setting| self.fits(outer, setting, domain)) {
                *value = match setting {
                    Setting::Constant(constant) => constant.clone(),
                    Setting::Outward(name) => around[name].clone(),
                };
            }
        }
        set
    }

    /// Whether a structural parameter of a node at a path may be set so.
    fn fits(&self, path: &[Id], setting: &Setting, domain: &Domain) -> bool {
        match setting {
            Setting::Constant(constant) => match (domain, constant) {
                (Domain::Values(space), Constant::Value(value)) => may_be(space, value),
                _ => domain.holds(constant),
            },
            Setting::Outward(name) => {
                let own = self.own(path).and_then(|own| own.parameters.get(name));
                own.is_some_and(|parameter| match (&parameter.domain, domain) {
                    (Domain::Values(given), Domain::Values(taken)) => is_among(given, taken),
                    (_, Domain::Unknown(_)) => true,
                    (given, taken) => given == taken,
                })
            }
        }
    }

    /// The ports of a node at a path; none where its kind is not known.
    pub fn interface(&self, path: &[Id], node: &Node) -> Option<Interface> {
        let set = self.set(path);
        kinds::interface(node, &|name| match node.settings.get(&kinds::slot(name))? {
            Setting::Constant(constant) => Some(constant.clone()),
            Setting::Outward(name) => set.get(name).cloned(),
        })
    }

    /// The paths of all networks, each followed by those of the instances in it.
    pub fn paths(&self) -> Vec<Path> {
        self.paths_from(&[])
    }

    fn paths_from(&self, path: &[Id]) -> Vec<Path> {
        let mut paths = vec![path.to_vec()];
        for (id, node) in self.network(path).nodes.entries() {
            if matches!(node.kind, Kind::Subgraph(_)) {
                paths.extend(self.paths_from(&[path, &[*id]].concat()));
            }
        }
        paths
    }

    /// The nodes that are no instances, in the order of the paths and then of their numbers.
    pub fn leaves(&self) -> Vec<(Path, Id)> {
        let mut leaves = Vec::new();
        for path in self.paths() {
            for (id, node) in self.network(&path).nodes.entries() {
                if !matches!(node.kind, Kind::Subgraph(_)) {
                    leaves.push((path.clone(), *id));
                }
            }
        }
        leaves
    }

    fn is_instance(&self, path: &[Id], id: Id) -> bool {
        matches!(
            self.network(path).nodes.get(&id).map(|node| &node.kind),
            Some(Kind::Subgraph(_))
        )
    }

    fn port_of_source(&self, path: &Path, source: &Source) -> Port {
        match source {
            Source::Input(name) => Port::Entrance(path.clone(), name.clone()),
            Source::Node(id, slot) if self.is_instance(path, *id) => {
                Port::Exit([path.as_slice(), &[*id]].concat(), slot.name.clone())
            }
            Source::Node(id, slot) => Port::OutOf(path.clone(), *id, slot.clone()),
        }
    }

    fn port_of_sink(&self, path: &Path, sink: &Sink) -> Port {
        match sink {
            Sink::Output(name) => Port::Exit(path.clone(), name.clone()),
            Sink::Node(id, slot) if self.is_instance(path, *id) => {
                Port::Entrance([path.as_slice(), &[*id]].concat(), slot.name.clone())
            }
            Sink::Node(id, slot) => Port::Into(path.clone(), *id, slot.clone()),
        }
    }

    /// All edges, each from port to port.
    pub fn edges(&self) -> Vec<(Port, Port)> {
        let mut edges = Vec::new();
        for path in self.paths() {
            for (sink, source) in self.network(&path).edges.entries() {
                edges.push((self.port_of_source(&path, source), self.port_of_sink(&path, sink)));
            }
        }
        edges
    }

    /// Whether signals go round: whether a port or a node is left when all are taken away, again and again, to which nothing
    /// comes.
    pub fn goes_round(&self) -> bool {
        // A node is told by its port without a name of its own; all of its ports lead into it, and it to all of its outputs.
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
        enum Stop {
            Port(Port),
            Node(Path, Id),
        }
        let stop = |port: Port| match port {
            Port::Into(path, id, _) | Port::OutOf(path, id, _) => Stop::Node(path, id),
            port => Stop::Port(port),
        };
        let mut ways: BTreeSet<(Stop, Stop)> = self
            .edges()
            .into_iter()
            .map(|(from, to)| (stop(from), stop(to)))
            .collect();
        loop {
            let reached: BTreeSet<Stop> = ways.iter().map(|(_, to)| to.clone()).collect();
            let before = ways.len();
            ways.retain(|(from, _)| reached.contains(from));
            if ways.is_empty() {
                return false;
            }
            if ways.len() == before {
                return true;
            }
        }
    }

    /// Whether something gets from an input port of the definition that is looked at to an output port of it.
    pub fn reaches(&self, input: &Name, output: &Name) -> bool {
        let node = |port: &Port| match port {
            Port::Into(path, id, _) | Port::OutOf(path, id, _) => Some((path.clone(), *id)),
            _ => None,
        };
        let edges = self.edges();
        let mut reached = BTreeSet::from([Port::Entrance(Vec::new(), input.clone())]);
        loop {
            let nodes: BTreeSet<_> = reached.iter().filter_map(node).collect();
            let on = |from: &Port| reached.contains(from) || node(from).is_some_and(|node| nodes.contains(&node));
            let more: Vec<Port> = edges
                .iter()
                .filter(|(from, _)| on(from))
                .map(|(_, to)| to.clone())
                .collect();
            let before = reached.len();
            reached.extend(more);
            if reached.len() == before {
                return reached.contains(&Port::Exit(Vec::new(), output.clone()));
            }
        }
    }

    /// The type of a port, and the layouts that it can have by itself; none within where its node is of an unknown kind.
    fn told(&self, port: &Port) -> Result<Option<Told>, String> {
        let exact = |layout: &Option<Layout>| layout.clone().map(|layout| vec![layout]);
        let of_output = |output: &Output| match output {
            Output::Audio(layout) => Ok(Some((Type::Audio, exact(layout)))),
            Output::Notes => Ok(Some((Type::Notes, None))),
            Output::Control(space) => Ok(Some((Type::Control(space.clone()), None))),
            Output::Unknown(what) => Err(format!("{port:?} gives {what}")),
        };
        let missing = || format!("there is no {port:?}");
        match port {
            Port::Entrance(path, name) => match self
                .own(path)
                .and_then(|own| own.inputs.get(name))
                .ok_or_else(missing)?
            {
                Entrance::Audio(layout) => Ok(Some((Type::Audio, exact(layout)))),
                Entrance::Notes => Ok(Some((Type::Notes, None))),
                Entrance::Control { space, .. } => Ok(Some((Type::Control(space.clone()), None))),
                Entrance::Unknown(what) => Err(format!("{port:?} takes {what}")),
            },
            Port::Exit(path, name) => {
                let output = self
                    .own(path)
                    .and_then(|own| own.outputs.get(name))
                    .ok_or_else(missing)?;
                of_output(output)
            }
            Port::Into(path, id, slot) | Port::OutOf(path, id, slot) => {
                let node = self.network(path).nodes.get(id).ok_or_else(missing)?;
                let Some(interface) = self.interface(path, node) else {
                    return Ok(None);
                };
                if matches!(port, Port::OutOf(..)) {
                    return of_output(interface.outputs.get(slot).ok_or_else(missing)?);
                }
                Ok(Some(match interface.inputs.get(slot).ok_or_else(missing)? {
                    Input::Audio(Takes::OneOf(layouts)) => (Type::Audio, Some(layouts.clone())),
                    Input::Audio(_) => (Type::Audio, None),
                    Input::Notes => (Type::Notes, None),
                    Input::Control { space, .. } => (Type::Control(space.clone()), None),
                }))
            }
        }
    }

    /// Whether every port gets what it takes, and every parameter is set to what it can be; else what is wrong.
    pub fn fits_together(&self) -> Result<(), String> {
        self.settings()?;
        // Ports of the same layout: those that an edge joins, and those of a node that has one layout.
        let mut same: Vec<BTreeSet<Port>> = Vec::new();
        let mut join = |a: Port, b: Port| {
            let (mut joined, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut same)
                .into_iter()
                .partition(|set| set.contains(&a) || set.contains(&b));
            let mut all: BTreeSet<Port> = joined.iter_mut().flat_map(std::mem::take).collect();
            all.extend([a, b]);
            same = rest;
            same.push(all);
        };
        for (from, to) in self.edges() {
            let (Some((gives, _)), Some((takes, _))) = (self.told(&from)?, self.told(&to)?) else {
                continue;
            };
            let fits = match (&gives, &takes) {
                (Type::Control(from), Type::Control(to)) => is_among(from, to),
                _ => gives == takes,
            };
            if !fits {
                return Err(format!("{gives:?} goes from {from:?} to {to:?}, which takes {takes:?}"));
            }
            let is_key = match &to {
                Port::Into(path, id, slot) => {
                    let node = self.network(path).nodes.get(id).expect("the node");
                    let interface = self.interface(path, node).expect("a known kind");
                    interface.inputs.get(slot) == Some(&Input::Audio(Takes::Key))
                }
                _ => false,
            };
            if gives == Type::Audio && !is_key {
                join(from, to);
            }
        }
        for (path, id) in self.leaves() {
            let Some(interface) = self.interface(&path, self.network(&path).nodes.get(&id).expect("the node")) else {
                continue;
            };
            let own_in = interface
                .inputs
                .entries()
                .iter()
                .filter(|(_, input)| *input == Input::Audio(Takes::Own));
            let own_out = interface
                .outputs
                .entries()
                .iter()
                .filter(|(_, output)| *output == Output::Audio(None));
            let ports = own_in.map(|(slot, _)| Port::Into(path.clone(), id, slot.clone()));
            let ports: Vec<Port> = ports
                .chain(own_out.map(|(slot, _)| Port::OutOf(path.clone(), id, slot.clone())))
                .collect();
            for pair in ports.windows(2) {
                join(pair[0].clone(), pair[1].clone());
            }
        }
        for ports in same {
            let mut can_be: Option<Vec<Layout>> = None;
            for port in &ports {
                if let Some((_, Some(layouts))) = self.told(port)? {
                    can_be = Some(match can_be {
                        None => layouts,
                        Some(all) => all.into_iter().filter(|layout| layouts.contains(layout)).collect(),
                    });
                }
            }
            if can_be.is_some_and(|layouts| layouts.is_empty()) {
                return Err(format!("no layout is that of all of {ports:?}"));
            }
        }
        Ok(())
    }

    fn settings(&self) -> Result<(), String> {
        let of_control = |space: &Space, setting: &Setting| matches!(setting, Setting::Constant(Constant::Value(value)) if may_be(space, value));
        for path in self.paths() {
            for (id, node) in self.network(&path).nodes.entries() {
                let interface = self.interface(&path, node);
                for (slot, setting) in node.settings.entries() {
                    let right = if let Kind::Subgraph(definition) = node.kind {
                        let definition = self.definition(definition);
                        if slot.row.is_some() {
                            None
                        } else if let Some(Entrance::Control { space, .. }) = definition.inputs.get(&slot.name) {
                            Some(of_control(space, setting))
                        } else {
                            let parameter = definition.parameters.get(&slot.name);
                            parameter.map(|parameter| self.fits(&path, setting, &parameter.domain))
                        }
                    } else if let Some(interface) = &interface {
                        if let Some(Input::Control { space, .. }) = interface.inputs.get(slot) {
                            Some(of_control(space, setting))
                        } else {
                            let parameter = interface.parameters.get(slot);
                            parameter.map(|parameter| self.fits(&path, setting, &parameter.domain))
                        }
                    } else {
                        Some(true)
                    };
                    match right {
                        None => return Err(format!("{id} at {path:?} has no {slot:?}")),
                        Some(false) => return Err(format!("{slot:?} of {id} at {path:?} cannot be {setting:?}")),
                        Some(true) => {}
                    }
                }
            }
        }
        Ok(())
    }

    /// Where the signal of a source at a path begins, back along the edges.
    fn begin(&self, path: &Path, source: &Source) -> Given {
        match source {
            Source::Node(id, slot) if self.is_instance(path, *id) => {
                let inner = [path.as_slice(), &[*id]].concat();
                let edge = self.network(&inner).edges.get(&Sink::Output(slot.name.clone()));
                edge.map_or(Given::Nothing, |source| self.begin(&inner, source))
            }
            Source::Node(id, slot) => Given::Node(path.clone(), *id, slot.clone()),
            Source::Input(name) => {
                let Some((id, outer)) = path.split_last() else {
                    return Given::Nothing;
                };
                let outer = outer.to_vec();
                let slot: Slot = name.clone().into();
                let edge = self.network(&outer).edges.get(&Sink::Node(*id, slot.clone()));
                let given = edge.map_or(Given::Nothing, |source| self.begin(&outer, source));
                match (given, self.own(path).and_then(|own| own.inputs.get(name))) {
                    (Given::Nothing, Some(Entrance::Control { default, .. })) => {
                        let node = self.network(&outer).nodes.get(id).expect("the instance");
                        Given::Constant(own_value(node, &slot).unwrap_or_else(|| default.clone()))
                    }
                    (given, _) => given,
                }
            }
        }
    }

    /// What each input port of a node is given.
    pub fn feeds(&self, path: &Path, id: Id) -> Vec<(Slot, Given)> {
        let network = self.network(path);
        let node = network.nodes.get(&id).expect("the node");
        let given = |slot: &Slot| {
            let edge = network.edges.get(&Sink::Node(id, slot.clone()));
            edge.map_or(Given::Nothing, |source| self.begin(path, source))
        };
        let Some(interface) = self.interface(path, node) else {
            let sinks = network.edges.entries().iter().filter_map(|(sink, _)| match sink {
                Sink::Node(other, slot) if *other == id => Some((slot.clone(), given(slot))),
                _ => None,
            });
            return sinks.collect();
        };
        let feed = |(slot, input): &(Slot, Input)| {
            let given = match (given(slot), input) {
                (Given::Nothing, Input::Control { default, .. }) => {
                    Given::Constant(own_value(node, slot).unwrap_or_else(|| default.clone()))
                }
                (given, _) => given,
            };
            (slot.clone(), given)
        };
        interface.inputs.entries().iter().map(feed).collect()
    }

    /// The layout of what a port is given, where that is known.
    pub fn layout_of(&self, given: &Given, known: &mut Known) -> Option<Layout> {
        let Given::Node(path, id, slot) = given else {
            return None;
        };
        let interface = self.interface(path, self.network(path).nodes.get(id)?)?;
        match interface.outputs.get(slot)? {
            Output::Audio(Some(layout)) => Some(layout.clone()),
            Output::Audio(None) => self.layout(path, *id, known),
            _ => None,
        }
    }

    /// The layout that a node takes on.
    pub fn layout(&self, path: &Path, id: Id, known: &mut Known) -> Option<Layout> {
        let node = (path.clone(), id);
        if let Some(layout) = known.get(&node) {
            return layout.clone();
        }
        let interface = self.interface(path, self.network(path).nodes.get(&id)?)?;
        let own = |slot: &Slot| interface.inputs.get(slot) == Some(&Input::Audio(Takes::Own));
        let feeds = self.feeds(path, id).into_iter().filter(|(slot, _)| own(slot));
        let layout = feeds.into_iter().find_map(|(_, given)| self.layout_of(&given, known));
        known.insert(node, layout.clone());
        layout
    }

    /// What a structural parameter of a node is.
    pub fn constant(&self, path: &Path, id: Id, slot: &Slot) -> Option<Constant> {
        let node = self.network(path).nodes.get(&id)?;
        match node.settings.get(slot) {
            Some(Setting::Constant(constant)) => Some(constant.clone()),
            Some(Setting::Outward(name)) => self.set(path).get(name).cloned(),
            None => Some(self.interface(path, node)?.parameters.get(slot)?.default.clone()),
        }
    }
}

fn own_value(node: &Node, slot: &Slot) -> Option<Value> {
    match node.settings.get(slot) {
        Some(Setting::Constant(Constant::Value(value))) => Some(value.clone()),
        _ => None,
    }
}

/// Whether a value is one of a space, or a whole number that stands for one, or a switch or infinity for a choice of that name, or
/// such a choice for a switch.
pub fn may_be(space: &Space, value: &Value) -> bool {
    space.holds(value)
        || match (space, value) {
            (Space::Linear(_) | Space::Decibels | Space::Angle, Value::Whole(_)) => true,
            (Space::Logarithmic(_), Value::Whole(whole)) => *whole > 0,
            (Space::Switch, Value::Choice(name)) => ["on", "off"].contains(&name.as_str()),
            (Space::Choice(names), Value::Switch(on)) => {
                let written = if *on { "on" } else { "off" };
                names.iter().any(|name| name.as_str() == written)
            }
            (Space::Choice(names), Value::Number(number)) => {
                number.get() == f64::INFINITY && names.iter().any(|name| name.as_str() == "inf")
            }
            _ => false,
        }
}
