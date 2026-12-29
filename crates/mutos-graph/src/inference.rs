// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The third part of the check: whether each port gets what it takes (docs/DESIGN.md §3.1, §3.4).
//!
//! The layouts of audio are found without expanding anything. A node that takes any layout has one unknown layout for all of
//! its ports, and so has each port of a definition that says none. An edge makes two of them the same. What comes of a
//! definition is which of its ports have the same layout, and which layouts these can be, and that holds at every instance:
//! one definition serves mono and stereo.
//!
//! A definition is looked at once for each way in which its structural parameters are set, as the ports of its nodes may
//! depend on them.

use std::collections::TryReserveError;

use crate::problem::{Problem, Type, What};
use crate::table::{filled, push};
use crate::wiring::{Wired, Wiring};
use crate::{
    Constant, Constants, Definition, Domain, Entrance, Graph, Id, Input, Interface, Kind, Kinds, Layout, Name, Network,
    Node, Output, Parameter, Setting, Sink, Slot, Source, Space, Table, Takes,
};

/// The network of a definition whose structural parameters are set in one way, or the uppermost network.
#[derive(Debug)]
pub(crate) struct Context {
    /// The definition's place in its table, if it is one's.
    pub(crate) definition: Option<usize>,
    /// What its structural parameters are set to, by their places in the table.
    pub(crate) set: Vec<Constant>,
    /// Of each node, by its place in the table, its ports; none of an instance and of a node of an unknown kind.
    pub(crate) interfaces: Vec<Option<Interface>>,
    /// Of each node that is an instance, the place of its context in the list of these.
    pub(crate) instances: Vec<Option<usize>>,
    signature: Signature,
}

/// What a definition says of the layouts of its ports.
#[derive(Debug, Default)]
struct Signature {
    /// Of each input port that takes audio, by its place in the table, the class to which it belongs.
    inputs: Vec<Option<usize>>,
    /// Of each output port that gives audio, the same.
    outputs: Vec<Option<usize>>,
    /// The classes of ports that have the same layout: which layouts it can be, any where none is told.
    classes: Vec<Option<Vec<Layout>>>,
}

/// Unknown layouts, some of which are the same.
#[derive(Debug, Default)]
struct Unknowns {
    /// Of each, one that is the same, down to that which stands for all of them and names itself.
    same: Vec<usize>,
    /// Of those that stand for others, which layouts it can be, any where none is told.
    sets: Vec<Option<Vec<Layout>>>,
}

impl Unknowns {
    /// Another one, which can be one of these.
    fn add(&mut self, set: Option<Vec<Layout>>) -> Result<usize, TryReserveError> {
        let new = self.same.len();
        push(&mut self.sets, set)?;
        push(&mut self.same, new)?;
        Ok(new)
    }

    /// That which stands for one.
    fn stands_for(&mut self, mut one: usize) -> usize {
        while self.same[one] != one {
            self.same[one] = self.same[self.same[one]];
            one = self.same[one];
        }
        one
    }

    /// Makes two the same, or gives the layouts that each can be, where they have none in common.
    fn unite(&mut self, a: usize, b: usize) -> Result<Option<[Vec<Layout>; 2]>, TryReserveError> {
        let (a, b) = (self.stands_for(a), self.stands_for(b));
        if a == b {
            return Ok(None);
        }
        let set = match (self.sets[a].take(), self.sets[b].take()) {
            (Some(one), Some(other)) => {
                let mut both = Vec::new();
                for layout in one.iter().filter(|layout| other.contains(layout)) {
                    push(&mut both, layout.clone())?;
                }
                if both.is_empty() {
                    let apart = [copied(&one)?, copied(&other)?];
                    (self.sets[a], self.sets[b]) = (Some(one), Some(other));
                    return Ok(Some(apart));
                }
                Some(both)
            }
            (one, other) => one.or(other),
        };
        self.same[b] = a;
        self.sets[a] = set;
        Ok(None)
    }
}

fn copied(layouts: &[Layout]) -> Result<Vec<Layout>, TryReserveError> {
    let mut list = Vec::new();
    list.try_reserve_exact(layouts.len())?;
    list.extend_from_slice(layouts);
    Ok(list)
}

