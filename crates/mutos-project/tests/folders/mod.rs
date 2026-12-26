// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a folder keeps, whoever changes it and whenever that is cut short, for the tests, which draw bytes, and for the fuzz
//! target, which is given any. A project is read, saved and gone on with, while someone else writes anything into its folder:
//! texts, manifests of other projects, what is no text at all, and files by the names that a save gives. Then any operation
//! fails, or the power does.
//!
//! What was whole in the folder is whole in the end, by the manifest before or by the new one. What someone else has written is
//! there still, unless the user gives it up. And what is read is what the folder has.

#![allow(dead_code, reason = "the fuzz target and the tests take what they need")]

use std::collections::BTreeMap;

use mutos_graph::{Digest, Id, Name, Table};
use mutos_hash::sha512;
use mutos_project::folder::{Folder as _, Last, Opened, Saved, State, Unopened, Unsaved, finish, open, save};
use mutos_project::{File, Kept, Manifest, Written};
use mutos_timeline::Medium;

#[path = "../disk/mod.rs"]
pub mod disk;

use disk::{Broken, Disk};

/// The texts that a project can have here.
const TEXTS: [&str; 8] = [
    "graph.txt",
    "canvas.txt",
    "settings.txt",
    "timelines/1/guides.txt",
    "timelines/1/lanes/1.txt",
    "timelines/1/lanes/2.txt",
    "timelines/2/guides.txt",
    "later/what-comes.txt",
];
/// Files that are the user's, whatever their names look like.
const OTHERS: [&str; 8] = [
    "notes.txt",
    "graph.txt.new",
    "graph.txt.mutos-new.bak",
    ".mutos-new",
    "Graph.mutos-new",
    "media/take 1.wav",
    "media/take 1.wav.mutos-new",
    "timelines/1/lanes/one more.txt",
];
const MANIFESTS: [&str; 2] = ["manifest.txt", "manifest.old.txt"];
const NEW: &str = ".mutos-new";

type Files = BTreeMap<String, Vec<u8>>;

/// Bytes that are drawn. Where there are no more, all are 0.
struct Drawn<'b>(&'b [u8]);

impl Drawn<'_> {
    fn byte(&mut self) -> usize {
        self.0.split_off_first().map_or(0, |byte| usize::from(*byte))
    }

    fn below(&mut self, limit: usize) -> usize {
        let high = if limit > 256 { self.byte() * 256 } else { 0 };
        (high + self.byte()) % limit
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }

    fn text(&mut self) -> String {
        self.one(&["", "a\n", "b\n", "c\n", "d\n"]).to_owned()
    }
}

fn digest(bytes: &[u8]) -> Digest {
    Digest(sha512(bytes))
}

fn medium_path(which: Digest) -> String {
    format!("media/sha512-{which:?}.wav")
}

fn state_path(which: Digest) -> String {
    format!("states/sha512-{which:?}")
}

/// A project as MUTOS has it: the manifest, and the texts as far as it has them.
#[derive(Clone)]
struct Project {
    manifest: Manifest,
    texts: Table<File, String>,
}

/// The file with a path, as a manifest names it.
fn file(path: &str) -> File {
    let zeros = "0".repeat(128);
    let text = format!("mutos project 1\n\nnext #1\nfile {path} sha512-{zeros}\n");
    let text = format!("{text}end sha512-{:?}\n", digest(text.as_bytes()));
    let manifest = Manifest::read(&text).expect("a manifest").file;
    manifest.files.entries()[0].0.clone()
}

impl Project {
    /// What is given to a save. Of a file that was missing MUTOS has no text.
    fn written(&self) -> Written {
        let texts = self.texts.entries().iter();
        let texts = texts.map(|(file, text)| (file.clone(), text.clone().into_bytes()));
        let files = self.manifest.files.entries().iter().map(|(file, _)| file);
        Written {
            manifest: self.manifest.clone(),
            texts: Table::of(texts.collect()).expect("different files"),
            missing: files.filter(|file| self.texts.get(file).is_none()).cloned().collect(),
        }
    }

