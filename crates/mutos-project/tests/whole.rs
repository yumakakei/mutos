// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A whole project, read from its files and written into them: a song, whatever is done to it, what a later version puts into it,
//! and files that are wrong, missing or of a kind that this version does not know. And the property that the fuzz target
//! `projects` holds (`documents::projects`), on the target's seeds and on the inputs that once failed.

use std::path::Path;

use mutos_edit::{Changes, Edit, Entry, History, Step};
use mutos_graph::{Digest, Id, Name, Table};
use mutos_hash::sha512;
use mutos_project::folder::{Folder as _, Last, Opened, Saved, State, open, save};
use mutos_project::{Document, Fault, File, Manifest, Unread, Written, Wrong};
use mutos_timeline::{Content, Medium, Sound};

mod disk;
mod documents;

use disk::Disk;
use documents::edits::graphs::kinds::TestKinds;
use documents::{Hand, Parts, files, song};

/// SplitMix64, by which the bytes are drawn.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn below(state: &mut u64, limit: usize) -> usize {
    let limit = u64::try_from(limit).expect("a small number");
    usize::try_from(next(state) % limit).expect("a small number")
}

fn bytes(state: &mut u64, most: usize) -> Vec<u8> {
    let words = below(state, most);
    (0..words).flat_map(|_| next(state).to_le_bytes()).collect()
}

#[test]
fn a_song_comes_back_from_all_its_files() {
    let parts = song();
    let (manifest, texts) = parts.sealed().expect("a manifest");
    // The manifest of the song tells of just these files.
    let (document, _) = documents::read(manifest, &texts).expect("a project");
    let written = document.write().expect("memory for small files");
    assert_eq!(written.manifest.write().as_deref(), Ok(files::SONG[0]));
    assert_eq!(written.texts, texts);
}

#[test]
fn whatever_is_done_comes_back_from_the_files() {
    let mut state = std::env::var("STATE").map_or(1, |state| state.parse().expect("a number"));
    let mut counts = documents::Counts::default();
    for round in 0..240 {
        let bytes = bytes(&mut state, 60);
        let (mut document, mut notices) = (documents::begun(), 0);
        if round % 2 == 0 {
            let (manifest, texts) = song().sealed().expect("a manifest");
            (document, notices) = documents::read(manifest, &texts).expect("a project");
        }
        let more = documents::work(&mut document, notices, &mut Hand::new(&bytes));
        counts.made += more.made;
        counts.refused += more.refused;
        counts.undone += more.undone;
    }
    println!("{counts:?}");
    assert!(
        counts.made > 1_000 && counts.refused > 100 && counts.undone > 200,
        "{counts:?}"
    );
}

#[test]
fn what_a_later_version_puts_in_stays_whatever_is_done() {
    let mut state = 2;
    for _ in 0..120 {
        let mut parts = song();
        let (mut put, mut told) = (Vec::new(), 0);
        for (path, text) in &mut parts.texts {
            // The lines of the work keep what stands with them.
            if path == "meta.txt" {
                continue;
            }
            let plain = String::from_utf8(text.clone()).expect("a text");
            let (later, pieces, more, _) = files::with_later_things(&plain, &mut |limit| below(&mut state, limit));
            (*text, told) = (later.into_bytes(), told + more);
            put.push((path.clone(), pieces));
        }
        let (manifest, texts) = parts.sealed().expect("a manifest");
        let (mut document, notices) = documents::read(manifest, &texts).expect("a project");
        // The plugin of the song has attributes already that this version does not know.
        assert_eq!(notices, told + 1);
        let written = document.write().expect("memory for small files");
        for (path, pieces) in put {
            let own = written
                .texts
                .entries()
                .iter()
                .find(|(file, _)| file.to_string() == path);
            let own = String::from_utf8(own.expect("the file").1.clone()).expect("a text");
            for piece in pieces {
                assert!(own.contains(&piece), "{piece} is lost of {path}:\n{own}");
            }
        }
        _ = documents::work(&mut document, notices, &mut Hand::new(&bytes(&mut state, 30)));
    }
}

fn id(number: u64) -> Id {
    Id::new(number).expect("a number")
}

/// The song with something else in some of its files, and with some that it does not have.
fn song_with(changes: &[(&str, &[u8])]) -> Parts {
    let mut parts = song();
    for (path, bytes) in changes {
        parts.texts.retain(|(own, _)| own != path);
        parts.texts.push(((*path).to_owned(), bytes.to_vec()));
    }
    parts
}