/// What a port gives or takes: its type, and, of audio whose layout matters, which unknown it is.
struct Port {
    kind: Type,
    layout: Option<usize>,
}

/// What the uppermost network has: no parameters and no input ports.
pub(crate) const NO_PARAMETERS: &Table<Name, Parameter> = &Table::EMPTY;
pub(crate) const NO_INPUTS: &Table<Name, Entrance> = &Table::EMPTY;

/// The contexts in which the networks of a graph stand, and what is wrong in them.
pub(crate) struct Inference<'a, 'w> {
    pub(crate) graph: &'a Graph,
    pub(crate) whole: &'w Wiring<'a>,
    pub(crate) wirings: &'w [Wiring<'a>],
    pub(crate) kinds: &'w dyn Kinds,
    pub(crate) contexts: Vec<Context>,
    /// The contexts of definitions that are done, by the definition's place and what is set.
    known: Table<(usize, Vec<Constant>), usize>,
    pub(crate) problems: Vec<Problem>,
}

/// A context that is being made: its instances up to a node have theirs.
struct Frame {
    definition: Option<usize>,
    set: Vec<Constant>,
    instances: Vec<Option<usize>>,
    next: usize,
}

impl<'a, 'w> Inference<'a, 'w> {
    pub(crate) fn new(
        graph: &'a Graph,
        whole: &'w Wiring<'a>,
        wirings: &'w [Wiring<'a>],
        kinds: &'w dyn Kinds,
        problems: Vec<Problem>,
    ) -> Self {
        Self {
            graph,
            whole,
            wirings,
            kinds,
            contexts: Vec::new(),
            known: Table::EMPTY,
            problems,
        }
    }

    fn definition(&self, at: usize) -> &'a Definition {
        &self.graph.definitions.entries()[at].1
    }

    fn network(&self, definition: Option<usize>) -> &'a Network {
        definition.map_or(&self.graph.network, |at| &self.definition(at).network)
    }

    fn parameters(&self, definition: Option<usize>) -> &'a Table<Name, Parameter> {
        definition.map_or(NO_PARAMETERS, |at| &self.definition(at).parameters)
    }

    fn add(&mut self, definition: Option<usize>, what: What) -> Result<(), TryReserveError> {
        let within = definition.map(|at| self.graph.definitions.entries()[at].0);
        push(&mut self.problems, Problem { within, what })
    }

    /// Makes the context of the uppermost network, or of a definition with its defaults, and those of the instances in it,
    /// and gives its place in the list.
    pub(crate) fn enter(&mut self, definition: Option<usize>) -> Result<usize, TryReserveError> {
        let mut set = Vec::new();
        for (_, parameter) in self.parameters(definition).entries() {
            push(&mut set, parameter.default.clone())?;
        }
        if let Some(known) = definition.and_then(|at| self.find(at, &set)) {
            return Ok(known);
        }
        let mut open = Vec::new();
        push(
            &mut open,
            Frame {
                definition,
                set,
                instances: Vec::new(),
                next: 0,
            },
        )?;
        let mut last = 0;
        while let Some(frame) = open.last_mut() {
            let nodes = self.network(frame.definition).nodes.entries();
            let Some((id, node)) = nodes.get(frame.next) else {
                let Some(frame) = open.pop() else { break };
                last = self.contexts.len();
                let key = match frame.definition {
                    None => None,
                    Some(at) => Some((at, copied_constants(&frame.set)?)),
                };
                let context = self.infer(frame)?;
                push(&mut self.contexts, context)?;
                if let Some(key) = key {
                    self.known.insert(key, last)?;
                }
                continue;
            };
            let inner = match node.kind {
                Kind::Subgraph(id) => self.graph.definitions.position(&id),
                _ => None,
            };
            let instance = match inner {
                None => None,
                Some(inner) => {
                    let set = self.set_at(frame, *id, node, inner)?;
                    let Some(known) = self.find(inner, &set) else {
                        push(
                            &mut open,
                            Frame {
                                definition: Some(inner),
                                set,
                                instances: Vec::new(),
                                next: 0,
                            },
                        )?;
                        continue;
                    };
                    Some(known)
                }
            };
            push(&mut frame.instances, instance)?;
            frame.next += 1;
        }
        Ok(last)
    }

    fn find(&self, definition: usize, set: &[Constant]) -> Option<usize> {
        let entries = self.known.entries();
        let at =
            entries.binary_search_by(|((other, constants), _)| (*other, constants.as_slice()).cmp(&(definition, set)));
        at.ok().map(|at| entries[at].1)
    }

    /// Whether a parameter of a node in a network can be set so.
    fn fits(&self, definition: Option<usize>, setting: &Setting, domain: &Domain) -> bool {
        match setting {
            Setting::Constant(constant) => domain.admits(constant),
            Setting::Outward(name) => {
                let parameter = self.parameters(definition).get(name);
                parameter.is_some_and(|parameter| domain.takes(&parameter.domain))
            }
        }
    }

    /// Whether a parameter that cannot be set so may be in a later version.
    fn may_fit(&self, definition: Option<usize>, setting: &Setting, domain: &Domain) -> bool {
        match setting {
            Setting::Constant(constant) => domain.may_admit(constant),
            Setting::Outward(name) => {
                let parameter = self.parameters(definition).get(name);
                parameter.is_some_and(|parameter| domain.may_take(&parameter.domain))
            }
        }
    }

    /// What an instance sets for the structural parameters of its definition.
    fn set_at(&mut self, frame: &Frame, id: Id, node: &Node, inner: usize) -> Result<Vec<Constant>, TryReserveError> {
        let definition = self.definition(inner);
        for (slot, setting) in node.settings.entries() {
            let plain = slot.row.is_none();
            let right = match (definition.inputs.get(&slot.name), definition.parameters.get(&slot.name)) {
                (Some(Entrance::Control { space, .. }), _) if plain => {
                    matches!(setting, Setting::Constant(Constant::Value(value)) if space.admits(value))
                }
                (_, Some(parameter)) if plain => self.fits(frame.definition, setting, &parameter.domain),
                (Some(Entrance::Unknown(_)), _) if plain => {
                    self.add(frame.definition, What::UnknownParameter(id, slot.clone()))?;
                    continue;
                }
                _ => {
                    self.add(frame.definition, What::NoParameter(id, slot.clone()))?;
                    continue;
                }
            };
            if !right {
                let may_be = match (definition.inputs.get(&slot.name), definition.parameters.get(&slot.name)) {
                    (Some(Entrance::Control { space, .. }), _) => may_be(space, setting),
                    (_, Some(parameter)) => self.may_fit(frame.definition, setting, &parameter.domain),
                    _ => false,
                };
                self.add(frame.definition, misfit(id, slot, may_be))?;
            }
        }
        let mut set = Vec::new();
        set.try_reserve_exact(definition.parameters.len())?;
        for (name, parameter) in definition.parameters.entries() {
            let setting = node.settings.get(&name.clone().into());
            let setting = setting.filter(|setting| self.fits(frame.definition, setting, &parameter.domain));
            let constant = match setting {
                Some(Setting::Constant(constant)) => Some(constant),
                Some(Setting::Outward(name)) => {
                    let at = self.parameters(frame.definition).position(name);
                    at.and_then(|at| frame.set.get(at))
                }
                None => None,
            };
            set.push(constant.unwrap_or(&parameter.default).clone());
        }
        Ok(set)
    }

    /// Finds the ports of the nodes of a network whose instances have their contexts, and looks at its edges.
    fn infer(&mut self, frame: Frame) -> Result<Context, TryReserveError> {
        let Frame {
            definition,
            set,
            instances,
            ..
        } = frame;
        let network = self.network(definition);
        let mut interfaces = Vec::new();
        interfaces.try_reserve_exact(network.nodes.len())?;
        for (id, node) in network.nodes.entries() {
            let constants = Constants {
                node,
                outward: self.parameters(definition),
                set: &set,
            };
            let interface = match node.kind {
                Kind::Subgraph(_) => None,
                _ => self.kinds.interface(*id, node, constants)?,
            };
            if let Some(interface) = &interface {
                self.settings(definition, *id, node, interface)?;
            }
            interfaces.push(interface);
        }
        let mut context = Context {
            definition,
            set,
            interfaces,
            instances,
            signature: Signature::default(),
        };
        context.signature = self.edges(&context)?;
        Ok(context)
    }

    /// Looks at what the parameters of a node are set to.
    fn settings(
        &mut self,
        definition: Option<usize>,
        id: Id,
        node: &Node,
        interface: &Interface,
    ) -> Result<(), TryReserveError> {
        for (slot, setting) in node.settings.entries() {
            let right = match (interface.inputs.get(slot), interface.parameters.get(slot)) {
                (Some(Input::Control { space, .. }), _) => {
                    matches!(setting, Setting::Constant(Constant::Value(value)) if space.admits(value))
                }
                (_, Some(parameter)) => self.fits(definition, setting, &parameter.domain),
                _ => {
                    self.add(definition, What::UnknownParameter(id, slot.clone()))?;
                    continue;
                }
            };
            if !right {
                let may_be = match (interface.inputs.get(slot), interface.parameters.get(slot)) {
                    (Some(Input::Control { space, .. }), _) => may_be(space, setting),
                    (_, Some(parameter)) => self.may_fit(definition, setting, &parameter.domain),
                    _ => false,
                };
                self.add(definition, misfit(id, slot, may_be))?;
            }
        }
        Ok(())
    }

    /// Looks at the edges of a network, and finds what it says of the layouts of its ports.
    fn edges(&mut self, context: &Context) -> Result<Signature, TryReserveError> {
        let network = self.network(context.definition);
        let own = context.definition.map(|at| self.definition(at));
        let wiring = context.definition.map_or(self.whole, |at| &self.wirings[at]);
        let mut unknowns = Unknowns::default();
        let mut signature = Signature::default();
        // First the unknowns of the definition's own ports, which are classes of their own for now.
        for (_, entrance) in own.map_or(&[][..], |own| own.inputs.entries()) {
            let input = match entrance {
                Entrance::Audio(layout) => Some(unknowns.add(one(layout.as_ref())?)?),
                _ => None,
            };
            push(&mut signature.inputs, input)?;
        }
        for (_, output) in own.map_or(&[][..], |own| own.outputs.entries()) {
            let output = match output {
                Output::Audio(layout) => Some(unknowns.add(one(layout.as_ref())?)?),
                _ => None,
            };
            push(&mut signature.outputs, output)?;
        }
        // Then those of the nodes: one of each, or as many as the definition of an instance has classes.
        let mut firsts = Vec::new();
        firsts.try_reserve_exact(network.nodes.len())?;
        for instance in &context.instances {
            firsts.push(unknowns.same.len());
            match instance {
                None => {
                    unknowns.add(None)?;
                }
                Some(instance) => {
                    for class in &self.contexts[*instance].signature.classes {
                        let set = class.as_ref().map(|set| copied(set)).transpose()?;
                        unknowns.add(set)?;
                    }
                }
            }
        }
        // The edges in the order in which the signals come, so that a layout is known where it does not fit, and then those
        // from which nothing gets to an output.
        let mut done = filled(false, network.edges.len())?;
        let wired = Wired {
            network,
            inputs: own.map_or(NO_INPUTS, |own| &own.inputs),
            definitions: &self.graph.definitions,
            wirings: self.wirings,
        };
        let mut ports = Ports {
            network,
            own,
            context,
            firsts: &firsts,
            unknowns,
            signature,
        };
        for station in &wiring.order {
            let station = wiring.station(*station);
            for edge in (0..wired.ports(station)).filter_map(|port| wired.edge(station, port)) {
                let Some(at) = network.edges.position(&edge.0) else {
                    continue;
                };
                if !std::mem::replace(&mut done[at], true) {
                    self.edge(&mut ports, edge)?;
                }
            }
        }
        for (edge, done) in network.edges.entries().iter().zip(&done) {
            if !done {
                self.edge(&mut ports, edge)?;
            }
        }
        ports.signature()
    }

    /// Looks at one edge.
    fn edge(&mut self, ports: &mut Ports<'a, '_>, (sink, source): &(Sink, Source)) -> Result<(), TryReserveError> {
        let definition = ports.context.definition;
        let (from, to) = (ports.given(self, source)?, ports.taken(self, sink)?);
        // That the nodes are there, and the ports of definitions, has been looked at before.
        if matches!(from, Told::Strange) {
            self.add(definition, What::UnknownSource(sink.clone()))?;
        }
        if matches!(to, Told::Strange) {
            self.add(definition, What::UnknownSink(sink.clone()))?;
        }
        let (Told::Port(from), Told::Port(to)) = (from, to) else {
            return Ok(());
        };
        let sink = || sink.clone();
        if !to.kind.takes(&from.kind) {
            let (sink, arrives, takes) = (sink(), from.kind, to.kind);
            return self.add(definition, What::Type { sink, arrives, takes });
        }
        if let (Some(from), Some(to)) = (from.layout, to.layout)
            && let Some([arrives, takes]) = ports.unknowns.unite(from, to)?
        {
            let sink = sink();
            self.add(definition, What::Layout { sink, arrives, takes })?;
        }
        Ok(())
    }
}

