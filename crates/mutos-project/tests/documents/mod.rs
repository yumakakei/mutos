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

use mutos_edit::{Edit, History, Project, Step};
use mutos_graph::{Digest, Table};
use mutos_hash::sha512;
use mutos_project::{Deed, Document, File, Heard, Manifest, Unread, Written};

#[path = "../properties/mod.rs"]
pub mod files;

use files::edits::graphs::kinds::TestKinds;
pub use files::edits::{self, Hand};
use files::edits::{by_looks, is_same};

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
    // What stands beside the known things keeps some of them from sounding as they are meant, and more is not lost by it.
    let (all, plain) = (document.rest(&TestKinds), document.project.rest(&TestKinds));
    match (all, plain) {
        (Ok(all), Ok(plain)) => {
            assert!(plain.silent.iter().all(|id| all.silent.contains(id)));
            assert!(all.silent.is_sorted_by(|a, b| a < b) && all.aside == plain.aside);
        }
        (all, plain) => assert_eq!(all.err(), plain.err()),
    }
    // The numbers of what has gone are still kept here, and no file tells of them any more.
    let (mut again, beyond) = (again, &document.project.beyond);
    let of_files = std::mem::replace(&mut again.document.project.beyond, beyond.clone());
    let mut of_files = of_files.entries().iter();
    assert!(of_files.all(|(id, ())| beyond.get(id).is_some()));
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
    // Of these, what stands beside that which is known.
    let beside = notices - files::unknowns(&document.project);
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
            assert!(again.notices.len() - files::unknowns(&document.project) <= beside);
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

/// A copy of a project, which is read from its files.
pub fn copy_of(document: &Document) -> Document {
    let Written { manifest, texts, .. } = document.write().expect("memory for small files");
    Document::read(manifest, texts).expect("a project").document
}

/// The edits of something that is done.
fn edits_of(deed: &Deed) -> &[Edit] {
    match deed {
        Deed::Made(step) => &step.edits,
        Deed::Undone(edits) | Deed::Redone(edits) => edits,
    }
}

/// Does to a project what a hand does, while a copy of it hears of that in lines and follows. After each of these things, both
/// have the same files, byte by byte. From time to time, the copy is a new one, which has no history.
pub fn follow(document: &mut Document, hand: &mut Hand<'_>) -> Counts {
    let mut copy = copy_of(document);
    let (mut history, mut its, mut counts) = (History::default(), History::default(), Counts::default());
    // How many copies there have been before this one.
    let mut old = 0;
    while let Some(which) = hand.next(10) {
        let (told, edits) = match which {
            9 => {
                (copy, its, old) = (copy_of(document), History::default(), old + 1);
                continue;
            }
            6 => {
                let told = document.told_undone(&history).expect("memory for some lines");
                let edits = format!("{:?}", history.undoing().map(Iterator::collect::<Vec<_>>));
                assert_eq!(history.undo(&mut document.project).is_some(), told.is_some());
                counts.undone += usize::from(told.is_some());
                (told, edits)
            }
            7 => {
                let told = document.told_redone(&history).expect("memory for some lines");
                let edits = format!("{:?}", history.redoing().map(Iterator::collect::<Vec<_>>));
                assert_eq!(history.redo(&mut document.project).is_some(), told.is_some());
                (told, edits)
            }
            _ => {
                // Some movements go on while a new copy is made. It knows their steps from there on, and not by the same names.
                let movement = [None, Some(old), Some(u64::MAX - old), Some(1 << 40)][which % 4];
                let is_across = if movement == Some(1 << 40) { "~" } else { "" };
                let name = format!("「{}」 \"b\"{is_across}", counts.made);
                let edits = hand.step(&document.project);
                let step = Step { name, edits, movement };
                let told = document.told(&step).expect("memory for some lines");
                let edits = format!("{:?}", Some(&step.edits));
                let is_made = history.make(&mut document.project, step, &TestKinds).is_ok();
                counts.made += usize::from(is_made);
                counts.refused += usize::from(!is_made);
                (is_made.then_some(told), edits)
            }
        };
        let Some(told) = told else { continue };
        let heard = Heard::read(&told).unwrap_or_else(|wrong| panic!("{wrong} of\n{told}"));
        if document.project.check(&TestKinds).is_ok() {
            assert_eq!(
                by_looks(&format!("{:?}", Some(edits_of(&heard.deed)))),
                by_looks(&edits),
                "{told}"
            );
        }
        heard
            .follow(&mut copy, &mut its)
            .unwrap_or_else(|refused| panic!("{refused:?} of\n{told}"));
        let (own, other) = (document.write(), copy.write());
        assert!(own.is_ok() && own == other, "the files differ after\n{told}");
        // What the copy can undo is what was done last, as far as it has heard of it.
        for (own, other) in [
            (history.next_to_undo(), its.next_to_undo()),
            (history.next_to_redo(), its.next_to_redo()),
        ] {
            let is_unknown = old > 0 && other.is_none_or(|other| other.ends_with('~'));
            assert!(is_unknown || own == other, "{own:?} is not {other:?} after\n{told}");
        }
    }
    // The copy goes back as far as it can, and forth again.
    let last = copy.write().expect("memory for small files");
    let undone = std::iter::from_fn(|| its.undo(&mut copy.project)).count();
    (0..undone).for_each(|_| assert!(its.redo(&mut copy.project).is_some()));
    assert!(
        copy.write() == Ok(last),
        "something is otherwise after all has been undone and made again"
    );
    counts
}

