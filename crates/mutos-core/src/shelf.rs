// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Where a work is kept until it is saved.

use std::collections::TryReserveError;
use std::fmt;

/// Where what belongs to one work lies until the project is saved: a folder of its own among the user's local data (docs/DESIGN.md
/// §11.11), into which no one else writes, or that of a test. Its files have plain names.
pub trait Shelf {
    /// Why something could not be done. Both that it can be made of tell that there is no memory, for a list or for a text.
    type Error: From<TryReserveError> + From<fmt::Error> + fmt::Debug;
    /// What waits for a file to be on the medium.
    type Wait: Wait<Error = Self::Error>;

    /// The names of the files, in any order.
    ///
    /// # Errors
    ///
    /// Where they cannot be told.
    fn names(&mut self) -> Result<Vec<String>, Self::Error>;

    /// What a file holds; none where there is no such file.
    ///
    /// # Errors
    ///
    /// Where there is one that cannot be read.
    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Makes a file without anything in it, in the place of one of this name if there is one.
    ///
    /// # Errors
    ///
    /// Where that fails.
    fn create(&mut self, name: &str) -> Result<(), Self::Error>;

    /// Adds something to the end of a file. Once this has been done, it is there even where MUTOS ends right after.
    ///
    /// # Errors
    ///
    /// Where that fails. Any part of it may be there then.
    fn add(&mut self, name: &str, bytes: &[u8]) -> Result<(), Self::Error>;

    /// What waits until a file is on the medium by its name, with all that has been added to it until now, so that it is there even
    /// where the power fails right after. For a file that has been created here and not renamed, this needs no memory.
    ///
    /// # Errors
    ///
    /// Where there is no such file.
    fn commit(&mut self, name: &str) -> Result<Self::Wait, Self::Error>;

    /// Gives a file another name, at once in the place of one that has it.
    ///
    /// # Errors
    ///
    /// Where that fails.
    fn rename(&mut self, from: &str, to: &str) -> Result<(), Self::Error>;

    /// Takes a file away, if it is there.
    ///
    /// # Errors
    ///
    /// Where that fails.
    fn remove(&mut self, name: &str) -> Result<(), Self::Error>;

    /// Waits until the names of all files are on the medium as they are now, so that none that has been taken away can come back
    /// where the power fails.
    ///
    /// # Errors
    ///
    /// Where that fails.
    fn settle(&mut self) -> Result<(), Self::Error>;

    /// Random bits of the system, by which one journal is told from all others.
    ///
    /// # Errors
    ///
    /// Where the system gives none.
    fn random(&mut self) -> Result<[u8; 64], Self::Error>;
}

/// What waits for a file to be on the medium. As that may take long, another thread can do so, while more is done on the shelf.
///
/// Once someone has waited for a file in vain, all others who wait for the same file do so in vain too, those as well who have asked
/// before. A system tells of the failure to one of them alone, and to the others that all is well.
pub trait Wait {
    /// What the shelf tells.
    type Error;

    /// Waits.
    ///
    /// # Errors
    ///
    /// Where that fails. No one knows then what is on the medium, and waiting once more would not tell.
    fn wait(self) -> Result<(), Self::Error>;
}
