// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The graph as a project holds it (docs/DESIGN.md §3): nodes, the edges between their ports, and the definitions of
//! subgraphs, which have nodes and edges of their own.

use std::sync::Arc;

use crate::{By, Constant, Domain, Id, Layout, Name, Role, Slot, Space, Table, Value, Weight};

/// The whole graph.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Graph {
    /// The nodes and edges of the uppermost level.
    pub network: Network,
    /// The definitions of subgraphs, by their numbers. An instance of one is a node ([`Kind::Subgraph`]).
    pub definitions: Table<Id, Definition>,
}

/// The nodes and edges of one level.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Network {
    /// The nodes by their numbers.
    pub nodes: Table<Id, Node>,
    /// The edges, each by the port into which it leads, as none takes more than one: signals are summed, notes joined and
    /// controls combined by nodes, where it is seen. From one port, any number may come.
    pub edges: Table<Sink, Source>,
}

/// Where an edge begins.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// An output port of a node.
    Node(Id, Slot),
    /// An input port of the definition in which the edge lies: what an instance of it is given there.
    Input(Name),
}

/// Where an edge ends.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sink {
    /// An input port of a node.
    Node(Id, Slot),
    /// An output port of the definition in which the edge lies: what an instance of it gives there.
    Output(Name),
}

/// A node.
#[derive(Debug, PartialEq, Eq)]
pub struct Node {
    /// What it is.
    pub kind: Kind,
    /// The numbers of what it has several of, such as the rows of a mixer, in their order.
    pub rows: Vec<Id>,
    /// What its parameters are set to, those that are not set having their defaults. A value of a control input counts while
    /// no edge leads there.
    pub settings: Table<Slot, Setting>,
    /// The guides by which it goes, each for a role, or all that lies in it, if it is an instance. For a role that is not told
    /// here, it goes by that of the instance in which it lies, or else, at the uppermost level, by that of the notes that it gets,
    /// or of the whole timeline.
    pub goes_by: Table<Role, By>,
}

impl Node {
    /// A node of a kind, of which nothing else is told.
    #[must_use]
    pub const fn new(kind: Kind) -> Self {
        Self {
            kind,
            rows: Vec::new(),
            settings: Table::EMPTY,
            goes_by: Table::EMPTY,
        }
    }
}

/// What a node is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One of MUTOS's own, by its name. A later version may have some that this one does not know.
    BuiltIn(Name),
    /// The lane of the timeline that has the node's number, whose notes or values it gives.
    Lane,
    /// An instance of the definition of this number.
    Subgraph(Id),
}

/// What a parameter of a node is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setting {
    /// This.
    Constant(Constant),
    /// What is set, at each instance, for this structural parameter of the definition in which the node lies. An input of a
    /// control can be bound so too: a parameter that has been structural may be a continuous one in a later version.
    Outward(Name),
}

/// A subgraph: a network with ports of its own, of which nodes of the graph are instances.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Definition {
    /// What it takes, each from one edge at most at an instance.
    pub inputs: Table<Name, Entrance>,
    /// What it gives.
    pub outputs: Table<Name, Output>,
    /// The structural parameters that each instance sets for itself.
    pub parameters: Table<Name, Parameter>,
    /// What it is made of.
    pub network: Network,
}

/// What an input port of a definition takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entrance {
    /// Audio of this layout, or of any, which may differ from one instance to the next.
    Audio(Option<Layout>),
    /// Notes.
    Notes,
    /// Values of a space.
    Control {
        /// The space.
        space: Space,
        /// The value where neither an edge nor a setting of the instance gives one.
        default: Value,
    },
    /// What this version does not know, as it is written: a later one may. Nothing gets through the port.
    Unknown(Arc<String>),
}

/// What an output port gives, of a node or of a definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    /// Audio of this layout; or else of the node's own, that of its inputs, and of a definition, whatever comes there.
    Audio(Option<Layout>),
    /// Notes.
    Notes,
    /// Values of a space.
    Control(Space),
    /// What this version does not know, as it is written: a later one may. Nothing gets through the port.
    Unknown(Arc<String>),
}

/// A structural parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    /// What it can be set to.
    pub domain: Domain,
    /// What it is where it is not set.
    pub default: Constant,
}

impl Parameter {
    /// What an input of a control can be set to while no edge leads there: the same as a structural parameter of its space.
    pub(crate) fn of_control(space: &Space, default: &Value) -> Self {
        Self {
            domain: Domain::Values(space.clone()),
            default: Constant::Value(default.clone()),
        }
    }

    /// What is in the way of setting it to a constant. Nothing is where its domain admits that, and none can be set where it is the
    /// default. Else a later version may know the constant, or it is wrong.
    #[must_use]
    pub fn refuses(&self, constant: &Constant) -> Option<Weight> {
        if self.domain.admits(constant) || (self.default.is_none() && constant.is_none()) {
            None
        } else if self.domain.may_admit(constant) {
            Some(Weight::Unknown)
        } else {
            Some(Weight::Part)
        }
    }

    /// What is in the way of binding it to another parameter, so that it is whatever that is.
    pub(crate) fn refuses_some_of(&self, other: &Self) -> Option<Weight> {
        if other.default.is_none() && self.refuses(&other.default).is_some() {
            Some(Weight::Part)
        } else if self.domain.takes(&other.domain) {
            None
        } else if self.domain.may_take(&other.domain) {
            Some(Weight::Unknown)
        } else {
            Some(Weight::Part)
        }
    }

    /// A constant to which it can be set as one of its domain: a value as [`Space::settle`] gives it.
    #[must_use]
    pub fn settle(&self, constant: &Constant) -> Constant {
        match (&self.domain, constant) {
            (Domain::Values(space), Constant::Value(value)) => Constant::Value(space.settle(value.clone())),
            _ => constant.clone(),
        }
    }
}

impl Network {
    /// The edges that lead into a node, in the order of its ports.
    pub(crate) fn edges_into(&self, node: Id) -> &[(Sink, Source)] {
        self.edges.part(
            |sink| matches!(sink, Sink::Node(other, _) if *other < node),
            |sink| matches!(sink, Sink::Node(other, _) if *other == node),
        )
    }

    /// The edge that leads into the port of an instance, which has a name alone.
    pub(crate) fn edge_into(&self, node: Id, name: &Name) -> Option<&(Sink, Source)> {
        let edges = self.edges_into(node);
        let at = edges.binary_search_by(|(sink, _)| match sink {
            Sink::Node(_, slot) => (&slot.name, slot.row).cmp(&(name, None)),
            Sink::Output(_) => std::cmp::Ordering::Greater,
        });
        at.ok().map(|at| &edges[at])
    }
}

impl Graph {
    /// The networks: the uppermost one, without a number, and that of each definition.
    pub(crate) fn networks(&self) -> impl Iterator<Item = (Option<Id>, &Network)> {
        let definitions = self.definitions.entries().iter();
        std::iter::once((None, &self.network))
            .chain(definitions.map(|(id, definition)| (Some(*id), &definition.network)))
    }
}