/// What is known of a port to which an edge refers.
enum Told {
    /// This version does not know it: the kind of its node has none of that name, or what it takes or gives is unknown.
    Strange,
    /// The node is of an unknown kind, so that it may be any.
    Unknown,
    /// This one.
    Port(Port),
}

/// The ports of a network and the unknown layouts of them.
struct Ports<'a, 'c> {
    network: &'a Network,
    own: Option<&'a Definition>,
    context: &'c Context,
    /// Of each node, its first unknown.
    firsts: &'c [usize],
    unknowns: Unknowns,
    signature: Signature,
}

impl Ports<'_, '_> {
    /// What the port gives at which an edge begins.
    fn given(&mut self, inference: &Inference<'_, '_>, source: &Source) -> Result<Told, TryReserveError> {
        let (id, slot) = match source {
            Source::Input(name) => {
                let input = self.own.and_then(|own| own.inputs.position(name));
                return Ok(self.own.zip(input).map_or(Told::Strange, |(own, input)| {
                    entrance(&own.inputs.entries()[input].1, self.signature.inputs[input])
                }));
            }
            Source::Node(id, slot) => (id, slot),
        };
        let Some(node) = self.network.nodes.position(id) else {
            return Ok(Told::Strange);
        };
        let first = self.firsts[node];
        if let Some(instance) = self.context.instances[node] {
            let instance = &inference.contexts[instance];
            let definition = instance.definition.map(|at| inference.definition(at));
            let output = definition.and_then(|definition| definition.outputs.position(&slot.name));
            return Ok(definition.zip(output).map_or(Told::Strange, |(definition, output)| {
                let class = instance.signature.outputs[output].map(|class| first + class);
                self::output(&definition.outputs.entries()[output].1, class)
            }));
        }
        let Some(interface) = &self.context.interfaces[node] else {
            return Ok(Told::Unknown);
        };
        let Some(given) = interface.outputs.get(slot) else {
            return Ok(Told::Strange);
        };
        let layout = match given {
            Output::Audio(Some(layout)) => Some(self.unknowns.add(one(Some(layout))?)?),
            _ => Some(first),
        };
        Ok(output(given, layout))
    }

