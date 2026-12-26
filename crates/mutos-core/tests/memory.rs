// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Wherever memory runs out while someone works on a project, nothing of the work is lost without a word: what is told to be kept
//! can be recovered, and what is not can be kept once there is memory again.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use mutos_core::{Base, NotSaved, Settings, Shelf, Stand, Unread, Wait, Work, recover};
use mutos_edit::{Changes, Edit, Refused, Step};
use mutos_graph::{Digest, Id, Name, Real, Table};
use mutos_hash::sha512;
use mutos_project::folder::{self, Last, Saved, Unsaved, open};
use mutos_project::journal::{End, Key};
use mutos_project::{Document, Written};
use mutos_timeline::Medium;

#[path = "../../mutos-project/tests/documents/mod.rs"]
mod documents;
#[path = "../../mutos-project/tests/plenty/mod.rs"]
mod plenty;
#[path = "../../mutos-graph/tests/scarce/mod.rs"]
mod scarce;

use documents::Parts;
use documents::edits::graphs::kinds::TestKinds;
use plenty::{Files, NoMemory};
use scarce::{whatever_is_refused, with_all, with_none};

const KEY: Key = Key([9; 32]);

/// A shelf whose own memory is always there, and which the test sees too.
#[derive(Clone, Debug, Default)]
struct Own(Rc<RefCell<BTreeMap<String, Vec<u8>>>>);

/// There is nothing to wait for.
#[derive(Debug)]
struct Ready;

impl Wait for Ready {
    type Error = NoMemory;

    fn wait(self) -> Result<(), NoMemory> {
        Ok(())
    }
}

impl Shelf for Own {
    type Error = NoMemory;
    type Wait = Ready;

    fn names(&mut self) -> Result<Vec<String>, NoMemory> {
        with_all(|| Ok(self.0.borrow().keys().cloned().collect()))
    }

    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, NoMemory> {
        with_all(|| Ok(self.0.borrow().get(name).cloned()))
    }

    fn create(&mut self, name: &str) -> Result<(), NoMemory> {
        with_all(|| self.0.borrow_mut().insert(name.to_owned(), Vec::new()));
        Ok(())
    }

    fn add(&mut self, name: &str, bytes: &[u8]) -> Result<(), NoMemory> {
        with_all(|| {
            let mut files = self.0.borrow_mut();
            files.get_mut(name).expect("a file").extend_from_slice(bytes);
        });
        Ok(())
    }

    fn commit(&mut self, _: &str) -> Result<Ready, NoMemory> {
        Ok(Ready)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), NoMemory> {
        with_all(|| {
            let mut files = self.0.borrow_mut();
            let bytes = files.remove(from).expect("a file");
            files.insert(to.to_owned(), bytes);
        });
        Ok(())
    }

    fn remove(&mut self, name: &str) -> Result<(), NoMemory> {
        with_all(|| self.0.borrow_mut().remove(name));
        Ok(())
    }

    fn settle(&mut self) -> Result<(), NoMemory> {
        Ok(())
    }

    fn random(&mut self) -> Result<[u8; 64], NoMemory> {
        Ok([7; 64])
    }
}

/// A folder with a small project.
fn folder() -> Files {
    let text = |path: &str, text: &str| (path.to_owned(), text.as_bytes().to_vec());
    let texts = vec![
        text("graph.txt", "mutos graph 1\nnode #1 lane\nnode #2 gain\n"),
        text("canvas.txt", "mutos canvas 1\nlanes #1\nplace #2 0.0 1.0\n"),
        text(
            "timelines/1/lanes/1.txt",
            "mutos lane 1\nlane #1 control level\npoint 0 -3\n",
        ),
    ];
    let manifest = "mutos project 1\nnext #3\n".to_owned();
    let (manifest, texts) = Parts { manifest, texts }.sealed().expect("a manifest");
    let missing = vec![];
    let small = Written {
        manifest,
        texts,
        missing,
    };
    let mut folder = Files::default();
    folder::save(&mut folder, Last::Nothing, &small, &[], &[]).expect("memory");
    folder
}

/// The project in a folder, and by what it is known.
fn found(folder: &Files) -> (Document, Base) {
    let mut folder = folder.clone();
    let opened = open(&mut folder).expect("a project");
    let imprint = folder::imprint(&mut folder, &opened).expect("memory");
    let texts = opened.texts.entries().iter();
    let texts = texts.map(|(file, (bytes, _))| (file.clone(), bytes.clone()));
    let texts = Table::of(texts.collect()).expect("different files");
    let document = Document::read(opened.manifest.clone(), texts)
        .expect("a project")
        .document;
    let base = Base {
        place: Some("a \"b\"".to_owned()),
        imprint: Some(imprint),
        manifest: Some(opened.manifest),
        is_from_old: opened.is_from_old,
    };
    (document, base)
}

fn step(right: f64) -> Step {
    let place = [right, 0.0].map(|x| Real::new(x).expect("a number"));
    let id = Id::new(2).expect("a number");
    Step {
        name: "a \"move\"".to_owned(),
        edits: vec![Edit::Places(Changes::one(id, Some(place)))],
        movement: None,
    }
}

