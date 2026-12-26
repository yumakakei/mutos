// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a work keeps, whatever is done, for the tests, which draw bytes, and for the fuzz target, which is given any. The folder of a
//! project and the shelf of the work on it stand on a disk that forgets. Whichever moment MUTOS ends at, only what it was about to
//! do is lost, and where the power fails, only what has been done since it waited for the disk last; what fails is told.

#![allow(dead_code, reason = "the fuzz target and the tests take what they need")]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::LazyLock;

use mutos_core::{Base, NotSaved, Recovered, Settings, Shelf, Stand, Unread, Wait, Work, recover};
use mutos_edit::{Changes, Edit, Step};
use mutos_graph::{Digest, Name, Table};
use mutos_hash::sha512;
use mutos_project::folder::{self, Folder, Saved, Unopened, Unsaved, open};
use mutos_project::journal::{About, End, Imprint, Journal, Key, of_whole};
use mutos_project::{Document, Written};
use mutos_timeline::Medium;

#[path = "../../../mutos-project/tests/disk/mod.rs"]
pub mod disk;
#[path = "../../../mutos-project/tests/documents/mod.rs"]
pub mod documents;

use disk::{Broken, Disk};
use documents::Hand;
use documents::edits::graphs::kinds::TestKinds;

pub const KEY: Key = Key([9; 32]);

/// A file on the shelf.
#[derive(Clone, Debug, Default)]
struct Kept {
    bytes: Vec<u8>,
    /// How much of it is on the medium for certain.
    certain: usize,
    /// Whether someone has waited for it in vain. Then the rest does not come there any more, whatever is told later.
    is_broken: bool,
}

/// Something that is done to the names on the shelf, at once or not at all.
#[derive(Clone, Debug)]
enum Change {
    Put(String, usize),
    Rename(String, String),
    Remove(String),
}

/// A shelf that forgets.
#[derive(Clone, Debug, Default)]
pub struct Drawer {
    files: Vec<Kept>,
    /// Which file has which name now, which had it when someone waited for that last, and what has been done to the names since.
    now: BTreeMap<String, usize>,
    kept: BTreeMap<String, usize>,
    pending: Vec<Change>,
}

fn change(names: &mut BTreeMap<String, usize>, change: &Change) {
    match change {
        Change::Put(name, file) => _ = names.insert(name.clone(), *file),
        Change::Rename(from, to) => {
            if let Some(file) = names.remove(from) {
                names.insert(to.clone(), file);
            }
        }
        Change::Remove(name) => _ = names.remove(name),
    }
}

impl Kept {
    /// What is on the medium where the power fails: what is there for certain, and any part of the rest, in which any piece may
    /// be missing.
    fn after(&self, choose: &mut impl FnMut(usize) -> usize) -> Self {
        let rest = self.bytes.len() - self.certain;
        let length = self.certain + [rest, choose(rest + 1), 0][choose(3)];
        let mut bytes = self.bytes[..length].to_vec();
        if choose(2) == 0 {
            for piece in bytes[self.certain..].chunks_mut(64) {
                if choose(4) == 0 {
                    piece.fill(0);
                }
            }
        }
        Self {
            certain: bytes.len(),
            bytes,
            is_broken: false,
        }
    }
}

