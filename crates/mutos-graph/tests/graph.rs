// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Graphs by hand: what is right, what is refused and why, and what comes of subgraphs, those among them that are nested very
//! deep and those that would have more nodes than any memory holds.

mod properties;

use std::sync::Arc;

use mutos_graph::{
    Checked, Constant, Definition, Domain, Entrance, Feed, Graph, Id, Kind, Layout, Network, Node, Output, Parameter,
    Problem, Refusal, Setting, Sink, Slot, Source, Table, Type, Value, Weight, What,
};
use properties::kinds::{TestKinds, layout, more_choices, name, number, row, slot, spaces};

fn id(number: u64) -> Id {
    Id::new(number).expect("a number above 0")
}

/// Puts a node into a network, and gives it for what is to be set there.
fn node(network: &mut Network, number: u64, kind: Kind) -> &mut Node {
    let node = Node {
        kind,
        rows: Vec::new(),
        settings: Table::default(),
    };
    network.nodes.insert(id(number), node).expect("memory for a node");
    network.nodes.get_mut(&id(number)).expect("the node")
}

fn built_in(network: &mut Network, number: u64, kind: &str) {
    node(network, number, Kind::BuiltIn(name(kind)));
}

/// A node that gives audio of a layout, or takes that alone.
fn of_layout(network: &mut Network, number: u64, kind: &str, layout: Layout) {
    let node = node(network, number, Kind::BuiltIn(name(kind)));
    set(node, "layout", Constant::Layout(layout));
}

fn set(node: &mut Node, slot: &str, constant: Constant) {
    let setting = Setting::Constant(constant);
    node.settings
        .insert(self::slot(slot), setting)
        .expect("memory for a setting");
}

/// Joins ports, each told by its node's number and its name, or by its name alone where it is one of the definition.
fn edge(network: &mut Network, from: &str, to: &str) {
    let port = |text: &str| match text.split_once('.') {
        None => (None, slot(text)),
        Some((node, port)) => {
            let (port, row) = port
                .split_once('#')
                .map_or((port, None), |(port, row)| (port, row.parse().ok()));
            let slot = row.map_or(slot(port), |number| self::row(port, id(number)));
            (Some(id(node.parse().expect("a number"))), slot)
        }
    };
    let source = match port(from) {
        (None, slot) => Source::Input(slot.name),
        (Some(id), slot) => Source::Node(id, slot),
    };
    let sink = match port(to) {
        (None, slot) => Sink::Output(slot.name),
        (Some(id), slot) => Sink::Node(id, slot),
    };
    network.edges.insert(sink, source).expect("memory for an edge");
}

fn define(graph: &mut Graph, number: u64, inputs: &[(&str, Entrance)], outputs: &[(&str, Output)], network: Network) {
    let mut definition = Definition {
        network,
        ..Definition::default()
    };
    for (port, entrance) in inputs {
        definition
            .inputs
            .insert(name(port), entrance.clone())
            .expect("memory for a port");
    }
    for (port, output) in outputs {
        definition
            .outputs
            .insert(name(port), output.clone())
            .expect("memory for a port");
    }
    graph
        .definitions
        .insert(id(number), definition)
        .expect("memory for a definition");
}

fn checked(graph: &Graph) -> Checked<'_> {
    graph.check(&TestKinds).unwrap_or_else(|refusal| panic!("{refusal:?}"))
}

fn problems(graph: &Graph) -> Vec<Problem> {
    match graph.check(&TestKinds) {
        Err(Refusal::Problems(problems)) => problems,
        other => panic!("{other:?}"),
    }
}

/// What is wrong in the uppermost network.
fn wrong(what: What) -> Vec<Problem> {
    vec![Problem { within: None, what }]
}

