// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What Linux and macOS have alike: the functions that take a directory that is open and a name in it.

use std::ffi::{CStr, c_char, c_int};
use std::fs::{DirBuilder, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

use super::system::{Mode, REMOVE_DIRECTORY, WAITS_FOR_NO_ONE};

unsafe extern "C" {
    fn mkdirat(directory: c_int, name: *const c_char, mode: Mode) -> c_int;
    fn renameat(from: c_int, name: *const c_char, to: c_int, other: *const c_char) -> c_int;
    fn unlinkat(directory: c_int, name: *const c_char, flags: c_int) -> c_int;
}

/// The most bytes of a path, one less than macOS takes.
pub const LONGEST: usize = 1023;

/// A path with the zero byte that these functions want behind it.
pub fn terminated<T>(path: &str, act: impl FnOnce(&CStr) -> io::Result<T>) -> io::Result<T> {
    let mut own = [0; LONGEST + 1];
    let place = own.get_mut(..path.len()).ok_or(ErrorKind::InvalidFilename)?;
    place.copy_from_slice(path.as_bytes());
    act(CStr::from_bytes_until_nul(&own).map_err(|_| ErrorKind::InvalidFilename)?)
}

/// The answer of a function that gives 0, or -1 with an error.
pub fn done(result: c_int) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// A directory that the user has chosen, whose path may lead over links.
pub fn chosen(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(WAITS_FOR_NO_ONE).open(path)
}

/// A directory for this user alone.
pub fn private(path: &Path) -> io::Result<File> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    let own = chosen(path)?;
    let found = own.metadata()?;
    // One of another user that this one can open has such rights too, and the system does not let this one change them.
    if found.is_dir() && found.mode() & 0o077 != 0 {
        own.set_permissions(Permissions::from_mode(0o700))?;
    }
    Ok(own)
}

/// Makes a directory, unless something has the name.
pub fn make(directory: &File, name: &str) -> io::Result<()> {
    let made = terminated(name, |name| {
        // SAFETY: the name ends with a zero byte and is only read, and the descriptor is that of a directory that is open.
        done(unsafe { mkdirat(directory.as_raw_fd(), name.as_ptr(), 0o777) })
    });
    // Someone else may have made it since it was looked for. What it is, whoever opens it is told.
    made.or_else(|error| {
        if error.kind() == ErrorKind::AlreadyExists {
            Ok(())
        } else {
            Err(error)
        }
    })
}

/// Gives a file another name in its directory.
pub fn rename(directory: &File, from: &str, to: &str) -> io::Result<()> {
    let own = directory.as_raw_fd();
    terminated(from, |from| {
        terminated(to, |to| {
            // SAFETY: both names end with a zero byte and are only read, and the descriptor is that of a directory that is open.
            done(unsafe { renameat(own, from.as_ptr(), own, to.as_ptr()) })
        })
    })
}

/// Takes away a name that is not that of a directory.
pub fn remove(directory: &File, name: &str) -> io::Result<()> {
    remove_as(directory, name, 0)
}

/// Takes away a directory in which there is nothing.
pub fn remove_directory(directory: &File, name: &str) -> io::Result<()> {
    remove_as(directory, name, REMOVE_DIRECTORY)
}

fn remove_as(directory: &File, name: &str, flags: c_int) -> io::Result<()> {
    terminated(name, |name| {
        // SAFETY: the name ends with a zero byte and is only read, and the descriptor is that of a directory that is open.
        done(unsafe { unlinkat(directory.as_raw_fd(), name.as_ptr(), flags) })
    })
}
