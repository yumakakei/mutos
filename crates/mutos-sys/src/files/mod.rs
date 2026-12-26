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

use std::collections::TryReserveError;
use std::fmt;
use std::fs::File;
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::Path;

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
        let own = system::chosen(path)?;
        if own.metadata()?.is_dir() {
            Ok(Self { own, limit })
        } else {
            Err(Failed::Kind)
        }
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
