// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What can be wrong with a graph.

use std::collections::TryReserveError;
use std::fmt;

use crate::{Id, Layout, Name, Role, Sink, Slot, Space};

/// Why a graph cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It is wrong at these places, at least one.
    Problems(Vec<Problem>),
    /// There is no memory to look at it.
    Memory(TryReserveError),
}

impl From<TryReserveError> for Refusal {
    fn from(error: TryReserveError) -> Self {
        Self::Memory(error)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Problems(problems) => write!(f, "the graph has {} problems", problems.len()),
            Self::Memory(error) => write!(f, "there is no memory to check the graph: {error}"),
        }
    }
}

impl std::error::Error for Refusal {}

/// Something wrong with a graph.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    /// The definition in whose network it lies; none for the uppermost level.
    pub within: Option<Id>,
    /// What it is.
    pub what: What,
}

/// How much of a graph a problem keeps from being computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weight {
    /// What it speaks of, and that alone. A later version may know that, and then nothing is wrong.
    Unknown,
    /// What it speaks of, and that alone: [`Graph::rest`](crate::Graph::rest) is the graph without it.
    Part,
    /// All of it.
    Whole,
}

/// The kinds of problems.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    /// More than one thing has this number.
    Number(Id),
    /// The node is an instance of a definition that is not there.
    NoDefinition(Id),
    /// The definition contains itself, by way of these, each of which has an instance of the next, and the last of the
    /// first.
    ContainsItself(Vec<Id>),
    /// The node is that of a lane, and lies in a subgraph, of which there may be several.
    LaneWithin(Id),
    /// The default of the definition's port or parameter is none of its values.
    Default(Name),
    /// The definition has an input port and a structural parameter of this name, so that a setting of an instance could mean
    /// either.
    SameName(Name),
    /// The edge into this port begins at a node or a port that is not there.
    NoSource(Sink),
    /// The edge leads to a node or a port that is not there.
    NoSink(Sink),
    /// Signals would go round for ever, through these nodes, each of which gets what the one before it gives, and the first
    /// what the last gives.
    Circle(Vec<Id>),
    /// Expanded, there are more nodes than can be counted.
    Size,
    /// The edge into this port brings something of another type than the port takes.
    Type {
        /// The port.
        sink: Sink,
        /// What comes.
        arrives: Type,
        /// What the port takes.
        takes: Type,
    },
    /// The edge into this port brings audio of a layout that cannot go there.
    Layout {
        /// The port.
        sink: Sink,
        /// The layouts of which one comes.
        arrives: Vec<Layout>,
        /// Those of which one can go there, by the port itself, by what comes to the node's other ports, or by where its
        /// outputs lead.
        takes: Vec<Layout>,
    },
    /// The definition of which the node is an instance has no such port or parameter.
    NoParameter(Id, Slot),
    /// The node's parameter is set to something that is none of its values.
    Setting(Id, Slot),
    /// The node, which lies in a definition, tells the number of a guide for this role. Where the definition comes into another
    /// project, that is something else.
    GuideWithin(Id, Role),
    /// There is no guide of the number that the node tells for this role, or that an instance sets for it, or it cannot serve for
    /// that.
    NoGuide(Id, Role),
    /// The node cannot go for this role by what it tells: by a parameter that is not there, or that can be something else than the
    /// number of a guide. Or there is no such role.
    GoesBy(Id, Role),
    /// The node is of a kind that this version knows, but that goes by nothing for this role, or it tells a parameter of which this
    /// version does not know what it can be.
    UnknownRole(Id, Role),
    /// The edge into this port begins at one that this version does not know, of a node of a kind that it does, or of a
    /// definition.
    UnknownSource(Sink),
    /// The edge leads to a port that this version does not know, of a node of a kind that it does, or of a definition.
    UnknownSink(Sink),
    /// The node is of a kind that this version knows, but not with this parameter.
    UnknownParameter(Id, Slot),
    /// The node's parameter is set to something that this version cannot read, or to a choice that it does not know.
    UnknownValue(Id, Slot),
}

impl What {
    /// The node that this keeps from being computed as it is meant, as nothing tells any more by which guide it goes.
    #[must_use]
    pub const fn unguided(&self) -> Option<Id> {
        match self {
            Self::GuideWithin(id, _) | Self::NoGuide(id, _) | Self::GoesBy(id, _) => Some(*id),
            _ => None,
        }
    }

    /// How much of the graph it keeps from being computed.
    #[must_use]
    pub const fn weight(&self) -> Weight {
        match self {
            Self::UnknownSource(_)
            | Self::UnknownSink(_)
            | Self::UnknownParameter(..)
            | Self::UnknownValue(..)
            | Self::UnknownRole(..)
            // The port may have more names in a later version, and take these then.
            | Self::Type {
                arrives: Type::Control(Space::Choice(_)),
                takes: Type::Control(Space::Choice(_)),
                ..
            } => Weight::Unknown,
            Self::NoDefinition(_)
            | Self::LaneWithin(_)
            | Self::NoSource(_)
            | Self::NoSink(_)
            | Self::Type { .. }
            | Self::Layout { .. }
            | Self::NoParameter(..)
            | Self::Setting(..)
            | Self::GuideWithin(..)
            | Self::NoGuide(..)
            | Self::GoesBy(..) => Weight::Part,
            Self::Number(_)
            | Self::ContainsItself(_)
            | Self::Default(_)
            | Self::SameName(_)
            | Self::Circle(_)
            | Self::Size => Weight::Whole,
        }
    }
}

/// The type of a port.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Type {
    /// Audio, whatever its layout.
    Audio,
    /// Notes.
    Notes,
    /// Values of a space.
    Control(Space),
}

impl Type {
    /// Whether a port of this type takes what one of another gives.
    pub(crate) fn takes(&self, given: &Self) -> bool {
        match (self, given) {
            (Self::Control(own), Self::Control(other)) => own.takes(other),
            _ => self == given,
        }
    }
}
