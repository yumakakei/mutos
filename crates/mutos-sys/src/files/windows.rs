// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Files below a directory on Windows: `NtCreateFile` opens a path below a directory that is open, which the functions of Win32
//! cannot, and with `OBJ_DONT_REPARSE` it fails at each link on the way: symbolic links, junctions and mounted volumes. What stands
//! at the end of a path is opened itself, and is no file where it is a link.

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle, RawHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

use super::{Failed, Kind};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(
        handle: *mut RawHandle,
        access: u32,
        object: *const Object,
        status: *mut Status,
        size: *const i64,
        attributes: u32,
        share: u32,
        disposition: u32,
        options: u32,
        extended: *const c_void,
        length: u32,
    ) -> i32;
    fn NtSetInformationFile(
        handle: RawHandle,
        status: *mut Status,
        information: *const c_void,
        length: u32,
        class: i32,
    ) -> i32;
    fn RtlNtStatusToDosError(status: i32) -> u32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetFileInformationByHandleEx(handle: RawHandle, class: i32, information: *mut c_void, length: u32) -> i32;
}

/// `UNICODE_STRING`, whose lengths are in bytes.
#[repr(C)]
struct Text {
    length: u16,
    room: u16,
    units: *const u16,
}

/// `OBJECT_ATTRIBUTES`.
#[repr(C)]
struct Object {
    length: u32,
    root: RawHandle,
    name: *const Text,
    attributes: u32,
    security: *const c_void,
    quality: *const c_void,
}

/// `IO_STATUS_BLOCK`, whose first part is a status or a pointer.
#[repr(C)]
struct Status {
    what: *mut c_void,
    information: usize,
}

/// `FILE_RENAME_INFORMATION` with room for the longest name.
#[repr(C)]
struct Rename {
    flags: u32,
    root: RawHandle,
    length: u32,
    name: [u16; 256],
}

/// Room for the entries of a directory, which begin at multiples of eight bytes.
#[repr(C, align(8))]
struct Entries([u8; 8192]);

// The rights.
const LIST: u32 = 0x1;
const ADD_FILE: u32 = 0x2;
const TRAVERSE: u32 = 0x20;
const READ_ATTRIBUTES: u32 = 0x80;
const DELETE: u32 = 0x1_0000;
const SYNCHRONIZE: u32 = 0x10_0000;
/// `FILE_GENERIC_READ` and `FILE_GENERIC_WRITE`.
const READ: u32 = 0x12_0089;
const WRITE: u32 = 0x12_0116;
/// Others may read, write, rename and take away meanwhile.
const SHARE: u32 = 0x7;

// The dispositions.
const OPEN: u32 = 1;
const CREATE: u32 = 2;
const OPEN_OR_CREATE: u32 = 3;

// The options.
const DIRECTORY: u32 = 0x1;
const WAIT_FOR_EACH: u32 = 0x20;
const NO_DIRECTORY: u32 = 0x40;
const LINK_ITSELF: u32 = 0x20_0000;

/// `OBJ_DONT_REPARSE`.
const NO_LINKS: u32 = 0x1000;
/// `FILE_FLAG_BACKUP_SEMANTICS`, without which no directory can be opened.
const MAY_BE_DIRECTORY: u32 = 0x200_0000;
const NORMAL: u32 = 0x80;

/// `STATUS_REPARSE_POINT_ENCOUNTERED`: what the kernel says of a link on the way.
const LINK_ON_THE_WAY: i32 = 0xC000_050B_u32.cast_signed();
/// `ERROR_REPARSE_POINT_ENCOUNTERED`: the same as an error of Win32.
const LINK: i32 = 4395;

/// The most units of a path, as on the other systems.
pub const LONGEST: usize = 1023;

/// Whether an error tells of a link that is not followed.
pub fn is_link(error: &io::Error) -> bool {
    error.raw_os_error() == Some(LINK)
}

/// The answer of a function of the kernel.
fn done(status: i32) -> io::Result<()> {
    if status >= 0 {
        return Ok(());
    }
    if status == LINK_ON_THE_WAY {
        return Err(io::Error::from_raw_os_error(LINK));
    }
    // SAFETY: the function takes a number and gives one.
    let error = unsafe { RtlNtStatusToDosError(status) };
    Err(io::Error::from_raw_os_error(error.cast_signed()))
}

/// Whether a file system says that it does not have a function: `ERROR_INVALID_FUNCTION`, `ERROR_NOT_SUPPORTED` and
/// `ERROR_INVALID_PARAMETER`, as those say that are not NTFS.
fn is_unknown(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(1 | 50 | 87))
}

fn length_of<T>() -> io::Result<u32> {
    u32::try_from(size_of::<T>()).map_err(|_| ErrorKind::InvalidInput.into())
}

