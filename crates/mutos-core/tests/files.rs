// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Works whose shelves lie in the file system: they are found again where they have come to no end, no two take the same, and a
//! thread waits for the medium while the work goes on.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mutos_core::{Base, Committer, Drawer, Settings, Shelf, Shelves, Stand, Work, recover};
use mutos_edit::{Changes, Edit, Step};
use mutos_graph::{Id, Real};
use mutos_project::folder::{self, Last, Saved, open};
use mutos_project::journal::{Imprint, Key};
use mutos_project::{Document, Written};
use mutos_sys::files::Directory;

#[path = "../../mutos-project/tests/documents/mod.rs"]
mod documents;

use documents::edits::graphs::kinds::TestKinds;

const KEY: Key = Key([9; 32]);

/// A place for a test, in which there is nothing.
fn place(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if path.exists() {
        fs::remove_dir_all(&path).expect("what an earlier run has left");
    }
    fs::create_dir_all(path.join("project")).expect("a folder");
    path
}

/// The project in a folder, and what stands there.
fn found(folder: &mut Directory) -> (Document, Base) {
    let opened = open(folder).expect("a project");
    let imprint = folder::imprint(folder, &opened).expect("a project");
    let texts = opened.texts.entries().iter();
    let texts = texts.map(|(file, (bytes, _))| (file.clone(), bytes.clone()));
    let texts = mutos_graph::Table::of(texts.collect()).expect("different files");
    let document = Document::read(opened.manifest.clone(), texts)
        .expect("a project")
        .document;
    let base = Base {
        place: Some("a/b.mutos".to_owned()),
        imprint: Some(imprint),
        manifest: Some(opened.manifest),
        is_from_old: opened.is_from_old,
    };
    (document, base)
}

fn with_a_song(path: &Path) -> Directory {
    let mut folder = Directory::open(&path.join("project"), u64::MAX).expect("a folder");
    let (manifest, texts) = documents::song().sealed().expect("a manifest");
    let missing = vec![];
    let song = Written {
        manifest,
        texts,
        missing,
    };
    let saved = folder::save(&mut folder, Last::Nothing, &song, &[], &[]);
    assert!(matches!(saved, Ok(Saved::Whole)));
    folder
}

fn make<S: Shelf>(work: &mut Work<S>, right: f64) {
    let id = Id::new(6).expect("a number");
    let place = [right, 0.0].map(|x| Real::new(x).expect("a number"));
    let edits = vec![Edit::Places(Changes::one(id, Some(place)))];
    let (name, movement) = ("a".to_owned(), None);
    work.make(Step { name, edits, movement }, &TestKinds).expect("a step");
}

fn files(document: &Document) -> Written {
    document.write().expect("memory for small files")
}

/// The only shelf that is left.
fn only(shelves: &Shelves) -> Drawer {
    let left = shelves.left().expect("the shelves");
    assert!(left.failed.is_empty(), "{:?}", left.failed);
    let [drawer] = <[Drawer; 1]>::try_from(left.drawers).expect("one shelf");
    drawer
}

fn is_none_left(shelves: &Shelves) -> bool {
    let left = shelves.left().expect("the shelves");
    left.drawers.is_empty() && left.failed.is_empty()
}

#[test]
fn a_work_is_found_again_until_it_is_saved() {
    let path = place("found-again");
    let mut folder = with_a_song(&path);
    let shelves = Shelves::open(&path.join("work"), Shelves::ROOM).expect("a folder");
    // Another MUTOS of the same user.
    let others = Shelves::open(&path.join("work"), Shelves::ROOM).expect("the same folder");
    assert!(is_none_left(&shelves));
    let (document, base) = found(&mut folder);
    let shelf = shelves.begin().expect("a shelf");
    let mut work = Work::new(document, base, shelf, KEY, Settings::default()).expect("nothing in the way");
    make(&mut work, 1.0);
    make(&mut work, 2.0);
    let bytes = vec![7; 100_000];
    work.medium(&bytes).expect("room");
    let last = files(work.document());
    // As long as someone works on it, no one else is offered it.
    assert!(is_none_left(&others) && is_none_left(&shelves));
    assert_eq!(others.left().expect("the shelves").taken, 1);
    drop(work);
    let mut shelf = only(&others);
    assert!(is_none_left(&shelves));
    assert_eq!(shelves.left().expect("the shelves").taken, 1);
    let recovered = recover(&mut shelf, Some(&KEY)).expect("a journal").expect("a work");
    let (_, base) = found(&mut folder);
    let imprint: Option<Imprint> = base.imprint;
    assert_eq!(recovered.stand(imprint.as_ref()), Stand::Unsaved);
    assert_eq!((recovered.deeds, files(&recovered.document)), (2, last));
    let mut work = Work::resume(recovered, base, shelf, KEY, Settings::default());
    make(&mut work, 3.0);
    assert!(work.trouble().is_none());
    work.commit_now();
    assert!(work.trouble().is_none());
    assert!(matches!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole)));
    assert_eq!(files(&found(&mut folder).0), files(work.document()));
    let shelf = work.close().expect("nothing in the way");
    others.end(shelf).expect("an empty shelf");
    assert_eq!(fs::read_dir(path.join("work")).expect("a folder").count(), 0);
}

