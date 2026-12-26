// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Files to which more is added while someone waits until they are on the medium, locks, and directories of MUTOS's own.

use std::fs;
use std::io::ErrorKind;
use std::thread;

use mutos_sys::files::{Directory, Failed};

use super::{folder, names};

fn is_missing<T>(result: &Result<T, Failed>) -> bool {
    matches!(result, Err(Failed::System(error)) if error.kind() == ErrorKind::NotFound)
}

#[test]
fn a_file_grows_while_someone_waits() {
    let (path, own) = folder("growing");
    fs::write(path.join("project/1.journal"), b"what an earlier one has left").expect("a file");
    // With room set aside and without, though a file has no more bytes for that.
    for room in [0, 1 << 16] {
        let mut file = own.grow("1.journal", room).expect("a file");
        let mut all = Vec::new();
        let read = || fs::read(path.join("project/1.journal")).expect("a file");
        assert_eq!(read(), all);
        let mut waiting = Vec::new();
        for part in 0..50_u8 {
            let bytes = vec![part; usize::from(part) * 100];
            file.add(&bytes).expect("room");
            all.extend(bytes);
            assert_eq!(read(), all, "{part}");
            if part % 10 == 0 {
                let settling = file.settling();
                waiting.push(thread::spawn(move || settling.wait()));
            }
        }
        for waiting in waiting {
            waiting.join().expect("no panic").expect("a file on the medium");
        }
        assert_eq!(read(), all);
        drop(file);
        assert_eq!(read(), all);
    }
    assert_eq!(names(&own, ""), ["1.journal"]);
}

/// Whoever adds to a file and whoever waits for it do not hold up anyone who gives it another name or takes it away.
#[test]
fn a_file_that_grows_can_be_renamed_and_taken_away() {
    let (path, own) = folder("growing-away");
    let mut file = own.grow("a.part", 0).expect("a file");
    file.add(b"one").expect("room");
    own.rename("a.part", "a").expect("another name");
    file.add(b", two").expect("room");
    file.settling().wait().expect("a file on the medium");
    assert_eq!(own.read("a").expect("a file"), Some(b"one, two".to_vec()));
    let settling = file.settling();
    own.remove("a").expect("no file");
    assert_eq!(names(&own, ""), [""; 0]);
    // Whatever comes of a file without a name, one that begins anew by the same name is another one.
    _ = (settling.wait(), file.add(b", three"));
    let mut other = own.grow("a", 0).expect("a file");
    _ = file.add(b", four");
    other.add(b"other").expect("room");
    assert_eq!(fs::read(path.join("project/a")).expect("a file"), b"other");
}

#[test]
fn a_file_that_is_there_can_be_waited_for() {
    let (path, own) = folder("settling");
    assert!(own.settling("a").expect("nothing").is_none());
    assert!(own.settling("a/b").expect("nothing").is_none());
    fs::write(path.join("project/a"), b"one").expect("a file");
    let settling = own.settling("a").expect("a file").expect("a file");
    settling.wait().expect("a file on the medium");
    assert_eq!(own.read("a").expect("a file"), Some(b"one".to_vec()));
    fs::create_dir(path.join("project/b")).expect("a directory");
    assert!(matches!(own.settling("b"), Err(Failed::Kind)));
    own.grow("b", 0).expect_err("a directory");
    assert!(is_missing(&own.grow("c/a", 0)));
}

#[test]
fn a_lock_is_held_by_one_alone() {
    let (path, own) = folder("locks");
    let other = Directory::open(&path.join("project"), 100).expect("the same directory");
    let lock = own.lock("lock").expect("a file").expect("the lock");
    for own in [&own, &other] {
        assert!(own.lock("lock").expect("the same file").is_none());
    }
    // Another name is another lock, and what a file holds does not matter.
    fs::write(path.join("project/b"), b"something").expect("a file");
    let another = other.lock("b").expect("a file").expect("the lock");
    drop(lock);
    let lock = other.lock("lock").expect("a file").expect("the lock");
    assert!(own.lock("lock").expect("the same file").is_none());
    drop((lock, another));
    assert!(own.lock("b").expect("a file").is_some());
    assert_eq!(own.read("b").expect("a file"), Some(b"something".to_vec()));
    // Whoever holds one can take its file away. Whoever comes then makes a new one.
    let lock = own.lock("lock").expect("a file").expect("the lock");
    own.remove("lock").expect("no file");
    assert!(own.lock("lock").expect("a new file").is_some());
    drop(lock);
    fs::create_dir(path.join("project/c")).expect("a directory");
    assert!(matches!(own.lock("c"), Err(Failed::Kind)));
    assert!(is_missing(&own.lock("d/lock")));
}

#[test]
fn a_directory_below_is_one_by_itself() {
    let (path, own) = folder("below");
    assert!(own.directory("a").expect("nothing").is_none());
    own.make("a/b").expect("directories");
    let below = own.directory("a/b").expect("a directory").expect("a directory");
    below.write("c", b"one").expect("a file");
    assert_eq!(own.read("a/b/c").expect("a file"), Some(b"one".to_vec()));
    // No more is read below it than here.
    fs::write(path.join("project/a/b/large"), [1; 101]).expect("a file");
    assert!(matches!(below.read("large"), Err(Failed::Large)));
    assert!(matches!(own.directory("a/b/c"), Err(Failed::Kind)));
    // Only what is empty goes, and a file is no directory.
    own.remove_directory("a/b").expect_err("something is in it");
    own.remove_directory("a/b/c").expect_err("a file");
    assert_eq!(names(&below, ""), ["c", "large"]);
    for name in ["c", "large"] {
        below.remove(name).expect("no file");
    }
    own.remove_directory("a/b").expect("no directory");
    own.remove_directory("a/b").expect("nothing");
    own.remove_directory("a/b/c").expect("nothing");
    assert_eq!(own.directories("a").expect("names"), [""; 0]);
    // What is open there finds nothing any more, and makes nothing.
    assert!(below.write("c", b"one").is_err());
    own.remove_directory("a").expect("no directory");
}

#[test]
fn a_directory_of_its_own_is_made_where_it_is_not_there() {
    let (path, _) = folder("private");
    let own = path.join("state/mutos/work");
    for _ in 0..2 {
        let directory = Directory::private(&own, 100).expect("a directory");
        directory.write("a", b"one").expect("a file");
        assert_eq!(fs::read(own.join("a")).expect("a file"), b"one");
    }
    fs::write(path.join("file"), b"one").expect("a file");
    Directory::private(&path.join("file"), 100).expect_err("a file");
    Directory::private(&path.join("file/within"), 100).expect_err("a file");
}