    /// A project that comes of another one, of which some things stay, change, come and go.
    fn of(before: Option<&Self>, drawn: &mut Drawn<'_>) -> Self {
        let (mut files, mut texts) = (Vec::new(), Vec::new());
        for path in TEXTS {
            let file = file(path);
            let last = before.and_then(|before| {
                let digest = before.manifest.files.get(&file)?;
                Some((*digest, before.texts.get(&file)))
            });
            match (drawn.below(4), last) {
                // It stays, though MUTOS may have no text of it.
                (0 | 1, Some((digest, None))) => files.push((file, digest)),
                (0 | 1, Some((_, Some(text)))) => {
                    files.push((file.clone(), digest(text.as_bytes())));
                    texts.push((file, text.clone()));
                }
                (2, _) => {
                    let text = drawn.text();
                    files.push((file.clone(), digest(text.as_bytes())));
                    texts.push((file, text));
                }
                _ => {}
            }
        }
        let name = |text| Name::new(text).expect("a name");
        let medium = || Medium {
            kind: name("audio"),
            format: name("wav"),
            name: String::new(),
            sound: None,
        };
        let media = MEDIA.into_iter().filter(|_| drawn.below(2) == 0);
        let media: Vec<_> = media.map(|bytes| (digest(bytes), medium())).collect();
        let states = STATES.into_iter().filter(|_| drawn.below(2) == 0);
        let states: Vec<_> = states.map(|bytes| (digest(bytes), ())).collect();
        Self {
            manifest: Manifest {
                next: Id::FIRST,
                files: Table::of(files).expect("different files"),
                media: Table::of(media).expect("different media"),
                states: Table::of(states).expect("different states"),
                kept: Kept::default(),
            },
            texts: Table::of(texts).expect("different files"),
        }
    }
}

const MEDIA: [&[u8]; 2] = [b"m1", b"m2"];
const STATES: [&[u8]; 2] = [b"s1", b"s2"];

/// The manifest that a folder has by one of its names, if it is whole.
fn manifest_in(files: &Files, name: &str) -> Option<Manifest> {
    let text = str::from_utf8(files.get(name)?).ok()?;
    Some(Manifest::read(text).ok()?.file)
}

/// What a folder has of a text that a manifest tells of: what was saved, by its own name or beside it; or else what is there.
fn text_in<'f>(files: &'f Files, path: &str, wanted: Digest) -> (Option<&'f Vec<u8>>, bool) {
    let own = files.get(path);
    let new = files.get(&format!("{path}{NEW}"));
    let saved = [own, new].into_iter().flatten().find(|bytes| digest(bytes) == wanted);
    (saved.or(own), saved.is_some())
}

/// Whether a folder has a medium or a state, whole.
fn is_medium_in(files: &Files, path: &str, wanted: Digest) -> bool {
    files.get(path).is_some_and(|bytes| digest(bytes) == wanted)
}

/// What a folder is read as is what it has.
fn is_read(disk: &Disk) -> Option<Opened> {
    let files = disk.files();
    let [own, old] = MANIFESTS.map(|name| manifest_in(&files, name));
    let is_broken = own.is_none();
    let expected = own.or(old);
    let opened = match (open(&mut disk.clone()), expected) {
        (Ok(opened), Some(expected)) => {
            assert_eq!((&opened.manifest, opened.is_from_old), (&expected, is_broken));
            opened
        }
        (Err(Unopened::None), None) => {
            assert!(!files.contains_key(MANIFESTS[0]));
            return None;
        }
        (Err(Unopened::Manifest(_)), None) => {
            assert!(files.contains_key(MANIFESTS[0]));
            return None;
        }
        (read, _) => panic!("{read:?} of {files:?}"),
    };
    for (file, wanted) in opened.manifest.files.entries() {
        let (bytes, is_saved) = text_in(&files, &file.to_string(), *wanted);
        match opened.texts.get(file) {
            Some((read, state)) => {
                assert_eq!((Some(read), *state != State::Changed), (bytes, is_saved), "{file}");
            }
            None => assert!(bytes.is_none() && opened.missing.contains(file), "{file}"),
        }
    }
    Some(opened)
}

