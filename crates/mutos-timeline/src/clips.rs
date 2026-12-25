// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Clips of audio (docs/DESIGN.md §3.8, §4.1): each stands at a beat or at a second, and what is in it flows in seconds,
//! whatever the tempo.

use mutos_graph::{Digest, Id, Layout, Real, Space, Table, Unit, Value};
use mutos_math::dd::DoubleDouble;
use mutos_math::elementary::cos_sin_2pi_dd;

use crate::bezier::{Across, Handle};
use crate::control::{Points, curved};
use crate::{Beats, Clock, Rational, Seconds};

/// What a lane of audio holds. Where clips lie over one another, they are summed.
#[derive(Clone, Debug, PartialEq)]
pub struct Audio {
    /// The layout of the lane's channels.
    pub layout: Layout,
    /// The clips.
    pub clips: Table<Id, Clip>,
}

/// A place on the timeline, on one of the two bases of time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    /// At a beat, which moves in time as the tempo changes.
    Beat(Beats),
    /// At a second, which stays, as the picture of a film does.
    Second(Seconds),
}

impl Position {
    /// The second on which it falls in a lane that goes by a clock.
    #[must_use]
    pub fn second(self, clock: &Clock) -> Seconds<DoubleDouble> {
        match self {
            Self::Beat(beat) => clock.second_of(beat),
            Self::Second(second) => second.into(),
        }
    }
}

/// A clip: a part of a time of its own, in seconds, in which lie the takes of a passage. One of them is heard at a time.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// Where it stands on the timeline.
    pub at: Position,
    /// Which of its own seconds falls there.
    pub anchor: Seconds,
    /// The second from which on it is heard.
    pub from: Seconds,
    /// The second at which it ends.
    pub to: Seconds,
    /// The takes.
    pub takes: Table<Id, Take>,
    /// Which take is heard from which second on. The first one holds before that too, and where nothing is chosen, the take
    /// of the lowest number is heard.
    pub chosen: Table<Seconds, Choice>,
    /// Its level in decibels.
    pub level: Real,
    /// How the level goes on its way, over the seconds of the clip: decibels that are added to that, such as those that make
    /// each word of a song as loud. Without a point they are 0.
    pub levels: Points<Seconds>,
    /// How it begins.
    pub fade_in: Fade,
    /// How it ends: the same backwards in time.
    pub fade_out: Fade,
    /// Values for lanes of controls, by their numbers, over the seconds of the clip: those of the places of a film's sounds
    /// come with their audio, and stay with it whatever the tempo. While the clip is heard, they take the place of the
    /// lane's own; of two clips that have some, those of the one count that began last.
    pub controls: Table<Id, Points<Seconds>>,
}

/// A take: a part of a medium, which is heard as fast as it was recorded. All times of a clip, those of its takes among them,
/// count what is heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Take {
    /// The medium.
    pub medium: Digest,
    /// Which of the medium's channels, counted from 0, each channel of the lane takes.
    pub channels: Vec<u32>,
    /// The second of the medium with which it begins.
    pub from: Seconds,
    /// The second of the clip at which it begins.
    pub at: Seconds,
    /// How long it is. Beyond its ends, and beyond those of the medium, there is silence.
    pub length: Seconds,
}

/// The choice of a take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    /// The take.
    pub take: Id,
    /// How the take before goes over into it, half of the time before the second of the choice and half of it behind: this
    /// one fades in as is told here, while the other fades out by the same backwards in time.
    pub fade: Fade,
}

/// How a sound begins, or, backwards in time, how it ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    /// How long it takes.
    pub length: Seconds,
    /// How the factor of the sound goes from 0 to 1.
    pub shape: FadeShape,
}

/// The way of a fade.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum FadeShape {
    /// Straight: where a sound goes over into itself, it stays as loud.
    Straight,
    /// By a quarter of a sine, so that the squares of both factors sum to 1: where a sound goes over into another, which has
    /// nothing in common with it, they stay as loud together.
    EqualPower,
    /// Along a cubic Bézier curve with these handles.
    Curve([Handle; 2]),
}

/// What is wrong with a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum ClipFault {
    /// It ends before it begins.
    Length,
    /// Its level is none.
    Level,
    /// The fade at its beginning or at its end is shorter than none, or has a curve that runs back in time or is no curve.
    Fade,
}

/// What is wrong with a take of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum TakeFault {
    /// It ends before it begins.
    Length,
    /// It has more channels, or fewer, than the lane.
    Channels,
}

impl Fade {
    /// None at all.
    pub const NONE: Self = Self {
        length: Seconds::ZERO,
        shape: FadeShape::Straight,
    };

    pub(crate) fn is_one(&self) -> bool {
        let is_shape = match self.shape {
            FadeShape::Curve(handles) => {
                let numbers = handles.iter().flat_map(|handle| [handle.at, handle.value]);
                numbers.into_iter().all(f64::is_finite) && Across::new(handles.map(|handle| handle.at)).is_some()
            }
            _ => true,
        };
        self.length >= Seconds::ZERO && is_shape
    }

    /// The factor of the sound so long after the beginning of the fade: 0 before it and 1 from its end on, and of one that
    /// is right, as near as a control has its values ([`Points::value_at`]).
    #[must_use]
    pub fn factor(&self, after: Seconds) -> f64 {
        if after >= self.length {
            return 1.0;
        }
        if after <= Seconds::ZERO {
            return 0.0;
        }
        let part = after.0.minus(Rational::ZERO) / self.length.0.minus(Rational::ZERO);
        match self.shape {
            FadeShape::Straight => part.hi,
            FadeShape::EqualPower => cos_sin_2pi_dd(part.scaled(-2)).1.hi,
            FadeShape::Curve(handles) => match curved(&Space::Linear(Unit::One), [0.0, 1.0], handles, part) {
                Some(Value::Number(factor)) => factor.get(),
                _ => part.hi,
            },
        }
    }
}

impl Clip {
    /// What is wrong with it, but for what it holds.
    pub(crate) fn fault(&self) -> Option<ClipFault> {
        if self.to < self.from {
            Some(ClipFault::Length)
        } else if !Space::Decibels.holds(&Value::Number(self.level)) {
            Some(ClipFault::Level)
        } else if !(self.fade_in.is_one() && self.fade_out.is_one()) {
            Some(ClipFault::Fade)
        } else {
            None
        }
    }

    /// The second of the timeline on which one of the clip's own falls.
    #[must_use]
    pub fn second_of(&self, own: Seconds, clock: &Clock) -> Seconds<DoubleDouble> {
        Seconds(self.at.second(clock).0 + own.0.minus(self.anchor.0))
    }

    /// The take that is heard at one of the clip's seconds, whether it has a sound there or not.
    #[must_use]
    pub fn take_at(&self, own: Seconds) -> Option<Id> {
        let chosen = self.chosen.holding(&own).map(|(_, choice)| choice.take);
        chosen.or_else(|| self.takes.entries().first().map(|(take, _)| *take))
    }
}

impl Take {
    /// What is wrong with it in a lane of so many channels.
    pub(crate) fn fault(&self, channels: usize) -> Option<TakeFault> {
        if self.length < Seconds::ZERO {
            Some(TakeFault::Length)
        } else if self.channels.len() != channels {
            Some(TakeFault::Channels)
        } else {
            None
        }
    }
}
