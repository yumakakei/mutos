// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A process that works on a project in real files is killed at any moment, over and over. Whatever it has told to be done is there
//! the next time, and at most the step that it was about to make beside that.

use std::env;
use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use mutos_core::{Base, Committer, Drawer, Recovered, Settings, Shelves, Stand, Work, recover};
use mutos_edit::{History, Step};
use mutos_project::folder::{self, Last, Saved, Unopened, open};
use mutos_project::journal::Key;
use mutos_project::{Document, Written};
use mutos_sys::files::Directory;

#[path = "../../mutos-project/tests/documents/mod.rs"]
mod documents;

use documents::Hand;
use documents::edits::graphs::kinds::TestKinds;

const KEY: Key = Key([9; 32]);
/// Where the process that is to be killed works, and from which number it draws what it does.
const PLACE: &str = "MUTOS_TEST_PLACE";
const STATE: &str = "MUTOS_TEST_STATE";
/// What stands before each line that it tells.
const TOLD: &str = "told ";

/// SplitMix64, by which it is drawn what is done.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn below(state: &mut u64, limit: u64) -> u64 {
    next(state) % limit
}

/// By what a state of the project is known again.
fn state_of(document: &Document) -> String {
    let files = document.write().expect("memory for small files");
    format!("{:?}", files.imprint().expect("memory").fingerprint)
}

