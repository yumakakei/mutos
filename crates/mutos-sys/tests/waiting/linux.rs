// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! This program has functions of its own in the place of the two of the C library by which one waits for the medium. They tell what
//! they are asked for, and fail when they are told to.

use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use mutos_sys::files::{Directory, Failed};

unsafe extern "C" {
    safe fn __errno_location() -> *mut c_int;
}

/// EIO: what the system says where a medium is broken.
const BROKEN: c_int = 5;

thread_local! {
    static ASKED: RefCell<Vec<(&'static str, PathBuf)>> = const { RefCell::new(Vec::new()) };
    static FAILS: Cell<bool> = const { Cell::new(false) };
    /// Tells someone that the system is asked now, which takes a while then.
    static BEGINS: Cell<Option<Sender<()>>> = const { Cell::new(None) };
}

fn ask(what: &'static str, file: c_int) -> c_int {
    let path = fs::read_link(format!("/proc/self/fd/{file}")).expect("a file that is open");
    ASKED.with_borrow_mut(|asked| asked.push((what, path)));
    if let Some(begins) = BEGINS.take() {
        begins.send(()).expect("someone who hears it");
        thread::sleep(Duration::from_millis(50));
    }
    if FAILS.get() {
        // SAFETY: the place of this thread's own number of the last error is there as long as the thread.
        unsafe { __errno_location().write(BROKEN) };
        return -1;
    }
    0
}

// SAFETY: it is what the C library has by this name, but for the waiting, on which no one's memory depends.
#[unsafe(no_mangle)]
extern "C" fn fsync(file: c_int) -> c_int {
    ask("fsync", file)
}

// SAFETY: likewise.
#[unsafe(no_mangle)]
extern "C" fn fdatasync(file: c_int) -> c_int {
    ask("fdatasync", file)
}

fn folder(name: &str) -> (PathBuf, Directory) {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("waiting-{name}"));
    if path.exists() {
        fs::remove_dir_all(&path).expect("the folder of an earlier run");
    }
    fs::create_dir_all(&path).expect("a folder");
    let path = path.canonicalize().expect("a folder");
    let own = Directory::open(&path, 100).expect("a directory");
    (path, own)
}

/// What has been asked for since this was called last, by the paths below a folder.
fn asked(path: &PathBuf) -> Vec<(&'static str, String)> {
    let below = |own: PathBuf| {
        let own = own.strip_prefix(path).expect("something in the folder");
        own.to_str().expect("a text").to_owned()
    };
    let asked = ASKED.take().into_iter();
    asked.map(|(what, own)| (what, below(own))).collect()
}

fn of(asked: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    asked.iter().map(|(what, path)| (*what, (*path).to_owned())).collect()
}

#[test]
fn a_file_that_grows_is_waited_for_and_its_name_once() {
    let (path, own) = folder("growing");
    let mut file = own.grow("a", 0).expect("a file");
    file.add(b"one").expect("room");
    assert_eq!(asked(&path), []);
    file.settling().wait().expect("the medium");
    assert_eq!(asked(&path), of(&[("fdatasync", "a"), ("fsync", "")]));
    file.add(b"two").expect("room");
    let (first, second) = (file.settling(), file.settling());
    first.wait().expect("the medium");
    second.wait().expect("the medium");
    assert_eq!(asked(&path), of(&[("fdatasync", "a"), ("fdatasync", "a")]));
    // Of a file that is there, no one knows whether its name is.
    let settling = own.settling("a").expect("a file").expect("a file");
    settling.wait().expect("the medium");
    assert_eq!(asked(&path), of(&[("fdatasync", "a"), ("fsync", "")]));
}

#[test]
fn whoever_waits_in_vain_is_told() {
    let (path, own) = folder("in-vain");
    let is_broken = |result: Result<(), Failed>| matches!(result, Err(Failed::System(error)) if error.raw_os_error() == Some(BROKEN));
    let mut file = own.grow("a", 0).expect("a file");
    file.add(b"one").expect("room");
    FAILS.set(true);
    assert!(is_broken(file.settling().wait()));
    // The name is not there for certain, for which no one has waited.
    assert_eq!(asked(&path), of(&[("fdatasync", "a")]));
    assert!(is_broken(own.settle("")) && is_broken(own.write("b", b"one")) && is_broken(own.make("c")));
    FAILS.set(false);
    asked(&path);
    // The system would say now that all is well, though what was to be written then never comes to the medium. So it is not asked.
    assert!(matches!(file.settling().wait(), Err(Failed::Lost)));
    file.add(b"two").expect("room");
    assert!(matches!(file.settling().wait(), Err(Failed::Lost)));
    assert_eq!(asked(&path), []);
    // A file that begins anew is another one.
    let mut file = own.grow("a", 0).expect("a file");
    file.add(b"one").expect("room");
    file.settling().wait().expect("the medium");
    assert_eq!(asked(&path), of(&[("fdatasync", "a"), ("fsync", "")]));
}

/// Of two who wait at once, the system tells one alone that it was in vain.
#[test]
fn both_who_wait_are_told_that_it_was_in_vain() {
    let (_, own) = folder("at-once");
    let mut file = own.grow("a", 0).expect("a file");
    file.add(b"one").expect("room");
    let (first, second) = (file.settling(), file.settling());
    let (begins, begun) = channel();
    let first = thread::spawn(move || {
        FAILS.set(true);
        BEGINS.set(Some(begins));
        first.wait()
    });
    begun.recv().expect("the first one waits");
    assert!(matches!(second.wait(), Err(Failed::Lost)));
    assert!(matches!(first.join().expect("no panic"), Err(Failed::System(_))));
}

#[test]
fn whatever_is_written_or_made_is_waited_for() {
    let (path, own) = folder("written");
    own.write("a", b"one").expect("a file");
    assert_eq!(asked(&path), of(&[("fsync", "a")]));
    own.make("b/c").expect("directories");
    assert_eq!(asked(&path), of(&[("fsync", ""), ("fsync", "b")]));
    own.make("b/c").expect("the same directories");
    own.rename("a", "d").expect("another name");
    own.remove("d").expect("no file");
    assert_eq!(asked(&path), []);
    own.settle("b/c").expect("the medium");
    own.settle("").expect("the medium");
    assert_eq!(asked(&path), of(&[("fsync", "b/c"), ("fsync", "")]));
}
