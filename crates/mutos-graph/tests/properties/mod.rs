// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the check of a graph and the expansion of its subgraphs keep, whatever the graph is, for the tests, which draw
//! bytes, and for the fuzz target, which is given any: they come to what going through every instance and along every edge
//! comes to ([`plain`]).

#![allow(dead_code, reason = "the fuzz target and each file of tests take what they need")]

pub mod kinds;
pub mod plain;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use mutos_graph::{
    By, Constant, Definition, Domain, Entrance, Feed, Graph, Id, Input as Takes, Kind, Name, Network, Node, Output,
    Parameter, Problem, Refusal, Role, Setting, Sink, Slot, Source, Space, Table, Type, Value, Weight, What,
};

use kinds::{TestKinds, default_of, layouts, name, slot, spaces};
use plain::{Given, Known, Plain};

/// The bytes that make up a graph, read from the front. After the last one there are zeros.
struct Input<'a>(&'a [u8]);

/// What gives and what takes something in a network that is being made.
struct Ends {
    sources: Vec<(Source, Type, usize)>,
    sinks: Vec<(Sink, Type, usize)>,
}

impl Input<'_> {
    fn byte(&mut self) -> usize {
        let (first, rest) = self.0.split_first().map_or((0, self.0), |(first, rest)| (*first, rest));
        self.0 = rest;
        first.into()
    }

    /// One of several, or none where there is none.
    fn pick<T: Clone>(&mut self, from: &[T]) -> Option<T> {
        let at = self.byte();
        (!from.is_empty()).then(|| from[at % from.len()].clone())
    }

    /// One of the spaces, and of the choices now and then a list that has one more.
    fn space(&mut self) -> Space {
        let (at, spaces) = (self.byte(), spaces());
        match &spaces[at % spaces.len()] {
            Space::Choice(_) if at >= 200 => kinds::more_choices(),
            space => space.clone(),
        }
    }

    /// Something of a domain. A value of a space is told by a number below 32.
    fn constant(&mut self, domain: &Domain, value: usize) -> Constant {
        match domain {
            Domain::Layouts => Constant::Layout(self.pick(&layouts()).expect("a layout")),
            Domain::Spaces => Constant::Space(self.space()),
            Domain::Values(Space::Switch) => Constant::Value(Value::Switch(!self.byte().is_multiple_of(2))),
            Domain::Unknown(_) => Constant::Unknown(text("7:9")),
            Domain::Things => Constant::Thing(Id::new([50, 2, 53, 1][self.byte() % 4]).expect("a number above 0")),
            Domain::Values(space) => Constant::Value(kinds::value_of(space, value)),
            _ => panic!("a domain of another sort"),
        }
    }

    /// The graph: up to three definitions, each with up to four nodes, and an uppermost network of up to five.
    fn graph(&mut self) -> Graph {
        let mut graph = Graph::default();
        let mut next = 1;
        let count = self.byte() % 4;
        let ids: Vec<Id> = (0..count).map(|_| self.number(&mut next)).collect();
        for at in 0..count {
            let mut definition = Definition::default();
            for port in 0..self.byte() % 4 {
                let kind = self.byte();
                let entrance = match kind % 8 {
                    _ if kind >= 250 => Entrance::Unknown(text("scene")),
                    0..=2 => Entrance::Audio(None),
                    3 => Entrance::Audio(self.pick(&layouts())),
                    4 => Entrance::Notes,
                    _ => {
                        let space = self.space();
                        let default = match (self.byte() % 64, &space) {
                            (62 | 63, Space::Choice(_)) => Value::Switch(true),
                            (62, Space::Switch) => Value::Choice(name("off")),
                            (62, _) => Value::Whole(3),
                            (63, _) => Value::Whole(0),
                            _ => default_of(&space),
                        };
                        Entrance::Control { space, default }
                    }
                };
                put(&mut definition.inputs, name(&format!("i{port}")), entrance);
            }
            for port in 0..self.byte() % 4 {
                let kind = self.byte();
                let output = match kind % 8 {
                    _ if kind >= 250 => Output::Unknown(text("scene")),
                    0..=3 => Output::Audio(None),
                    4 => Output::Audio(self.pick(&layouts())),
                    5 => Output::Notes,
                    _ => Output::Control(self.space()),
                };
                put(&mut definition.outputs, name(&format!("o{port}")), output);
            }
            for parameter in 0..self.byte() % 3 {
                let kind = self.byte();
                let domain = match kind % 4 {
                    _ if (240..248).contains(&kind) => Domain::Unknown(text("tables")),
                    0 => Domain::Layouts,
                    1 if kind >= 128 => Domain::Layouts,
                    1 => Domain::Things,
                    2 => Domain::Spaces,
                    _ if kind >= 192 => Domain::Values(Space::Switch),
                    _ => Domain::Values(self.space()),
                };
                let default = match (kind, &domain) {
                    (251, Domain::Values(_)) => Constant::Value(Value::Choice(name("on"))),
                    // Any may be none by default.
                    (0..=15 | 248, _) => kinds::none(),
                    // A file tells what this version does not know of a parameter all in one.
                    (_, Domain::Unknown(_)) => Constant::Unknown(text("")),
                    _ => self.constant(&domain, 0),
                };
                let of = if kind >= 252 { "i" } else { "p" };
                put(
                    &mut definition.parameters,
                    name(&format!("{of}{parameter}")),
                    Parameter { domain, default },
                );
            }
            let inner = if self.byte() % 32 == 31 { &ids[..] } else { &ids[..at] };
            let most = self.byte() % 5;
            definition.network = self.network(&graph, Some(&definition), inner, most, &mut next);
            put(&mut graph.definitions, ids[at], definition);
        }
        let most = self.byte() % 6;
        graph.network = self.network(&graph, None, &ids, most, &mut next);
        graph
    }

    /// The next number, or, seldom, one that was there before.
    fn number(&mut self, next: &mut u64) -> Id {
        let again = self.byte() == 255 && *next > 1;
        let number = if again { *next - 1 } else { *next };
        *next = number + 1;
        Id::new(number).expect("a number above 0")
    }

    fn network(
        &mut self,
        graph: &Graph,
        own: Option<&Definition>,
        inner: &[Id],
        most: usize,
        next: &mut u64,
    ) -> Network {
        let mut network = Network::default();
        for _ in 0..most {
            let id = self.number(next);
            let kind = match self.byte() % 32 {
                0..=15 => Kind::BuiltIn(name(kinds::NAMES[self.byte() % kinds::NAMES.len()])),
                16..=28 => match self.pick(inner) {
                    Some(id) => Kind::Subgraph(id),
                    None => Kind::BuiltIn(name("gain")),
                },
                29 => Kind::BuiltIn(name("of-a-later-version")),
                30 => Kind::Lane,
                _ => Kind::Subgraph(Id::new(1 + u64::from(self.byte() > 128)).expect("a number above 0")),
            };
            let rows = (0..self.byte() % 3).map(|_| self.number(next)).collect();
            let mut node = Node {
                rows,
                ..Node::new(kind)
            };
            self.set(graph, own, &mut node);
            self.go_by(own, &mut node);
            put(&mut network.nodes, id, node);
        }
        let ends = ends(graph, own, &network);
        for (sink, takes, at) in &ends.sinks {
            let how = self.byte();
            let fits = |(_, gives, from): &&(Source, Type, usize)| match how % 16 {
                0 => true,
                1 => gives == takes,
                _ => gives == takes && from < at,
            };
            let sources: Vec<Source> = ends
                .sources
                .iter()
                .filter(fits)
                .map(|(source, ..)| source.clone())
                .collect();
            let source = match how {
                252 => Some(Source::Node(Id::new(99).expect("a number"), slot("out"))),
                253 => Some(Source::Input(name("nothing"))),
                _ if how % 4 == 3 => None,
                _ => self.pick(&sources),
            };
            if let Some(source) = source {
                put(&mut network.edges, sink.clone(), source);
            }
        }
        if self.byte() == 255 {
            let sink = [Sink::Output(name("nothing")), Sink::Node(Id::FIRST, slot("nothing"))];
            let sink = self.pick(&sink).expect("a port");
            if let Some((source, ..)) = ends.sources.first() {
                put(&mut network.edges, sink, source.clone());
            }
        }
        network
    }

    /// Tells by which guide a node goes, of a few nodes.
    fn go_by(&mut self, own: Option<&Definition>, node: &mut Node) {
        while self.byte() >= 192 {
            let role = self.pick(&roles()).expect("a role");
            let by = match self.byte() % 8 {
                0 | 1 => By::None,
                2..=4 => By::Guide(Id::new([50, 51, 53, 99][self.byte() % 4]).expect("a number above 0")),
                _ => {
                    let outward = own.map_or(&[][..], |own| own.parameters.entries()).iter();
                    let outward: Vec<Name> = outward.map(|(name, _)| name.clone()).collect();
                    By::Outward(self.pick(&outward).unwrap_or_else(|| name("p0")))
                }
            };
            put(&mut node.goes_by, role, by);
        }
    }

    /// Sets some of what a node can be set to.
    fn set(&mut self, graph: &Graph, own: Option<&Definition>, node: &mut Node) {
        let mut can_be: Vec<(Slot, Domain, bool)> = Vec::new();
        if let Kind::Subgraph(id) = node.kind {
            if let Some(definition) = graph.definitions.get(&id) {
                for (name, entrance) in definition.inputs.entries() {
                    if let Entrance::Control { space, .. } = entrance {
                        can_be.push((name.clone().into(), Domain::Values(space.clone()), false));
                    }
                }
                for (name, parameter) in definition.parameters.entries() {
                    can_be.push((name.clone().into(), parameter.domain.clone(), true));
                }
            }
        } else if let Some(interface) = kinds::interface(node, &|_, parameter| parameter.default.clone()) {
            for (slot, input) in interface.inputs.entries() {
                if let Takes::Control { space, .. } = input {
                    can_be.push((slot.clone(), Domain::Values(space.clone()), false));
                }
            }
            for (slot, parameter) in interface.parameters.entries() {
                can_be.push((slot.clone(), parameter.domain.clone(), true));
            }
        }
        for (slot, domain, structural) in can_be {
            let how = self.byte();
            let outward = own.map_or(&[][..], |own| own.parameters.entries()).iter();
            let outward: Vec<Name> = outward
                .filter(|(_, own)| own.domain == domain)
                .map(|(name, _)| name.clone())
                .collect();
            let setting = match how % 8 {
                0..=2 => continue,
                3 | 4 if !outward.is_empty() => Setting::Outward(self.pick(&outward).expect("a name")),
                _ if how == 255 => Setting::Outward(name("p0")),
                _ if how == 231 => Setting::Constant(kinds::none()),
                _ if how == 223 => {
                    Setting::Constant(Constant::Value(kinds::fraction(-1 + 2 * i64::from(structural), 3)))
                }
                _ if how == 215 => Setting::Constant(Constant::Value(kinds::fraction(1, 3))),
                _ if how == 247 => Setting::Constant(Constant::Value(Value::Whole(1))),
                _ if how == 239 => Setting::Constant(Constant::Unknown(text("5:5"))),
                _ => Setting::Constant(self.constant(&domain, how / 8)),
            };
            put(&mut node.settings, slot, setting);
        }
        if self.byte() == 255 {
            let setting = Setting::Constant(Constant::Value(Value::Switch(false)));
            put(&mut node.settings, slot("nothing"), setting);
        }
    }
}

