// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Files below a directory on macOS: `openat` with `O_NOFOLLOW_ANY` looks up a path without following any link in it. No path that
//! comes here begins with a slash or has `..` in it, so that none leaves the directory.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::fs::File;
use std::io::{self, ErrorKind};
use std::mem::offset_of;
use std::os::fd::{AsRawFd as _, FromRawFd as _, IntoRawFd as _, OwnedFd};
use std::ptr::NonNull;

pub use super::unix::{LONGEST, chosen, make, private, remove, remove_directory, rename};
use super::unix::{done, terminated};
use super::{Failed, Kind};

unsafe extern "C" {
    fn openat(directory: c_int, path: *const c_char, flags: c_int, ...) -> c_int;
    fn fstatat(directory: c_int, name: *const c_char, found: *mut Found, flags: c_int) -> c_int;
    fn fsync(file: c_int) -> c_int;
    fn fcntl(file: c_int, command: c_int, ...) -> c_int;
    fn fdopendir(directory: c_int) -> *mut c_void;
    fn readdir(listing: *mut c_void) -> *const Entry;
    fn closedir(listing: *mut c_void) -> c_int;
    fn __error() -> *mut c_int;
}

/// `struct stat` of `sys/stat.h`, of which the mode alone is of use here. It has 144 bytes, and holds numbers of 64 bits.
#[repr(C)]
#[derive(Default)]
struct Found {
    device: i32,
    mode: u16,
    links: u16,
    rest: [u64; 17],
}

/// `struct dirent` of `sys/dirent.h`, with inodes of 64 bits, the only ones on Apple's own processors.
#[repr(C)]
struct Entry {
    inode: u64,
    place: u64,
    length: u16,
    name_length: u16,
    kind: u8,
    name: [c_char; 1024],
}

/// `struct fstore` of `sys/fcntl.h`: how much room a file is to have beyond what it has.
#[repr(C)]
struct Room {
    flags: u32,
    place: c_int,
    from: i64,
    length: i64,
    done: i64,
}

/// The rights of a file as the functions of the system take them.
pub type Mode = u16;

// The flags of `sys/fcntl.h`.
const WRITE: c_int = 0x1;
const NO_WAIT: c_int = 0x4;
const CREATE: c_int = 0x200;
const EXCLUSIVE: c_int = 0x800;
const NO_TERMINAL: c_int = 0x2_0000;
const CLOSE_ON_EXEC: c_int = 0x100_0000;
/// `O_NOFOLLOW_ANY`, since macOS 11.
const NO_LINKS: c_int = 0x2000_0000;
/// `AT_SYMLINK_NOFOLLOW`: of a link the kind is its own.
const LINK_ITSELF: c_int = 0x20;
/// `AT_REMOVEDIR`.
pub const REMOVE_DIRECTORY: c_int = 0x80;
/// `F_PREALLOCATE`, with `F_ALLOCATEALL` and `F_PEOFPOSMODE`: all of the room or none, behind what the file has.
const RESERVE: c_int = 42;
const ALL: u32 = 0x4;
const BEHIND: c_int = 3;

/// How a directory is opened that the user has chosen: not as a terminal, and without waiting for anyone, whatever stands there.
pub const WAITS_FOR_NO_ONE: c_int = NO_WAIT | NO_TERMINAL;

/// ELOOP: what the system says of a link.
const LOOP: i32 = 62;

/// Whether an error tells of a link that is not followed.
pub fn is_link(error: &io::Error) -> bool {
    error.raw_os_error() == Some(LOOP)
}

