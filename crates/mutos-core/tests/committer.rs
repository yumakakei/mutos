// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The thread that waits for the medium does not hold up the work, however long the medium takes, and hears of all that is done.

use std::collections::{BTreeMap, TryReserveError};
use std::fmt;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use mutos_core::{Base, Committer, Settings, Shelf, Wait, Work};
use mutos_edit::{Changes, Edit, Step};
use mutos_graph::{Constant, Name, Value};
use mutos_project::Document;
use mutos_project::journal::Key;

#[path = "../../mutos-project/tests/documents/mod.rs"]
mod documents;

use documents::edits::graphs::kinds::TestKinds;

#[derive(Debug)]
struct Broken;

impl From<TryReserveError> for Broken {
    fn from(_: TryReserveError) -> Self {
        Self
    }
}

impl From<fmt::Error> for Broken {
    fn from(_: fmt::Error) -> Self {
        Self
    }
}

/// A shelf whose medium takes as long as the test wants.
struct Slow {
    files: BTreeMap<String, Vec<u8>>,
    /// Tells of each wait that is asked for.
    asked: Sender<()>,
    /// Each thing that comes here ends one wait, well or not.
    ends: Arc<Mutex<Receiver<bool>>>,
}

struct Waiting(Arc<Mutex<Receiver<bool>>>);

impl Wait for Waiting {
    type Error = Broken;

    fn wait(self) -> Result<(), Broken> {
        let ends = self.0.lock().expect("no panic").recv();
        if ends.expect("the test tells") {
            Ok(())
        } else {
            Err(Broken)
        }
    }
}

impl Shelf for Slow {
    type Error = Broken;
    type Wait = Waiting;

    fn names(&mut self) -> Result<Vec<String>, Broken> {
        Ok(self.files.keys().cloned().collect())
    }

    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, Broken> {
        Ok(self.files.get(name).cloned())
    }

    fn create(&mut self, name: &str) -> Result<(), Broken> {
        self.files.insert(name.to_owned(), Vec::new());
        Ok(())
    }

    fn add(&mut self, name: &str, bytes: &[u8]) -> Result<(), Broken> {
        self.files.get_mut(name).ok_or(Broken)?.extend_from_slice(bytes);
        Ok(())
    }

    fn commit(&mut self, _: &str) -> Result<Waiting, Broken> {
        self.asked.send(()).expect("the test hears it");
        Ok(Waiting(Arc::clone(&self.ends)))
    }

    fn rename(&mut self, _: &str, _: &str) -> Result<(), Broken> {
        Err(Broken)
    }

    fn remove(&mut self, name: &str) -> Result<(), Broken> {
        self.files.remove(name);
        Ok(())
    }

    fn settle(&mut self) -> Result<(), Broken> {
        Ok(())
    }

    fn random(&mut self) -> Result<[u8; 64], Broken> {
        Ok([1; 64])
    }
}

fn make(work: &mut Work<Slow>, limit: i64) {
    let name = Name::new("flush-below").expect("a name");
    let edits = vec![Edit::Project(Changes::one(
        name,
        Some(Constant::Value(Value::Whole(limit))),
    ))];
    let (name, movement) = (String::new(), None);
    work.make(Step { name, edits, movement }, &TestKinds).expect("a step");
}

#[test]
fn no_one_waits_but_the_thread() {
    let (asked, hears) = channel();
    let (tells, ends) = channel();
    let files = BTreeMap::new();
    let ends = Arc::new(Mutex::new(ends));
    let shelf = Slow { files, asked, ends };
    let key = Key([1; 32]);
    let work = Work::new(Document::default(), Base::default(), shelf, key, Settings::default());
    let mut work = work.expect("an empty shelf");
    let mut committer = Committer::new().expect("a thread");
    // Whoever would wait here nonetheless does so for that long.
    let long = Duration::from_secs(20);
    let late = tells.clone();
    thread::spawn(move || {
        thread::sleep(long);
        while late.send(true).is_ok() {}
    });
    let begun = Instant::now();
    let count = |hears: &Receiver<()>| hears.try_iter().count();
    // Nothing has been done, and there is nothing to wait for.
    committer.go_on(&mut work);
    assert_eq!(count(&hears), 0);
    for round in 0..3 {
        // What is done while the thread waits is asked for when that has come to its end, and all of it at once.
        make(&mut work, round * 10);
        committer.go_on(&mut work);
        assert_eq!(count(&hears), 1, "{round}");
        for more in 1..6 {
            make(&mut work, round * 10 + more);
            committer.go_on(&mut work);
        }
        assert_eq!(count(&hears), 0, "{round}");
        tells.send(true).expect("a thread that waits");
        let mut more = 0;
        while more == 0 {
            assert!(begun.elapsed() < long, "someone waits, or the thread is not heard");
            committer.go_on(&mut work);
            more = count(&hears);
            thread::yield_now();
        }
        tells.send(true).expect("a thread that waits");
        // Then all is there, and nothing more is asked for.
        while work.commit().is_some() {
            assert!(begun.elapsed() < long, "someone waits, or the thread is not heard");
            committer.go_on(&mut work);
            thread::yield_now();
        }
        count(&hears);
        committer.go_on(&mut work);
        assert_eq!((more, count(&hears)), (1, 0), "{round}");
        assert!(work.trouble().is_none());
    }
    // What fails is told too.
    make(&mut work, 100);
    committer.go_on(&mut work);
    tells.send(false).expect("a thread that waits");
    // The journal has been on the medium before, so that a new one begins, which is not there either.
    while work.trouble().is_none() {
        assert!(begun.elapsed() < long, "someone waits, or the thread is not heard");
        if count(&hears) > 0 {
            tells.send(false).expect("a thread that waits");
        }
        committer.go_on(&mut work);
        thread::yield_now();
    }
}