#[test]
fn a_mixer_takes_mono_and_stereo_and_a_sum_one_of_them() {
    let mut graph = Graph::default();
    let network = &mut graph.network;
    of_layout(network, 1, "source", layout("mono"));
    of_layout(network, 2, "source", layout("stereo"));
    built_in(network, 3, "gain");
    node(network, 4, Kind::BuiltIn(name("mixer"))).rows = vec![id(5), id(6)];
    edge(network, "1.out", "3.in");
    edge(network, "3.out", "4.in#5");
    edge(network, "2.out", "4.in#6");
    let checked = checked(&graph);
    let expansion = checked.expand().expect("memory");
    assert_eq!(
        expansion.layout(2),
        Some(&layout("mono")),
        "the gain takes on what it gets"
    );
    let given = expansion
        .feeds(3)
        .iter()
        .filter(|(_, feed)| matches!(feed, Feed::Node { .. }))
        .count();
    assert_eq!(
        (given, expansion.feeds(3).len()),
        (2, 4),
        "two signals, and two levels that are not driven"
    );

    let network = &mut graph.network;
    built_in(network, 7, "sum");
    edge(network, "1.out", "7.a");
    edge(network, "2.out", "7.b");
    assert_eq!(
        problems(&graph),
        wrong(What::Layout {
            sink: Sink::Node(id(7), slot("b")),
            arrives: vec![layout("stereo")],
            takes: vec![layout("mono")],
        })
    );
}

#[test]
fn a_port_takes_choices_that_are_among_its_own() {
    // An oscillator that gives one of two choices, into an adder of the same with one more, and the other way round.
    let (few, more) = (spaces()[4].clone(), more_choices());
    for (gives, takes, right) in [(&few, &more, true), (&more, &few, false), (&more, &more, true)] {
        let mut graph = Graph::default();
        let network = &mut graph.network;
        for (number, kind, space) in [(1, "lfo", gives), (2, "add", takes)] {
            let node = node(network, number, Kind::BuiltIn(name(kind)));
            set(node, "space", Constant::Space(space.clone()));
        }
        edge(network, "1.out", "2.a");
        assert_eq!(graph.check(&TestKinds).is_ok(), right, "{gives:?} into {takes:?}");
    }
}

#[test]
fn ports_take_their_type_and_no_other() {
    let mut graph = Graph::default();
    let network = &mut graph.network;
    built_in(network, 1, "source");
    built_in(network, 2, "synth");
    built_in(network, 3, "lfo");
    edge(network, "1.out", "2.in");
    edge(network, "3.out", "2.cutoff");
    let types: Vec<(Type, Type)> = problems(&graph)
        .into_iter()
        .map(|problem| match problem.what {
            What::Type { arrives, takes, .. } => (arrives, takes),
            other => panic!("{other:?}"),
        })
        .collect();
    let [decibels, hertz] = [0, 1].map(|at| Type::Control(spaces()[at].clone()));
    assert_eq!(
        types,
        [(decibels, hertz), (Type::Audio, Type::Notes)],
        "a level is no frequency"
    );
}

#[test]
fn one_subgraph_serves_every_layout() {
    let mut inside = Network::default();
    built_in(&mut inside, 11, "gain");
    built_in(&mut inside, 12, "gain");
    edge(&mut inside, "in", "11.in");
    edge(&mut inside, "11.out", "12.in");
    edge(&mut inside, "12.out", "out");
    let mut graph = Graph::default();
    let any = [("in", Entrance::Audio(None))];
    define(&mut graph, 10, &any, &[("out", Output::Audio(None))], inside);
    let network = &mut graph.network;
    for (at, layout) in [(1, "mono"), (4, "5.1")] {
        of_layout(network, at, "source", self::layout(layout));
        node(network, at + 1, Kind::Subgraph(id(10)));
        of_layout(network, at + 2, "only", self::layout(layout));
        edge(network, &format!("{at}.out"), &format!("{}.in", at + 1));
        edge(network, &format!("{}.out", at + 1), &format!("{}.in", at + 2));
    }
    let all = checked(&graph);
    assert_eq!(
        (all.size(), all.reaches(id(10), &name("in"), &name("out"))),
        (8, Some(true))
    );
    let expansion = all.expand().expect("memory");
    let within: Vec<(Vec<Id>, Option<&Layout>)> = (4..8)
        .map(|at| (expansion.within(at).collect(), expansion.layout(at)))
        .collect();
    let (mono, five) = (layout("mono"), layout("5.1"));
    let [first, second] = [(vec![id(2)], Some(&mono)), (vec![id(5)], Some(&five))];
    assert_eq!(within, [first.clone(), first, second.clone(), second]);

    // What the instance gives is what it gets, and that does not fit here.
    of_layout(&mut graph.network, 6, "only", layout("stereo"));
    let refused = wrong(What::Layout {
        sink: Sink::Node(id(6), slot("in")),
        arrives: vec![layout("5.1")],
        takes: vec![layout("stereo")],
    });
    assert_eq!(problems(&graph), refused);
}

