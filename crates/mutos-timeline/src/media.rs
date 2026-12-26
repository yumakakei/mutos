// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The media of a project (docs/DESIGN.md §11.5): the sounds that clips play, and whatever else belongs to it. Each is named by the
//! digest of its file, and here is what that was found to hold.

use mutos_graph::Name;

use crate::Rational;

/// A medium of a project: a sound, a picture, a score, a tuning, or anything else that belongs to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Medium {
    /// What it is: `audio`, `image`, or another name.
    pub kind: Name,
    /// The format that was found in it, whatever its name said.
    pub format: Name,
    /// The name of the file that the user imported.
    pub name: String,
    /// How large it is, if it is a sound.
    pub sound: Option<Sound>,
}

/// The size of a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    /// Its channels.
    pub channels: u32,
    /// Its samples in each channel.
    pub frames: u64,
    /// Its samples a second.
    pub rate: Rational,
}

impl Sound {
    /// Whether it can be: a sound goes on in time.
    #[must_use]
    pub fn is_one(&self) -> bool {
        self.rate > Rational::ZERO
    }
}