/// The project in a folder, and what stands there.
fn found(folder: &mut Directory) -> (Document, Base) {
    let opened = match open(folder) {
        Err(Unopened::None) => return (Document::default(), Base::default()),
        opened => opened.expect("a project"),
    };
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

/// What there is at a place: the folder, the shelf that is left if there is one, and what is recovered from it.
struct Ground {
    folder: Directory,
    shelves: Shelves,
    shelf: Option<Drawer>,
    recovered: Option<Recovered>,
}

impl Ground {
    fn at(path: &Path) -> Self {
        let mut folder = Directory::open(&path.join("project"), u64::MAX).expect("a folder");
        let shelves = Shelves::open(&path.join("work"), 1 << 12).expect("a folder");
        let begun = Instant::now();
        let left = loop {
            let left = shelves.left().expect("the shelves");
            // Windows may take a while to free the lock of a process that has ended.
            if left.taken == 0 {
                break left;
            }
            assert!(begun.elapsed() < Duration::from_secs(60), "the lock is not freed");
            thread::sleep(Duration::from_millis(5));
        };
        assert!(left.failed.is_empty() && left.drawers.len() < 2, "{left:?}");
        let mut shelf = left.drawers.into_iter().next();
        let recovered = shelf
            .as_mut()
            .and_then(|shelf| recover(shelf, Some(&KEY)).expect("a journal"));
        let imprint = found(&mut folder).1.imprint;
        let recovered = recovered.filter(|recovered| match recovered.stand(imprint.as_ref()) {
            Stand::Unsaved => true,
            Stand::Done => false,
            Stand::Apart => panic!("no one else has changed the folder"),
        });
        Self {
            folder,
            shelves,
            shelf,
            recovered,
        }
    }

    /// The state that the user finds there.
    fn state(&mut self) -> String {
        match &self.recovered {
            Some(recovered) => state_of(&recovered.document),
            None => state_of(&found(&mut self.folder).0),
        }
    }
}

/// Works until it is killed. Before each step it tells to what that will lead, and after it that it has been made.
fn work_at(path: &Path, mut state: u64) -> ! {
    let tell = |what: &str, state: &str| {
        let mut out = std::io::stdout().lock();
        writeln!(out, "\n{TOLD}{what} {state}").expect("someone who hears it");
        out.flush().expect("someone who hears it");
    };
    let mut ground = Ground::at(path);
    // What is about to be done is done to a copy before.
    let mut copy = match (&ground.recovered, &mut ground.shelf) {
        (Some(_), Some(shelf)) => {
            let again = recover(shelf, Some(&KEY)).expect("a journal").expect("the same work");
            (again.document, again.history)
        }
        _ => (found(&mut ground.folder).0, History::default()),
    };
    let Ground {
        mut folder,
        shelves,
        shelf,
        recovered,
    } = ground;
    let (document, base) = found(&mut folder);
    let shelf = shelf.unwrap_or_else(|| shelves.begin().expect("a shelf"));
    // Now and then a journal is long.
    let most = 1 << (8 + below(&mut state, 8));
    let settings = Settings { most };
    let mut work = match recovered {
        Some(recovered) => Work::resume(recovered, base, shelf, KEY, settings),
        None => Work::new(document, base, shelf, KEY, settings).expect("nothing in the way"),
    };
    tell("done", &state_of(work.document()));
    let mut committer = Committer::new().expect("a thread");
    loop {
        let (document, history) = (&mut copy.0, &mut copy.1);
        match below(&mut state, 16) {
            0..9 => {
                let bytes: Vec<u8> = (0..40).flat_map(|_| next(&mut state).to_le_bytes()).collect();
                let step = |document: &Document| Step {
                    name: "a".to_owned(),
                    edits: Hand::new(&bytes).step(&document.project),
                    movement: None,
                };
                let own = step(document);
                if own.edits.is_empty() || history.make(&mut document.project, own, &TestKinds).is_err() {
                    continue;
                }
                tell("next", &state_of(document));
                let own = step(work.document());
                work.make(own, &TestKinds).expect("a step");
            }
            9 | 10 => {
                if history.undo(&mut document.project).is_some() {
                    tell("next", &state_of(document));
                    work.undo().expect("a step");
                }
            }
            11 => {
                if history.redo(&mut document.project).is_some() {
                    tell("next", &state_of(document));
                    work.redo().expect("a step");
                }
            }
            12 | 13 => committer.go_on(&mut work),
            14 => work.commit_now(),
            _ => {
                // A hand has brought nothing but the digests of these.
                let project = &work.document().project;
                let media = project.media.entries().iter().map(|(own, _)| *own);
                let without: Vec<_> = media
                    .chain(project.states.entries().iter().map(|(own, ())| *own))
                    .collect();
                let saved = work.save(&mut folder, &[], &without);
                assert!(matches!(saved, Ok(Saved::Whole)), "{saved:?}");
                tell("saved", "");
            }
        }
        assert!(work.trouble().is_none());
        tell("done", &state_of(work.document()));
    }
}

/// This is the process that is killed, when it is told where to work, and nothing otherwise.
#[test]
fn someone_works() {
    if let (Ok(path), Ok(state)) = (env::var(PLACE), env::var(STATE)) {
        work_at(Path::new(&path), state.parse().expect("a number"));
    }
}

#[test]
fn a_process_that_is_killed_loses_nothing_that_it_has_done() {
    let given = |name: &str| env::var(name).map(|text| text.parse().expect("a number"));
    let mut state = given("STATE").unwrap_or(1);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("killed-{state}"));
    if path.exists() {
        fs::remove_dir_all(&path).expect("what an earlier run has left");
    }
    fs::create_dir_all(path.join("project")).expect("a folder");
    let (manifest, texts) = documents::song().sealed().expect("a manifest");
    let missing = vec![];
    let song = Written {
        manifest,
        texts,
        missing,
    };
    let mut folder = Directory::open(&path.join("project"), u64::MAX).expect("a folder");
    let saved = folder::save(&mut folder, Last::Nothing, &song, &[], &[]);
    assert!(matches!(saved, Ok(Saved::Whole)));
    let mut last = Ground::at(&path).state();
    let (mut done, mut saved, mut unsaved, mut ahead) = (0, 0, 0, 0);
    for round in 0..given("SOME").unwrap_or(25) {
        let mut process = Command::new(env::current_exe().expect("this program"))
            .args(["--exact", "someone_works", "--nocapture"])
            .env(PLACE, &path)
            .env(STATE, next(&mut state).to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("a process");
        let out = BufReader::new(process.stdout.take().expect("what it tells"));
        let (more, told_more) = channel();
        let hears = thread::spawn(move || {
            // The last line may be cut off, and tells nothing then.
            let lines = out.lines().map_while(Result::ok);
            let told = lines.filter_map(|line| line.strip_prefix(TOLD).map(str::to_owned));
            told.inspect(|_| _ = more.send(())).collect::<Vec<_>>()
        });
        let hears_more = || told_more.recv_timeout(Duration::from_secs(60)).expect("it works");
        hears_more();
        // While it works no one else is offered what it does.
        let shelves = Shelves::open(&path.join("work"), 0).expect("a folder");
        let left = shelves.left().expect("the shelves");
        assert!(left.drawers.is_empty() && left.failed.is_empty(), "{left:?}");
        assert_eq!(left.taken, 1);
        // It ends after some steps, however long these take, and in the midst of one.
        (0..below(&mut state, 40)).for_each(|_| hears_more());
        thread::sleep(Duration::from_micros(below(&mut state, 20_000)));
        process.kill().expect("a process that works");
        let status = process.wait().expect("a process");
        let told = hears.join().expect("no panic");
        assert!(!status.success());

        let mut may_be = vec![last.clone()];
        for told in &told {
            let (what, state) = told.split_once(' ').expect("two words");
            match what {
                "done" => may_be = vec![state.to_owned()],
                "next" => may_be.push(state.to_owned()),
                _ => saved += 1,
            }
        }
        done += told.len();
        // What it began with is what was found last time.
        assert_eq!(told.first().map(String::as_str), Some(format!("done {last}").as_str()));
        let mut ground = Ground::at(&path);
        unsaved += usize::from(ground.recovered.is_some());
        last = ground.state();
        // Of the last line, which may have been cut off, only the beginning counts.
        let at = may_be
            .iter()
            .position(|own| *own == last || own.len() < last.len() && last.starts_with(own.as_str()));
        assert!(at.is_some(), "round {round}: {last} is none of {may_be:?}");
        ahead += at.unwrap_or(0);
    }
    println!("{done} told, {saved} saves, {unsaved} times unsaved, {ahead} times ahead of what was told");
    assert!(done > 100 && saved > 0 && unsaved > 0);
}