    /// What the port takes to which an edge leads.
    fn taken(&mut self, inference: &Inference<'_, '_>, sink: &Sink) -> Result<Told, TryReserveError> {
        let (id, slot) = match sink {
            Sink::Output(name) => {
                let output = self.own.and_then(|own| own.outputs.position(name));
                return Ok(self.own.zip(output).map_or(Told::Strange, |(own, output)| {
                    self::output(&own.outputs.entries()[output].1, self.signature.outputs[output])
                }));
            }
            Sink::Node(id, slot) => (id, slot),
        };
        let Some(node) = self.network.nodes.position(id) else {
            return Ok(Told::Strange);
        };
        let first = self.firsts[node];
        if let Some(instance) = self.context.instances[node] {
            let instance = &inference.contexts[instance];
            let definition = instance.definition.map(|at| inference.definition(at));
            let input = definition.and_then(|definition| definition.inputs.position(&slot.name));
            return Ok(definition.zip(input).map_or(Told::Strange, |(definition, input)| {
                let class = instance.signature.inputs[input].map(|class| first + class);
                entrance(&definition.inputs.entries()[input].1, class)
            }));
        }
        let Some(interface) = &self.context.interfaces[node] else {
            return Ok(Told::Unknown);
        };
        let port = |kind, layout| Told::Port(Port { kind, layout });
        Ok(match interface.inputs.get(slot) {
            None => Told::Strange,
            Some(Input::Audio(Takes::Own)) => port(Type::Audio, Some(first)),
            Some(Input::Audio(Takes::Key)) => port(Type::Audio, None),
            Some(Input::Audio(Takes::OneOf(layouts))) => {
                let layout = self.unknowns.add(Some(copied(layouts)?))?;
                port(Type::Audio, Some(layout))
            }
            Some(Input::Notes) => port(Type::Notes, None),
            Some(Input::Control { space, .. }) => port(Type::Control(space.clone()), None),
        })
    }