#[test]
fn a_circle_may_lead_through_subgraphs_and_what_looks_like_one_may_be_none() {
    // Two ways through one subgraph that have nothing to do with each other.
    let mut inside = Network::default();
    built_in(&mut inside, 11, "gain");
    built_in(&mut inside, 12, "gain");
    for (at, way) in [(11, "a"), (12, "b")] {
        edge(&mut inside, way, &format!("{at}.in"));
        edge(&mut inside, &format!("{at}.out"), way);
    }
    let mut graph = Graph::default();
    let inputs = ["a", "b"].map(|port| (port, Entrance::Audio(None)));
    let outputs = ["a", "b"].map(|port| (port, Output::Audio(None)));
    define(&mut graph, 10, &inputs, &outputs, inside);
    let network = &mut graph.network;
    built_in(network, 1, "source");
    node(network, 2, Kind::Subgraph(id(10)));
    built_in(network, 3, "gain");
    edge(network, "1.out", "2.a");
    edge(network, "2.a", "3.in");
    edge(network, "3.out", "2.b");
    let all = checked(&graph);
    assert_eq!(all.reaches(id(10), &name("a"), &name("b")), Some(false));
    let order: Vec<Id> = all
        .expand()
        .expect("memory")
        .order()
        .iter()
        .map(|at| [1, 3, 11, 12][*at])
        .map(id)
        .collect();
    assert_eq!(order, [1, 11, 3, 12].map(id));

    // The other way round, the signal would come back to where it went in.
    edge(&mut graph.network, "3.out", "2.a");
    assert_eq!(problems(&graph), wrong(What::Circle(vec![id(3), id(2)])));
}

#[test]
fn wires_alone_can_make_a_circle_too() {
    let mut inside = Network::default();
    edge(&mut inside, "in", "out");
    let mut graph = Graph::default();
    let any = [("in", Entrance::Audio(None))];
    define(&mut graph, 10, &any, &[("out", Output::Audio(None))], inside);
    node(&mut graph.network, 1, Kind::Subgraph(id(10)));
    edge(&mut graph.network, "1.out", "1.in");
    assert_eq!(problems(&graph), wrong(What::Circle(vec![id(1)])));
}

#[test]
fn a_definition_may_have_any_number_of_ports() {
    // Each input goes through a gain to an output of its own, and two of them, far apart, to one more.
    let ports: Vec<String> = (0..150).map(|at| format!("p{at:03}")).collect();
    let mut inside = Network::default();
    for (at, port) in (1000..).zip(&ports) {
        built_in(&mut inside, at, "gain");
        edge(&mut inside, port, &format!("{at}.in"));
        edge(&mut inside, &format!("{at}.out"), port);
    }
    built_in(&mut inside, 2000, "sum");
    edge(&mut inside, "p003", "2000.a");
    edge(&mut inside, "p140", "2000.b");
    edge(&mut inside, "2000.out", "sum");
    let mut graph = Graph::default();
    let inputs: Vec<(&str, Entrance)> = ports
        .iter()
        .map(|port| (port.as_str(), Entrance::Audio(None)))
        .collect();
    let mut outputs: Vec<(&str, Output)> = ports.iter().map(|port| (port.as_str(), Output::Audio(None))).collect();
    outputs.push(("sum", Output::Audio(None)));
    define(&mut graph, 999, &inputs, &outputs, inside);
    let checked = checked(&graph);
    let reaches = |from: &str, to: &str| checked.reaches(id(999), &name(from), &name(to));
    for (at, port) in ports.iter().enumerate() {
        assert_eq!(reaches(port, "sum"), Some(at == 3 || at == 140), "{port}");
        assert!(ports.iter().all(|to| reaches(port, to) == Some(to == port)), "{port}");
    }
    assert_eq!((reaches("p150", "sum"), reaches("p003", "none")), (None, None));
}

