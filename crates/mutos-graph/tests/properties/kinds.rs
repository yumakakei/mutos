// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Kinds of nodes for the tests, of each sort that the graph knows: nodes that take on the layout of what they get, that
//! change it, that take keys and one of several layouts, whose ports depend on their rows and on their parameters, and those
//! of notes and of controls.

use std::collections::TryReserveError;
use std::sync::Arc;

use mutos_graph::{
    Constant, Constants, Domain, Fraction, Id, Input, Interface, Kind, Kinds, Layout, Name, Node, Output, Parameter,
    Real, Role, Slot, Space, Takes, Unit, Value,
};

/// The names of the kinds.
pub const NAMES: [&str; 13] = [
    "gain",
    "sum",
    "mixer",
    "compressor",
    "source",
    "only",
    "split",
    "transpose",
    "synth",
    "lfo",
    "add",
    "follower",
    "delay",
];

pub fn name(text: &str) -> Name {
    Name::new(text).expect("a name")
}

pub fn slot(text: &str) -> Slot {
    name(text).into()
}

pub fn row(text: &str, row: Id) -> Slot {
    Slot {
        name: name(text),
        row: Some(row),
    }
}

pub fn layout(text: &str) -> Layout {
    Layout::named(text)
        .expect("memory for a few channels")
        .expect("a layout with a name")
}

pub fn number(x: f64) -> Value {
    Value::Number(Real::new(x).expect("a number"))
}

pub fn fraction(numerator: i64, denominator: i64) -> Value {
    Value::Fraction(Fraction::new(numerator, denominator).expect("a fraction"))
}

/// The layouts and the spaces of which the tests make graphs.
pub fn layouts() -> [Layout; 4] {
    ["mono", "stereo", "5.1", "mid-side"].map(layout)
}

pub fn spaces() -> [Space; 5] {
    [
        Space::Decibels,
        Space::Logarithmic(Unit::Hertz),
        Space::Linear(Unit::Seconds),
        Space::Switch,
        Space::Choice(Arc::new(vec![name("low"), name("high")])),
    ]
}

/// The choices among those spaces, in another order and with one more.
pub fn more_choices() -> Space {
    Space::Choice(Arc::new(["band", "high", "low"].map(name).to_vec()))
}

/// What says that there is nothing.
pub fn none() -> Constant {
    Constant::Value(Value::Choice(name("none")))
}

/// A value of each of these spaces.
pub fn default_of(space: &Space) -> Value {
    match space {
        Space::Switch => Value::Switch(true),
        Space::Choice(choices) => Value::Choice(choices[0].clone()),
        Space::Logarithmic(_) => number(440.0),
        _ => number(0.0),
    }
}

/// Another value of the space for each of 32 numbers.
pub fn value_of(space: &Space, which: usize) -> Value {
    let x = f64::from(u8::try_from(which).expect("a small number"));
    match space {
        Space::Switch => Value::Switch(which.is_multiple_of(2)),
        Space::Choice(choices) => Value::Choice(choices[which % choices.len()].clone()),
        Space::Logarithmic(_) => number(1.0 + x),
        _ => number(-x),
    }
}

/// What a kind of node takes and gives, as it is told below.
type Ports = (Vec<(Slot, Input)>, Vec<(Slot, Output)>, Vec<(Slot, Parameter)>);

/// The guides that there are for the tests: two tempi, a metre and a tuning.
pub const GUIDES: [(u64, Role); 4] = [
    (50, Role::Tempo),
    (51, Role::Tempo),
    (53, Role::Metre),
    (54, Role::Tuning),
];

/// For what a kind of node goes by a guide.
fn goes_by(kind: &str) -> &'static [Role] {
    match kind {
        "delay" => &[Role::Tempo],
        "lfo" => &[Role::Tempo, Role::Metre],
        "transpose" => &[Role::Tuning],
        _ => &[],
    }
}

/// What a structural parameter of a node is, by its name and what it can be.
pub type Set<'a> = &'a dyn Fn(&str, &Parameter) -> Constant;

/// The ports of a node by what its structural parameters are.
pub fn interface(node: &Node, set: Set<'_>) -> Option<Interface> {
    let (inputs, outputs, parameters) = match &node.kind {
        Kind::BuiltIn(kind) => ports(kind.as_str(), &node.rows, set)?,
        // The lanes of the tests give notes.
        _ => (Vec::new(), vec![(slot("out"), Output::Notes)], Vec::new()),
    };
    let mut interface = Interface::default();
    if let Kind::BuiltIn(kind) = &node.kind {
        for role in goes_by(kind.as_str()) {
            interface.goes_by.insert(role.clone(), ()).expect("memory for a role");
        }
    }
    for (slot, input) in inputs {
        interface.inputs.insert(slot, input).expect("memory for a port");
    }
    for (slot, output) in outputs {
        interface.outputs.insert(slot, output).expect("memory for a port");
    }
    for (slot, parameter) in parameters {
        interface
            .parameters
            .insert(slot, parameter)
            .expect("memory for a parameter");
    }
    Some(interface)
}