/// Whether what someone else has written is still there: all that is no file of MUTOS's own, and each text that is none of those
/// that a project had or has there, but for those that are given up.
fn is_kept(theirs: &mut Files, after: &Files, known: &[&Manifest], over: &[File]) {
    for (path, bytes) in &*theirs {
        let may_change = if TEXTS.contains(&path.as_str()) {
            let (file, own) = (file(path), digest(bytes));
            over.contains(&file) || known.iter().any(|manifest| manifest.files.get(&file) == Some(&own))
        } else {
            !OTHERS.contains(&path.as_str())
        };
        let is = after.get(path);
        assert!(may_change || is == Some(bytes), "{path} was {bytes:?}, is {is:?}");
    }
    theirs.retain(|path, bytes| after.get(path) == Some(bytes));
    let strange = after
        .keys()
        .find(|path| OTHERS.contains(&path.as_str()) && !theirs.contains_key(*path));
    assert_eq!(strange, None);
}

/// What a folder had: as it could be seen, and as it was certain to be on the medium.
type Before<'f> = [&'f Files; 2];

/// Whether whatever a manifest tells of is as whole as it was, or as it was to become with what was given for it.
fn is_as_whole(before: Before<'_>, last: Option<&Manifest>, after: &Files, now: &Manifest, given: &[Digest]) {
    for (file, wanted) in now.files.entries() {
        let path = file.to_string();
        let is_whole = |files: &Files| text_in(files, &path, *wanted).1;
        // What was missing or changed by someone else, and MUTOS has not changed, may be so still.
        let is_left =
            last.is_some_and(|last| last.files.get(file) == Some(wanted)) && !before.into_iter().all(is_whole);
        assert!(is_whole(after) || is_left, "{path} is lost");
    }
    let media = now.media.entries().iter().map(|(own, _)| (medium_path(*own), *own));
    let states = now.states.entries().iter().map(|(own, ())| (state_path(*own), *own));
    for (path, wanted) in media.chain(states) {
        let had = before.into_iter().all(|files| is_medium_in(files, &path, wanted));
        let is_new = given.contains(&wanted) && !before.into_iter().any(|files| files.contains_key(&path));
        assert!(!(had || is_new) || is_medium_in(after, &path, wanted), "{path} is lost");
    }
}

/// Someone else writes a file or takes one away, and that is on the medium at once.
fn someone_changes(disk: &mut Disk, theirs: &mut Files, drawn: &mut Drawn<'_>) {
    let path = match drawn.below(8) {
        0..3 => drawn.one(&TEXTS).to_owned(),
        3 => format!("{}{NEW}", drawn.one(&TEXTS)),
        4 => drawn.one(&OTHERS).to_owned(),
        5 => drawn
            .one(&["manifest.txt", "manifest.old.txt", "manifest.txt.mutos-new"])
            .to_owned(),
        6 => format!("{}{}", medium_path(digest(drawn.one(&MEDIA))), drawn.one(&["", NEW])),
        _ => format!("{}{}", state_path(digest(drawn.one(&STATES))), drawn.one(&["", NEW])),
    };
    let directory = path.rsplit_once('/').map_or("", |(directory, _)| directory);
    let files = disk.files();
    let bytes = match drawn.below(6) {
        0 => None,
        1 | 2 => Some(drawn.text().into_bytes()),
        3 => Some(vec![0xFF, 0]),
        // What another file has, such as the manifest before the last.
        4 => files.values().nth(drawn.below(files.len().max(1))).cloned(),
        _ => Some(Project::of(None, drawn).manifest.write().expect("memory").into_bytes()),
    };
    match bytes {
        Some(bytes) => {
            disk.make(directory).expect("no failure");
            disk.write(&path, &bytes).expect("no failure");
            theirs.insert(path.clone(), bytes);
        }
        None if files.contains_key(&path) => {
            disk.remove(&path).expect("no failure");
            theirs.remove(&path);
        }
        None => return,
    }
    // The names of all directories on the way are on the medium too, whoever has made them.
    for (at, _) in directory.match_indices('/').chain([(directory.len(), ""), (0, "")]) {
        disk.settle(&directory[..at]).expect("no failure");
    }
}

/// How often things have happened.
#[derive(Debug, Default)]
pub struct Counts {
    pub changes: usize,
    pub saved: usize,
    pub failed: usize,
    pub cut_short: usize,
    pub refused: usize,
    pub given_up: usize,
}

/// What MUTOS knows of the folder.
struct Session {
    project: Project,
    is_broken: bool,
}