    /// The signature: the unknowns that stand for the ports of the definition become its classes.
    fn signature(mut self) -> Result<Signature, TryReserveError> {
        let mut classes: Table<usize, usize> = Table::EMPTY;
        let mut signature = Signature::default();
        let ports = self.signature.inputs.iter_mut().chain(&mut self.signature.outputs);
        for unknown in ports.flatten() {
            let stands = self.unknowns.stands_for(*unknown);
            if let Some(class) = classes.get(&stands) {
                *unknown = *class;
                continue;
            }
            *unknown = signature.classes.len();
            classes.insert(stands, *unknown)?;
            push(&mut signature.classes, self.unknowns.sets[stands].take())?;
        }
        signature.inputs = self.signature.inputs;
        signature.outputs = self.signature.outputs;
        Ok(signature)
    }
}

/// The port of a definition that takes this, whose layout, if it takes audio, is that unknown.
fn entrance(entrance: &Entrance, layout: Option<usize>) -> Told {
    let (kind, layout) = match entrance {
        Entrance::Audio(_) => (Type::Audio, layout),
        Entrance::Notes => (Type::Notes, None),
        Entrance::Control { space, .. } => (Type::Control(space.clone()), None),
        Entrance::Unknown(_) => return Told::Strange,
    };
    Told::Port(Port { kind, layout })
}

