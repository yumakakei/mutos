// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Notes (docs/DESIGN.md §3.7, §3.8, §4.4): what a score has of them, what is heard, and whatever else belongs to them. What
//! MIDI 2.0 has of a note, it means here too.

use mutos_graph::{Constant, Id, Name, Real, Space, Table, Unit};
use mutos_math::dd::DoubleDouble;

use crate::control::{ControlFault, ControlPoint, Points};
use crate::midi::Scaling;
use crate::{Beats, Clock, Member, Pitch, Rational, Seconds};

/// A note. It has a pitch, or presses a key of an instrument, or both.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// Where it begins, as a score has it.
    pub at: Beats,
    /// How long it is, as a score has it.
    pub length: Beats,
    /// When it is heard; if it does not tell, just as the score has it.
    pub played: Option<Played>,
    /// Its pitch; none where it has no definite one, as a clap.
    pub pitch: Option<Pitch>,
    /// Which key it presses; if it does not tell, the one that is nearest to its pitch.
    pub key: Option<Pad>,
    /// Its channel, by which controls of a layer reach it. There is no last one: what plays the notes may have as few as it
    /// likes.
    pub channel: u32,
    /// How fast the key goes down, from 0 to 1: 0 is no end of the note, as it was in MIDI 1.0.
    pub velocity: Real,
    /// How fast the key comes up again, from 0 to 1.
    pub release: Real,
    /// Its own controls, from where it is heard to begin.
    pub controls: Table<NoteController, Gesture>,
    /// Whatever else belongs to it, by names: a syllable, a bowing, a finger, a string and a fret, a stroke of a drum. A later
    /// version, a script or a user may have names that this one does not know.
    pub marks: Table<Name, Constant>,
    /// Which numbers of rows it stands for.
    pub rows: Vec<Member>,
}

/// A key or a pad of an instrument.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pad {
    /// The key of this number, of which middle C is 60 on a keyboard of MIDI.
    Number(u32),
    /// The one with this name, such as `snare`: which number that is, the instrument tells.
    Named(Name),
}

/// A length of time on one of the two bases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Span {
    /// In beats, which go with the tempo.
    Beats(Beats),
    /// In seconds.
    Seconds(Seconds),
}

/// When a note is heard that is not played just as it is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Played {
    /// How much later than it is written it begins; below 0, how much earlier.
    pub late: Span,
    /// How long its key stays down; if it does not tell, as long as it is written.
    pub length: Option<Span>,
}

/// The points of a control of a note, over beats or over seconds: a slide goes with the tempo, and a vibrato may not.
#[derive(Clone, Debug, PartialEq)]
pub enum Gesture {
    /// Over beats.
    Beats(Points<Beats>),
    /// Over seconds.
    Seconds(Points<Seconds>),
}

impl Gesture {
    /// Tells of each point with a fault, by a rule, where it is and what it is.
    fn faults<'a>(
        &'a self,
        fault: impl Fn(&ControlPoint) -> Option<ControlFault> + Copy + 'a,
    ) -> impl Iterator<Item = (Rational, ControlFault)> + 'a {
        let (beats, seconds) = match self {
            Self::Beats(points) => (Some(points), None),
            Self::Seconds(points) => (None, Some(points)),
        };
        let beats = beats.into_iter().flat_map(move |points| points.faults_by(fault));
        let seconds = seconds.into_iter().flat_map(move |points| points.faults_by(fault));
        beats
            .map(|(at, fault)| (at.0, fault))
            .chain(seconds.map(|(at, fault)| (at.0, fault)))
    }
}

/// What a control of a single note drives.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum NoteController {
    /// How far its pitch moves from that with which it begins, in semitones.
    Pitch,
    /// The pressure on its key.
    Pressure,
    /// The registered controller of notes with this number.
    Registered(u8),
    /// The assignable controller of notes with this number.
    Assignable(u8),
    /// Something else that has a name, such as a parameter of an instrument, with the space of its values.
    Named(Name, Space),
}