fn medium(bytes: &[u8]) -> Step {
    let name = |text| Name::new(text).expect("a name");
    let medium = Medium {
        kind: name("audio"),
        format: name("wav"),
        name: "a.wav".to_owned(),
        sound: None,
    };
    Step {
        name: "import".to_owned(),
        edits: vec![Edit::Media(Changes::one(Digest(sha512(bytes)), Some(medium)))],
        movement: None,
    }
}

/// Someone who works on the project in a folder, and what the shelf of that has.
#[derive(Debug)]
struct Hand {
    work: Work<Own>,
    shelf: Own,
    folder: Files,
}

impl Hand {
    fn new(folder: &Files, settings: Settings) -> Self {
        let shelf = Own::default();
        let (document, base) = found(folder);
        let work = Work::new(document, base, shelf.clone(), KEY, settings).expect("memory");
        let folder = folder.clone();
        Self { work, shelf, folder }
    }

    fn files(&self) -> Written {
        self.work.document().write().expect("memory")
    }

    /// What is left of the work if all ends now, and how that stands to the folder; none where nothing is left to recover.
    fn left(&self) -> Option<(Written, Stand)> {
        let recovered = recover(&mut self.shelf.clone(), Some(&KEY)).expect("memory")?;
        let stand = recovered.stand(found(&self.folder).1.imprint.as_ref());
        let left = (recovered.document.write().expect("memory"), stand);
        (stand != Stand::Done).then_some(left)
    }

    /// Whether all that has been done is kept, on the shelf or in the folder.
    fn is_kept(&self) -> bool {
        match self.left() {
            Some((left, stand)) => stand == Stand::Unsaved && left == self.files(),
            None => found(&self.folder).0.write().expect("memory") == self.files(),
        }
    }
}

/// Does something to a work that has gone so far, whatever of its memory is refused. What is done is kept, or it is told that it is
/// not, and that is over as soon as there is memory again. `act` tells whether it is done.
fn whatever_is_refused_of(name: &str, begun: impl Fn() -> Hand, act: impl Fn(&mut Hand) -> bool) {
    whatever_is_refused(name, || {
        let (mut hand, was) = with_all(|| {
            let hand = begun();
            let was = (hand.files(), hand.is_kept());
            (hand, was)
        });
        assert!(was.1, "{name}: all is kept before");
        let is_done = act(&mut hand);
        with_all(|| {
            let now = hand.files();
            assert!(is_done || now == was.0, "{name}: something is done that is not told");
            let is_whole = is_done && hand.work.trouble().is_none();
            // Without a word, nothing is lost. Where there is one, what had been kept before is there still.
            assert!(hand.is_kept() || hand.work.trouble().is_some(), "{name}: {hand:?}");
            let before = hand
                .left()
                .map_or_else(|| found(&hand.folder).0.write().expect("memory"), |(left, _)| left);
            assert!([&was.0, &now].contains(&&before), "{name}: what was kept is lost");
            hand.work.commit_now();
            assert!(hand.work.trouble().is_none() && hand.is_kept(), "{name}: {hand:?}");
            is_whole.then_some((now, hand.folder.files))
        })
    });
}

/// How long journals may be: so that none is too long, and so that each is.
const LENGTHS: [Settings; 2] = [Settings { most: 1 << 20 }, Settings { most: 0 }];

#[test]
fn what_is_done_is_kept_or_told_with_any_memory() {
    let folder = folder();
    for settings in LENGTHS {
        let begun = || Hand::new(&folder, settings);
        let changed = || {
            let mut hand = begun();
            hand.work.make(step(1.0), &TestKinds).expect("memory");
            hand
        };
        let undone = || {
            let mut hand = changed();
            hand.work.undo().expect("a step");
            hand
        };
        let make = |hand: &mut Hand| match hand.work.make(with_all(|| step(2.0)), &TestKinds) {
            Err(Refused::Memory) => false,
            made => made.is_ok() || panic!("{made:?}"),
        };
        whatever_is_refused_of("the first step", begun, make);
        whatever_is_refused_of("another step", changed, make);
        whatever_is_refused_of("a step that is undone", changed, |hand| hand.work.undo().is_some());
        whatever_is_refused_of("a step that is made again", undone, |hand| hand.work.redo().is_some());
    }
    // To wait for the medium takes no memory at all, as MUTOS does so right when there is little left.
    let mut hand = Hand::new(&folder, LENGTHS[0]);
    hand.work.make(step(1.0), &TestKinds).expect("memory");
    with_none(|| hand.work.commit_now());
    assert!(hand.work.trouble().is_none() && hand.is_kept());
}