/// Lines that may tell of something that is done, or not. A project that follows them comes back from its files, and one that
/// does not is as it was.
pub fn hear(document: &mut Document, told: &str) -> bool {
    let Ok(heard) = Heard::read(told) else {
        return false;
    };
    let before = document.write().expect("memory for small files");
    let is_done = heard.follow(document, &mut History::default()).is_ok();
    let after = document.write().expect("memory for small files");
    assert!(is_done || after == before, "something is left of\n{told}");
    let Written { manifest, texts, .. } = after;
    let notices = Document::read(manifest, texts).expect("a project").notices.len();
    comes_back(document, notices);
    is_done
}

/// How the edits of each table are told, on the song, by the names of their kinds.
const EVERY_TABLE: [(&str, &str); 40] = [
    (
        "Nodes",
        "nodes\n-node #10\n+node #64 mixer\n+  row #65\n+  set level#65 -3.0\n",
    ),
    ("Nodes", "nodes of=#40\n-node #41\n+  node #64 gain\n"),
    ("NodeRows", "node-rows #8\n+  row #9\n+  row #64\n"),
    (
        "Settings",
        "settings #8\n+  set level -3.0\n-set level#9\n+  set shape curve:\n+    point 0.0 1.0\n",
    ),
    (
        "NodeGoesBy",
        "node-by #6\n+  by tempo #52\n-by metre\n+  by tuning none\n",
    ),
    ("NodeGoesBy", "node-by #41 of=#40\n+    by tempo @order\n"),
    ("Edges", "edges\n+edge #1.out #6.in\n-edge #7.in#8\n"),
    ("Edges", "edges of=#40\n+  edge #40.in #41.in\n-edge #40.out\n"),
    (
        "Definitions",
        "definitions\n-definition #40\n+definition #64\n+  input in audio stereo\n+  node #65 gain\n",
    ),
    ("Inputs", "inputs #40\n-input in\n+  input more notes\n"),
    ("Outputs", "outputs #40\n+  output more audio\n-output out\n"),
    (
        "Parameters",
        "parameters #40\n+  parameter more whole default=2\n-parameter order\n",
    ),
    ("Scales", "scales\n-scale #50\n+scale #64 name=\"a\"\n+  up 0.0 1\n"),
    (
        "Steps",
        "steps\n-steps #52\n+steps #64 level name=\"a\"\n+  value -3.0\n",
    ),
    ("Rows", "rows\n-row #53\n+row #64 #50 0,2,1\n"),
    ("Statements", "statements\n-statement #57\n+statement #64 #53 plus=2\n"),
    ("Guides", "guides\n-guide #54\n+tempo #64\n+  point 0 120.0\n"),
    ("GoesBy", "by\n-by tempo\n+by chord #64\n"),
    ("Order", "order\n+lanes #2 #1\n"),
    (
        "Lanes",
        "lanes\n-lane #2\n=lane #64\n+mutos lane 1\n+\n+lane #64 control level\n+point 0 -3.0\n",
    ),
    ("LaneName", "lane-name #1\n+lane name=\"a b\" icon=piano\n"),
    ("LaneGoesBy", "lane-by #1\n+by tempo #64\n-by tuning\n+by key none\n"),
    (
        "Layers",
        "layers #1\n-layer #11\n+layer #64\n+  note #65 0 1 C4 velocity=0.5\n",
    ),
    ("LayerChoices", "layer-choices #1\n+use 4 #20\n-use 16\n"),
    (
        "Notes",
        "notes #1 #11\n-note #12\n+  note #64 0 1/2 - key=snare velocity=0.5\n+    mark finger 3\n",
    ),
    (
        "LayerControls",
        "controls #1 #11\n+  control 0 bend\n+    point 0 0.5\n-control 0 change/64\n",
    ),
    (
        "LayerPoints",
        "control-points #1 #11 0 change/64\n-point 4\n+    point 5 1.0 line 0.0\n",
    ),
    (
        "LayerPoints",
        "control-points #1 #11 2 cutoff log/Hz\n+    point 5 800.0\n",
    ),
    ("Points", "points #2\n+point 1 800.0\n-point 16\n"),
    (
        "Clips",
        "clips #3\n-clip #35\n+clip #64 second 1/2 anchor=0 from=0 to=1 level=0.0\n",
    ),
    (
        "Frame",
        "frame #3 #30\n+clip #30 beat 8 anchor=0 from=0 to=12 level=-3.0 in=1/10,power\n",
    ),
    ("Takes", "takes #3 #30\n-take #31\n"),
    (
        "TakeChoices",
        "take-choices #3 #30\n+  use 3 #32 fade=1/50,power\n-use 5\n",
    ),
    (
        "ClipControls",
        "clip-controls #3 #30\n+  values #2\n+    point 0 1000.0\n-values #64\n",
    ),
    ("ClipPoints", "clip-points #3 #30 levels\n+    point 1 -1.0\n-point 2\n"),
    (
        "ClipPoints",
        "clip-points #3 #30 values #2\n-point 0\n+    point 1 1000.0\n",
    ),
    ("Marks", "marks #59\n-mark #60\n+mark #64 0 4 section \"A\"\n"),
    ("Names", "names\n+name #6 \"a \\\"b\\\"\"\n-name #8\n"),
    ("Places", "places\n+place #6 0.0 -1.5\n-place #7\n"),
    ("Project", "project\n+set rate 96000\n-set title\n"),
];

