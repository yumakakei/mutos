// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What lanes go by (docs/DESIGN.md §4.1, §4.5): tempi, metres, keys, scales, chords, tunings and signs. A timeline has as many
//! of each as its music needs, each with a number, and every lane tells which of them it goes by, or takes those of the
//! whole. So one voice may hurry while another one slows down, one hand play in another key than the other, and what belongs to
//! a film stay on its second.

use mutos_graph::{Id, Name, Table};
use mutos_math::dd::DoubleDouble;

use crate::{Beats, MapError, MetrePoint, Pitch, Seconds, Signs, TempoMap, TempoPoint, Tuned};

/// Something that lanes go by.
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    /// What the user calls it.
    pub name: String,
    /// What it holds.
    pub content: GuideContent,
}

/// What a guide holds.
#[derive(Clone, Debug, PartialEq)]
pub enum GuideContent {
    /// A tempo.
    Tempo(Tempo),
    /// Metres, each from its point on.
    Metres(Vec<MetrePoint>),
    /// Notes above a root, each from its beat on, or none: a key, a scale, a chord. The first one holds before its beat too.
    Harmony(Table<Beats, Option<Rooted>>),
    /// Tunings, likewise. Where there is none, an octave has twelve equal semitones, and A has 440 Hz.
    Tuning(Table<Beats, Option<Tuned>>),
    /// The signs that notes have.
    Signs(Signs),
}

impl Guide {
    /// Whether it tells of the scale of this number anywhere.
    #[must_use]
    pub fn tells_of(&self, scale: Id) -> bool {
        match &self.content {
            GuideContent::Harmony(points) => {
                let mut rooted = points.entries().iter().filter_map(|(_, rooted)| rooted.as_ref());
                rooted.any(|rooted| rooted.scale == scale)
            }
            GuideContent::Tuning(points) => {
                let mut tuned = points.entries().iter().filter_map(|(_, tuned)| tuned.as_ref());
                tuned.any(|tuned| tuned.scale == scale)
            }
            GuideContent::Tempo(_) | GuideContent::Metres(_) | GuideContent::Signs(_) => false,
        }
    }
}

/// A tempo that changes on its way.
#[derive(Clone, Debug, PartialEq)]
pub struct Tempo {
    /// The second of the timeline on which its beat 0 falls.
    pub origin: Seconds,
    /// The points of its map, at least one.
    pub points: Vec<TempoPoint>,
}

/// Notes above a root: those of a key, of a scale or of a chord.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Rooted {
    /// The root. Where the scale repeats at the octave, it is that of every octave.
    pub root: Pitch,
    /// The number of the [`Scale`](crate::Scale).
    pub scale: Id,
    /// The lowest note, where it is not the root, as that of C over E.
    pub bass: Option<Pitch>,
}

/// What a lane goes by a guide for.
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
    pub(crate) fn is_one(&self) -> bool {
        !matches!(self, Self::Other(name) if ROLES.iter().any(|(_, own)| *own == name.as_str()))
    }

    /// Whether a guide with this content serves for it.
    #[must_use]
    pub fn takes(&self, content: &GuideContent) -> bool {
        match self {
            Self::Tempo => matches!(content, GuideContent::Tempo(_)),
            Self::Metre => matches!(content, GuideContent::Metres(_)),
            Self::Tuning => matches!(content, GuideContent::Tuning(_)),
            Self::Signs => matches!(content, GuideContent::Signs(_)),
            Self::Key | Self::Scale | Self::Chord | Self::Other(_) => {
                matches!(content, GuideContent::Harmony(_)) && self.is_one()
            }
        }
    }
}

/// How the beats of a lane fall on the seconds of the timeline.
#[derive(Clone, Debug)]
pub struct Clock {
    origin: Seconds,
    /// None where a beat lasts a second.
    map: Option<TempoMap>,
}

impl Clock {
    /// That of a lane without a tempo: each beat falls on the second of the same number.
    pub const SECONDS: Self = Self {
        origin: Seconds::ZERO,
        map: None,
    };

    /// That of a tempo.
    ///
    /// # Errors
    ///
    /// Where its points make no map.
    pub fn new(tempo: &Tempo) -> Result<Self, MapError> {
        Ok(Self {
            origin: tempo.origin,
            map: Some(TempoMap::new(&tempo.points)?),
        })
    }

    /// The second on which a beat falls: that of the map ([`TempoMap::seconds_at`]) and that of its beat 0, summed in
    /// double-double.
    #[must_use]
    pub fn second_of(&self, beat: Beats) -> Seconds<DoubleDouble> {
        match &self.map {
            Some(map) => Seconds(map.seconds_at(beat).0 + self.origin.0.to_double_double()),
            None => Seconds(beat.0.to_double_double()),
        }
    }

    /// The beat that falls on a second ([`TempoMap::beats_at`]).
    #[must_use]
    pub fn beat_at(&self, second: Seconds<DoubleDouble>) -> Beats<DoubleDouble> {
        match &self.map {
            Some(map) => map.beats_at(Seconds(second.0 - self.origin.0.to_double_double())),
            None => Beats(second.0),
        }
    }

    /// Its tempo at a beat, in beats a minute.
    #[must_use]
    pub fn tempo_at(&self, beat: Beats) -> f64 {
        self.map.as_ref().map_or(60.0, |map| map.tempo_at(beat))
    }
}
