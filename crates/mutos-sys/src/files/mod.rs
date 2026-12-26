// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Files in a folder that is not trusted (docs/DESIGN.md §11.13), such as a project that has come as a repository of Git or
//! as an archive: they are opened by their names below the folder, no link is followed on the way, only regular files are read,
//! and nothing that stands in the place of one makes anyone wait.
//!
//! Each system has functions that look up a name below a directory that is open already, so that no one can put a link into the
//! way between a check and what it is for. What they do alike is here, and each has a file of its own.
//!
//! What MUTOS keeps for itself, such as the recovery journal (§11.11), lies in a directory that no other user can open. There files
//! grow while others wait until they are on the medium, and a lock tells whether another process works there.

use std::collections::TryReserveError;
use std::fmt;
use std::fs::{File, TryLockError};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(unix)]
mod unix;

/// What stands by a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    /// A link, or anything else of which MUTOS makes no use.
    Other,
}

/// Why something cannot be done with a file.
#[derive(Debug)]
pub enum Failed {
    /// The path is none of those that a project has: it leads up, or has other than letters, digits, `.`, `_` and `-` in a name.
    Name,
    /// A link stands at the place, or on the way to it.
    Link,
    /// What stands there is no regular file, or no directory where one should be.
    Kind,
    /// The file has more bytes than were to be read.
    Large,
    /// There is no memory for it.
    Memory,
    /// Someone has waited in vain for this file before. What it holds may not be on the medium, whatever the system says now.
    Lost,
    /// The system says so.
    System(io::Error),
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name => f.write_str("no file of a project has such a name"),
            Self::Link => f.write_str("a link is in the way"),
            Self::Kind => f.write_str("it is another kind of file"),
            Self::Large => f.write_str("the file is too large"),
            Self::Memory => f.write_str("there is not enough memory"),
            Self::Lost => f.write_str("what was written to it before may not be on the disk"),
            Self::System(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Failed {}

impl From<TryReserveError> for Failed {
    fn from(_: TryReserveError) -> Self {
        Self::Memory
    }
}

/// A text that is being made has no other fault.
impl From<fmt::Error> for Failed {
    fn from(_: fmt::Error) -> Self {
        Self::Memory
    }
}

impl From<io::Error> for Failed {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            ErrorKind::OutOfMemory => Self::Memory,
            ErrorKind::NotADirectory | ErrorKind::IsADirectory => Self::Kind,
            _ if system::is_link(&error) => Self::Link,
            _ => Self::System(error),
        }
    }
}