/// What a control of a whole channel drives.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ChannelController {
    /// How far the pitches of all its notes are moved, in semitones.
    Pitch,
    /// The bend of the pitch as MIDI has it: 1/2 is none, and how far 0 and 1 lead, what plays the notes decides.
    Bend,
    /// The pressure on all of its keys.
    Pressure,
    /// The control change of this number, up to 127: 64 is the sustain pedal.
    Change(u8),
    /// The registered controller of a bank and an index in it, each up to 127.
    Registered(u8, u8),
    /// The assignable controller, likewise.
    Assignable(u8, u8),
    /// Something else that has a name, with the space of its values.
    Named(Name, Space),
}

/// The space of the controllers of MIDI, whose values lie from 0 to 1.
const PART: Space = Space::Linear(Unit::One);

/// What is wrong with a point of these. As a curve stays between the least and the greatest of its four numbers, its handles
/// lie from 0 to 1 as well.
fn part_fault(point: &ControlPoint) -> Option<ControlFault> {
    let is_part = |number: f64| (0.0..=1.0).contains(&number);
    let beyond = || (!point.numbers().all(is_part)).then_some(ControlFault::Range);
    point.fault(&PART).or_else(beyond)
}

/// The space of pitches.
const PITCH: Space = Space::Linear(Unit::Semitones);

impl NoteController {
    /// The space of its values.
    #[must_use]
    pub const fn space(&self) -> &Space {
        match self {
            Self::Pitch => &PITCH,
            Self::Named(_, space) => space,
            _ => &PART,
        }
    }

    /// Tells of each point with a fault where it is and what it is.
    pub fn faults<'a>(&'a self, gesture: &'a Gesture) -> impl Iterator<Item = (Rational, ControlFault)> + 'a {
        gesture.faults(move |point| match self {
            Self::Pitch | Self::Named(..) => point.fault(self.space()),
            _ => part_fault(point),
        })
    }

    /// How the integers of MIDI become its values. That of the third registered controller is a pitch, with seven bits
    /// before the point.
    #[must_use]
    pub const fn scaling(&self) -> Scaling {
        match self {
            Self::Registered(3) => Scaling::ZeroExtension,
            _ => Scaling::MinCenterMax,
        }
    }
}

impl ChannelController {
    /// The space of its values.
    #[must_use]
    pub const fn space(&self) -> &Space {
        match self {
            Self::Pitch => &PITCH,
            Self::Named(_, space) => space,
            _ => &PART,
        }
    }

    /// Tells of each point with a fault where it is and what it is.
    pub fn faults<'a>(&'a self, points: &'a Points) -> impl Iterator<Item = (Beats, ControlFault)> + 'a {
        points.faults_by(move |point| match self {
            Self::Pitch | Self::Named(..) => point.fault(self.space()),
            _ => part_fault(point),
        })
    }

    /// How the integers of MIDI become its values. The registered controllers up to index 31, such as the range of the pitch
    /// bend, are numbers of a fixed point.
    #[must_use]
    pub const fn scaling(&self) -> Scaling {
        match self {
            Self::Registered(_, 0..=31) => Scaling::ZeroExtension,
            _ => Scaling::MinCenterMax,
        }
    }

    /// Whether there is such a controller.
    pub(crate) const fn is_one(&self) -> bool {
        match self {
            Self::Pitch | Self::Bend | Self::Pressure | Self::Named(..) => true,
            Self::Change(number) => *number < 128,
            Self::Registered(bank, index) | Self::Assignable(bank, index) => *bank < 128 && *index < 128,
        }
    }
}

/// The controller of a channel.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChannelControl {
    /// The channel.
    pub channel: u32,
    /// Which controller.
    pub controller: ChannelController,
}

/// What a lane of notes holds: the takes of a passage lie in it as layers, of which one is heard at a time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes {
    /// The layers.
    pub layers: Table<Id, Layer>,
    /// Which layer is heard from which beat on. The first one holds before that too, and where nothing is chosen, the layer
    /// of the lowest number is heard.
    pub chosen: Table<Beats, Id>,
}

/// A layer of a lane of notes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    /// Its notes.
    pub notes: Table<Id, Note>,
    /// The controls of its channels.
    pub controls: Table<ChannelControl, Points>,
}

