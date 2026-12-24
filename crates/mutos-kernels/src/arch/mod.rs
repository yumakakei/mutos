// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels in assembly (docs/DESIGN.md §7): what lays the parts out for them and calls them, which is
//! the same on every processor, and a module for each architecture, whose naked functions are the
//! kernels, a file for each level. Where a part has no kernel, or one has it but a state is not finite,
//! the portable form serves.
//!
//! Every kernel is a leaf that calls nothing, moves no stack pointer and changes no register that its
//! calling convention keeps, and takes its constants from memory that its caller gives it.

#![cfg_attr(
    not(any(all(target_arch = "aarch64", target_endian = "little"), target_arch = "x86_64")),
    allow(dead_code, reason = "what only the kernels take, where there are none")
)]

mod bins;
mod eights;
mod lanes;
mod paths;
mod stages;
#[cfg(test)]
mod tests;
mod windowed;

// Before the kernels, which are made by its macros.
#[cfg(any(all(target_arch = "aarch64", target_endian = "little"), target_arch = "x86_64"))]
#[macro_use]
mod allpasses;

#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
#[path = "../aarch64/mod.rs"]
mod set;
#[cfg(not(any(all(target_arch = "aarch64", target_endian = "little"), target_arch = "x86_64")))]
#[path = "../other.rs"]
mod set;
#[cfg(target_arch = "x86_64")]
#[path = "../x86_64/mod.rs"]
mod set;

pub use bins::Bins;
pub use eights::Eights;
#[cfg(test)]
pub use lanes::fewest_in_lanes;
pub use lanes::{Lanes, ROWS};
pub use paths::{Down, Paths, Rows, Up, halves};
pub use stages::{FirstStage, Inputs, LaterStage, least};
pub use windowed::Windowed;

/// The kernels that a set of instructions has for each part, where they take less time than the portable forms.
pub trait Choice: Sized {
    /// Those of the complex transform's stages.
    fn stages(self) -> Option<&'static stages::Kernels> {
        None
    }

    /// Those of the real transform's own steps.
    fn bins(self) -> Option<&'static bins::Kernels> {
        None
    }

    /// Those of a windowed halfband stage of this many taps besides the middle one.
    fn windowed(self, _taps: usize) -> Option<windowed::Kernels> {
        None
    }

    /// Those of the two paths of an elliptic halfband stage for this many signals side by side, where they take less time than
    /// those for fewer.
    fn paths(self, _signals: usize) -> Option<&'static paths::Kernels> {
        None
    }

    /// That of the outputs of a decimating elliptic stage from the pairs of its paths' outputs.
    fn halves(self) -> Option<set::Kernel<paths::Halves>> {
        None
    }

    /// That of a section by itself.
    fn eights(self) -> Option<Eights> {
        None
    }

    /// Those that run the sections of so many signals side by side, 1, 2 or 4: those that take the least time, and where
    /// others take fewer samples, these.
    fn lanes(self, _signals: usize) -> Option<[&'static lanes::Kernels; 2]> {
        None
    }
}