fn text<'a>(texts: &'a Table<File, Vec<u8>>, path: &str) -> Option<&'a [u8]> {
    let file = texts.entries().iter().find(|(file, _)| file.to_string() == path);
    file.map(|(_, bytes)| bytes.as_slice())
}

fn digest(manifest: &Manifest, path: &str) -> Option<Digest> {
    let file = manifest
        .files
        .entries()
        .iter()
        .find(|(file, _)| file.to_string() == path);
    file.map(|(_, digest)| *digest)
}

fn written(document: &Document) -> Written {
    document.write().expect("memory for small files")
}

/// Makes a step of these edits, and undoes it, where the files are what `then` looks at in between, and as before in the end.
fn for_a_while(document: &mut Document, edits: Vec<Edit>, then: impl FnOnce(&Written)) {
    let (before, mut history) = (written(document), History::default());
    let (name, movement) = (String::new(), None);
    let made = history.make(&mut document.project, Step { name, edits, movement }, &TestKinds);
    assert!(made.is_ok(), "{made:?}");
    then(&written(document));
    assert!(history.undo(&mut document.project).is_some());
    assert_eq!(written(document), before);
}

#[test]
fn files_that_are_not_understood_stay_as_they_are() {
    let canvas = files::SONG[5].replace("lanes #59 ", "lanes #59 #60 ");
    let others: [(&str, &[u8]); 4] = [
        (
            "timelines/1/lanes/60.txt",
            b"mutos lane 1\n\n//  of a later version\nlane #60 shapes name=\"a\"\nshape #61  1 2\n",
        ),
        (
            "timelines/2/guides.txt",
            b"mutos guides 1\ntempo #62\n  point 0  120.0\n",
        ),
        ("timelines/2/lanes/63.txt", b"mutos lane 7\n"),
        ("x-notes/today.txt", b"\xFF no text"),
    ];
    let mut parts = song_with(&others);
    let own = parts.texts.iter_mut().find(|(path, _)| path == "canvas.txt");
    own.expect("the canvas").1 = canvas.into_bytes();
    let (manifest, texts) = parts.sealed().expect("a manifest");
    let (mut document, notices) = documents::read(manifest.clone(), &texts).expect("a project");
    // The attributes of the plugin, and the lane.
    assert_eq!(notices, 2);
    let mut unknown: Vec<u64> = document.unknown().map(Id::get).collect();
    unknown.sort_unstable();
    assert_eq!(unknown, [60, 63]);
    let all = written(&document);
    assert_eq!((&all.manifest, &all.texts), (&manifest, &texts));
    // The lane goes with its place among the others, and comes back with it. The other files stay.
    let order = document.project.timeline.order.iter().copied();
    let order = Edit::Order(order.filter(|lane| *lane != id(60)).collect());
    for_a_while(&mut document, vec![order], |without| {
        for (path, bytes) in others {
            let is_there = path != "timelines/1/lanes/60.txt";
            assert_eq!(text(&without.texts, path), is_there.then_some(bytes), "{path}");
            assert_eq!(
                digest(&without.manifest, path),
                is_there.then(|| Digest(sha512(bytes))),
                "{path}"
            );
        }
    });
}

#[test]
fn the_first_timeline_is_the_one_that_is_read() {
    // A later version may have several, and have deleted the first.
    let mut parts = song();
    for (path, _) in &mut parts.texts {
        *path = path.replace("timelines/1/", "timelines/3/");
    }
    let guides = ("timelines/12/guides.txt".to_owned(), b"mutos guides 2\n".to_vec());
    parts.texts.push(guides);
    let (manifest, texts) = parts.sealed().expect("a manifest");
    let (document, _) = documents::read(manifest, &texts).expect("a project");
    assert_eq!(document.project.timeline.lanes.len(), 4);
    assert_eq!(written(&document).texts, texts);
}