/// Opens what stands at a path itself, be it a link.
fn open_itself(within: &File, path: &str, access: u32, disposition: u32, options: u32) -> io::Result<File> {
    let mut text = [0_u16; LONGEST];
    let own = text.get_mut(..path.len()).ok_or(ErrorKind::InvalidFilename)?;
    // The names are of ASCII alone.
    for (unit, byte) in own.iter_mut().zip(path.bytes()) {
        *unit = u16::from(if byte == b'/' { b'\\' } else { byte });
    }
    let length = u16::try_from(size_of_val(own)).map_err(|_| ErrorKind::InvalidFilename)?;
    let name = Text {
        length,
        room: length,
        units: text.as_ptr(),
    };
    let object = Object {
        length: length_of::<Object>()?,
        root: within.as_raw_handle(),
        name: &raw const name,
        attributes: NO_LINKS,
        security: null(),
        quality: null(),
    };
    let mut status = Status {
        what: null_mut(),
        information: 0,
    };
    let mut handle = null_mut();
    // SAFETY: the object names a directory that is open and a text of the length that is told, all of which outlive the call. It
    // writes the handle and the status, for which there is room, and waits until it is done.
    let result = unsafe {
        NtCreateFile(
            &raw mut handle,
            access | SYNCHRONIZE,
            &raw const object,
            &raw mut status,
            null(),
            NORMAL,
            SHARE,
            disposition,
            options | WAIT_FOR_EACH | LINK_ITSELF,
            null(),
            0,
        )
    };
    done(result)?;
    // SAFETY: the call has opened this handle, which no one else has.
    Ok(File::from(unsafe { OwnedHandle::from_raw_handle(handle) }))
}

/// The same, where a link is an error.
fn open(within: &File, path: &str, access: u32, disposition: u32, options: u32) -> io::Result<File> {
    let own = open_itself(within, path, access | READ_ATTRIBUTES, disposition, options)?;
    if own.metadata()?.file_type().is_symlink() {
        Err(io::Error::from_raw_os_error(LINK))
    } else {
        Ok(own)
    }
}

/// A directory that the user has chosen, whose path may lead over links.
pub fn chosen(path: &Path) -> io::Result<File> {
    let rights = LIST | TRAVERSE | READ_ATTRIBUTES | SYNCHRONIZE;
    OpenOptions::new()
        .access_mode(rights)
        .custom_flags(MAY_BE_DIRECTORY)
        .open(path)
}

/// A directory that is as private as the one in which it lies.
pub fn private(path: &Path) -> io::Result<File> {
    std::fs::create_dir_all(path)?;
    chosen(path)
}

/// What stands at a place, which is not read for that.
pub fn kind(within: &File, path: &str) -> io::Result<Kind> {
    let found = open(within, path, 0, OPEN, 0)?.metadata()?;
    Ok(if found.is_file() {
        Kind::File
    } else if found.is_dir() {
        Kind::Directory
    } else {
        Kind::Other
    })
}

/// A file for reading.
pub fn file(within: &File, path: &str) -> io::Result<File> {
    open(within, path, READ, OPEN, NO_DIRECTORY)
}

/// A directory, for its names.
pub fn directory(within: &File, path: &str) -> io::Result<File> {
    open(within, path, LIST | TRAVERSE, OPEN, DIRECTORY)
}

/// A file that was not there.
pub fn anew(directory: &File, name: &str) -> io::Result<File> {
    open(directory, name, WRITE, CREATE, NO_DIRECTORY)
}

/// A file that is there, for writing.
pub fn again(directory: &File, name: &str) -> io::Result<File> {
    open(directory, name, WRITE, OPEN, NO_DIRECTORY)
}

/// Makes a directory, unless one is there.
pub fn make(directory: &File, name: &str) -> io::Result<()> {
    open(directory, name, LIST, OPEN_OR_CREATE, DIRECTORY).map(drop)
}

/// Tells the system something of a file that is open.
fn tell<T>(file: &File, information: &T, class: i32) -> io::Result<()> {
    let mut status = Status {
        what: null_mut(),
        information: 0,
    };
    let length = length_of::<T>()?;
    // SAFETY: the handle is open, and what is told is read alone, has this length, and is what the class takes, as whoever calls this sees
    // to. The call waits until it is done.
    done(unsafe {
        NtSetInformationFile(
            file.as_raw_handle(),
            &raw mut status,
            (&raw const *information).cast(),
            length,
            class,
        )
    })
}

/// Gives a file another name in its directory.
pub fn rename(directory: &File, from: &str, to: &str) -> io::Result<()> {
    let own = open_itself(directory, from, DELETE, OPEN, NO_DIRECTORY)?;
    let mut name = [0; 256];
    let place = name.get_mut(..to.len()).ok_or(ErrorKind::InvalidFilename)?;
    for (unit, byte) in place.iter_mut().zip(to.bytes()) {
        *unit = u16::from(byte);
    }
    let length = u32::try_from(size_of_val(place)).map_err(|_| ErrorKind::InvalidFilename)?;
    let told = |flags| Rename {
        flags,
        root: null_mut(),
        length,
        name,
    };
    // `FileRenameInformationEx`: in the place of what has the name, though someone reads that, and though it is read-only.
    tell(&own, &told(0x1 | 0x2 | 0x40), 65).or_else(|error| {
        // Other file systems than NTFS may know `FileRenameInformation` alone, whose first byte says whether something is replaced.
        if is_unknown(&error) {
            tell(&own, &told(1), 10)
        } else {
            Err(error)
        }
    })
}