impl Drawer {
    /// The shelf after the power has failed. Of what has been done to the names, any part may be on the medium.
    pub fn after(&self, choose: &mut impl FnMut(usize) -> usize) -> Self {
        let mut names = self.kept.clone();
        for done in &self.pending {
            if choose(2) == 0 {
                change(&mut names, done);
            }
        }
        Self {
            files: self.files.iter().map(|file| file.after(choose)).collect(),
            now: names.clone(),
            kept: names,
            pending: vec![],
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.now.keys().cloned().collect()
    }

    /// Whether someone has waited in vain for anything that is there.
    fn is_broken(&self) -> bool {
        self.now.values().any(|file| self.files[*file].is_broken)
    }

    fn get(&self, name: &str) -> Option<&Vec<u8>> {
        self.now.get(name).map(|file| &self.files[*file].bytes)
    }

    fn file(&mut self, name: &str) -> &mut Kept {
        let file = self.now.get(name).unwrap_or_else(|| panic!("there is no {name}"));
        &mut self.files[*file]
    }

    fn change(&mut self, done: Change) {
        change(&mut self.now, &done);
        self.pending.push(done);
    }

    /// Puts something there that no one has added.
    pub fn put(&mut self, name: &str, bytes: &[u8]) {
        self.create(name);
        self.file(name).bytes = bytes.to_vec();
        self.commit(self.now[name], bytes.len());
    }

    fn create(&mut self, name: &str) {
        self.files.push(Kept::default());
        self.change(Change::Put(name.to_owned(), self.files.len() - 1));
    }

    /// So much of a file is there by the name that it has now. Of the other names no one knows.
    fn commit(&mut self, own: usize, length: usize) {
        let file = &mut self.files[own];
        file.certain = file.certain.max(length);
        let Some((name, _)) = self.now.iter().find(|(_, file)| **file == own) else {
            return;
        };
        self.kept.insert(name.clone(), own);
        self.pending.retain(|done| match done {
            Change::Put(own, _) | Change::Remove(own) => own != name,
            Change::Rename(from, to) => from != name && to != name,
        });
    }

    fn settle(&mut self) {
        self.kept = self.now.clone();
        self.pending.clear();
    }
}

/// What is known of a work at some moment, by the numbers of the states of the project.
#[derive(Clone, Copy, Debug, Default)]
pub struct Known {
    /// The state that has been reached. Something may be about to make the next one of it.
    now: usize,
    /// The last one that is kept where MUTOS ends, and where the power fails.
    kept: usize,
    certain: usize,
    /// Whether what is done is not kept, as the journal could not be written.
    is_in_trouble: bool,
}

/// A moment at which all may end.
#[derive(Clone, Debug)]
pub struct Moment {
    pub disk: Disk,
    pub drawer: Drawer,
    pub known: Known,
}

/// What can fail on a shelf for a while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fails {
    /// There is no room for anything more.
    Add,
    /// No journal can begin.
    Begin,
    /// Whoever waits does so in vain.
    Wait,
}

/// The folder and the shelf, and every moment that there has been.
#[derive(Debug)]
pub struct World {
    pub disk: Disk,
    pub drawer: Drawer,
    pub known: Known,
    pub moments: Vec<Moment>,
    /// How many more things can be done before one fails, or that one and all after it.
    pub left: Option<usize>,
    is_for_good: bool,
    /// What always fails, until this is over.
    pub fails: Option<Fails>,
    /// How often a journal was to begin.
    pub begun: usize,
    random: u8,
    /// What has been done, each with how many moments there had been before it, to be told where something is lost.
    log: Vec<(usize, String)>,
}

impl World {
    pub fn new(disk: Disk, drawer: Drawer) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            disk,
            drawer,
            known: Known::default(),
            moments: vec![],
            left: None,
            is_for_good: false,
            fails: None,
            begun: 0,
            random: 0,
            log: vec![],
        }))
    }

    /// Another world that is as this one is now.
    pub fn copy_of(world: &Self) -> Self {
        Self {
            disk: world.disk.clone(),
            drawer: world.drawer.clone(),
            known: world.known,
            moments: vec![],
            left: None,
            is_for_good: false,
            fails: None,
            begun: 0,
            random: 100,
            log: vec![],
        }
    }

    fn note(&mut self, what: String) {
        self.log.push((self.moments.len(), what));
    }

    /// What there is now.
    pub fn now(&self) -> Moment {
        Moment {
            disk: self.disk.clone(),
            drawer: self.drawer.clone(),
            known: self.known,
        }
    }

    fn moment(&mut self) {
        self.moments.push(self.now());
    }

    /// Whether something that is about to be done fails.
    fn fails(&mut self) -> bool {
        match &mut self.left {
            Some(0) => {
                if !self.is_for_good {
                    self.left = None;
                }
                true
            }
            Some(left) => {
                *left -= 1;
                false
            }
            None => false,
        }
    }

    /// Does something with the disk, which records each moment of it.
    fn with_disk<T>(&mut self, act: impl FnOnce(&mut Disk) -> Result<T, Broken>) -> Result<T, Broken> {
        self.disk.left = self.fails().then_some(0);
        self.disk.moments = Some(vec![]);
        let done = act(&mut self.disk);
        self.disk.left = None;
        for disk in self.disk.moments.take().unwrap_or_default() {
            self.moments.push(Moment {
                disk,
                drawer: self.drawer.clone(),
                known: self.known,
            });
        }
        done
    }
}