impl Session {
    fn last(&self) -> Last<'_> {
        let own = &self.project.manifest;
        if self.is_broken {
            Last::Broken(own)
        } else {
            Last::Manifest(own)
        }
    }

    fn of(opened: &Opened) -> Self {
        // A file that is no text cannot be changed by MUTOS, and stays.
        let texts = opened.texts.entries().iter().filter_map(|(file, (bytes, _))| {
            let text = str::from_utf8(bytes).ok()?;
            Some((file.clone(), text.to_owned()))
        });
        Self {
            project: Project {
                manifest: opened.manifest.clone(),
                texts: Table::of(texts.collect()).expect("different files"),
            },
            is_broken: opened.is_from_old,
        }
    }
}

/// Reads and saves projects in a folder that someone else changes too, as the bytes have it.
pub fn saves(bytes: &[u8]) -> Counts {
    let mut drawn = Drawn(bytes);
    let mut disk = Disk::new();
    disk.is_other = drawn.below(2) == 0;
    let mut session = None::<Session>;
    let mut theirs = Files::new();
    let mut counts = Counts::default();
    for _ in 0..16 {
        if drawn.0.is_empty() {
            break;
        }
        match drawn.below(4) {
            0 | 1 => {
                someone_changes(&mut disk, &mut theirs, &mut drawn);
                counts.changes += 1;
            }
            2 => session = reads(&mut disk, &mut theirs, &mut drawn, &mut counts),
            _ => session = saves_once(&mut disk, session, &mut theirs, &mut drawn, &mut counts),
        }
        is_read(&disk);
    }
    counts
}

/// The power may fail while something is done, and what is left of it is what the disk has then.
fn may_be_cut_short(disk: &mut Disk, drawn: &mut Drawn<'_>, is_cut: bool) {
    let moments = disk.moments.take().unwrap_or_default();
    if is_cut && !moments.is_empty() {
        *disk = moments[drawn.below(moments.len())].after(|ways| drawn.below(ways));
    }
}

/// The manifest by which a folder is read, if there is one: that of the project, or else the one before it.
fn manifest_of(files: &Files) -> Option<Manifest> {
    MANIFESTS.iter().find_map(|name| manifest_in(files, name))
}

/// Whether the manifests are those that were there, or were certain to be on the medium.
fn has_the_manifests_of(after: &Files, before: Before<'_>) -> bool {
    MANIFESTS
        .iter()
        .all(|name| before.iter().any(|before| after.get(*name) == before.get(*name)))
}

/// Whether a project that is not saved is there as it was.
fn is_as_before(before: Before<'_>, last: Option<&Manifest>, after: &Files) {
    let own = after.get(MANIFESTS[0]);
    assert!(before.iter().any(|before| before.get(MANIFESTS[0]) == own));
    // Where the manifest is gone, and MUTOS knows it still, it does not go by the one before.
    let there = manifest_of(after).filter(|there| own.is_some() || last.is_none_or(|last| last == there));
    if let Some(there) = there {
        is_as_whole(before, Some(&there), after, &there, &[]);
    }
}

/// Someone opens the project, who goes on where the last save ended.
fn reads(disk: &mut Disk, theirs: &mut Files, drawn: &mut Drawn<'_>, counts: &mut Counts) -> Option<Session> {
    let opened = is_read(disk)?;
    let before = disk.files();
    let is_cut = drawn.below(3) == 0;
    // What the power may take with it is not certain: only what someone has waited for is.
    let certain = if is_cut {
        disk.after(|_| 0).files()
    } else {
        before.clone()
    };
    disk.moments = is_cut.then(Vec::new);
    disk.left = (drawn.below(4) == 0).then(|| drawn.below(20));
    let done = finish(disk, &opened.manifest, opened.old.as_ref());
    disk.left = None;
    counts.failed += usize::from(done.is_err());
    counts.cut_short += usize::from(is_cut);
    may_be_cut_short(disk, drawn, is_cut);
    let after = disk.files();
    let known: Vec<_> = [Some(&opened.manifest), opened.old.as_ref()]
        .into_iter()
        .flatten()
        .collect();
    is_kept(theirs, &after, &known, &[]);
    assert!(has_the_manifests_of(&after, [&before, &certain]));
    if let Some(there) = manifest_of(&after) {
        is_as_whole([&before, &certain], Some(&there), &after, &there, &[]);
    }
    is_read(disk).as_ref().map(Session::of)
}