#[test]
fn a_definition_cannot_contain_itself() {
    let mut graph = Graph::default();
    for (at, inner) in [(10, 20), (20, 30), (30, 10)] {
        let mut inside = Network::default();
        node(&mut inside, at + 1, Kind::Subgraph(id(inner)));
        define(&mut graph, at, &[], &[], inside);
    }
    let what = What::ContainsItself([10, 20, 30].map(id).to_vec());
    let within = Some(id(10));
    assert_eq!(problems(&graph), vec![Problem { within, what }]);
}

/// Definitions, each of which has as many instances of the one before it as is told, and the first a gain.
fn nested(depth: u64, instances: u64) -> Graph {
    let mut graph = Graph::default();
    let number = |level: u64| 1 + level * (instances + 1);
    for level in 0..depth {
        let mut inside = Network::default();
        let mut last = "in".to_owned();
        for at in 1..=if level == 0 { 1 } else { instances } {
            let own = number(level) + at;
            let kind = if level == 0 {
                Kind::BuiltIn(name("gain"))
            } else {
                Kind::Subgraph(id(number(level - 1)))
            };
            node(&mut inside, own, kind);
            edge(&mut inside, &last, &format!("{own}.in"));
            last = format!("{own}.out");
        }
        edge(&mut inside, &last, "out");
        let any = [("in", Entrance::Audio(None))];
        define(&mut graph, number(level), &any, &[("out", Output::Audio(None))], inside);
    }
    let first = number(depth);
    built_in(&mut graph.network, first, "source");
    node(&mut graph.network, first + 1, Kind::Subgraph(id(number(depth - 1))));
    edge(
        &mut graph.network,
        &format!("{first}.out"),
        &format!("{}.in", first + 1),
    );
    graph
}

#[test]
fn sizes_are_told_before_anything_is_expanded() {
    let graph = nested(8, 3);
    let checked = checked(&graph);
    assert_eq!(checked.size(), 1 + 3_usize.pow(7));
    let expansion = checked.expand().expect("memory");
    assert_eq!(expansion.order().len(), checked.size());
    let stereo = layout("stereo");
    assert!((1..checked.size()).all(|at| expansion.layout(at) == Some(&stereo) && expansion.within(at).count() == 8));

    // Sixty short definitions, and more nodes than any memory holds.
    let graph = nested(61, 2);
    let checked = self::checked(&graph);
    assert_eq!(checked.size(), 1 + (1 << 60));
    assert!(checked.expand().is_err());
    // A few more, and they cannot be counted.
    let graph = nested(80, 2);
    let what = |problem: &Problem| problem.what == What::Size && problem.within.is_some();
    assert!(problems(&graph).iter().all(what));
}

#[test]
fn nesting_has_no_limit() {
    let graph = nested(100_000, 1);
    let checked = checked(&graph);
    let expansion = checked.expand().expect("memory");
    assert_eq!((checked.size(), expansion.within(1).count()), (2, 100_000));
    assert_eq!(
        expansion.feeds(1)[0].1,
        Feed::Node {
            at: 0,
            slot: &slot("out"),
        }
    );
    assert_eq!(expansion.layout(1), Some(&layout("stereo")));
}

#[test]
fn an_instance_sets_what_its_definition_leaves_open() {
    // A splitter, whose layout each instance sets, gives as many channels as that has.
    let mut inside = Network::default();
    let splitter = node(&mut inside, 11, Kind::BuiltIn(name("split")));
    let outward = Setting::Outward(name("of"));
    splitter
        .settings
        .insert(slot("layout"), outward)
        .expect("memory for a setting");
    edge(&mut inside, "in", "11.in");
    edge(&mut inside, "11.out2", "third");
    let mut graph = Graph::default();
    let any = [("in", Entrance::Audio(None))];
    define(&mut graph, 10, &any, &[("third", Output::Audio(None))], inside);
    let parameter = Parameter {
        domain: Domain::Layouts,
        default: Constant::Layout(layout("stereo")),
    };
    let definition = graph.definitions.get_mut(&id(10)).expect("the definition");
    definition
        .parameters
        .insert(name("of"), parameter)
        .expect("memory for a parameter");
    let instance = node(&mut graph.network, 1, Kind::Subgraph(id(10)));
    set(instance, "of", Constant::Layout(layout("5.1")));
    let all = checked(&graph);
    let expansion = all.expand().expect("memory");
    assert_eq!(
        expansion.constant(0, &slot("layout")),
        Some(&Constant::Layout(layout("5.1")))
    );

    // Another instance leaves it stereo, where there is no third channel.
    node(&mut graph.network, 2, Kind::Subgraph(id(10)));
    let missing = Problem {
        within: Some(id(10)),
        what: What::UnknownSource(Sink::Output(name("third"))),
    };
    assert_eq!(problems(&graph), [missing]);
}