/// None where there is nothing by that name.
fn unless_missing<T>(result: io::Result<T>) -> Result<Option<T>, Failed> {
    match result {
        Ok(found) => Ok(Some(found)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Waits until the names in a directory are on the medium, unless the file system cannot do that.
fn settle_names(directory: &File) -> Result<(), Failed> {
    match system::settle_names(directory) {
        Err(error) if matches!(error.kind(), ErrorKind::InvalidInput | ErrorKind::Unsupported) => Ok(()),
        settled => Ok(settled?),
    }
}

/// Whether each part of a path is a name that a file of a project can have, on every system.
fn check(path: &str) -> Result<(), Failed> {
    let belongs = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-');
    let is_name = |name: &str| {
        (1..=255).contains(&name.len()) && name.bytes().all(belongs) && !name.starts_with('.') && !name.ends_with('.')
    };
    let is_path = path.len() <= system::LONGEST && path.split('/').all(is_name);
    if is_path { Ok(()) } else { Err(Failed::Name) }
}

/// A directory that is open, below which files are found by paths with `/` between their names. The empty path is the directory
/// itself.
#[derive(Debug)]
pub struct Directory {
    own: File,
    /// How many bytes a file may have that is read.
    limit: u64,
}

impl Directory {
    /// Opens a directory that the user has chosen, wherever its path leads. No file of more than `limit` bytes is read below it.
    ///
    /// # Errors
    ///
    /// Where there is none, or it cannot be read.
    pub fn open(path: &Path, limit: u64) -> Result<Self, Failed> {
        Self::of(system::chosen(path)?, limit)
    }

    /// Opens a directory of MUTOS's own, and makes it where it is not there, with those in which it lies. No other user can open what
    /// is in it, as far as the system knows users: where one could, that ends here. On Windows it is as private as the
    /// directory in which it lies, as the local data of a user are.
    ///
    /// # Errors
    ///
    /// Where it cannot be made, or belongs to another user.
    pub fn private(path: &Path, limit: u64) -> Result<Self, Failed> {
        Self::of(system::private(path)?, limit)
    }

    fn of(own: File, limit: u64) -> Result<Self, Failed> {
        if own.metadata()?.is_dir() {
            Ok(Self { own, limit })
        } else {
            Err(Failed::Kind)
        }
    }

    /// A directory below this one, by itself; none where there is none.
    ///
    /// # Errors
    ///
    /// Where something else stands there, or it cannot be read.
    pub fn directory(&self, path: &str) -> Result<Option<Self>, Failed> {
        check(path)?;
        let own = unless_missing(system::directory(&self.own, path))?;
        own.map(|own| Self::of(own, self.limit)).transpose()
    }

    /// Does something with a directory below this one; none where there is no such directory.
    fn within<T>(&self, path: &str, act: impl FnOnce(&File) -> Result<T, Failed>) -> Result<Option<T>, Failed> {
        if path.is_empty() {
            return act(&self.own).map(Some);
        }
        check(path)?;
        unless_missing(system::directory(&self.own, path))?
            .map(|directory| act(&directory))
            .transpose()
    }

    /// The same with the directory in which a path lies, and its last name.
    fn beside<T>(&self, path: &str, act: impl FnOnce(&File, &str) -> Result<T, Failed>) -> Result<Option<T>, Failed> {
        check(path)?;
        let (directory, name) = path.rsplit_once('/').unwrap_or(("", path));
        self.within(directory, |directory| act(directory, name))
    }

    /// What a file holds; none where there is no such file.
    ///
    /// # Errors
    ///
    /// Where something else than a regular file stands there, or one that has more bytes than are read here, or it cannot be read.
    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>, Failed> {
        // It is looked at before it is opened, as to open a device may do something already.
        if !self.has(path)? {
            return Ok(None);
        }
        let Some(file) = unless_missing(system::file(&self.own, path))? else {
            return Ok(None);
        };
        // And again, as this is the file that is read, whatever stood there before.
        let found = file.metadata()?;
        if !found.is_file() {
            return Err(Failed::Kind);
        }
        if found.len() > self.limit {
            return Err(Failed::Large);
        }
        let mut bytes = Vec::new();
        // One more, by which the end is seen without more room being asked for.
        let length = usize::try_from(found.len()).map_err(|_| Failed::Memory)?;
        bytes.try_reserve_exact(length.saturating_add(1))?;
        // It may grow while it is read.
        file.take(self.limit.saturating_add(1)).read_to_end(&mut bytes)?;
        if u64::try_from(bytes.len()).is_ok_and(|length| length <= self.limit) {
            Ok(Some(bytes))
        } else {
            Err(Failed::Large)
        }
    }

    /// Whether there is a file, without a look at what it holds.
    ///
    /// # Errors
    ///
    /// Where something else than a regular file stands there, or that cannot be told.
    pub fn has(&self, path: &str) -> Result<bool, Failed> {
        check(path)?;
        match unless_missing(system::kind(&self.own, path))? {
            None => Ok(false),
            Some(Kind::File) => Ok(true),
            Some(_) => Err(Failed::Kind),
        }
    }

    /// The names of the regular files in a directory, in any order, as far as they are text; none where there is no such
    /// directory.
    ///
    /// # Errors
    ///
    /// Where they cannot be told.
    pub fn names(&self, path: &str) -> Result<Vec<String>, Failed> {
        self.names_of(path, Kind::File)
    }

    /// The names of the directories in a directory, likewise.
    ///
    /// # Errors
    ///
    /// Where they cannot be told.
    pub fn directories(&self, path: &str) -> Result<Vec<String>, Failed> {
        self.names_of(path, Kind::Directory)
    }

    fn names_of(&self, path: &str, wanted: Kind) -> Result<Vec<String>, Failed> {
        let mut names = Vec::new();
        self.within(path, |directory| {
            system::each(directory, |name, kind| {
                let Ok(name) = str::from_utf8(name) else { return Ok(()) };
                if kind != wanted {
                    return Ok(());
                }
                let mut own = String::new();
                own.try_reserve_exact(name.len())?;
                own.push_str(name);
                names.try_reserve(1)?;
                names.push(own);
                Ok(())
            })
        })?;
        Ok(names)
    }

    /// Makes a directory and those in which it lies, unless they are there, and waits until they are on the medium.
    ///
    /// # Errors
    ///
    /// Where it cannot be made, or something else stands there.
    pub fn make(&self, path: &str) -> Result<(), Failed> {
        if path.is_empty() {
            return Ok(());
        }
        check(path)?;
        for (at, _) in path.match_indices('/').chain([(path.len(), "")]) {
            let own = &path[..at];
            if unless_missing(system::directory(&self.own, own))?.is_some() {
                continue;
            }
            let made = self.beside(own, |directory, name| {
                system::make(directory, name)?;
                settle_names(directory)
            })?;
            made.ok_or(io::Error::from(ErrorKind::NotFound))?;
        }
        Ok(())
    }

    /// Writes a file anew, and waits until all that it holds is on the medium, though its name may not be there yet. What has had
    /// this name is taken away first and not written into, as it may be a link, or the same file as one elsewhere.
    ///
    /// # Errors
    ///
    /// Where that fails, or the directory is not there.
    pub fn write(&self, path: &str, bytes: &[u8]) -> Result<(), Failed> {
        let written = self.beside(path, |directory, name| {
            unless_missing(system::remove(directory, name))?;
            let mut file = system::anew(directory, name)?;
            file.write_all(bytes)?;
            Ok(system::settle(&file)?)
        })?;
        Ok(written.ok_or(io::Error::from(ErrorKind::NotFound))?)
    }

    /// Begins a file anew, as [`Self::write`] does, to which more is added from time to time. For so many bytes more than it has, room is
    /// set aside on the medium, where the file system can do so.
    ///
    /// # Errors
    ///
    /// Where that fails, or the directory is not there.
    pub fn grow(&self, path: &str, room: u64) -> Result<Growing, Failed> {
        let begun = self.beside(path, |directory, name| {
            unless_missing(system::remove(directory, name))?;
            let shared = Shared::new(system::anew(directory, name)?, directory)?;
            let (length, set_aside) = (0, 0);
            Ok(Growing {
                shared,
                length,
                set_aside,
                room,
            })
        })?;
        Ok(begun.ok_or(io::Error::from(ErrorKind::NotFound))?)
    }

    /// What waits until a file that is there is on the medium by this name; none where there is none.
    ///
    /// # Errors
    ///
    /// Where something else than a regular file stands there, or it cannot be written.
    pub fn settling(&self, path: &str) -> Result<Option<Settling>, Failed> {
        if !self.has(path)? {
            return Ok(None);
        }
        let found = self.beside(path, |directory, name| {
            let Some(file) = unless_missing(system::again(directory, name))? else {
                return Ok(None);
            };
            if !file.metadata()?.is_file() {
                return Err(Failed::Kind);
            }
            Ok(Some(Settling(Shared::new(file, directory)?)))
        })?;
        Ok(found.flatten())
    }

    /// Takes hold of something for this process alone, by a file that is made for that if it is not there. None where someone else
    /// has it. No one waits. What the file holds does not matter, and on Windows no one else can read it meanwhile.
    ///
    /// # Errors
    ///
    /// Where the directory is not there, something else than a regular file has the name, or the file system knows no locks.
    pub fn lock(&self, path: &str) -> Result<Option<Lock>, Failed> {
        // As with what is read, nothing is opened that is no file.
        self.has(path)?;
        let file = self.beside(path, |directory, name| {
            loop {
                if let Some(file) = unless_missing(system::file(directory, name))? {
                    return Ok(file);
                }
                // Someone else may make it, or take it away, meanwhile.
                match system::anew(directory, name) {
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                    made => return Ok(made?),
                }
            }
        })?;
        let file = file.ok_or(io::Error::from(ErrorKind::NotFound))?;
        if !file.metadata()?.is_file() {
            return Err(Failed::Kind);
        }
        match file.try_lock() {
            Ok(()) => Ok(Some(Lock(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// Gives a file another name in the same directory, at once in the place of what has it. Where both are names of one file
    /// already, it may keep them.
    ///
    /// # Errors
    ///
    /// Where that fails, or the two do not lie in the same directory.
    pub fn rename(&self, from: &str, to: &str) -> Result<(), Failed> {
        check(to)?;
        let (within, to) = to.rsplit_once('/').unwrap_or(("", to));
        if from.rsplit_once('/').map_or("", |(directory, _)| directory) != within {
            return Err(Failed::Name);
        }
        let renamed = self.beside(from, |directory, from| Ok(system::rename(directory, from, to)?))?;
        Ok(renamed.ok_or(io::Error::from(ErrorKind::NotFound))?)
    }

    /// Takes a file away, if it is there.
    ///
    /// # Errors
    ///
    /// Where that fails, or a directory stands there.
    pub fn remove(&self, path: &str) -> Result<(), Failed> {
        self.beside(path, |directory, name| unless_missing(system::remove(directory, name)))?;
        Ok(())
    }

    /// Takes a directory away in which there is nothing, if it is there.
    ///
    /// # Errors
    ///
    /// Where there is something in it, or something else than a directory stands there.
    pub fn remove_directory(&self, path: &str) -> Result<(), Failed> {
        self.beside(path, |directory, name| {
            unless_missing(system::remove_directory(directory, name))
        })?;
        Ok(())
    }

    /// Waits until the names in a directory are on the medium as they are now, if there is such a directory.
    ///
    /// # Errors
    ///
    /// Where that fails. Some file systems cannot wait for a directory, as those of a network, and that is no failure.
    pub fn settle(&self, path: &str) -> Result<(), Failed> {
        self.within(path, settle_names)?;
        Ok(())
    }
}

/// What belongs both to whoever adds to a file and to whoever waits for it.
#[derive(Debug)]
struct Shared {
    file: File,
    /// The directory in which it has its name.
    directory: File,
    /// How it stands on the medium. Whoever waits for it holds this, so that no two wait for one file at once: a system tells of what
    /// has failed to one of them alone.
    settled: Mutex<Settled>,
}

#[derive(Debug, Default)]
struct Settled {
    is_named: bool,
    has_failed: bool,
}

impl Shared {
    fn new(file: File, directory: &File) -> Result<Arc<Self>, Failed> {
        let settled = Mutex::default();
        // Where a lock takes memory, it does so the first time, which is now, and not when there is little left.
        drop(settled.lock());
        Ok(Arc::new(Self {
            file,
            directory: directory.try_clone()?,
            settled,
        }))
    }
}

/// A file to which more and more is added.
#[derive(Debug)]
pub struct Growing {
    shared: Arc<Shared>,
    /// How many bytes it has, and for how many there is room.
    length: u64,
    set_aside: u64,
    /// For how many more there shall be room.
    room: u64,
}

impl Growing {
    /// Adds something to its end.
    ///
    /// # Errors
    ///
    /// Where that fails. Any part of it may be there then.
    pub fn add(&mut self, bytes: &[u8]) -> Result<(), Failed> {
        let length = self
            .length
            .saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        if length > self.set_aside && self.room > 0 {
            let more = length.saturating_add(self.room);
            // Where this fails, the file grows without it, or cannot, which is told then.
            _ = system::reserve(&self.shared.file, self.set_aside.max(self.length), more);
            self.set_aside = more;
        }
        (&self.shared.file).write_all(bytes)?;
        self.length = length;
        Ok(())
    }

    /// What waits until all that has been added until now is on the medium.
    #[must_use]
    pub fn settling(&self) -> Settling {
        Settling(Arc::clone(&self.shared))
    }
}

/// What waits until a file is on the medium, by its name and with all that it had when this was asked for. As that may take long,
/// another thread can do so. No memory is needed for it.
#[derive(Debug)]
pub struct Settling(Arc<Shared>);

impl Settling {
    /// Waits.
    ///
    /// # Errors
    ///
    /// Where that fails, or has failed for this file before. No one knows then what is on the medium, and a system would say the next
    /// time that all is well.
    pub fn wait(self) -> Result<(), Failed> {
        let Shared {
            file,
            directory,
            settled,
        } = &*self.0;
        let mut settled = settled.lock().unwrap_or_else(PoisonError::into_inner);
        if settled.has_failed {
            return Err(Failed::Lost);
        }
        settled.has_failed = true;
        system::settle_contents(file)?;
        // A name that is there once stays there. Whoever gives the file another one waits for that apart.
        if !settled.is_named {
            settle_names(directory)?;
            settled.is_named = true;
        }
        settled.has_failed = false;
        Ok(())
    }
}

/// Something that this process holds alone, until this is dropped or the process ends, in whatever way.
#[derive(Debug)]
#[expect(
    dead_code,
    reason = "the file is open as long as this is there, and that is all there is to it"
)]
pub struct Lock(File);