fn ports(kind: &str, rows: &[Id], set: Set<'_>) -> Option<Ports> {
    let audio = || Input::Audio(Takes::Own);
    let control = |space: Space| Input::Control {
        default: default_of(&space),
        space,
    };
    let one_of = |layouts| Input::Audio(Takes::OneOf(layouts));
    let (own, stereo) = (|| Output::Audio(None), || Output::Audio(Some(layout("stereo"))));
    let parameter = |domain, default| Parameter { domain, default };
    let layouts = parameter(Domain::Layouts, Constant::Layout(layout("stereo")));
    let Constant::Layout(to) = set("layout", &layouts) else {
        panic!("a layout is no layout");
    };
    let of_layout = || vec![(slot("layout"), layouts.clone())];
    let spaces = parameter(Domain::Spaces, Constant::Space(Space::Decibels));
    let Constant::Space(space) = set("space", &spaces) else {
        panic!("a space is no space");
    };
    let of_space = || vec![(slot("space"), spaces.clone())];
    Some(match kind {
        "gain" => (
            vec![(slot("in"), audio()), (slot("level"), control(Space::Decibels))],
            vec![(slot("out"), own())],
            vec![],
        ),
        "sum" => (
            vec![(slot("a"), audio()), (slot("b"), audio())],
            vec![(slot("out"), own())],
            vec![],
        ),
        "mixer" => {
            let some = || one_of(vec![layout("mono"), layout("stereo")]);
            let ports = |each: &Id| {
                [
                    (row("in", *each), some()),
                    (row("level", *each), control(Space::Decibels)),
                ]
            };
            (
                rows.iter().flat_map(ports).collect(),
                vec![(slot("out"), stereo())],
                vec![],
            )
        }
        "compressor" => {
            let switch = parameter(Domain::Values(Space::Switch), Constant::Value(Value::Switch(true)));
            let key = match set("linked", &switch) {
                Constant::Value(Value::Switch(true)) => Input::Audio(Takes::Key),
                Constant::Value(Value::Switch(false)) => audio(),
                other => panic!("a switch is {other:?}"),
            };
            (
                vec![(slot("in"), audio()), (slot("key"), key)],
                vec![(slot("out"), own())],
                vec![(slot("linked"), switch)],
            )
        }
        "source" => (vec![], vec![(slot("out"), Output::Audio(Some(to)))], of_layout()),
        "only" => (vec![(slot("in"), one_of(vec![to]))], vec![], of_layout()),
        "split" => {
            let channel = |at| (slot(&format!("out{at}")), Output::Audio(Some(layout("mono"))));
            let channels = (0..to.channels().len()).map(channel).collect();
            (vec![(slot("in"), one_of(vec![to]))], channels, of_layout())
        }
        "transpose" => (
            vec![(slot("in"), Input::Notes)],
            vec![(slot("out"), Output::Notes)],
            vec![],
        ),
        "synth" => (
            vec![
                (slot("in"), Input::Notes),
                (slot("cutoff"), control(Space::Logarithmic(Unit::Hertz))),
            ],
            vec![(slot("out"), stereo())],
            vec![],
        ),
        "lfo" => (vec![], vec![(slot("out"), Output::Control(space))], of_space()),
        "add" => (
            ["a", "b"].map(|port| (slot(port), control(space.clone()))).to_vec(),
            vec![(slot("out"), Output::Control(space))],
            of_space(),
        ),
        "delay" => (
            vec![
                (slot("in"), audio()),
                (slot("time"), control(Space::Linear(Unit::Seconds))),
            ],
            vec![(slot("out"), own())],
            vec![(slot("tempo"), parameter(Domain::Things, none()))],
        ),
        "follower" => (
            vec![(slot("in"), audio())],
            vec![(slot("out"), Output::Control(Space::Decibels))],
            vec![],
        ),
        _ => return None,
    })
}

/// These kinds, as the graph asks for them.
#[derive(Debug)]
pub struct TestKinds;

impl Kinds for TestKinds {
    fn interface(&self, _: Id, node: &Node, set: Constants<'_>) -> Result<Option<Interface>, TryReserveError> {
        Ok(interface(node, &|name, parameter| set.of(&slot(name), parameter)))
    }

    fn serves(&self, guide: Id, role: &Role) -> bool {
        GUIDES.contains(&(guide.get(), role.clone()))
    }
}