/// The roles for which the nodes of the tests tell a guide, and one that is none.
fn roles() -> [Role; 5] {
    let other = |text| Role::Other(name(text));
    [Role::Tempo, Role::Metre, Role::Tuning, other("verse"), other("tempo")]
}

fn text(written: &str) -> Arc<String> {
    Arc::new(written.to_owned())
}

fn put<K: Ord, V>(table: &mut Table<K, V>, key: K, value: V) {
    table.insert(key, value).expect("memory for an entry");
}

/// The ports of a network from which edges can come and to which they can lead, with their types, as far as they are known
/// without what is set from the outside, and the place of their node: those of the network's own inputs come first, and
/// those of its outputs last.
fn ends(graph: &Graph, own: Option<&Definition>, network: &Network) -> Ends {
    let entrance = |entrance: &Entrance| match entrance {
        // Of one that is not known, any type will do, as nothing fits there.
        Entrance::Audio(_) | Entrance::Unknown(_) => Type::Audio,
        Entrance::Notes => Type::Notes,
        Entrance::Control { space, .. } => Type::Control(space.clone()),
    };
    let output = |output: &Output| match output {
        Output::Audio(_) | Output::Unknown(_) => Type::Audio,
        Output::Notes => Type::Notes,
        Output::Control(space) => Type::Control(space.clone()),
    };
    let (mut sources, mut sinks) = (Vec::new(), Vec::new());
    for (name, input) in own.map_or(&[][..], |own| own.inputs.entries()) {
        sources.push((Source::Input(name.clone()), entrance(input), 0));
    }
    for (at, (id, node)) in network.nodes.entries().iter().enumerate() {
        let at = at + 1;
        if let Kind::Subgraph(definition) = &node.kind {
            let Some(definition) = graph.definitions.get(definition) else {
                continue;
            };
            for (name, given) in definition.outputs.entries() {
                sources.push((Source::Node(*id, name.clone().into()), output(given), at));
            }
            for (name, input) in definition.inputs.entries() {
                sinks.push((Sink::Node(*id, name.clone().into()), entrance(input), at));
            }
            continue;
        }
        let set = |name: &str, parameter: &Parameter| match node.settings.get(&slot(name)) {
            Some(Setting::Constant(constant)) if parameter.domain.holds(constant) => constant.clone(),
            _ => parameter.default.clone(),
        };
        let Some(interface) = kinds::interface(node, &set) else {
            sources.push((Source::Node(*id, slot("anything")), Type::Audio, at));
            sinks.push((Sink::Node(*id, slot("whatever")), Type::Notes, at));
            continue;
        };
        for (slot, given) in interface.outputs.entries() {
            sources.push((Source::Node(*id, slot.clone()), output(given), at));
        }
        for (slot, input) in interface.inputs.entries() {
            let takes = match input {
                Takes::Audio(_) => Type::Audio,
                Takes::Notes => Type::Notes,
                Takes::Control { space, .. } => Type::Control(space.clone()),
            };
            sinks.push((Sink::Node(*id, slot.clone()), takes, at));
        }
    }
    for (name, given) in own.map_or(&[][..], |own| own.outputs.entries()) {
        sinks.push((Sink::Output(name.clone()), output(given), usize::MAX));
    }
    Ends { sources, sinks }
}