/// What is wrong with a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum NoteFault {
    /// It has neither a pitch nor a key.
    Nothing,
    /// Its pitch is infinite.
    Pitch,
    /// A velocity of it is not from 0 to 1.
    Velocity,
    /// It ends before it begins, or where there is no fraction any more.
    Length,
    /// It is heard to end before it begins, or begins or ends where there is no fraction any more.
    Played,
}

impl Note {
    /// Where it ends, as a score has it; none beyond the range of fractions.
    #[must_use]
    pub fn end(&self) -> Option<Beats> {
        self.at.checked_add(self.length)
    }

    /// The seconds on which it is heard to begin and to end by a clock; none beyond the range of fractions. A length in beats
    /// goes with the tempo from the beat at which it is played, and what it comes late by in seconds is added to both.
    #[must_use]
    pub fn heard(&self, clock: &Clock) -> Option<[Seconds<DoubleDouble>; 2]> {
        let late = self.played.map_or(Span::Beats(Beats::ZERO), |played| played.late);
        let length = self.played.and_then(|played| played.length);
        let (from, late) = match late {
            Span::Beats(beats) => (self.at.checked_add(beats)?, DoubleDouble::from_f64(0.0)),
            Span::Seconds(seconds) => (self.at, seconds.0.to_double_double()),
        };
        let second = |beat| clock.second_of(beat).0 + late;
        let end = match length.unwrap_or(Span::Beats(self.length)) {
            Span::Beats(beats) => second(from.checked_add(beats)?),
            Span::Seconds(seconds) => second(from) + seconds.0.to_double_double(),
        };
        Some([second(from), end].map(Seconds))
    }

    /// What is wrong with it, but for its controls and its rows.
    pub(crate) fn fault(&self) -> Option<NoteFault> {
        let is_part = |velocity: Real| (0.0..=1.0).contains(&velocity.get());
        let is_infinite =
            |pitch: &Pitch| matches!(pitch, Pitch::Height { semitones, .. } if !semitones.get().is_finite());
        if self.pitch.is_none() && self.key.is_none() {
            Some(NoteFault::Nothing)
        } else if self.pitch.as_ref().is_some_and(is_infinite) {
            Some(NoteFault::Pitch)
        } else if !(is_part(self.velocity) && is_part(self.release)) {
            Some(NoteFault::Velocity)
        } else if self.length < Beats::ZERO || self.end().is_none() {
            Some(NoteFault::Length)
        } else if !self.played.is_none_or(|played| self.can_be(played)) {
            Some(NoteFault::Played)
        } else {
            None
        }
    }

    /// Whether the note can be played so.
    fn can_be(&self, played: Played) -> bool {
        let from = match played.late {
            Span::Beats(beats) => self.at.checked_add(beats),
            Span::Seconds(_) => Some(self.at),
        };
        let has_end = |from: Beats| match played.length {
            Some(Span::Beats(beats)) => beats >= Beats::ZERO && from.checked_add(beats).is_some(),
            Some(Span::Seconds(seconds)) => seconds >= Seconds::ZERO,
            None => from.checked_add(self.length).is_some(),
        };
        from.is_some_and(has_end)
    }
}

impl Notes {
    /// The layer that is heard at a beat.
    #[must_use]
    pub fn layer_at(&self, beat: Beats) -> Option<Id> {
        let chosen = self.chosen.holding(&beat).map(|(_, layer)| *layer);
        chosen.or_else(|| self.layers.entries().first().map(|(layer, _)| *layer))
    }

    /// The notes that are heard: of each layer those that begin where it is, each to its own end, so that a note goes on
    /// where another layer takes over.
    pub fn heard(&self) -> impl Iterator<Item = (Id, &Note)> {
        let layers = self.layers.entries().iter();
        layers.flat_map(move |(layer, Layer { notes, .. })| {
            let notes = notes.entries().iter().map(|(id, note)| (*id, note));
            notes.filter(move |(_, note)| self.layer_at(note.at) == Some(*layer))
        })
    }
}
