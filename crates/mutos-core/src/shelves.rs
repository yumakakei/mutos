// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The shelves in the file system: a folder among the user's local data, in which each work has a directory of its own
//! (docs/DESIGN.md §11.11).

use std::io::{self, ErrorKind};
use std::path::Path;

use mutos_sys::files::{Directory, Failed, Growing, Lock, Settling};
use mutos_sys::random;

use crate::keeper::number_of;
use crate::shelf::{Shelf, Wait};

/// The file by which a MUTOS keeps others away from the work that it has open. The system gives it free when that MUTOS ends, in
/// whatever way.
const LOCK: &str = "lock";

/// Whether a directory has a name as [`Shelves::begin`] gives.
fn is_shelf(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// The folder with the shelves of all works.
#[derive(Debug)]
pub struct Shelves {
    own: Directory,
    room: u64,
}

/// What [`Shelves::left`] has found.
#[derive(Debug, Default)]
pub struct Left {
    /// The shelves of works that have come to no end.
    pub drawers: Vec<Drawer>,
    /// How many there are besides, on which another MUTOS works. The lock of one that has just ended may stay for a moment on Windows,
    /// so that it is worth a second look.
    pub taken: usize,
    /// Those that cannot be looked at, by their names.
    pub failed: Vec<(String, Failed)>,
}

/// What comes of taking a shelf.
enum Take {
    Mine(Drawer),
    /// Another MUTOS has it.
    Taken,
    /// It has gone meanwhile.
    Gone,
}

impl Shelves {
    /// How much room is set aside for a journal unless the user sets something else: 1 MiB, thousands of steps.
    pub const ROOM: u64 = 1 << 20;

    /// Opens the folder at this path, and makes it for the user alone where it is not there. For a journal, room is set aside on the
    /// medium for so many bytes more than it has, so that there is some already when something is done.
    ///
    /// # Errors
    ///
    /// Where that fails, or the folder belongs to another user.
    pub fn open(path: &Path, room: u64) -> Result<Self, Failed> {
        // What is there, MUTOS has written itself, however large it is.
        let own = Directory::private(path, u64::MAX)?;
        Ok(Self { own, room })
    }

    /// A shelf for a new work. There is nothing on it.
    ///
    /// # Errors
    ///
    /// Where none can be made.
    pub fn begin(&self) -> Result<Drawer, Failed> {
        // That one is taken away is rare, and that the next one is too even more so. Where something is always in the way, this ends.
        for _ in 0..8 {
            let name = format!("{:016x}", u64::from_ne_bytes(random::bytes()?));
            self.own.make(&name)?;
            // Another MUTOS that looks for works right now may take it for one that is left, and clear it away.
            if let Take::Mine(mut drawer) = self.take(name)?
                && drawer.names()?.is_empty()
            {
                return Ok(drawer);
            }
        }
        Err(io::Error::from(ErrorKind::AlreadyExists).into())
    }

    /// The shelves of works that have come to no end, as MUTOS or the system has ended while someone worked. What another MUTOS has
    /// open now is not among them. A shelf without a journal goes away, as it has nothing to recover.
    ///
    /// # Errors
    ///
    /// Where no one can tell which shelves there are.
    pub fn left(&self) -> Result<Left, Failed> {
        let mut left = Left::default();
        let mut names = self.own.directories("")?;
        names.retain(|name| is_shelf(name));
        for name in names {
            let found = self.take(name.clone()).and_then(|mut take| {
                let has_journal = match &mut take {
                    Take::Mine(drawer) => drawer.names()?.iter().any(|name| number_of(name).is_some()),
                    Take::Taken | Take::Gone => false,
                };
                Ok((take, has_journal))
            });
            match found {
                Ok((Take::Mine(drawer), true)) => {
                    left.drawers.try_reserve(1)?;
                    left.drawers.push(drawer);
                }
                // Where it stays, it is found again the next time.
                Ok((Take::Mine(mut drawer), false)) => {
                    if crate::clear(&mut drawer).is_ok() {
                        _ = self.end(drawer);
                    }
                }
                Ok((Take::Taken, _)) => left.taken += 1,
                Ok((Take::Gone, _)) => {}
                Err(error) => {
                    left.failed.try_reserve(1)?;
                    left.failed.push((name, error));
                }
            }
        }
        Ok(left)
    }

    /// Takes a shelf away on which nothing is left, as that of a work which is closed.
    ///
    /// # Errors
    ///
    /// Where that fails, or something is on it still.
    pub fn end(&self, drawer: Drawer) -> Result<(), Failed> {
        let Drawer { own, name, lock, .. } = drawer;
        // As long as this one is locked, no other MUTOS takes the directory for one that is left.
        own.remove(LOCK)?;
        drop(own);
        let ended = self.own.remove_directory(&name);
        drop(lock);
        ended
    }

    /// The shelf of this name.
    fn take(&self, name: String) -> Result<Take, Failed> {
        let Some(own) = self.own.directory(&name)? else {
            return Ok(Take::Gone);
        };
        let lock = match own.lock(LOCK) {
            Ok(Some(lock)) => lock,
            Ok(None) => return Ok(Take::Taken),
            Err(Failed::System(error)) if error.kind() == ErrorKind::NotFound => return Ok(Take::Gone),
            Err(error) => return Err(error),
        };
        let (growing, room) = (Vec::new(), self.room);
        Ok(Take::Mine(Drawer {
            own,
            name,
            lock,
            growing,
            room,
        }))
    }
}

/// A shelf in the file system. No other MUTOS takes it as long as this one has it.
#[derive(Debug)]
pub struct Drawer {
    own: Directory,
    name: String,
    lock: Lock,
    /// The files that have been begun here, by the names that they have still.
    growing: Vec<(String, Growing)>,
    room: u64,
}

impl Drawer {
    fn forget(&mut self, name: &str) {
        self.growing.retain(|(own, _)| own != name);
    }

    fn growing(&mut self, name: &str) -> Option<&mut Growing> {
        self.growing
            .iter_mut()
            .find(|(own, _)| own == name)
            .map(|(_, file)| file)
    }
}

fn missing() -> Failed {
    io::Error::from(ErrorKind::NotFound).into()
}

impl Shelf for Drawer {
    type Error = Failed;
    type Wait = Settling;

    fn names(&mut self) -> Result<Vec<String>, Failed> {
        let mut names = self.own.names("")?;
        names.retain(|name| name != LOCK);
        Ok(names)
    }

    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, Failed> {
        self.own.read(name)
    }

    fn create(&mut self, name: &str) -> Result<(), Failed> {
        let mut own = String::new();
        own.try_reserve_exact(name.len())?;
        own.push_str(name);
        self.growing.try_reserve(1)?;
        // Media come all at once, and need no more than that.
        let room = if number_of(name).is_some() { self.room } else { 0 };
        let file = self.own.grow(name, room)?;
        self.forget(name);
        self.growing.push((own, file));
        Ok(())
    }

    fn add(&mut self, name: &str, bytes: &[u8]) -> Result<(), Failed> {
        self.growing(name).ok_or_else(missing)?.add(bytes)
    }

    fn commit(&mut self, name: &str) -> Result<Settling, Failed> {
        if let Some(file) = self.growing(name) {
            return Ok(file.settling());
        }
        self.own.settling(name)?.ok_or_else(missing)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Failed> {
        self.own.rename(from, to)?;
        self.forget(from);
        self.forget(to);
        Ok(())
    }

    fn remove(&mut self, name: &str) -> Result<(), Failed> {
        self.own.remove(name)?;
        self.forget(name);
        Ok(())
    }

    fn settle(&mut self) -> Result<(), Failed> {
        self.own.settle("")
    }

    fn random(&mut self) -> Result<[u8; 64], Failed> {
        Ok(random::bytes()?)
    }
}

impl Wait for Settling {
    type Error = Failed;

    fn wait(self) -> Result<(), Failed> {
        Self::wait(self)
    }
}