/// Whether all is there of which a graph speaks, and there once, and no definition contains itself.
fn is_all_there(graph: &Graph) -> bool {
    let mut numbers = BTreeMap::new();
    let mut whole = true;
    let networks = graph
        .definitions
        .entries()
        .iter()
        .map(|(id, definition)| (Some(*id), Some(definition), &definition.network));
    for (id, own, network) in std::iter::once((None, None, &graph.network)).chain(networks) {
        *numbers.entry(id).or_insert(0) += 1;
        let ends = ends(graph, own, network);
        for (id, node) in network.nodes.entries() {
            node.rows
                .iter()
                .chain([id])
                .for_each(|id| *numbers.entry(Some(*id)).or_insert(0) += 1);
            whole &= match node.kind {
                Kind::Subgraph(id) => graph.definitions.get(&id).is_some(),
                Kind::Lane => own.is_none(),
                Kind::BuiltIn(_) => true,
            };
        }
        // An edge to or from a node that is no instance may name a port that only its parameters tell to be there.
        let is_plain = |id: &Id| matches!(network.nodes.get(id), Some(node) if !matches!(node.kind, Kind::Subgraph(_)));
        for (sink, source) in network.edges.entries() {
            whole &=
                matches!(sink, Sink::Node(id, _) if is_plain(id)) || ends.sinks.iter().any(|(other, ..)| other == sink);
            whole &= matches!(source, Source::Node(id, _) if is_plain(id))
                || ends.sources.iter().any(|(other, ..)| other == source);
        }
        if let Some(own) = own {
            whole &= own.inputs.entries().iter().all(|(name, entrance)| {
                let right = !matches!(entrance, Entrance::Control { space, default } if !plain::may_be(space, default));
                right && own.parameters.get(name).is_none()
            });
        }
    }
    whole
        && numbers.values().all(|count| *count == 1)
        && !graph
            .definitions
            .entries()
            .iter()
            .any(|(id, _)| contains(graph, *id, &mut BTreeSet::new()))
}