/// The one of these that MUTOS uses.
#[derive(Clone, Debug)]
pub struct Both(pub Rc<RefCell<World>>);

impl Folder for Both {
    type Error = Broken;

    fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>, Broken> {
        self.0.borrow_mut().with_disk(|disk| disk.read(path))
    }

    fn has(&mut self, path: &str) -> Result<bool, Broken> {
        self.0.borrow_mut().with_disk(|disk| disk.has(path))
    }

    fn names(&mut self, directory: &str) -> Result<Vec<String>, Broken> {
        self.0.borrow_mut().with_disk(|disk| Folder::names(disk, directory))
    }

    fn directories(&mut self, directory: &str) -> Result<Vec<String>, Broken> {
        self.0.borrow_mut().with_disk(|disk| disk.directories(directory))
    }

    fn make(&mut self, directory: &str) -> Result<(), Broken> {
        self.0.borrow_mut().with_disk(|disk| disk.make(directory))
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), Broken> {
        self.0.borrow_mut().with_disk(|disk| disk.write(path, bytes))
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Broken> {
        self.0.borrow_mut().with_disk(|disk| disk.rename(from, to))
    }

    fn remove(&mut self, path: &str) -> Result<(), Broken> {
        self.0.borrow_mut().with_disk(|disk| Folder::remove(disk, path))
    }

    fn settle(&mut self, directory: &str) -> Result<(), Broken> {
        self.0.borrow_mut().with_disk(|disk| Folder::settle(disk, directory))
    }
}

/// What waits for so much of a file on the shelf.
#[derive(Debug)]
pub struct Waiting {
    world: Rc<RefCell<World>>,
    file: usize,
    length: usize,
}

impl Wait for Waiting {
    type Error = Broken;

    fn wait(self) -> Result<(), Broken> {
        let mut world = self.world.borrow_mut();
        world.note(format!("    wait for file {}", self.file));
        if world.fails() || world.fails == Some(Fails::Wait) {
            world.drawer.files[self.file].is_broken = true;
        }
        if world.drawer.files[self.file].is_broken {
            return Err(Broken);
        }
        world.drawer.commit(self.file, self.length);
        world.moment();
        Ok(())
    }
}

impl Shelf for Both {
    type Error = Broken;
    type Wait = Waiting;

    fn names(&mut self) -> Result<Vec<String>, Broken> {
        let mut world = self.0.borrow_mut();
        if world.fails() {
            Err(Broken)
        } else {
            Ok(world.drawer.names())
        }
    }

    fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, Broken> {
        let mut world = self.0.borrow_mut();
        if world.fails() {
            return Err(Broken);
        }
        Ok(world.drawer.get(name).cloned())
    }

    fn create(&mut self, name: &str) -> Result<(), Broken> {
        let mut world = self.0.borrow_mut();
        world.note(format!("    create {name}"));
        if world.fails() {
            return Err(Broken);
        }
        world.drawer.create(name);
        world.moment();
        Ok(())
    }

    fn add(&mut self, name: &str, bytes: &[u8]) -> Result<(), Broken> {
        let mut world = self.0.borrow_mut();
        world.note(format!(
            "    add {} to {name}",
            String::from_utf8_lossy(bytes)
                .chars()
                .skip(16)
                .take(40)
                .collect::<String>()
                .replace('\n', "|")
        ));
        let fails = world.fails() || world.fails == Some(Fails::Add);
        // It may end in the midst of what it writes.
        let (first, rest) = bytes.split_at(bytes.len() / 2);
        let kept = |world: &mut World, part: &[u8]| {
            world.drawer.file(name).bytes.extend_from_slice(part);
        };
        kept(&mut world, first);
        world.moment();
        if fails {
            return Err(Broken);
        }
        kept(&mut world, rest);
        world.moment();
        Ok(())
    }