/// The same with some whose hashes are long.
pub fn examples() -> Vec<(&'static str, String)> {
    let own = "0a".repeat(64);
    let others = [
        (
            "Media",
            format!("media\n+medium sha512-{own} audio/wav name=\"a.wav\" channels=2 frames=10 rate=48000\n-medium sha512-{}\n", "b0".repeat(64)),
        ),
        ("States", format!("states\n+state sha512-{own}\n-state sha512-{}\n", "b0".repeat(64))),
        (
            "Work",
            "work\n+title \"a\" lang=en x-by=1\n+  x-more 1\n+author \"b\" role=\"composer\"\n+created 1999-12-31T23:59:59Z\n"
                .to_owned(),
        ),
    ];
    let all = EVERY_TABLE.into_iter().map(|(kind, told)| (kind, told.to_owned()));
    all.chain(others).collect()
}

/// The property that the fuzz target `deeds` holds. Of what stands before the first byte 0, the first byte tells to which project
/// something is done, and the others what is done, while a copy follows. What stands behind it, are lines that tell of more.
pub fn deeds(bytes: &[u8]) -> bool {
    let (done, told) = match bytes.iter().position(|byte| *byte == 0) {
        Some(at) => (&bytes[..at], &bytes[at + 1..]),
        None => (bytes, &[][..]),
    };
    let (which, done) = done.split_first().map_or((0, done), |(first, rest)| (*first, rest));
    let mut document = if which % 2 == 0 {
        let (manifest, texts) = song().sealed().expect("a manifest");
        Document::read(manifest, texts).expect("a project").document
    } else {
        begun()
    };
    follow(&mut document, &mut Hand::new(done));
    told.is_empty() || hear(&mut document, &String::from_utf8_lossy(told))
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