/// Whether a definition contains one of those in which it is already.
fn contains(graph: &Graph, id: Id, around: &mut BTreeSet<Id>) -> bool {
    let Some(definition) = graph.definitions.get(&id) else {
        return false;
    };
    if !around.insert(id) {
        return true;
    }
    let found = definition
        .network
        .nodes
        .entries()
        .iter()
        .any(|(_, node)| match node.kind {
            Kind::Subgraph(inner) => contains(graph, inner, around),
            _ => false,
        });
    around.remove(&id);
    found
}

/// The graph that bytes make up.
pub fn made_of(bytes: &[u8]) -> Graph {
    Input(bytes).graph()
}

/// The property that the fuzz target holds, on the graph that bytes make up.
pub fn graph(bytes: &[u8]) {
    holds(&made_of(bytes));
}

/// Whether the check of a graph and its expansion are what going through it comes to.
pub fn holds(graph: &Graph) {
    let result = graph.check(&TestKinds);
    let problems = match &result {
        Ok(_) => &[][..],
        Err(Refusal::Problems(problems)) => problems,
        Err(Refusal::Memory(error)) => panic!("{error}"),
    };
    assert!(result.is_ok() || !problems.is_empty(), "refused for nothing: {graph:?}");
    leaves_the_rest(graph, problems);
    let all = |kind: fn(&What) -> bool| !problems.is_empty() && problems.iter().all(|problem| kind(&problem.what));
    if !is_all_there(graph) {
        let of_structure = all(|what| {
            use What::{ContainsItself, Default, LaneWithin, NoDefinition, NoSink, NoSource, Number, SameName};
            matches!(
                what,
                Number(_)
                    | NoDefinition(_)
                    | ContainsItself(_)
                    | LaneWithin(_)
                    | Default(_)
                    | SameName(_)
                    | NoSource(_)
                    | NoSink(_)
            )
        });
        return assert!(of_structure, "something is not there, but {problems:?} in {graph:?}");
    }
    // The uppermost network, and each definition of which there is no instance.
    let networks = graph
        .definitions
        .entries()
        .iter()
        .map(|(_, definition)| &definition.network);
    let nodes = networks
        .chain([&graph.network])
        .flat_map(|network| network.nodes.entries());
    let used: BTreeSet<Id> = nodes
        .filter_map(|(_, node)| {
            if let Kind::Subgraph(id) = node.kind {
                Some(id)
            } else {
                None
            }
        })
        .collect();
    let unused = graph
        .definitions
        .entries()
        .iter()
        .map(|(id, _)| Some(*id))
        .filter(|id| id.is_none_or(|id| !used.contains(&id)));
    let roots: Vec<Plain<'_>> = [None]
        .into_iter()
        .chain(unused)
        .map(|root| Plain { graph, root })
        .collect();
    let goes_round = roots.iter().any(Plain::goes_round);
    let told = all(|what| matches!(what, What::Circle(_)));
    assert_eq!(goes_round, told, "whether signals go round: {problems:?} in {graph:?}");
    if goes_round {
        return;
    }
    let fits = roots.iter().try_for_each(Plain::fits_together);
    assert_eq!(fits.is_ok(), result.is_ok(), "{fits:?}, but {problems:?} in {graph:?}");
    let Ok(checked) = result else {
        return;
    };
    for (id, definition) in graph.definitions.entries() {
        let plain = Plain { graph, root: Some(*id) };
        for (input, _) in definition.inputs.entries() {
            for (output, _) in definition.outputs.entries() {
                let reaches = plain.reaches(input, output);
                assert_eq!(
                    checked.reaches(*id, input, output),
                    Some(reaches),
                    "{input} to {output} of {id} in {graph:?}"
                );
            }
        }
    }
    expands(graph, &checked);
}