#[test]
fn a_file_that_is_missing_stays_so() {
    let (manifest, texts) = song().sealed().expect("a manifest");
    let without = |paths: &[&str]| {
        let there = texts
            .entries()
            .iter()
            .filter(|(file, _)| !paths.contains(&file.to_string().as_str()));
        let there = Table::of(there.cloned().collect()).expect("different files");
        Document::read(manifest.clone(), there).expect("a project").document
    };
    let lane = "timelines/1/lanes/2.txt";
    let mut document = without(&[lane]);
    let all = written(&document);
    assert_eq!(
        (digest(&all.manifest, lane), text(&all.texts, lane)),
        (digest(&manifest, lane), None)
    );
    assert_eq!(all.manifest, manifest);
    // It is gone where the user takes away what tells of it: its node, and its place among the others.
    let lanes: Vec<Id> = document.project.timeline.order.clone();
    let order = || Edit::Order(lanes.iter().copied().filter(|lane| *lane != id(2)).collect());
    let node = || Edit::Nodes(None, Changes::one(id(2), None));
    for_a_while(&mut document, vec![node()], |then| {
        assert!(digest(&then.manifest, lane).is_some());
    });
    for_a_while(&mut document, vec![order()], |then| {
        assert!(digest(&then.manifest, lane).is_some());
    });
    for_a_while(&mut document, vec![node(), order()], |then| {
        assert_eq!(digest(&then.manifest, lane), None);
    });
    // What every project has is written anew, with nothing in it but what the others tell.
    let fixed = [
        "canvas.txt",
        "scales.txt",
        "graph.txt",
        "settings.txt",
        "meta.txt",
        "timelines/1/guides.txt",
    ];
    let document = without(&fixed);
    let all = written(&document);
    for path in fixed {
        let own = text(&all.texts, path).expect("a file");
        assert_eq!(own.split(|byte| *byte == b'\n').count(), 3, "{path}");
        assert_eq!(digest(&all.manifest, path), Some(Digest(sha512(own))), "{path}");
    }
    // A lane of which nothing tells is not taken for one that the user has taken away.
    let document = without(&["canvas.txt", "graph.txt", lane]);
    assert!(digest(&written(&document).manifest, lane).is_some());
}

/// The project in a folder, as it is read there.
fn in_folder(disk: &Disk) -> (Document, Opened) {
    let mut opened = open(&mut disk.clone()).expect("a project");
    let texts = std::mem::take(&mut opened.texts).into_entries();
    opened.texts = Table::of(texts.clone()).expect("different files");
    let texts = texts.into_iter().map(|(file, (bytes, _))| (file, bytes)).collect();
    let texts = Table::of(texts).expect("different files");
    let found = Document::read(opened.manifest.clone(), texts).expect("a project");
    (found.document, opened)
}

/// The whole way into a folder and back. The file of a lane is missing there. The user takes the lane away, and thinks better of
/// it, and in the end the file is found again.
#[test]
fn a_project_goes_into_a_folder_and_comes_back() {
    let (manifest, texts) = song().sealed().expect("a manifest");
    let mut disk = Disk::new();
    let missing = vec![];
    let song = Written {
        manifest,
        texts,
        missing,
    };
    assert_eq!(save(&mut disk, Last::Nothing, &song, &[], &[]), Ok(Saved::Whole));
    let lane = "timelines/1/lanes/2.txt";
    disk.remove(lane).expect("no failure");
    let (mut document, opened) = in_folder(&disk);
    assert_eq!((opened.missing.len(), opened.notices.len()), (1, 0));
    let (mut last, mut history) = (opened.manifest, History::default());
    let mut save = |document: &Document, has_lane| {
        let now = written(document);
        assert_eq!(digest(&now.manifest, lane).is_some(), has_lane);
        assert_eq!(save(&mut disk, Last::Manifest(&last), &now, &[], &[]), Ok(Saved::Whole));
        let (mut again, opened) = in_folder(&disk);
        // What is told of the lane is unknown there, and once nothing tells of it, no one knows its number any more.
        let beyond = document.project.beyond.clone();
        assert_eq!(again.project.beyond.len(), usize::from(has_lane));
        again.project.beyond = beyond;
        assert_eq!(
            (&again.project, opened.missing.len()),
            (&document.project, usize::from(has_lane))
        );
        last = now.manifest;
    };
    save(&document, true);
    let order = document.project.timeline.order.iter().copied();
    let edits = vec![
        Edit::Order(order.filter(|lane| *lane != id(2)).collect()),
        Edit::Nodes(None, Changes::one(id(2), None)),
    ];
    let (name, movement) = (String::new(), None);
    let made = history.make(&mut document.project, Step { name, edits, movement }, &TestKinds);
    assert!(made.is_ok(), "{made:?}");
    save(&document, false);
    history.undo(&mut document.project).expect("a step");
    save(&document, true);
    disk.write(lane, files::SONG[8].as_bytes()).expect("no failure");
    let (document, opened) = in_folder(&disk);
    assert_eq!((written(&document).texts, opened.missing.len()), (song.texts, 0));
    let state = |(_, (_, state)): &(File, (Vec<u8>, State))| *state == State::Saved;
    assert!(opened.texts.entries().iter().all(state));
    // What a later version has put into the manifest is told as well.
    let later = files::sealed(&files::SONG[0].replacen("next ", "!later 1\nnext ", 1));
    disk.write("manifest.txt", later.as_bytes()).expect("no failure");
    let notices = in_folder(&disk).1.notices;
    assert_eq!(notices.iter().map(|notice| notice.is_vital).collect::<Vec<_>>(), [true]);
}

