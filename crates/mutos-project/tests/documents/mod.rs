// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a whole project keeps, whatever its files hold and whatever is done to it, for the tests, which draw bytes, and for the
//! fuzz target, which is given any. A project that can be read comes to the same when it is written and read again, in the same
//! bytes, after any steps as well. Nothing of the files is lost that is not known, and where all steps have been undone, all
//! files are as they were.

#![allow(dead_code, reason = "the fuzz target and the tests take what they need")]

use std::fmt::Write as _;

use mutos_edit::{History, Project, Step};
use mutos_graph::{Digest, Table};
use mutos_hash::sha512;
use mutos_project::{Document, File, Manifest, Unread, Written};

#[path = "../properties/mod.rs"]
pub mod files;

use files::edits::graphs::kinds::TestKinds;
use files::edits::is_same;
pub use files::edits::{self, Hand};

/// The paths of the song's files, in the order in which `files::SONG` has them, behind that of its manifest.
const PATHS: [&str; 10] = [
    "meta.txt",
    "settings.txt",
    "graph.txt",
    "scales.txt",
    "canvas.txt",
    "timelines/1/guides.txt",
    "timelines/1/lanes/1.txt",
    "timelines/1/lanes/2.txt",
    "timelines/1/lanes/3.txt",
    "timelines/1/lanes/59.txt",
];

/// What a project is made of, before it is read: the lines of its manifest that tell of no file, and its files by their paths.
#[derive(Clone, Debug)]
pub struct Parts {
    pub manifest: String,
    pub texts: Vec<(String, Vec<u8>)>,
}

/// The song.
pub fn song() -> Parts {
    let [manifest, texts @ ..] = files::SONG;
    let texts = PATHS.iter().zip(texts);
    Parts {
        manifest: manifest.to_owned(),
        texts: texts.map(|(path, text)| ((*path).to_owned(), text.into())).collect(),
    }
}

impl Parts {
    /// The manifest, which tells of all the files, and these by their names; none where one of these is that of no file.
    pub fn sealed(&self) -> Option<(Manifest, Table<File, Vec<u8>>)> {
        let is_other = |line: &&str| !["file", "end"].contains(&line.split_whitespace().next().unwrap_or_default());
        let mut all = String::from("mutos project 1\n");
        for line in self.manifest.lines().skip(1).filter(is_other) {
            all.extend([line, "\n"]);
        }
        for (path, bytes) in &self.texts {
            _ = writeln!(all, "file {path} sha512-{:?}", Digest(sha512(bytes)));
        }
        let manifest = Manifest::read(&files::sealed(&all)).ok()?.file;
        let named = manifest
            .files
            .entries()
            .iter()
            .map(|(file, _)| (file.to_string(), file));
        let texts = named.map(|(path, file)| {
            let bytes = self.texts.iter().find(|(own, _)| *own == path);
            (file.clone(), bytes.map_or_default(|(_, bytes)| bytes.clone()))
        });
        let texts = Table::of(texts.collect()).expect("different files");
        Some((manifest, texts))
    }
}

/// The project of some files, if it can be read, and what is not understood of it. It comes back from what is written.
pub fn read(manifest: Manifest, texts: &Table<File, Vec<u8>>) -> Option<(Document, usize)> {
    let found = match Document::read(manifest, texts.clone()) {
        Ok(found) => found,
        Err(Unread::Wrong(wrong)) => {
            assert!(
                !wrong.is_empty() && wrong.iter().all(|(file, _)| texts.get(file).is_some()),
                "{wrong:?}"
            );
            return None;
        }
        Err(Unread::Number(_)) => return None,
        Err(Unread::Memory) => panic!("no memory for a few small files"),
    };
    let written = comes_back(&found.document, found.notices.len());
    for (file, bytes) in texts.entries() {
        let text = String::from_utf8_lossy(bytes);
        let after = written
            .texts
            .get(file)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        let after = after.unwrap_or_else(|| panic!("{file} is gone"));
        let kept = files::strangers(&after);
        for (line, times) in files::strangers(&text) {
            let is_there = kept.get(line).is_some_and(|kept| *kept >= times);
            assert!(is_there, "{line} is lost of {file}:\n{text}\nin\n{after}");
        }
    }
    Some((found.document, found.notices.len()))
}