/// Whether what is wrong or unknown in a graph keeps nothing else from being computed: the rest is right, it lacks what the
/// problems speak of and no more, and nothing of that can be put back. But an edge may fit then whose layouts did not, as what a
/// definition gives goes by the edges in it, of which one may have been left out.
fn leaves_the_rest(graph: &Graph, found: &[Problem]) {
    let is_whole = |problem: &Problem| problem.what.weight() == Weight::Whole;
    let rest = match graph.rest(&TestKinds) {
        Ok(rest) => rest,
        Err(Refusal::Problems(all)) => {
            assert!(
                all.iter().any(is_whole),
                "{all:?} keeps all of {graph:?} from being computed"
            );
            return assert!(
                found.iter().all(|problem| all.contains(problem)),
                "{found:?}, and then {all:?}"
            );
        }
        Err(Refusal::Memory(error)) => panic!("{error}"),
    };
    let aside = &rest.aside;
    assert!(!aside.iter().any(is_whole), "{aside:?} concerns all of {graph:?}");
    assert!(
        found.iter().all(|problem| aside.contains(problem)),
        "{found:?}, and then {aside:?}"
    );
    assert!(aside.is_sorted_by(|a, b| a < b), "{aside:?} is in no order");
    let mut without = copy_of(graph);
    for problem in aside {
        leave_out(&mut without, problem);
    }
    assert_eq!(rest.graph(), &without, "without {aside:?}");
    let left = without.check(&TestKinds).map(|_| ());
    assert!(left.is_ok(), "{left:?} without {aside:?} of {graph:?}");
    if aside.is_empty() {
        return assert!(found.is_empty() && std::ptr::eq(rest.graph(), graph), "{found:?}");
    }
    holds(&without);
    let is_of_layouts = |problem: &Problem| matches!(problem.what, What::Layout { .. });
    let mut others_gone = copy_of(graph);
    for problem in aside.iter().filter(|problem| !is_of_layouts(problem)) {
        leave_out(&mut others_gone, problem);
    }
    let left = match others_gone.check(&TestKinds) {
        Ok(_) => Vec::new(),
        Err(Refusal::Problems(problems)) => problems,
        Err(Refusal::Memory(error)) => panic!("{error}"),
    };
    for problem in aside {
        let fits_now = is_of_layouts(problem) && !left.contains(problem);
        let mut again = copy_of(&without);
        let what = put_back(&mut again, graph, problem);
        assert!(
            !what || fits_now || again.check(&TestKinds).is_err(),
            "{problem:?} is not in the way, but left out with {aside:?} of {graph:?}"
        );
    }
}