/// Takes away a name that is not that of a directory.
pub fn remove(directory: &File, name: &str) -> io::Result<()> {
    remove_itself(&open_itself(directory, name, DELETE, OPEN, NO_DIRECTORY)?)
}

/// Takes away a directory in which there is nothing.
pub fn remove_directory(directory: &File, name: &str) -> io::Result<()> {
    remove_itself(&open(directory, name, DELETE, OPEN, DIRECTORY)?)
}

fn remove_itself(own: &File) -> io::Result<()> {
    // `FileDispositionInformationEx`: at once, though someone reads it, and though it is read-only.
    tell(own, &(0x1_u32 | 0x2 | 0x10), 64).or_else(|error| {
        // `FileDispositionInformation`: once no one has it open.
        if is_unknown(&error) {
            tell(own, &1_u8, 13)
        } else {
            Err(error)
        }
    })
}

/// Sets room aside for a file, up to so many bytes, by `FileAllocationInformation`. It is never less than the file has, which would
/// cut it off.
pub fn reserve(file: &File, _: u64, to: u64) -> io::Result<()> {
    let to = i64::try_from(to).map_err(|_| ErrorKind::InvalidInput)?;
    tell(file, &to, 19)
}

/// Waits until a file is on the medium.
pub fn settle(file: &File) -> io::Result<()> {
    file.sync_all()
}

/// The same, as Windows has nothing less that would do.
pub fn settle_contents(file: &File) -> io::Result<()> {
    settle(file)
}

/// Waits until the names in a directory are on the medium. That takes the right to add a file to it, with which it is opened once
/// more: the empty path is the directory itself.
pub fn settle_names(directory: &File) -> io::Result<()> {
    let settled = open(directory, "", LIST | ADD_FILE, OPEN, DIRECTORY)?.sync_all();
    settled.map_err(|error| {
        if is_unknown(&error) {
            ErrorKind::Unsupported.into()
        } else {
            error
        }
    })
}

/// Tells of all that is in a directory, by its name and its kind.
pub fn each(directory: &File, mut act: impl FnMut(&[u8], Kind) -> Result<(), Failed>) -> Result<(), Failed> {
    let mut entries = Entries([0; 8192]);
    let length = length_of::<Entries>()?;
    // FileFullDirectoryRestartInfo, and then FileFullDirectoryInfo.
    for class in std::iter::once(15).chain(std::iter::repeat(14)) {
        // SAFETY: the handle is that of a directory that is open, and there is as much room as is told, at a multiple of eight bytes.
        let found = unsafe {
            GetFileInformationByHandleEx(directory.as_raw_handle(), class, entries.0.as_mut_ptr().cast(), length)
        };
        if found == 0 {
            let error = io::Error::last_os_error();
            // ERROR_NO_MORE_FILES.
            return if error.raw_os_error() == Some(18) {
                Ok(())
            } else {
                Err(error.into())
            };
        }
        let mut rest = entries.0.as_slice();
        // Each has the place of the next one, the attributes at 56, the length of its name at 60, the kind of a link at 64 and its name
        // at 68.
        while let (Some(next), Some(attributes), Some(length), Some(tag)) =
            (number(rest, 0), number(rest, 56), number(rest, 60), number(rest, 64))
        {
            let name = usize::try_from(length)
                .ok()
                .and_then(|length| rest.get(68..)?.get(..length));
            let units = name
                .unwrap_or_default()
                .as_chunks()
                .0
                .iter()
                .map(|unit| u16::from_ne_bytes(*unit));
            let mut own = [0; 1024];
            if let Some(name) = text_of(units, &mut own)
                && !matches!(name, b"." | b"..")
            {
                // A reparse point whose tag stands for another name is a link.
                let is_link = attributes & 0x400 != 0 && tag & 0x2000_0000 != 0;
                act(
                    name,
                    match attributes {
                        _ if is_link => Kind::Other,
                        _ if attributes & 0x10 != 0 => Kind::Directory,
                        _ if attributes & 0x40 != 0 => Kind::Other,
                        _ => Kind::File,
                    },
                )?;
            }
            let next = usize::try_from(next).unwrap_or_default();
            if next == 0 {
                break;
            }
            rest = rest.get(next..).unwrap_or_default();
        }
    }
    Ok(())
}

fn number(entry: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(entry.get(at..)?.first_chunk().copied()?))
}

/// A name as UTF-8, where it is a text.
fn text_of(units: impl Iterator<Item = u16>, own: &mut [u8]) -> Option<&[u8]> {
    let mut length = 0;
    for letter in char::decode_utf16(units) {
        length += letter.ok()?.encode_utf8(own.get_mut(length..)?.get_mut(..4)?).len();
    }
    own.get(..length)
}