    fn commit(&mut self, name: &str) -> Result<Waiting, Broken> {
        let mut world = self.0.borrow_mut();
        world.note(format!("    commit {name}"));
        if world.fails() {
            return Err(Broken);
        }
        let (file, length) = (world.drawer.now[name], world.drawer.file(name).bytes.len());
        Ok(Waiting {
            world: Rc::clone(&self.0),
            file,
            length,
        })
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Broken> {
        let mut world = self.0.borrow_mut();
        if world.fails() {
            return Err(Broken);
        }
        world.drawer.change(Change::Rename(from.to_owned(), to.to_owned()));
        world.moment();
        Ok(())
    }

    fn remove(&mut self, name: &str) -> Result<(), Broken> {
        let mut world = self.0.borrow_mut();
        world.note(format!("    remove {name}"));
        if world.fails() {
            return Err(Broken);
        }
        world.drawer.change(Change::Remove(name.to_owned()));
        world.moment();
        Ok(())
    }

    fn settle(&mut self) -> Result<(), Broken> {
        let mut world = self.0.borrow_mut();
        if world.fails() {
            return Err(Broken);
        }
        world.drawer.settle();
        world.moment();
        Ok(())
    }

    fn random(&mut self) -> Result<[u8; 64], Broken> {
        let mut world = self.0.borrow_mut();
        world.begun += 1;
        if world.fails() || world.fails == Some(Fails::Begin) {
            return Err(Broken);
        }
        world.random += 1;
        Ok([world.random; 64])
    }
}

/// The project in a folder, and by what it is known; none where there is none.
pub fn in_folder(disk: &mut Disk) -> Option<(Document, Imprint, folder::Opened)> {
    let opened = match open(disk) {
        Ok(opened) => opened,
        Err(Unopened::None) => return None,
        Err(other) => panic!("{other:?}"),
    };
    let imprint = folder::imprint(disk, &opened).expect("no failure");
    let texts = opened.texts.entries().iter();
    let texts = texts.map(|(file, (bytes, _))| (file.clone(), bytes.clone()));
    let texts = Table::of(texts.collect()).expect("different files");
    let document = Document::read(opened.manifest.clone(), texts)
        .expect("a project")
        .document;
    Some((document, imprint, opened))
}

fn files_of(document: &Document) -> Written {
    document.write().expect("memory for small files")
}

/// What stands in a folder, for whoever goes on to work there.
pub fn base_of(disk: &mut Disk) -> Base {
    let found = in_folder(disk);
    Base {
        place: found.is_some().then(|| "a/b.mutos".to_owned()),
        imprint: found.as_ref().map(|(_, imprint, _)| *imprint),
        is_from_old: found.as_ref().is_some_and(|(.., opened)| opened.is_from_old),
        manifest: found.map(|(.., opened)| opened.manifest),
    }
}

/// What has been done, and how it has ended.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub done: usize,
    pub saved: usize,
    pub failed: usize,
    pub in_trouble: usize,
    pub ended: usize,
    pub without_power: usize,
    pub recovered: usize,
    pub nothing_to_recover: usize,
    pub broken: usize,
    pub gone_on: usize,
    pub apart: usize,
}

/// A medium that a test brings: some bytes that no other one has.
fn a_medium(number: usize) -> Vec<u8> {
    format!("medium {number}").into_bytes()
}

/// The digests of these. The other media of which projects tell here have never been anywhere.
static MEDIA: LazyLock<BTreeSet<Digest>> =
    LazyLock::new(|| (0..1_000).map(|number| Digest(sha512(&a_medium(number)))).collect());

/// The media and states of a project that have never been anywhere: a hand has brought nothing but their digests.
pub fn never_there(document: &Document) -> Vec<Digest> {
    let project = &document.project;
    let media = project.media.entries().iter().map(|(own, _)| *own);
    let all = media.chain(project.states.entries().iter().map(|(own, ())| *own));
    all.filter(|own| !MEDIA.contains(own)).collect()
}

/// Works on a project, and tells all states that it has gone through.
fn session(
    work: &mut Work<Both>,
    world: &Rc<RefCell<World>>,
    hand: &mut Hand<'_>,
    counts: &mut Counts,
) -> Vec<Written> {
    let mut states = vec![files_of(work.document())];
    let mut folder = Both(Rc::clone(world));
    // No more than that, as the fuzz target has ten seconds for each input.
    let mut most = hand.next(48).unwrap_or(0);
    // What someone waits for on another thread, and the state that is on the medium then.
    let mut asked = None;
    while let Some(which) = hand.next(28).filter(|_| most > 0) {
        most -= 1;
        // Some of what is done now fails, or all from some moment on, for a while.
        if !world.borrow().is_for_good && hand.next(6) == Some(5) {
            let mut world = world.borrow_mut();
            world.left = hand.next(8).map(|which| [0, 0, 1, 2, 3, 5, 8, 11][which]);
            world.is_for_good = hand.next(3) == Some(2);
        }
        let mut certain = None;
        match which {
            0..12 => {
                let step = Step {
                    name: format!("{}", states.len()),
                    edits: hand.step(&work.document().project),
                    movement: None,
                };
                if !step.edits.is_empty() {
                    _ = work.make(step, &TestKinds);
                }
            }
            12..15 => _ = work.undo(),
            15 | 16 => _ = work.redo(),
            17 | 18 => {
                if let Ok(own) = work.medium(&a_medium(states.len())) {
                    let name = |text| Name::new(text).expect("a name");
                    let medium = Medium {
                        kind: name("audio"),
                        format: name("wav"),
                        name: String::new(),
                        sound: None,
                    };
                    let step = Step {
                        name: "a medium".to_owned(),
                        edits: vec![Edit::Media(Changes::one(own, Some(medium)))],
                        movement: None,
                    };
                    assert!(work.make(step, &TestKinds).is_ok());
                }
            }
            19..22 => match (asked.take(), work.commit()) {
                // Whoever asks twice has waited in vain for the first.
                (_, Some(commit)) => asked = Some((commit, states.len() - 1)),
                (_, None) => certain = work.trouble().is_none().then_some(states.len() - 1),
            },
            22..26 => {
                if let Some((commit, state)) = asked.take() {
                    let done = commit.wait();
                    certain = done.is_certain().then_some(state);
                    work.committed(done);
                }
            }
            _ => match work.save(&mut folder, &[], &never_there(work.document())) {
                Ok(Saved::Whole | Saved::Unfinished(Broken)) => {
                    world.borrow_mut().note("  saved".to_owned());
                    counts.saved += 1;
                    certain = Some(states.len() - 1);
                }
                Err(
                    NotSaved::Folder(Unsaved::Failed(Broken) | Unsaved::Unsure(Broken))
                    | NotSaved::Medium(_, Some(Unread::Shelf(Broken))),
                ) => {
                    world.borrow_mut().note("  not saved".to_owned());
                    counts.failed += 1;
                }
                Err(other) => panic!("{other:?}"),
            },
        }
        counts.done += 1;
        let mut world = world.borrow_mut();
        world.is_for_good &= hand.next(4).unwrap_or(0) > 0;
        if !world.is_for_good {
            world.left = None;
        }
        let trouble = work.trouble().map_or("", |_| ", in trouble");
        world.note(format!("  {which} is done, state {}{trouble}", states.len() - 1));
        let now = files_of(work.document());
        if states.last() != Some(&now) {
            states.push(now);
        }
        let last = states.len() - 1;
        world.known.now = last;
        world.known.is_in_trouble = work.trouble().is_some();
        if world.known.is_in_trouble {
            counts.in_trouble += 1;
        } else {
            world.known.kept = last;
        }
        // In trouble as well, what has been on the medium stays there.
        world.known.certain = certain.unwrap_or(0).max(world.known.certain);
        world.moment();
    }
    states
}

/// Where a project differs from the ones that it may be.
fn differ(files: &Written, others: &[Written]) -> String {
    let lines = |files: &Written| -> Vec<String> {
        let manifest = files.manifest.write().expect("memory");
        let texts = files
            .texts
            .entries()
            .iter()
            .map(|(file, bytes)| format!("{file}\n{}", String::from_utf8_lossy(bytes)));
        std::iter::once(manifest)
            .chain(texts)
            .flat_map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
            .collect()
    };
    let own = lines(files);
    let of = |other: &Written| {
        let other = lines(other);
        let lost = other
            .iter()
            .filter(|line| !own.contains(line))
            .map(|line| format!("- {line:.150}\n"));
        let more = own
            .iter()
            .filter(|line| !other.contains(line))
            .map(|line| format!("+ {line:.150}\n"));
        lost.chain(more).collect::<String>()
    };
    others.iter().map(of).collect::<Vec<_>>().join("\n")
}

/// The worst that a power failure can leave: nothing is on the medium but what is there for certain, or beside that all that has been
/// done in the folder, or all changes of names on the shelf, though not what the files there hold, or both.
pub fn at_worst(moment: &Moment) -> [Moment; 4] {
    [(false, false), (true, false), (false, true), (true, true)].map(|(all_in_folder, names_on_shelf)| Moment {
        disk: moment.disk.after(|ways| if all_in_folder { ways - 1 } else { 0 }),
        drawer: moment
            .drawer
            .after(&mut |ways| if names_on_shelf && ways == 2 { 0 } else { ways - 1 }),
        known: moment.known,
    })
}

/// What a power failure can leave of a moment, drawn four times.
fn at_random(moment: &Moment, hand: &mut Hand<'_>) -> [Moment; 4] {
    let mut seed = 0_u64;
    for _ in 0..4 {
        seed = seed * 256 + u64::try_from(hand.next(256).unwrap_or(0)).expect("a byte");
    }
    [0, 1, 2, 3].map(|round: u64| {
        let mut state = seed ^ (round << 40);
        let mut choose = |ways: usize| draw(&mut state) % ways.max(1);
        Moment {
            disk: moment.disk.after(&mut choose),
            drawer: moment.drawer.after(&mut choose),
            known: moment.known,
        }
    })
}

/// The moments before each of which less was certain.
fn rises(moments: &[Moment]) -> Vec<usize> {
    let mut certain = 0;
    let rises = moments.iter().enumerate().filter(|(_, moment)| {
        let before = std::mem::replace(&mut certain, moment.known.certain);
        certain > before
    });
    rises.map(|(at, _)| at).collect()
}

/// Looks whether nothing is lost but what may be, where all has ended at some moment, and tells what is left of the work.
///
/// Whoever has seen that, finds it there once more, even where the power fails right after MUTOS has begun.
fn is_kept(moment: &mut Moment, states: &[Written], least: usize, log: &str, counts: &mut Counts) -> Option<Recovered> {
    let found = is_there(moment, states, least, log, counts);
    let seen = match &found {
        Some(recovered) => files_of(&recovered.document),
        None => in_folder(&mut moment.disk.clone())
            .map_or_else(|| files_of(&Document::default()), |(own, ..)| files_of(&own)),
    };
    let world = World::new(moment.disk.clone(), moment.drawer.clone());
    let base = base_of(&mut world.borrow_mut().disk);
    let shelf = Both(Rc::clone(&world));
    // What stood apart from the folder is let go here.
    let again = recover(&mut shelf.clone(), Some(&KEY))
        .expect("no failure")
        .filter(|_| found.is_some());
    let work = if let Some(recovered) = again {
        Work::resume(recovered, base, shelf, KEY, Settings::default())
    } else {
        let own = in_folder(&mut world.borrow_mut().disk).map_or_else(Document::default, |(own, ..)| own);
        Work::new(own, base, shelf, KEY, Settings::default()).expect("no failure")
    };
    drop(work);
    let known = Known::default();
    let begun = Moment {
        disk: world.borrow().disk.clone(),
        drawer: world.borrow().drawer.clone(),
        known,
    };
    for mut after in at_worst(&begun) {
        is_there(&mut after, std::slice::from_ref(&seen), 0, log, &mut Counts::default());
    }
    found
}

fn is_there(
    moment: &mut Moment,
    states: &[Written],
    least: usize,
    log: &str,
    counts: &mut Counts,
) -> Option<Recovered> {
    let world = World::new(moment.disk.clone(), moment.drawer.clone());
    let found = in_folder(&mut moment.disk);
    let recovered = recover(&mut Both(Rc::clone(&world)), Some(&KEY)).expect("no failure");
    moment.drawer = world.borrow().drawer.clone();
    let stand = recovered
        .as_ref()
        .map(|recovered| recovered.stand(found.as_ref().map(|(_, imprint, _)| imprint)));
    // What has been about to be done may be there already.
    let may_be = states.get(least..).unwrap_or_default();
    let may_be = &may_be[..may_be.len().min(moment.known.now + 2 - least)];
    let is_one = |files: &Written| may_be.contains(files);
    match (recovered, stand) {
        (Some(recovered), Some(Stand::Unsaved)) => {
            let files = files_of(&recovered.document);
            assert!(
                is_one(&files),
                "recovered is another state than {least} to {}: {}{log}",
                moment.known.now,
                differ(&files, may_be)
            );
            assert!(recovered.is_proven);
            counts.recovered += 1;
            counts.broken += usize::from(recovered.end != End::Whole);
            // Every medium is there of which it tells, in the folder or on the shelf.
            for (own, _) in recovered.document.project.media.entries() {
                let is_there = |bytes: Option<&Vec<u8>>| bytes.is_some_and(|bytes| sha512(bytes) == own.0);
                let on_shelf = moment.drawer.get(&format!("sha512-{own:?}"));
                let files = moment.disk.files();
                let in_folder = files.get(&format!("media/sha512-{own:?}.wav"));
                let was_there = MEDIA.contains(own);
                assert!(
                    !was_there || is_there(on_shelf) || is_there(in_folder),
                    "the medium {own:?} is lost: {log}"
                );
            }
            Some(recovered)
        }
        // The journal could not be written before the project was saved, nor while it was, and so it cannot tell what stands in the
        // folder now. Both are there.
        (Some(recovered), Some(Stand::Apart)) if moment.known.is_in_trouble => {
            let files = files_of(&recovered.document);
            assert!(
                states[..=moment.known.now].contains(&files),
                "recovered is none of the states: {log}"
            );
            let files = found.map_or_else(|| files_of(&Document::default()), |(document, ..)| files_of(&document));
            assert!(
                is_one(&files),
                "the folder has another state than {least} to {}: {log}",
                moment.known.now
            );
            counts.apart += 1;
            None
        }
        (Some(recovered), Some(Stand::Apart)) => {
            let told = format!("{recovered:?}");
            let told = told.split("place: ").last().unwrap_or_default();
            let imprint = found.map(|(_, imprint, _)| imprint);

            panic!(
                "no one else has changed the folder: {imprint:?} is none of {told}, {:?}: {log}",
                moment.drawer.names()
            );
        }
        (recovered, _) => {
            // All is in the folder, or nothing has been done yet.
            let files = found.map_or_else(|| files_of(&Document::default()), |(document, ..)| files_of(&document));

            assert!(
                is_one(&files),
                "the folder has another state than {least} to {}: {}{log}",
                moment.known.now,
                differ(&files, may_be)
            );
            counts.nothing_to_recover += usize::from(recovered.is_some());
            None
        }
    }
}

/// The property that the fuzz target holds: someone works on a project, all ends at any moment, and the work is taken up again, over
/// and over.
pub fn works(bytes: &[u8]) -> Counts {
    let mut counts = Counts::default();
    let mut hand = Hand::new(bytes);
    let mut disk = Disk::both()[hand.next(2).unwrap_or(0)].clone();
    if hand.next(2) == Some(1) {
        let (manifest, texts) = documents::song().sealed().expect("a manifest");
        let missing = vec![];
        let song = Written {
            manifest,
            texts,
            missing,
        };
        folder::save(&mut disk, folder::Last::Nothing, &song, &[], &[]).expect("no failure");
        disk = disk.after(|ways| ways - 1);
    }
    let mut drawer = Drawer::default();
    let settings = Settings {
        most: [400, 4_000, 1 << 24][hand.next(3).unwrap_or(0)],
    };
    let mut recovered: Option<Recovered> = None;
    let mut apart = 0;
    for _ in 0..4 {
        let base = base_of(&mut disk);
        let world = World::new(disk.clone(), drawer.clone());
        world.borrow_mut().random = u8::try_from(counts.gone_on * 60).unwrap_or(200);
        let shelf = Both(Rc::clone(&world));
        let is_new = recovered.is_none();
        let mut work = if let Some(recovered) = recovered.take() {
            counts.gone_on += 1;
            Work::resume(recovered, base, shelf, KEY, settings)
        } else {
            let document = in_folder(&mut disk).map_or_else(Document::default, |(document, ..)| document);
            Work::new(document, base, shelf, KEY, settings).expect("no failure")
        };
        assert!(is_new || work.trouble().is_none());

        if counts.apart > apart {
            // The user has let go what stood apart from the folder. Until it is gone, it may be offered once more.
            let mut world = world.borrow_mut();
            (world.moments, world.log) = (vec![], vec![]);
            apart = counts.apart;
        }
        // What a work is recovered from may not be on the medium. It is there when the work has begun.
        let begun = world.borrow().moments.len();
        world.borrow_mut().moment();
        let is_told = |at: usize, moment: &Moment| at >= begun || !moment.drawer.is_broken();
        let states = session(&mut work, &world, &mut hand, &mut counts);

        let moments = std::mem::take(&mut world.borrow_mut().moments);
        let log = std::mem::take(&mut world.borrow_mut().log);
        let told = |at: usize| -> String {
            let before = log
                .iter()
                .filter(|(before, _)| *before <= at)
                .map(|(before, what)| format!("\n{before} {what}"));
            before.collect::<Vec<_>>().into_iter().rev().take(60).rev().collect()
        };
        let which = |hand: &mut Hand<'_>, most: usize| {
            let far = hand.next(256).unwrap_or(0) * 256 + hand.next(256).unwrap_or(0);
            far % most.max(1)
        };
        // MUTOS ends at some of these moments.
        for _ in 0..6 {
            let at = which(&mut hand, moments.len());
            let Some(moment) = moments.get(at) else { break };
            let mut moment = moment.clone();
            counts.ended += 1;
            let least = moment.known.kept;
            recovered = is_kept(&mut moment, &states, least, &told(at), &mut counts);
            (disk, drawer) = (moment.disk, moment.drawer);
        }
        drop(work);
        // What is certain is there, as soon as that has been told, and at some other moments.
        let mut looked = rises(&moments);
        looked.extend((0..6).map(|_| which(&mut hand, moments.len())));
        for at in looked {
            let Some(moment) = moments.get(at).filter(|moment| is_told(at, moment)) else {
                continue;
            };
            for mut after in at_worst(moment) {
                counts.without_power += 1;
                is_there(&mut after, &states, moment.known.certain, &told(at), &mut counts);
            }
        }
        // It goes on where MUTOS has ended, or where the power fails.
        if hand.next(2) == Some(0) {
            continue;
        }
        let at = which(&mut hand, moments.len());
        let Some(moment) = moments.get(at).filter(|moment| is_told(at, moment)) else {
            continue;
        };
        for mut after in at_random(moment, &mut hand) {
            counts.without_power += 1;
            let least = after.known.certain;
            recovered = is_kept(&mut after, &states, least, &told(at), &mut counts);
            (disk, drawer) = (after.disk, after.drawer);
        }
    }
    counts
}

