// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the nodes of a graph go by, as the lanes of the timeline do: a tempo, a metre, a tuning, a harmony. These lie on the
//! timeline, and each has a number there. That is no signal, so that no edge tells it (docs/DESIGN.md §1).

use crate::{Id, Name};

/// What a lane or a node goes by a guide for (docs/DESIGN.md §4.4).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// Its beats fall on the seconds that a tempo tells. Without a tempo, a beat lasts a second.
    Tempo,
    /// Its bars are those of a metre.
    Metre,
    /// Its notes that tell a name sound as a tuning has it.
    Tuning,
    /// Its notes are written with these signs.
    Signs,
    /// It is in a key, which tells its signature, and how notes are written that do not tell it.
    Key,
    /// It takes the notes of a scale.
    Scale,
    /// It goes with chords.
    Chord,
    /// Something else, by which a user has notes above a root: the upper tetrachord of a maqam, or a second harmony. By the
    /// name of one of those above it is none; [`Role::of`] gives the right one for any name.
    Other(Name),
}

/// The names of the roles.
const ROLES: [(Role, &str); 7] = [
    (Role::Tempo, "tempo"),
    (Role::Metre, "metre"),
    (Role::Tuning, "tuning"),
    (Role::Signs, "signs"),
    (Role::Key, "key"),
    (Role::Scale, "scale"),
    (Role::Chord, "chord"),
];

impl Role {
    /// The role that has a name.
    #[must_use]
    pub fn of(name: Name) -> Self {
        let own = ROLES.iter().find(|(_, own)| *own == name.as_str());
        own.map_or(Self::Other(name), |(role, _)| role.clone())
    }

    /// Its name.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Other(name) => name.as_str(),
            _ => ROLES
                .iter()
                .find(|(role, _)| role == self)
                .map_or("", |(_, name)| *name),
        }
    }

    /// Whether it is one, and not another by the name of one of MUTOS's own.
    #[must_use]
    pub fn is_one(&self) -> bool {
        !matches!(self, Self::Other(name) if ROLES.iter().any(|(_, own)| *own == name.as_str()))
    }
}

/// By which guide something goes, where that is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guided {
    /// By that of this number.
    By(Id),
    /// By none.
    ByNone,
}

/// By which guide a node goes for a role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By {
    /// By that of this number.
    Guide(Id),
    /// By none, where the others go by one.
    None,
    /// By that which each instance sets for this structural parameter of the definition in which the node lies.
    Outward(Name),
}