#[test]
fn what_is_wrong_in_a_definition_is_told_once() {
    let mut inside = Network::default();
    built_in(&mut inside, 11, "source");
    built_in(&mut inside, 12, "synth");
    edge(&mut inside, "11.out", "12.in");
    let mut graph = Graph::default();
    define(&mut graph, 10, &[], &[], inside);
    let parameter = Parameter {
        domain: Domain::Layouts,
        default: Constant::Layout(layout("stereo")),
    };
    let definition = graph.definitions.get_mut(&id(10)).expect("the definition");
    definition
        .parameters
        .insert(name("of"), parameter)
        .expect("memory for a parameter");
    for (at, of) in [(1, "mono"), (2, "5.1"), (3, "stereo")] {
        set(
            node(&mut graph.network, at, Kind::Subgraph(id(10))),
            "of",
            Constant::Layout(layout(of)),
        );
    }
    let what = What::Type {
        sink: Sink::Node(id(12), slot("in")),
        arrives: Type::Audio,
        takes: Type::Notes,
    };
    let within = Some(id(10));
    assert_eq!(
        problems(&graph),
        [Problem { within, what }],
        "though it is looked at in three ways"
    );
}

#[test]
fn a_control_input_has_the_value_nearest_to_it() {
    // A level goes through the subgraph to a gain, and out again.
    let mut inside = Network::default();
    built_in(&mut inside, 11, "gain");
    edge(&mut inside, "level", "11.level");
    edge(&mut inside, "level", "same");
    let decibels = spaces()[0].clone();
    let level = Entrance::Control {
        space: decibels.clone(),
        default: number(-6.0),
    };
    let mut graph = Graph::default();
    define(
        &mut graph,
        10,
        &[("level", level)],
        &[("same", Output::Control(decibels))],
        inside,
    );
    let network = &mut graph.network;
    node(network, 1, Kind::Subgraph(id(10)));
    let instance = node(network, 2, Kind::Subgraph(id(10)));
    set(instance, "level", Constant::Value(number(-3.0)));
    built_in(network, 3, "gain");
    edge(network, "2.same", "3.level");
    // Of each node that has a level, what this is.
    let levels = |graph: &Graph| -> Vec<String> {
        let checked = checked(graph);
        let expansion = checked.expand().expect("memory");
        let level = |at| {
            let (_, feed) = expansion
                .feeds(at)
                .iter()
                .find(|(slot, _)| slot.name == name("level"))?;
            Some(match feed {
                Feed::Constant(Value::Number(level)) => format!("{}", level.get()),
                other => format!("{other:?}"),
            })
        };
        (0..expansion.nodes().len()).filter_map(level).collect()
    };
    assert_eq!(
        levels(&graph),
        ["-3", "-6", "-3"],
        "of the third gain, and in the two instances"
    );
    built_in(&mut graph.network, 4, "lfo");
    edge(&mut graph.network, "4.out", "2.level");
    let driven = "Node { at: 1, slot: out }";
    assert_eq!(levels(&graph), [driven, "-6", driven], "an edge comes before a value");
}

#[test]
fn a_key_of_another_layout_is_told() {
    let mut graph = Graph::default();
    let network = &mut graph.network;
    of_layout(network, 1, "source", layout("mono"));
    of_layout(network, 2, "source", layout("stereo"));
    built_in(network, 3, "compressor");
    edge(network, "2.out", "3.in");
    edge(network, "1.out", "3.key");
    let all = checked(&graph);
    let expansion = all.expand().expect("memory");
    let keys: Vec<_> = expansion
        .keys()
        .iter()
        .map(|key| (key.node, key.slot.clone(), key.key.clone()))
        .collect();
    assert_eq!(keys, [(2, slot("key"), layout("mono"))]);

    // Channels that are not linked each need one of the key.
    let compressor = graph.network.nodes.get_mut(&id(3)).expect("the compressor");
    set(compressor, "linked", Constant::Value(Value::Switch(false)));
    assert!(matches!(problems(&graph)[0].what, What::Layout { .. }));
}