/// The network in which a problem lies.
fn network_of<'g>(graph: &'g mut Graph, problem: &Problem) -> &'g mut Network {
    match problem.within {
        None => &mut graph.network,
        Some(id) => &mut graph.definitions.get_mut(&id).expect("the definition").network,
    }
}

/// Which edge, which setting or which node a problem speaks of.
enum About<'p> {
    Edge(&'p Sink),
    Setting(Id, &'p Slot),
    Guide(Id, &'p Role),
    Node(Id),
}

fn about(problem: &Problem) -> About<'_> {
    match &problem.what {
        What::NoDefinition(id) | What::LaneWithin(id) => About::Node(*id),
        What::NoSource(sink)
        | What::NoSink(sink)
        | What::UnknownSource(sink)
        | What::UnknownSink(sink)
        | What::Type { sink, .. }
        | What::Layout { sink, .. } => About::Edge(sink),
        What::NoParameter(id, slot)
        | What::Setting(id, slot)
        | What::UnknownParameter(id, slot)
        | What::UnknownValue(id, slot) => About::Setting(*id, slot),
        What::GuideWithin(id, role)
        | What::NoGuide(id, role)
        | What::GoesBy(id, role)
        | What::UnknownRole(id, role) => About::Guide(*id, role),
        what => panic!("{what:?} speaks of nothing alone"),
    }
}

fn leave_out(graph: &mut Graph, problem: &Problem) {
    let network = network_of(graph, problem);
    match about(problem) {
        About::Edge(sink) => _ = network.edges.remove(sink),
        About::Setting(id, slot) => {
            // Its node may have been left out already.
            if let Some(node) = network.nodes.get_mut(&id) {
                node.settings.remove(slot);
            }
        }
        About::Guide(id, role) => {
            if let Some(node) = network.nodes.get_mut(&id) {
                node.goes_by.remove(role);
            }
        }
        About::Node(id) => {
            network.nodes.remove(&id);
            let at_it = |(sink, source): &&(Sink, Source)| {
                matches!(sink, Sink::Node(other, _) if *other == id)
                    || matches!(source, Source::Node(other, _) if *other == id)
            };
            let edges = network.edges.entries().iter().filter(at_it);
            let edges: Vec<Sink> = edges.map(|(sink, _)| sink.clone()).collect();
            for sink in edges {
                network.edges.remove(&sink);
            }
        }
    }
}

/// Puts what a problem speaks of back as it was, and tells whether it did: an edge to or from a node that has been left out
/// stays away.
fn put_back(graph: &mut Graph, whole: &Graph, problem: &Problem) -> bool {
    let old = match problem.within {
        None => &whole.network,
        Some(id) => &whole.definitions.get(&id).expect("the definition").network,
    };
    let network = network_of(graph, problem);
    match about(problem) {
        About::Edge(sink) => {
            let source = old.edges.get(sink).expect("the edge").clone();
            // One that a problem finds nowhere was in no table, and is still wrong; the others are there or gone.
            let was_left_out = |id: &Id| old.nodes.get(id).is_some() && network.nodes.get(id).is_none();
            let gone = matches!(sink, Sink::Node(id, _) if was_left_out(id))
                || matches!(&source, Source::Node(id, _) if was_left_out(id));
            if !gone {
                put(&mut network.edges, sink.clone(), source);
            }
            !gone
        }
        About::Setting(id, slot) => {
            let setting = old.nodes.get(&id).and_then(|node| node.settings.get(slot));
            let node = network.nodes.get_mut(&id);
            let is_there = node.is_some();
            if let (Some(node), Some(setting)) = (node, setting) {
                put(&mut node.settings, slot.clone(), setting.clone());
            }
            is_there
        }
        About::Guide(id, role) => {
            let by = old.nodes.get(&id).and_then(|node| node.goes_by.get(role));
            let node = network.nodes.get_mut(&id);
            let is_there = node.is_some();
            if let (Some(node), Some(by)) = (node, by) {
                put(&mut node.goes_by, role.clone(), by.clone());
            }
            is_there
        }
        About::Node(id) => {
            let node = copy_of_node(old.nodes.get(&id).expect("the node"));
            put(&mut network.nodes, id, node);
            true
        }
    }
}

fn copy_of_node(node: &Node) -> Node {
    Node {
        kind: node.kind.clone(),
        rows: node.rows.clone(),
        settings: node.settings.clone(),
        goes_by: node.goes_by.clone(),
    }
}

fn copy_of(graph: &Graph) -> Graph {
    let network = |network: &Network| Network {
        nodes: {
            let nodes = network.nodes.entries().iter();
            Table::of(nodes.map(|(id, node)| (*id, copy_of_node(node))).collect()).expect("different numbers")
        },
        edges: network.edges.clone(),
    };
    let definitions = graph.definitions.entries().iter().map(|(id, own)| {
        let copy = Definition {
            inputs: own.inputs.clone(),
            outputs: own.outputs.clone(),
            parameters: own.parameters.clone(),
            network: network(&own.network),
        };
        (*id, copy)
    });
    Graph {
        network: network(&graph.network),
        definitions: Table::of(definitions.collect()).expect("different numbers"),
    }
}

/// Whether the expansion of a graph has the nodes that going through its instances finds, each with what it is given, its
/// parameters and its layout.
fn expands(graph: &Graph, checked: &mutos_graph::Checked<'_>) {
    let plain = Plain { graph, root: None };
    let expansion = checked.expand().expect("memory for a small graph");
    let leaves = plain.leaves();
    assert_eq!(
        (expansion.nodes().len(), checked.size()),
        (leaves.len(), leaves.len()),
        "how many nodes: {graph:?}"
    );
    let (mut keys, mut known) = (Vec::new(), Known::new());
    for (at, (path, id)) in leaves.iter().enumerate() {
        let leaf = &expansion.nodes()[at];
        let mut within: Vec<Id> = expansion.within(at).collect();
        within.reverse();
        assert_eq!((&within, leaf.id), (path, *id), "node {at} of {graph:?}");
        let given = |feed: Feed<'_>| match feed {
            Feed::Nothing => Given::Nothing,
            Feed::Constant(value) => Given::Constant(value.clone()),
            Feed::Node { at, slot } => Given::Node(leaves[at].0.clone(), leaves[at].1, slot.clone()),
        };
        // A value is told as it is written, or as one of the space of a parameter through which it comes.
        let settled = |slot: &Slot, given: Given| match (leaf.interface.and_then(|own| own.inputs.get(slot)), given) {
            (Some(Takes::Control { space, .. }), Given::Constant(value)) => {
                let settled = space.settle(value);
                assert!(space.holds(&settled), "{settled:?} at {slot:?} of {id} in {graph:?}");
                (slot.clone(), Given::Constant(settled))
            }
            (_, given) => (slot.clone(), given),
        };
        let feeds = expansion.feeds(at).iter();
        let feeds: Vec<(Slot, Given)> = feeds.map(|(slot, feed)| settled(slot, given(*feed))).collect();
        let expected = plain.feeds(path, *id).into_iter();
        let expected: Vec<(Slot, Given)> = expected.map(|(slot, given)| settled(&slot, given)).collect();
        assert_eq!(feeds, expected, "what {id} at {path:?} is given in {graph:?}");
        let layout = plain.layout(path, *id, &mut known);
        assert_eq!(
            expansion.layout(at),
            layout.as_ref(),
            "the layout of {id} at {path:?} in {graph:?}"
        );
        for text in ["layout", "space", "linked", "tempo", "nothing"] {
            let constant = expansion.constant(at, &slot(text));
            assert_eq!(
                constant,
                plain.constant(path, *id, &slot(text)),
                "{text} of {id} at {path:?} in {graph:?}"
            );
        }
        for role in roles() {
            assert_eq!(
                expansion.guide(at, &role),
                plain.guide(path, *id, &role),
                "by which {role:?} {id} at {path:?} goes in {graph:?}"
            );
        }
        let key = feeds.iter().find(|(slot, _)| {
            let input = leaf.interface.and_then(|interface| interface.inputs.get(slot));
            input == Some(&Takes::Audio(mutos_graph::Takes::Key))
        });
        let key = key
            .and_then(|(_, given)| plain.layout_of(given, &mut known))
            .zip(layout);
        keys.extend(
            key.filter(|(key, layout)| key != layout)
                .map(|(key, layout)| (at, key, layout)),
        );
    }
    let mut told: Vec<_> = expansion
        .keys()
        .iter()
        .map(|key| (key.node, key.key.clone(), key.layout.clone()))
        .collect();
    told.sort();
    assert_eq!(told, keys, "keys of other layouts in {graph:?}");
    let mut done = BTreeSet::new();
    for &at in expansion.order() {
        for (_, feed) in expansion.feeds(at) {
            assert!(
                !matches!(feed, Feed::Node { at, .. } if !done.contains(at)),
                "{at} comes too early in {graph:?}"
            );
        }
        assert!(done.insert(at));
    }
    assert_eq!(done.len(), leaves.len(), "every node has its turn");
}