#[test]
fn a_work_is_saved_with_any_memory() {
    let folder = folder();
    let bytes = b"some samples";
    let begun = || {
        let mut hand = Hand::new(&folder, LENGTHS[0]);
        hand.work.make(step(1.0), &TestKinds).expect("memory");
        assert_eq!(hand.work.medium(bytes), Ok(Digest(sha512(bytes))));
        hand.work.make(medium(bytes), &TestKinds).expect("memory");
        hand
    };
    whatever_is_refused_of("a save", begun, |hand| {
        let Hand { work, folder, .. } = hand;
        match work.save(folder, &[], &[]) {
            Ok(Saved::Whole) => true,
            Ok(Saved::Unfinished(NoMemory)) | Err(NotSaved::Folder(Unsaved::Failed(NoMemory))) => false,
            other => panic!("{other:?}"),
        }
    });
    let mut hand = begun();
    assert!(matches!(hand.work.save(&mut hand.folder, &[], &[]), Ok(Saved::Whole)));
    assert!(hand.shelf.0.borrow().is_empty() && hand.left().is_none());
    // One medium is in the folder where the project has been, and the other one on the shelf.
    let others = b"others";
    let begun = || {
        let mut hand = begun();
        assert!(matches!(hand.work.save(&mut hand.folder, &[], &[]), Ok(Saved::Whole)));
        hand.work.medium(others).expect("memory");
        hand.work.make(medium(others), &TestKinds).expect("memory");
        hand
    };
    whatever_is_refused_of("a save elsewhere", begun, |hand| {
        let Hand { work, folder, .. } = hand;
        let mut other = Files::default();
        let saved = work.save_elsewhere(Some(&mut *folder), &mut other, None, &[]);
        if saved.is_ok() {
            with_all(|| *folder = other);
        }
        match saved {
            Ok(Saved::Whole) => true,
            Ok(Saved::Unfinished(NoMemory))
            | Err(NotSaved::Folder(Unsaved::Failed(NoMemory)) | NotSaved::Medium(_, Some(Unread::Folder(NoMemory)))) => {
                false
            }
            other => panic!("{other:?}"),
        }
    });
}

#[test]
fn a_medium_is_kept_with_any_memory() {
    let folder = folder();
    let bytes = b"some samples";
    let shelf = whatever_is_refused("a medium", || {
        let mut hand = with_all(|| Hand::new(&folder, LENGTHS[0]));
        let own = hand.work.medium(bytes);
        with_all(|| {
            let files = hand.shelf.0.borrow().clone();
            let name = format!("sha512-{:?}", Digest(sha512(bytes)));
            // By its name it is whole or not there.
            assert!(files.get(&name).map_or(own.is_err(), |own| own == bytes));
            own.is_ok().then_some(files)
        })
    });
    assert_eq!(shelf.len(), 1);
}

#[test]
fn a_work_is_recovered_and_ended_with_any_memory() {
    let folder = folder();
    let bytes = b"some samples";
    let begun = || {
        let mut hand = Hand::new(&folder, LENGTHS[0]);
        hand.work.make(step(1.0), &TestKinds).expect("memory");
        hand.work.medium(bytes).expect("memory");
        hand.work.make(medium(bytes), &TestKinds).expect("memory");
        hand.work.undo().expect("a step");
        hand
    };
    let recovered = |shelf: &Own| match recover(&mut shelf.clone(), Some(&KEY)) {
        Err(NoMemory) => None,
        Ok(recovered) => Some(recovered.expect("a work")),
    };
    let left = begun();
    let found = whatever_is_refused("what is left", || {
        let recovered = recovered(&left.shelf)?;
        let files = with_all(|| recovered.document.write()).expect("memory");
        Some((
            files,
            recovered.deeds,
            recovered.end,
            recovered.place,
            recovered.is_proven,
        ))
    });
    assert_eq!(found, (left.files(), 3, End::Whole, Some(r#"a "b""#.to_owned()), true));
    // The next journal begins with it, and until then the last one is there.
    whatever_is_refused("to go on", || {
        let (hand, recovered, base) = with_all(|| {
            let hand = begun();
            let recovered = recovered(&hand.shelf).expect("memory");
            let (_, base) = self::found(&folder);
            (hand, recovered, base)
        });
        let work = Work::resume(recovered, base, hand.shelf.clone(), KEY, LENGTHS[0]);
        with_all(|| {
            let is_kept = work.trouble().is_none();
            let hand = Hand { work, ..hand };
            assert!(hand.is_kept() && hand.files() == found.0);
            is_kept.then_some(hand.left())
        })
    });
    whatever_is_refused("to give it up", || {
        let hand = with_all(begun);
        let is_done = hand.work.close().is_ok();
        with_all(|| {
            // Where something stays, that is told, and what stays is given up. Otherwise the work would be offered once more.
            assert_eq!(is_done, hand.shelf.0.borrow().is_empty());
            let left = recover(&mut hand.shelf.clone(), Some(&KEY)).expect("memory");
            assert!(left.is_none_or(|left| left.stand(None) == Stand::Done));
            is_done.then_some(())
        })
    });
    // Whoever begins anew leaves nothing there either.
    whatever_is_refused("to begin anew", || {
        let (hand, document, base) = with_all(|| {
            let (document, base) = self::found(&folder);
            (begun(), document, base)
        });
        let work = Work::new(document, base, hand.shelf.clone(), KEY, LENGTHS[0]);
        with_all(|| {
            assert!(work.is_err() || hand.shelf.0.borrow().is_empty());
            work.is_ok().then_some(())
        })
    });
}