/// Writes a project, reads that, and writes it once more.
pub fn comes_back(document: &Document, notices: usize) -> Written {
    let told = |written: &Written| -> String {
        let texts = written.texts.entries().iter();
        let texts = texts.map(|(file, bytes)| format!("--- {file}\n{}", String::from_utf8_lossy(bytes)));
        texts.collect()
    };
    let written = document.write().expect("memory for small files");
    let again = Document::read(written.manifest.clone(), written.texts.clone())
        .unwrap_or_else(|unread| panic!("{unread:?} of\n{}", told(&written)));
    assert_eq!(
        again.notices.len(),
        notices,
        "{:?} of\n{}",
        again.notices,
        told(&written)
    );
    if document.project.check(&TestKinds).is_ok() {
        assert!(
            is_same(&again.document.project, &document.project),
            "{:?}\nis not\n{:?}\n{}",
            again.document.project,
            document.project,
            told(&written)
        );
    }
    let twice = again.document.write().expect("memory for small files");
    assert!(twice == written, "{}\nis not\n{}", told(&twice), told(&written));
    written
}

/// How often something was done, and undone or made again.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub made: usize,
    pub refused: usize,
    pub undone: usize,
}

/// Does to a project what a hand does, and undoes all of it. Whatever it comes to, it comes back from its files.
pub fn work(document: &mut Document, notices: usize, hand: &mut Hand<'_>) -> Counts {
    let begun = document.write().expect("memory for small files");
    let (mut history, mut counts) = (History::default(), Counts::default());
    while let Some(which) = hand.next(8) {
        let is_done = match which {
            6 => history
                .undo(&mut document.project)
                .inspect(|_| counts.undone += 1)
                .is_some(),
            7 => history.redo(&mut document.project).is_some(),
            _ => {
                let (name, movement, edits) = (String::new(), None, hand.step(&document.project));
                let step = Step { name, edits, movement };
                let is_made = !step.edits.is_empty() && history.make(&mut document.project, step, &TestKinds).is_ok();
                counts.made += usize::from(is_made);
                counts.refused += usize::from(!is_made);
                is_made
            }
        };
        if is_done {
            let told = document.write().expect("memory for small files");
            let again = Document::read(told.manifest, told.texts).expect("a project");
            // What is not known of a thing that is gone, is gone with it.
            assert!(again.notices.len() <= notices);
            comes_back(document, again.notices.len());
        }
    }
    while history.undo(&mut document.project).is_some() {}
    // Numbers are not given again.
    let next = std::mem::replace(&mut document.project.next, begun.manifest.next);
    let ended = document.write().expect("memory for small files");
    assert!(ended == begun, "something is left of what was undone");
    document.project.next = next;
    counts
}

/// The property that the fuzz target holds. Of what stands between two bytes 0, the first tells what is done, and each other is
/// the path of a file, a line end and the file. Without any, they are those of the song.
pub fn projects(bytes: &[u8]) -> Option<Counts> {
    let mut all = bytes.split(|byte| *byte == 0);
    let done = all.next().unwrap_or_default();
    let mut parts = song();
    let texts = all.map(|part| {
        let end = part.iter().position(|byte| *byte == b'\n').unwrap_or(part.len());
        let path = String::from_utf8_lossy(&part[..end]).into_owned();
        (path, part.get(end + 1..).unwrap_or_default().to_vec())
    });
    let texts: Vec<(String, Vec<u8>)> = texts.collect();
    if !texts.is_empty() {
        let (manifests, texts): (Vec<_>, Vec<_>) = texts.into_iter().partition(|(path, _)| path == "manifest.txt");
        let manifest = manifests
            .first()
            .map_or("\nnext #1\n".into(), |(_, bytes)| String::from_utf8_lossy(bytes));
        parts = Parts {
            manifest: manifest.into_owned(),
            texts,
        };
    }
    let (manifest, texts) = parts.sealed()?;
    let (mut document, notices) = read(manifest, &texts)?;
    Some(work(&mut document, notices, &mut Hand::new(done)))
}

/// A new project with a lane of each sort.
pub fn begun() -> Document {
    let mut project = Project::default();
    project.apply(&mut edits::beginning(), &TestKinds).expect("a beginning");
    Document::new(project)
}
