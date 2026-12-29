// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The graph of MUTOS (docs/DESIGN.md §3): the one place that tells where every signal comes from and where it goes.
//!
//! - [`Graph`] is the graph as a project holds it: nodes, the edges between their ports, and the definitions of subgraphs.
//! - A port has a type: audio of a [`Layout`], a sequence of what each channel means and not one of a list of formats
//!   (§2.4); notes; or controls of a [`Space`], which tells what lies between two values (§3.1).
//! - [`Graph::check`] looks whether all is there, no signal goes round for ever and every port gets what it takes, without
//!   expanding a subgraph (§3.4). What the kinds of nodes take and give, it asks of [`Kinds`].
//! - [`Graph::rest`] is what can be computed of a graph in which something is wrong, or that a later version has written.
//! - [`Checked::expand`] gives the nodes that are to be computed, with every subgraph expanded.
//!
//! Delay compensation is to follow (§3.5). Nothing here recurses with the depth of a graph, and nothing whose size a
//! project's file decides is allocated without the means to tell that there is no memory (§13.3).
#![forbid(unsafe_code)]

mod check;
mod drawn;
mod expansion;
mod fraction;
mod inference;
mod interface;
mod layout;
mod model;
mod name;
mod problem;
#[cfg(kani)]
mod proofs;
mod real;
mod rest;
mod role;
mod space;
mod structure;
mod table;
mod wiring;

pub use check::Checked;
pub use drawn::{Curve, CurvePoint, Line, Numbers};
pub use expansion::{Expansion, Feed, Key, Leaf};
pub use fraction::Fraction;
pub use interface::{Constants, Input, Interface, Kinds, Takes};
pub use layout::{Channel, Digest, Ear, Layout, Normalization, Place};
pub use model::{Definition, Entrance, Graph, Kind, Network, Node, Output, Parameter, Setting, Sink, Source};
pub use name::{Id, Name, NameError, Slot};
pub use problem::{Problem, Refusal, Type, Weight, What};
pub use real::Real;
pub use rest::Rest;
pub use role::{By, Guided, Role};
pub use space::{Constant, Domain, Space, Unit, Value};
pub use table::Table;