#[test]
fn all_files_that_are_wrong_are_told_at_once() {
    let graph = b"mutos graph 1\nnode #1 lane\nedge #1.out #1.in\nedge #1.out #1.in\n";
    let lane = files::SONG[7].as_bytes();
    let parts = song_with(&[
        ("graph.txt", graph),
        ("settings.txt", b"mutos settings 1\n\nset a \"\xE3\x81\"\n"),
        ("timelines/1/lanes/3.txt", lane),
    ]);
    let (manifest, texts) = parts.sealed().expect("a manifest");
    let line_of_the_lane = 1 + files::SONG[7]
        .lines()
        .position(|line| line.starts_with("lane "))
        .expect("a lane");
    let Err(Unread::Wrong(wrong)) = Document::read(manifest, texts) else {
        panic!("a project though some files are wrong");
    };
    let told: Vec<_> = wrong.iter().map(|(file, wrong)| (file.to_string(), *wrong)).collect();
    let expected = [
        ("graph.txt", 4, Fault::Twice),
        ("settings.txt", 3, Fault::Text),
        ("timelines/1/lanes/3.txt", line_of_the_lane, Fault::Lane),
    ];
    assert_eq!(
        told,
        expected.map(|(path, line, what)| (path.to_owned(), Wrong { line, what }))
    );
}

/// Someone has written a whole number where the lane has frequencies, which another file tells. It is right there, and stays so.
#[test]
fn a_whole_number_among_the_values_of_a_clip_stands_for_one_of_its_lane() {
    let path = "timelines/1/lanes/3.txt";
    let own = files::SONG[9];
    let at = own.find("values #2").expect("values for the lane 2");
    let (before, values) = own.split_at(at);
    let by_hand = format!("{before}{}", values.replacen(".0", "", 1));
    let wrong = format!("{before}{}", values.replacen("2000.0", "-2000", 1));
    for (lane, is_right) in [(own, true), (&by_hand, true), (&wrong, false)] {
        let (manifest, texts) = song_with(&[(path, lane.as_bytes())]).sealed().expect("a manifest");
        let document = Document::read(manifest, texts).expect("a project").document;
        assert_eq!(document.project.timeline.check().is_ok(), is_right, "{lane}");
        let texts = document.write().expect("memory").texts;
        let mut written = texts.entries().iter().filter(|(file, _)| file.to_string() == path);
        let written = written
            .next()
            .map(|(_, text)| String::from_utf8_lossy(text).into_owned());
        assert_eq!(written.as_deref(), Some(lane));
    }
    assert_ne!(by_hand, own);
}