/// The port that gives this, whose layout, if it gives audio, is that unknown.
fn output(output: &Output, layout: Option<usize>) -> Told {
    let (kind, layout) = match output {
        Output::Audio(_) => (Type::Audio, layout),
        Output::Notes => (Type::Notes, None),
        Output::Control(space) => (Type::Control(space.clone()), None),
        Output::Unknown(_) => return Told::Strange,
    };
    Told::Port(Port { kind, layout })
}

/// Whether an input of a control that cannot have what is set may have it in a later version.
fn may_be(space: &Space, setting: &Setting) -> bool {
    match setting {
        Setting::Constant(constant) => space.may_admit(constant),
        Setting::Outward(_) => false,
    }
}

/// What is wrong with a parameter that cannot be set as it is, by whether it may be in a later version.
fn misfit(id: Id, slot: &Slot, may_be: bool) -> What {
    if may_be {
        What::UnknownValue(id, slot.clone())
    } else {
        What::Setting(id, slot.clone())
    }
}

/// The set of one layout, or that of any.
fn one(layout: Option<&Layout>) -> Result<Option<Vec<Layout>>, TryReserveError> {
    layout.map(|layout| copied(std::slice::from_ref(layout))).transpose()
}

fn copied_constants(constants: &[Constant]) -> Result<Vec<Constant>, TryReserveError> {
    let mut list = Vec::new();
    list.try_reserve_exact(constants.len())?;
    list.extend_from_slice(constants);
    Ok(list)
}