fn saves_once(
    disk: &mut Disk,
    session: Option<Session>,
    theirs: &mut Files,
    drawn: &mut Drawn<'_>,
    counts: &mut Counts,
) -> Option<Session> {
    let now = Project::of(session.as_ref().map(|session| &session.project), drawn);
    let mut over: Vec<File> = Vec::new();
    loop {
        let before = disk.files();
        let last_known = session.as_ref().map(|session| &session.project.manifest);
        let last = session.as_ref().map_or(Last::Nothing, Session::last);
        let new = |own: &Digest| {
            last_known.is_none_or(|last| last.media.get(own).is_none() && last.states.get(own).is_none())
        };
        let others: Vec<(Digest, &[u8])> = MEDIA
            .into_iter()
            .chain(STATES)
            .map(|bytes| (digest(bytes), bytes))
            .filter(|(own, _)| now.manifest.media.get(own).is_some() || now.manifest.states.get(own).is_some())
            .filter(|(own, _)| new(own))
            .collect();
        let given: Vec<Digest> = others.iter().map(|(own, _)| *own).collect();
        let is_cut = drawn.below(3) == 0;
        let certain = if is_cut {
            disk.after(|_| 0).files()
        } else {
            before.clone()
        };
        disk.moments = is_cut.then(Vec::new);
        disk.left = (drawn.below(4) == 0).then(|| drawn.below(80));
        let result = save(disk, last, &now.written(), &others, &over);
        disk.left = None;
        // What it says holds as long as the power does.
        let at_the_end = disk.files();
        let is_now = manifest_in(&at_the_end, MANIFESTS[0]).as_ref() == Some(&now.manifest);
        match &result {
            Ok(Saved::Whole | Saved::Unfinished(Broken)) => assert!(is_now, "{result:?}"),
            Err(Unsaved::Another) => assert_eq!(at_the_end, before),
            Err(Unsaved::Changed(files)) => assert!(!files.is_empty() && files.iter().all(|file| !over.contains(file))),
            Err(Unsaved::Unfit(file)) => assert!(now.texts.get(file).is_none(), "{file}"),
            Err(Unsaved::Failed(Broken) | Unsaved::Unsure(Broken)) => {}
            // What is not given, is missing.
            Err(Unsaved::Medium(own)) => panic!("{own:?} is not asked for"),
        }
        may_be_cut_short(disk, drawn, is_cut);
        let after = disk.files();
        let old = manifest_in(&before, MANIFESTS[1]);
        let known: Vec<_> = [Some(&now.manifest), last_known, old.as_ref()]
            .into_iter()
            .flatten()
            .collect();
        is_kept(theirs, &after, &known, &over);
        // The manifest that was there may be the same as the new one, which is saved then only where that is told.
        let is_saved = if is_cut {
            let own = after.get(MANIFESTS[0]);
            manifest_in(&after, MANIFESTS[0]).as_ref() == Some(&now.manifest) && own != before.get(MANIFESTS[0])
        } else {
            matches!(result, Ok(_) | Err(Unsaved::Unsure(Broken)))
        };
        let before = [&before, &certain];
        if is_saved {
            is_as_whole(before, last_known, &after, &now.manifest, &given);
        } else {
            is_as_before(before, last_known, &after);
        }
        counts.cut_short += usize::from(is_cut);
        match result {
            // The user gives up what someone else has changed, reads it, or leaves all as it is.
            Err(Unsaved::Changed(files)) if !is_cut => {
                counts.refused += 1;
                match drawn.below(3) {
                    0 => {
                        counts.given_up += 1;
                        over.extend(files);
                    }
                    1 => return is_read(disk).as_ref().map(Session::of),
                    _ => return session,
                }
            }
            Err(Unsaved::Another | Unsaved::Unfit(_)) if !is_cut => {
                counts.refused += 1;
                return session;
            }
            Ok(Saved::Whole) if !is_cut => {
                counts.saved += 1;
                return Some(Session {
                    project: now,
                    is_broken: false,
                });
            }
            _ => {
                counts.failed += 1;
                return is_read(disk).as_ref().map(Session::of);
            }
        }
    }
}
