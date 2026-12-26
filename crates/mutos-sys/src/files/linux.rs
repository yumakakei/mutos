// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Files below a directory on Linux: `openat2` looks up a path without following any link and without leaving the directory.

use std::ffi::{c_int, c_long, c_void};
use std::fs::File;
use std::io::{self, ErrorKind, Seek as _};
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};

pub use super::unix::{LONGEST, chosen, make, private, remove, remove_directory, rename};
use super::unix::{done, terminated};
use super::{Failed, Kind};

unsafe extern "C" {
    // glibc has no function of its own for openat2.
    fn syscall(number: c_long, ...) -> c_long;
    fn getdents64(directory: c_int, entries: *mut c_void, length: usize) -> isize;
    fn fallocate(file: c_int, mode: c_int, from: i64, length: i64) -> c_int;
}

/// The number of openat2, which is the same on all architectures.
const OPENAT2: c_long = 437;

/// What openat2 is told, as `struct open_how` of `linux/openat2.h`.
#[repr(C)]
struct How {
    flags: u64,
    mode: u64,
    resolve: u64,
}

// The flags that x86-64 and AArch64 have alike (asm-generic/fcntl.h).
const WRITE: u64 = 0o1;
const CREATE: u64 = 0o100;
const EXCLUSIVE: u64 = 0o200;
const NO_TERMINAL: u64 = 0o400;
const NO_WAIT: u64 = 0o4000;
const CLOSE_ON_EXEC: u64 = 0o2_000_000;
const PLACE: u64 = 0o10_000_000;
/// `RESOLVE_NO_MAGICLINKS`, `RESOLVE_NO_SYMLINKS` and `RESOLVE_BENEATH`.
const NO_LINKS: u64 = 0x02 | 0x04 | 0x08;

/// `AT_REMOVEDIR`.
pub const REMOVE_DIRECTORY: c_int = 0x200;
/// `FALLOC_FL_KEEP_SIZE`: the file has room, but no more bytes than before.
const KEEP_SIZE: c_int = 0x1;

/// ELOOP: what openat2 says of a link.
const LOOP: i32 = 40;

/// How a directory is opened that the user has chosen: not as a terminal, and without waiting for anyone, whatever stands there.
pub const WAITS_FOR_NO_ONE: c_int = 0o4400;

/// The rights of a file as the functions of the system take them.
pub type Mode = u32;

/// Whether an error tells of a link that is not followed.
pub fn is_link(error: &io::Error) -> bool {
    error.raw_os_error() == Some(LOOP)
}

fn open(within: &File, path: &str, flags: u64, mode: u64) -> io::Result<File> {
    let how = How {
        flags: flags | CLOSE_ON_EXEC,
        mode,
        resolve: NO_LINKS,
    };
    terminated(path, |path| {
        loop {
            let within = c_long::from(within.as_raw_fd());
            // SAFETY: the path ends with a zero byte and `how` has the size that is told. The call reads both and keeps neither, and
            // the descriptor is that of a file that is open.
            let opened = unsafe { syscall(OPENAT2, within, path.as_ptr(), &raw const how, size_of::<How>()) };
            if let Ok(opened) = c_int::try_from(opened)
                && opened >= 0
            {
                // SAFETY: the call has opened this descriptor, which no one else has.
                return Ok(File::from(unsafe { OwnedFd::from_raw_fd(opened) }));
            }
            let error = io::Error::last_os_error();
            if error.kind() != ErrorKind::Interrupted {
                return Err(error);
            }
        }
    })
}

/// What stands at a place, which is not opened for that.
pub fn kind(within: &File, path: &str) -> io::Result<Kind> {
    let found = open(within, path, PLACE, 0)?.metadata()?;
    Ok(if found.is_file() {
        Kind::File
    } else if found.is_dir() {
        Kind::Directory
    } else {
        Kind::Other
    })
}

/// A file for reading. A named pipe opens at once, and whoever asks for this looks at the kind before anything is read.
pub fn file(within: &File, path: &str) -> io::Result<File> {
    open(within, path, NO_WAIT | NO_TERMINAL, 0)
}

/// A directory, for its names.
pub fn directory(within: &File, path: &str) -> io::Result<File> {
    let found = file(within, path)?;
    if found.metadata()?.is_dir() {
        Ok(found)
    } else {
        Err(ErrorKind::NotADirectory.into())
    }
}

/// A file that was not there.
pub fn anew(directory: &File, name: &str) -> io::Result<File> {
    open(directory, name, WRITE | CREATE | EXCLUSIVE | NO_TERMINAL, 0o666)
}

/// A file that is there, for writing.
pub fn again(directory: &File, name: &str) -> io::Result<File> {
    open(directory, name, WRITE | NO_WAIT | NO_TERMINAL, 0)
}

/// Sets room aside for a file, from its end or that of the room which it has.
pub fn reserve(file: &File, from: u64, to: u64) -> io::Result<()> {
    let length = i64::try_from(to.saturating_sub(from)).map_err(|_| ErrorKind::InvalidInput)?;
    let from = i64::try_from(from).map_err(|_| ErrorKind::InvalidInput)?;
    // SAFETY: the call takes numbers alone, and the descriptor is that of a file that is open.
    done(unsafe { fallocate(file.as_raw_fd(), KEEP_SIZE, from, length) })
}

/// Waits until a file is on the medium.
pub fn settle(file: &File) -> io::Result<()> {
    file.sync_all()
}

/// Waits until what a file holds is on the medium, though not when it was changed last, by `fdatasync`.
pub fn settle_contents(file: &File) -> io::Result<()> {
    file.sync_data()
}

/// Waits until the names in a directory are on the medium.
pub fn settle_names(directory: &File) -> io::Result<()> {
    directory.sync_all()
}

/// Tells of all that is in a directory, by its name and its kind.
pub fn each(directory: &File, mut act: impl FnMut(&[u8], Kind) -> Result<(), Failed>) -> Result<(), Failed> {
    // It may have been read before.
    (&*directory).rewind()?;
    let mut entries = [0_u8; 8192];
    loop {
        // SAFETY: the call writes at most as many bytes as there are, and the descriptor is that of a directory that is open.
        let length = unsafe { getdents64(directory.as_raw_fd(), entries.as_mut_ptr().cast(), entries.len()) };
        let length = usize::try_from(length).map_err(|_| io::Error::last_os_error())?;
        if length == 0 {
            return Ok(());
        }
        let mut rest = entries.get(..length).unwrap_or_default();
        // Each has the number of the file, the place of the next one, its own length, the kind and the name with a zero byte.
        while let Some((entry, others)) = rest
            .get(16..18)
            .and_then(|length| Some(usize::from(u16::from_ne_bytes(length.try_into().ok()?))))
            .and_then(|length| rest.split_at_checked(length))
            && let Some((what, name)) = entry.get(18..).and_then(<[u8]>::split_first)
        {
            rest = others;
            let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
            if matches!(name, b"." | b"..") {
                continue;
            }
            let found = match what {
                8 => Kind::File,
                4 => Kind::Directory,
                // Some file systems do not tell.
                0 => str::from_utf8(name)
                    .ok()
                    .and_then(|name| kind(directory, name).ok())
                    .unwrap_or(Kind::Other),
                _ => Kind::Other,
            };
            act(name, found)?;
        }
    }
}