fn open(within: &File, path: &str, flags: c_int, mode: Mode) -> io::Result<File> {
    terminated(path, |path| {
        loop {
            let flags = flags | CLOSE_ON_EXEC | NO_LINKS;
            // SAFETY: the path ends with a zero byte and is only read, the descriptor is that of a directory that is open, and the one
            // more argument is a mode, which stands as an int among arguments of any number.
            let opened = unsafe { openat(within.as_raw_fd(), path.as_ptr(), flags, c_int::from(mode)) };
            if opened >= 0 {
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
    let (above, name) = path.rsplit_once('/').unwrap_or((".", path));
    let above = open(within, above, WAITS_FOR_NO_ONE, 0)?;
    let mut found = Found::default();
    terminated(name, |name| {
        // SAFETY: the name ends with a zero byte and is only read, the descriptor is that of a file that is open, and what is written has
        // the size of what it is written to.
        done(unsafe { fstatat(above.as_raw_fd(), name.as_ptr(), &raw mut found, LINK_ITSELF) })
    })?;
    // The four bits of the kind: S_IFREG, S_IFDIR and S_IFLNK.
    match found.mode & 0o170_000 {
        0o100_000 => Ok(Kind::File),
        0o040_000 => Ok(Kind::Directory),
        0o120_000 => Err(io::Error::from_raw_os_error(LOOP)),
        _ => Ok(Kind::Other),
    }
}

/// A file for reading. A named pipe opens at once, and whoever asks for this looks at the kind before anything is read.
pub fn file(within: &File, path: &str) -> io::Result<File> {
    open(within, path, WAITS_FOR_NO_ONE, 0)
}

/// A directory, for its names.
pub fn directory(within: &File, path: &str) -> io::Result<File> {
    match kind(within, path)? {
        Kind::Directory => file(within, path),
        _ => Err(ErrorKind::NotADirectory.into()),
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
    let mut room = Room {
        flags: ALL,
        place: BEHIND,
        from: 0,
        length: i64::try_from(to.saturating_sub(from)).map_err(|_| ErrorKind::InvalidInput)?,
        done: 0,
    };
    // SAFETY: the descriptor is that of a file that is open, and what this command reads and writes is there and has its form.
    let answer = unsafe { fcntl(file.as_raw_fd(), RESERVE, &raw mut room) };
    if answer == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Waits until the names in a directory are on the medium.
pub fn settle_names(directory: &File) -> io::Result<()> {
    settle(directory)
}

/// Waits until a file is on the medium.
pub fn settle(file: &File) -> io::Result<()> {
    // The library asks for F_FULLFSYNC, for which the disk empties its own memory too. Some file systems cannot do that, as those of a
    // network and of other systems.
    file.sync_all().or_else(|_| {
        // SAFETY: the descriptor is that of a file that is open.
        done(unsafe { fsync(file.as_raw_fd()) })
    })
}

/// The same, as macOS has nothing less.
pub fn settle_contents(file: &File) -> io::Result<()> {
    settle(file)
}

/// The names of a directory while they are read.
struct Listing(NonNull<c_void>);

impl Listing {
    fn of(directory: &File) -> io::Result<Self> {
        // A descriptor of its own, whose place no one else moves.
        let own = OwnedFd::from(open(directory, ".", 0, 0)?).into_raw_fd();
        // SAFETY: the descriptor is that of a directory that is open, and belongs to the listing where there is one.
        let listing = NonNull::new(unsafe { fdopendir(own) });
        listing.map(Self).ok_or_else(|| {
            let error = io::Error::last_os_error();
            // SAFETY: there is no listing, so that the descriptor belongs to no one else.
            drop(unsafe { OwnedFd::from_raw_fd(own) });
            error
        })
    }
}

impl Drop for Listing {
    fn drop(&mut self) {
        // SAFETY: the listing is open, and no one uses it any more. It closes its descriptor.
        _ = unsafe { closedir(self.0.as_ptr()) };
    }
}

/// Tells of all that is in a directory, by its name and its kind.
pub fn each(directory: &File, mut act: impl FnMut(&[u8], Kind) -> Result<(), Failed>) -> Result<(), Failed> {
    let listing = Listing::of(directory)?;
    loop {
        // At the end there is no entry and no error, which only shows where there was none before.
        // SAFETY: the function gives the place of this thread's own number of the last error.
        let last = unsafe { __error() };
        // SAFETY: that place is there as long as the thread.
        unsafe { last.write(0) };
        // SAFETY: the listing is open, and no one else reads it.
        let entry = unsafe { readdir(listing.0.as_ptr()) };
        if entry.is_null() {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(0) {
                Ok(())
            } else {
                Err(error.into())
            };
        }
        // An entry takes only as much room as its name needs, so that no reference is made to the whole of it.
        let part = |offset| entry.cast::<u8>().wrapping_add(offset);
        // SAFETY: the entry is there until the next one is read, and has a kind.
        let what = unsafe { part(offset_of!(Entry, kind)).read() };
        // SAFETY: likewise, and its name ends with a zero byte.
        let name = unsafe { CStr::from_ptr(part(offset_of!(Entry, name)).cast()) }.to_bytes();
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