#[test]
fn what_has_no_number_gets_one_that_nothing_has() {
    let lane = b"mutos lane 1\nlane #3 notes\nlayer\n  note 0 1 C4\n  note #7 1 1 D4\n";
    let next = |changes: &[(&str, &[u8])]| {
        let (manifest, texts) = song_with(changes).sealed().expect("a manifest");
        Document::read(manifest, texts).map(|found| found.document)
    };
    let document = next(&[("timelines/1/lanes/3.txt", lane)]).expect("a project");
    let Some(Content::Notes(notes)) = document.project.timeline.lanes.get(&id(3)).map(|lane| &lane.content) else {
        panic!("a lane of notes");
    };
    let (layer, notes) = &notes.layers.entries()[0];
    let notes: Vec<Id> = notes.notes.entries().iter().map(|(id, _)| *id).collect();
    assert_eq!(
        (*layer, notes, document.project.next),
        (id(64), vec![id(7), id(65)], id(66))
    );
    // Above whatever stands anywhere in the files, where a number is given. Where none is, that alone counts which is the
    // number of something.
    let remark: &[u8] = b"mutos settings 1\n// see #1000\n";
    let both = [("settings.txt", remark), ("timelines/1/lanes/3.txt", lane.as_slice())];
    assert_eq!(next(&both).expect("a project").project.next, id(1003));
    assert_eq!(next(&both[..1]).expect("a project").project.next, id(64));
    let more = ("meta.txt", b"mutos meta 1\nx-of #200 1\n".as_slice());
    assert_eq!(next(&[more]).expect("a project").project.next, id(201));
    let place = ("canvas.txt", b"mutos canvas 1\nplace #300 0 0\n".as_slice());
    assert_eq!(next(&[place]).expect("a project").project.next, id(64));
    let node = ("graph.txt", b"mutos graph 1\nnode #300 gain\n".as_slice());
    assert_eq!(next(&[node]).expect("a project").project.next, id(301));
    // Behind the last number of all there is none.
    for last in ["node #18446744073709551615 gain", "x-of #18446744073709551615"] {
        let graph = format!("mutos graph 1\n{last}\n");
        let read = next(&[("graph.txt", graph.as_bytes())]);
        assert_eq!(read.map(|_| ()), Err(Unread::Number(id(u64::MAX))), "{last}");
    }
}

/// No step leaves any of this, but whoever makes a project in another way might.
#[test]
fn nothing_is_written_that_would_not_be_read() {
    let name = |text| Name::new(text).expect("a name");
    let entry = |kind, more: &str, below: &str| Entry {
        more: more.to_owned(),
        below: below.to_owned(),
        ..Entry::new(name(kind), "a".to_owned())
    };
    let mut document = documents::begun();
    let project = &mut document.project;
    let kept = entry("title", "x-a=1 !b=\"c d\"", "x-b 1\n  title \"c\"\n");
    let others = [
        entry("title", "role=\"b\"", ""),
        entry("title", "x-a=\"", ""),
        entry("title", "b", ""),
        entry("title", "x-a=1  x-b=1", ""),
        entry("title", "x-a=1\ncreated 1999-12-31T23:59:59Z", ""),
        entry("title", "", "title \"b\"\n"),
        entry("title", "x-a=1", "x-b\r\n"),
        entry("title", "", "x-b"),
    ];
    let count = others.len();
    project.work.entries.push(kept.clone());
    project.work.entries.extend(others);
    project.work.entries.push(entry("created", "", ""));
    let sound = Sound {
        channels: 1,
        frames: 1,
        rate: 0.into(),
    };
    let medium = Medium {
        kind: name("audio"),
        format: name("wav"),
        name: String::new(),
        sound: Some(sound),
    };
    project.media.insert(Digest([1; 64]), medium).expect("memory");
    for (number, called) in [(1, ""), (2, "b"), (999, "c")] {
        project.names.insert(id(number), called.to_owned()).expect("memory");
    }
    let Written { manifest, texts, .. } = written(&document);
    let found = Document::read(manifest, texts).expect("a project");
    // Of the attribute that is vital to the first entry, and of nothing else.
    assert_eq!(found.notices.len(), 1, "{:?}", found.notices);
    let read = found.document.project;
    let mut plain = vec![kept];
    plain.extend(std::iter::repeat_n(entry("title", "", ""), count));
    assert_eq!(read.work.entries, plain);
    assert_eq!(read.media.entries()[0].1.sound, None);
    assert_eq!(read.names.entries(), [(id(2), "b".to_owned())]);
}

#[test]
fn the_seeds_and_the_inputs_that_once_failed_hold_it_too() {
    for kind in ["seeds", "regressions"] {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/projects"));
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries {
            let entry = entry.expect("a directory entry");
            let done = documents::projects(&std::fs::read(entry.path()).expect("an input"));
            // Each seed is a project, but for the one that shall be none.
            let is_wrong = entry.file_name() == "a-file-that-is-wrong";
            assert!(
                kind != "seeds" || done.is_none() == is_wrong,
                "{}",
                entry.path().display()
            );
        }
    }
}
