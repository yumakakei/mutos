// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the kinds of nodes are to the graph: their ports and structural parameters.

use std::collections::TryReserveError;

use crate::{
    By, Constant, Guided, Id, Layout, Name, Node, Output, Parameter, Role, Setting, Slot, Space, Table, Value, Weight,
};

/// The ports and the structural parameters of a node that is no subgraph.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Interface {
    /// What it takes.
    pub inputs: Table<Slot, Input>,
    /// What it gives.
    pub outputs: Table<Slot, Output>,
    /// Its structural parameters.
    pub parameters: Table<Slot, Parameter>,
    /// For what it goes by a guide: a delay by a tempo, a metronome by a metre as well.
    pub goes_by: Table<Role, ()>,
}

/// What an input port of a node takes.
#[derive(Clone, Debug, PartialEq, Eq)]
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
pub enum Takes {
    /// Of any layout, but of one and the same at all such ports of the node: this is the node's own, and that of its outputs.
    Own,
    /// Of any layout whatever, as the node makes one signal of the channels, by which it drives all of its own: the key of a
    /// compressor whose detection is linked fully.
    Key,
    /// Of one of these, whatever comes to the other ports.
    OneOf(Vec<Layout>),
}

/// What the parameters of a node are set to where it stands: also those that are bound to what each instance of its definition sets.
#[derive(Clone, Copy, Debug)]
pub struct Constants<'a> {
    pub(crate) node: &'a Node,
    /// The parameters of the definition in which the node lies, with what is set for them.
    pub(crate) outward: &'a Table<Name, Parameter>,
    pub(crate) set: &'a [Constant],
}

impl<'a> Constants<'a> {
    /// What a structural parameter of the node is: what is set for it, or its default where nothing is, or something that it
    /// cannot be. So a node has the same ports as if that were not there. A value is one of the parameter's space
    /// ([`Space::settle`]).
    #[must_use]
    pub fn of(&self, slot: &Slot, parameter: &Parameter) -> Constant {
        let set = self.node.settings.get(slot);
        let set = set.filter(|set| self.refuses(set, parameter).is_none());
        parameter.settle(set.and_then(|set| self.told(set)).unwrap_or(&parameter.default))
    }

    /// What is in the way of setting a parameter so where the node stands, as [`Parameter::refuses`] tells it.
    pub(crate) fn refuses(&self, setting: &Setting, parameter: &Parameter) -> Option<Weight> {
        match setting {
            Setting::Constant(constant) => parameter.refuses(constant),
            Setting::Outward(name) => match self.outward.get(name) {
                Some(outward) => parameter.refuses_some_of(outward),
                None => Some(Weight::Part),
            },
        }
    }

    /// The constant of which a setting tells.
    fn told(&self, setting: &'a Setting) -> Option<&'a Constant> {
        match setting {
            Setting::Constant(constant) => Some(constant),
            Setting::Outward(name) => self.set.get(self.outward.position(name)?),
        }
    }

    /// The value to which an input of a control is set, as it is told; none where it has its default. That it can be this has been
    /// looked at.
    pub(crate) fn value(&self, slot: &Slot) -> Option<&'a Value> {
        self.told(self.node.settings.get(slot)?).and_then(value)
    }

    /// By which guide the node goes for a role, if it tells that.
    pub(crate) fn guide(&self, role: &Role) -> Option<Guided> {
        Some(match self.node.goes_by.get(role)? {
            By::Guide(guide) => Guided::By(*guide),
            By::None => Guided::ByNone,
            By::Outward(name) => match self.set.get(self.outward.position(name)?)? {
                Constant::Thing(guide) => Guided::By(*guide),
                _ => Guided::ByNone,
            },
        })
    }

    /// The value that is set for a structural parameter of the definition in which the node lies.
    pub(crate) fn outward(&self, name: &Name) -> Option<&'a Value> {
        self.set.get(self.outward.position(name)?).and_then(value)
    }
}

const fn value(constant: &Constant) -> Option<&Value> {
    match constant {
        Constant::Value(value) => Some(value),
        _ => None,
    }
}

/// The kinds of nodes that there are.
pub trait Kinds {
    /// The ports and structural parameters of a node that is no subgraph. The ports may depend on its rows and on what its
    /// structural parameters are ([`Constants::of`]), and these on its rows alone: what is set for one is there still when another
    /// one is changed. None where the kind is not known: any edges may lead to and from such a node then, and any parameters be
    /// set, so that a project of a later version keeps them.
    ///
    /// # Errors
    ///
    /// Where there is no memory for them.
    fn interface(&self, id: Id, node: &Node, constants: Constants<'_>) -> Result<Option<Interface>, TryReserveError>;

    /// Whether there is a guide of this number, which can serve for a role. Those lie on the timeline.
    fn serves(&self, guide: Id, role: &Role) -> bool;
}