/// What is left of a graph lacks what the problems speak of, and nothing else.
#[test]
fn what_is_wrong_or_unknown_keeps_nothing_else_from_being_computed() {
    let mut graph = Graph::default();
    let network = &mut graph.network;
    let kinds = [(1, "source"), (2, "gain"), (3, "gain"), (4, "lfo"), (5, "synth")];
    for (number, kind) in kinds {
        built_in(network, number, kind);
    }
    // More choices come out of one node than another one takes. A later version of that may take them all.
    let choices = Constant::Space(more_choices());
    set(network.nodes.get_mut(&id(4)).expect("the node"), "space", choices);
    built_in(network, 6, "add");
    let fewer = Constant::Space(spaces()[4].clone());
    set(network.nodes.get_mut(&id(6)).expect("the node"), "space", fewer);
    for (from, to) in [
        ("1.out", "2.in"),
        ("4.out", "6.a"),
        ("2.side", "3.in"),
        ("1.out", "3.side"),
    ] {
        edge(network, from, to);
    }
    // Audio goes into notes, and a level is on.
    edge(network, "3.out", "5.in");
    let on = Constant::Value(Value::Switch(true));
    set(network.nodes.get_mut(&id(2)).expect("the node"), "level", on);
    let what_cannot_be_read = Constant::Unknown(Arc::new("5:4".to_owned()));
    set(
        network.nodes.get_mut(&id(3)).expect("the node"),
        "level",
        what_cannot_be_read,
    );
    // A node of a kind that is not known may have any ports, and one without its definition is none.
    built_in(network, 7, "of-a-later-version");
    edge(network, "7.out", "2.level");
    node(network, 8, Kind::Subgraph(id(9)));
    edge(network, "8.out", "6.b");
    let rest = graph.rest(&TestKinds).expect("a part of it");
    let told = |problem: &Problem| (problem.what.weight(), graph.missing(problem).map(Id::get));
    let mut told: Vec<_> = rest.aside.iter().map(told).collect();
    told.sort_unstable();
    let (unknown, part) = (Weight::Unknown, Weight::Part);
    let of_choices_ports_and_a_value = [(unknown, None); 4];
    let of_a_type_and_a_level = [(part, None); 2];
    assert_eq!(
        told,
        [
            &of_choices_ports_and_a_value[..],
            &of_a_type_and_a_level[..],
            &[(part, Some(9))]
        ]
        .concat()
    );
    let left = &rest.graph().network;
    assert_eq!(left.nodes.len(), 7);
    let edges: Vec<String> = left
        .edges
        .entries()
        .iter()
        .map(|(sink, _)| format!("{sink:?}"))
        .collect();
    assert_eq!(edges, ["Node(2, in)", "Node(2, level)"]);
    let settings = left.nodes.entries().iter().map(|(_, node)| node.settings.len());
    assert_eq!(settings.sum::<usize>(), 2);
    // A signal that goes round concerns all of it.
    edge(&mut graph.network, "2.out", "2.in");
    let Err(Refusal::Problems(all)) = graph.rest(&TestKinds) else {
        panic!("a circle")
    };
    let whole = all.iter().filter(|problem| problem.what.weight() == Weight::Whole);
    assert_eq!(
        whole.map(|problem| &problem.what).collect::<Vec<_>>(),
        [&What::Circle(vec![id(2)])]
    );
    // Beside it, only that is told which can be before anything is known of the ports.
    assert_eq!(all.len(), 2);
}