#[test]
fn a_shelf_on_which_there_is_nothing_goes_away() {
    let path = place("nothing");
    let shelves = Shelves::open(&path.join("work"), 0).expect("a folder");
    let count = || fs::read_dir(path.join("work")).expect("a folder").count();
    let shelf = shelves.begin().expect("a shelf");
    let mut other = shelves.begin().expect("another shelf");
    assert!(is_none_left(&shelves));
    assert_eq!(count(), 2);
    // MUTOS ends before anything has been done, and while a medium was written.
    other.create("sha512-0.part").expect("a file");
    drop((shelf, other));
    assert!(is_none_left(&shelves));
    assert_eq!((count(), shelves.left().expect("the shelves").taken), (0, 0));
    // And before it has locked the shelf, or while it takes that away.
    fs::create_dir(path.join("work/0123456789abcdef")).expect("a directory");
    assert!(is_none_left(&shelves));
    assert_eq!(count(), 0);
    // What MUTOS does not know does not go, neither beside the shelves nor on one of them.
    for file in ["work/other/1.journal", "work/0123456789abcdef/notes.txt"] {
        fs::create_dir(path.join(file).parent().expect("a directory")).expect("a directory");
        fs::write(path.join(file), b"a").expect("a file");
        assert!(is_none_left(&shelves));
        assert_eq!(fs::read(path.join(file)).expect("a file"), b"a");
    }
}

#[test]
fn a_file_grows_by_the_name_that_it_has() {
    let path = place("names");
    let shelves = Shelves::open(&path.join("work"), 100).expect("a folder");
    let mut shelf = shelves.begin().expect("a shelf");
    for name in ["1.journal", "a.part"] {
        shelf.create(name).expect("a file");
        shelf.add(name, b"one").expect("room");
        shelf.commit(name).expect("a file").wait().expect("the medium");
    }
    shelf.rename("a.part", "a").expect("another name");
    // What has been written once is not written any more.
    for name in ["a.part", "a", "b"] {
        shelf.add(name, b"two").expect_err("no file that grows");
    }
    shelf.commit("a").expect("a file").wait().expect("the medium");
    shelf.commit("a.part").expect_err("no file");
    // One that begins anew is another one.
    shelf.create("1.journal").expect("a file");
    shelf.add("1.journal", b"two").expect("room");
    let read = |shelf: &mut Drawer, name: &str| shelf.read(name).expect("a shelf");
    assert_eq!(read(&mut shelf, "1.journal"), Some(b"two".to_vec()));
    assert_eq!(read(&mut shelf, "a"), Some(b"one".to_vec()));
    shelf.remove("1.journal").expect("no file");
    shelf.add("1.journal", b"three").expect_err("no file");
    assert_eq!(read(&mut shelf, "1.journal"), None);
    assert_eq!(shelf.names().expect("the names"), ["a"]);
}

#[test]
fn one_shelf_that_cannot_be_read_does_not_hide_the_others() {
    let path = place("one-is-broken");
    let shelves = Shelves::open(&path.join("work"), 0).expect("a folder");
    let mut shelf = shelves.begin().expect("a shelf");
    shelf.create("1.journal").expect("a file");
    drop(shelf);
    fs::create_dir_all(path.join("work/00000000deadbeef/lock")).expect("a directory in the place of a file");
    let left = shelves.left().expect("the shelves");
    assert_eq!((left.drawers.len(), left.failed.len()), (1, 1));
    assert_eq!(left.failed[0].0, "00000000deadbeef");
}

#[test]
fn a_thread_waits_while_the_work_goes_on() {
    let path = place("a-thread");
    let mut folder = with_a_song(&path);
    let shelves = Shelves::open(&path.join("work"), Shelves::ROOM).expect("a folder");
    let (document, base) = found(&mut folder);
    let shelf = shelves.begin().expect("a shelf");
    // Journals make way for new ones all the time.
    let settings = Settings { most: 2_000 };
    let mut work = Work::new(document, base, shelf, KEY, settings).expect("nothing in the way");
    let mut committer = Committer::new().expect("a thread");
    committer.go_on(&mut work);
    for x in 0..300_u32 {
        make(&mut work, f64::from(x));
        committer.go_on(&mut work);
        assert!(work.trouble().is_none());
    }
    // In the end all is on the medium, and nothing is left to wait for.
    let begun = Instant::now();
    while work.commit().is_some() {
        committer.go_on(&mut work);
        assert!(
            begun.elapsed() < Duration::from_secs(30),
            "the thread does not come to an end"
        );
        std::thread::yield_now();
    }
    let last = files(work.document());
    drop((work, committer));
    let mut shelf = only(&shelves);
    assert_eq!(shelf.names().expect("the names").len(), 1);
    let recovered = recover(&mut shelf, Some(&KEY)).expect("a journal").expect("a work");
    assert_eq!(files(&recovered.document), last);
}
