// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The timeline of MUTOS (docs/DESIGN.md §4): positions held as rational numbers of beats and of seconds, the tempo map,
//! which leads from the one to the other and on to samples, and the metres, which divide the beats into bars. The lanes,
//! each of which is a source node of the graph (§3.3), are to follow.
#![forbid(unsafe_code)]

use std::fmt;

mod curve;
mod metre;
mod nodes;
mod rational;
mod tempo;
mod time;

pub use curve::{Fault, Handle, Shape};
pub use metre::{BarPosition, Metre, MetreMap, MetrePoint};
pub use rational::Rational;
pub use tempo::{TempoMap, TempoPoint};
pub use time::{Beats, SamplePosition, Seconds};

/// Why a list of points makes no map. Points are named by their index in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
