// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the kinds of nodes are to the graph: their ports and structural parameters.

use std::collections::TryReserveError;

use crate::{Constant, Id, Layout, Node, Output, Parameter, Setting, Slot, Space, Table, Value};

/// The ports and the structural parameters of a node that is no subgraph.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Interface {
    /// What it takes.
    pub inputs: Table<Slot, Input>,
    /// What it gives.
    pub outputs: Table<Slot, Output>,
    /// Its structural parameters.
    pub parameters: Table<Slot, Parameter>,
}

/// What an input port of a node takes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Input {
    /// Audio.
    Audio(Takes),
    /// Notes.
    Notes,
    /// Values of a space. The port is a continuous parameter of the node: without an edge, it has the value that is set.
    Control {
        /// The space.
        space: Space,
        /// The value where none is set.
        default: Value,
    },
}

/// Audio of which layouts an input port takes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Takes {
    /// Of any layout, but of one and the same at all such ports of the node: this is the node's own, and that of its outputs.
    Own,
    /// Of any layout whatever, as the node makes one signal of the channels, by which it drives all of its own: the key of a
    /// compressor whose detection is linked fully.
    Key,
    /// Of one of these, whatever comes to the other ports.
    OneOf(Vec<Layout>),
}

/// The structural parameters of a node as they are set where it stands: those that its definition takes from the outside too.
#[derive(Clone, Copy, Debug)]
pub struct Constants<'a> {
    pub(crate) node: &'a Node,
    /// The parameters of the definition in which the node lies, with what is set for them.
    pub(crate) outward: &'a Table<crate::Name, Parameter>,
    pub(crate) set: &'a [Constant],
}

impl<'a> Constants<'a> {
    /// What a parameter is set to; none where it has its default.
    #[must_use]
    pub fn get(&self, slot: &Slot) -> Option<&'a Constant> {
        match self.node.settings.get(slot)? {
            Setting::Constant(constant) => Some(constant),
            Setting::Outward(name) => self.set.get(self.outward.position(name)?),
        }
    }
}

/// The kinds of nodes that there are.
pub trait Kinds {
    /// The ports and structural parameters of a node that is no subgraph, which may depend on its rows and on what its
    /// structural parameters are set to. None where the kind is not known: any edges may lead to and from such a node then,
    /// and any parameters be set, so that a project of a later version keeps them.
    ///
    /// # Errors
    ///
    /// Where there is no memory for them.
    fn interface(&self, id: Id, node: &Node, constants: Constants<'_>) -> Result<Option<Interface>, TryReserveError>;
}
