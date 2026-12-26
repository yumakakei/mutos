// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The core process of MUTOS (docs/DESIGN.md §8.4), which holds the one authoritative state of a project. Everything that is done
//! to the project goes through a [`Work`]. It makes the steps, undoes them and makes them again, saves the project, and keeps on
//! a [`Shelf`] what is not saved yet: in a recovery journal (§11.11), from which [`recover`] takes it up again where MUTOS or the
//! system has come to an end in between.
#![forbid(unsafe_code)]

mod committer;
mod keeper;
mod media;
mod recovery;
mod shelf;
mod shelves;
mod work;

pub use committer::Committer;
pub use keeper::{Commit, Committed, Settings, clear};
pub use media::Unread;
pub use recovery::{Recovered, Stand, recover};
pub use shelf::{Shelf, Wait};
pub use shelves::{Drawer, Left, Shelves};
pub use work::{Base, Ending, NotSaved, Work};