/// What a definition gives goes by the edges in it. Where one of them is left out, which leads nowhere at one of the instances, an
/// edge fits at another one that did not. It is left out as well, as both are found at once.
#[test]
fn an_edge_may_fit_without_another_that_is_left_out() {
    let mut inside = Network::default();
    let splitter = node(&mut inside, 11, Kind::BuiltIn(name("split")));
    let of = Setting::Outward(name("of"));
    splitter
        .settings
        .insert(slot("layout"), of)
        .expect("memory for a setting");
    edge(&mut inside, "in", "11.in");
    edge(&mut inside, "11.out1", "second");
    let mut graph = Graph::default();
    let any = [("in", Entrance::Audio(None))];
    define(&mut graph, 10, &any, &[("second", Output::Audio(None))], inside);
    let parameter = Parameter {
        domain: Domain::Layouts,
        default: Constant::Layout(layout("stereo")),
    };
    let definition = graph.definitions.get_mut(&id(10)).expect("the definition");
    definition
        .parameters
        .insert(name("of"), parameter)
        .expect("memory for a parameter");
    let network = &mut graph.network;
    node(network, 1, Kind::Subgraph(id(10)));
    of_layout(network, 2, "source", layout("stereo"));
    built_in(network, 3, "sum");
    edge(network, "1.second", "3.a");
    edge(network, "2.out", "3.b");
    let of_layouts = |what: &What| matches!(what, What::Layout { .. });
    let found = problems(&graph);
    assert!(found.len() == 1 && of_layouts(&found[0].what), "{found:?}");
    properties::holds(&graph);
    // Of mono, there is no second channel.
    let mono = node(&mut graph.network, 4, Kind::Subgraph(id(10)));
    set(mono, "of", Constant::Layout(layout("mono")));
    let found = problems(&graph);
    assert!(
        found.len() == 2 && found.iter().filter(|own| of_layouts(&own.what)).count() == 1,
        "{found:?}"
    );
    properties::holds(&graph);
}

#[test]
fn what_is_not_there_is_named() {
    let mut graph = Graph::default();
    let network = &mut graph.network;
    built_in(network, 1, "gain");
    node(network, 2, Kind::Subgraph(id(9)));
    edge(network, "3.out", "1.in");
    edge(network, "1.out", "4.in");
    assert_eq!(
        problems(&graph)
            .into_iter()
            .map(|problem| problem.what)
            .collect::<Vec<_>>(),
        [
            What::NoDefinition(id(2)),
            What::NoSource(Sink::Node(id(1), slot("in"))),
            What::NoSink(Sink::Node(id(4), slot("in"))),
        ]
    );
    // The ports and the parameters of an instance belong to no row.
    let mut inside = Network::default();
    edge(&mut inside, "in", "out");
    let mut graph = Graph::default();
    let any = [("in", Entrance::Audio(None))];
    define(&mut graph, 10, &any, &[("out", Output::Audio(None))], inside);
    let network = &mut graph.network;
    node(network, 1, Kind::Subgraph(id(10)));
    built_in(network, 2, "gain");
    edge(network, "2.out", "1.in#7");
    edge(network, "1.out#7", "2.in");
    let what: Vec<What> = problems(&graph).into_iter().map(|problem| problem.what).collect();
    let [source, sink] = [(2, slot("in")), (1, row("in", id(7)))].map(|(at, slot)| Sink::Node(id(at), slot));
    assert_eq!(what, [What::NoSource(source), What::NoSink(sink)]);

    let mut graph = Graph::default();
    built_in(&mut graph.network, 1, "gain");
    node(&mut graph.network, 2, Kind::BuiltIn(name("mixer"))).rows = vec![id(3), id(1)];
    assert_eq!(problems(&graph), wrong(What::Number(id(1))));
    let mut inside = Network::default();
    node(&mut inside, 3, Kind::Lane);
    let mut graph = Graph::default();
    define(&mut graph, 1, &[], &[], inside);
    let within = Some(id(1));
    assert_eq!(
        problems(&graph),
        [Problem {
            within,
            what: What::LaneWithin(id(3))
        }]
    );
    let mut graph = Graph::default();
    let gain = node(&mut graph.network, 1, Kind::BuiltIn(name("gain")));
    set(gain, "level", Constant::Value(Value::Switch(true)));
    set(gain, "size", Constant::Value(Value::Switch(true)));
    let what: Vec<What> = problems(&graph).into_iter().map(|problem| problem.what).collect();
    let [size, level]: [Slot; 2] = ["size", "level"].map(slot);
    assert_eq!(what, [What::Setting(id(1), level), What::UnknownParameter(id(1), size)]);
}
