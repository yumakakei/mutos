// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The timeline of MUTOS (docs/DESIGN.md §4): what changes with time, while the graph stays as it is.
//!
//! - [`Beats`] and [`Seconds`] are the two bases of time, held as fractions. A [`TempoMap`] leads from the one to the other
//!   and on to samples, and a [`MetreMap`] divides the beats into bars.
//! - A [`Timeline`] has [`Lane`]s: of [`Notes`], of a [`Control`] or of [`Audio`], each of which is a source node of the graph
//!   (§3.3), and of [`Mark`]s. [`Timeline::check`] looks whether all of it is right.
//! - Lanes go by [`Guide`]s: by a tempo, a metre, a key, a scale, chords, a tuning, signs. There may be several of each.
//! - What lies between two points of a control, its value space decides ([`Points`], [`Way`]).
//! - A [`Note`] has any [`Pitch`], or none. A [`Tuning`] tells how high names sound, and a key how the others are written.
//! - A [`Scale`] is any notes above a root, and a [`Row`] an order of them.
//! - What has 7, 16 or 32 bits in MIDI, is a number from 0 to 1 here ([`Scaling`]).
#![forbid(unsafe_code)]

use std::fmt;

mod bezier;
mod clips;
mod control;
mod curve;
mod guides;
mod lanes;
mod media;
mod metre;
mod midi;
mod nodes;
mod notes;
mod pitch;
mod rational;
mod rows;
mod scale;
mod signs;
mod tempo;
mod time;
mod tuning;

pub use bezier::Handle;
pub use clips::{Audio, Choice, Clip, ClipFault, Fade, FadeShape, Position, Take, TakeFault};
pub use control::{ControlFault, ControlPoint, Points, Way};
pub use curve::{Fault, Shape};
pub use guides::{Clock, Guide, GuideContent, Role, Rooted, Tempo};
pub use lanes::{Content, Control, Heard, Holder, Lane, Maps, Mark, Part, Problem, Refusal, Timeline};
pub use media::{Medium, Sound};
pub use metre::{BarPosition, Group, Metre, MetreMap, MetrePoint};
pub use midi::Scaling;
pub use notes::{
    ChannelControl, ChannelController, Gesture, Layer, Note, NoteController, NoteFault, Notes, Pad, Played, Span,
};
pub use pitch::{Letter, Pitch, Spelling};
pub use rational::Rational;
pub use rows::{Form, Member, Row, RowFault, Statement, Steps};
pub use scale::{About, Degree, Interval, Motion, Nearest, Scale, ScaleFault};
pub use signs::{Sign, Signs};
pub use tempo::{TempoMap, TempoPoint};
pub use time::{Beats, SamplePosition, Seconds};
pub use tuning::{Reference, Tuned, Tuning};

/// Why a list of points makes no map. Points are named by their index in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MapError {
    /// There is no point.
    Empty,
    /// The point does not stand after the one before it.
    Order(usize),
    /// The tempo of the point, or its shape, is none.
    Tempo(usize, Fault),
    /// The bar that begins at the point has no number of 64 bits.
    Bars(usize),
    /// There is no memory for the map.
    Memory,
}

impl fmt::Display for MapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "there is no point"),
            Self::Order(point) => write!(f, "point {point} does not stand after the one before it"),
            Self::Tempo(point, fault) => write!(f, "the tempo from point {point} on {fault}"),
            Self::Bars(point) => write!(f, "too many bars lie before point {point}"),
            Self::Memory => write!(f, "there is no memory for the map"),
        }
    }
}

impl std::error::Error for MapError {}