/// A journal of any bytes: as they are, or as the contents of entries that MUTOS seems to have written, with a byte 0 between them, the
/// first of which is the song where it has nothing. Whatever is recovered, is a project that comes back from its files.
fn journal(bytes: &[u8]) -> bool {
    let (as_entries, rest) = bytes
        .split_first()
        .map_or((false, bytes), |(first, rest)| (first % 2 == 0, rest));
    let mut file = rest.to_vec();
    if as_entries {
        let (mut journal, begins) = Journal::begin(KEY, [1; 64]);
        file = begins.to_vec();
        for (at, contents) in rest.split(|byte| *byte == 0).enumerate() {
            let mut contents = contents.to_vec();
            if at == 0 && contents.is_empty() {
                let (manifest, texts) = documents::song().sealed().expect("a manifest");
                let missing = vec![];
                let song = Written {
                    manifest,
                    texts,
                    missing,
                };
                contents = of_whole(&song, &About::default()).expect("memory");
            }
            file.extend(journal.entry(&contents).expect("memory"));
        }
    }
    let mut is_one = false;
    for key in [None, Some(&KEY)] {
        let mut drawer = Drawer::default();
        drawer.put("1.journal", &file);
        let world = World::new(Disk::new(), drawer);
        let Some(recovered) = recover(&mut Both(world), key).expect("no failure") else {
            continue;
        };
        let Written { manifest, texts, .. } = files_of(&recovered.document);
        let notices = Document::read(manifest, texts).expect("a project").notices.len();
        documents::comes_back(&recovered.document, notices);
        is_one = true;
    }
    is_one
}

/// The property that the fuzz target holds, by the first byte: of a journal, or of someone who works.
pub fn anything(bytes: &[u8]) -> bool {
    match bytes.split_first() {
        Some((b'j', rest)) => journal(rest),
        _ => works(bytes).done > 0,
    }
}

/// SplitMix64, by which it is chosen what is left on the medium.
fn draw(state: &mut u64) -> usize {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    usize::try_from((z ^ (z >> 31)) >> 33).expect("a number of 31 bits")
}

pub fn digest(bytes: &[u8]) -> Digest {
    Digest(sha512(bytes))
}
