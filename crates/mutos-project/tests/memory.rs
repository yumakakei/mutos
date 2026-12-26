// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Wherever memory runs out while a file is read or written, that is told, and nothing else is made of it: the files of a
//! song, as they are and with anything changed in them, and the folder in which they are saved.

use std::collections::{BTreeMap, TryReserveError};
use std::fmt::{self, Debug};

use mutos_edit::{History, Refused};
use mutos_graph::{Digest, Id, Name, Table};
use mutos_hash::sha512;
use mutos_project::folder::{Folder, Last, Opened, Saved, State, Unopened, Unsaved, finish, open, save};
use mutos_project::{
    CanvasFile, Deed, Document, Fault, File, GraphFile, GuidesFile, Kept, LIBRARY, LaneFile, Manifest, MetaFile,
    Numbering, Read, ScalesFile, SettingsFile, Unread, Written, Wrong,
};
use mutos_timeline::Medium;

mod documents;
#[path = "../../mutos-graph/tests/scarce/mod.rs"]
mod scarce;

use documents::Parts;
use documents::files::{self as properties, SONG};
use scarce::{whatever_is_refused, with_all};

/// Whether a text is a file of a form, and whatever is refused while it is read and written.
fn is_one<T: PartialEq + Debug>(
    text: &str,
    read: impl Fn(&str) -> Result<Read<T>, Wrong>,
    write: impl Fn(&T) -> Result<String, fmt::Error>,
) -> bool {
    let read = whatever_is_refused(text, || match read(text) {
        Err(Wrong {
            what: Fault::Memory, ..
        }) => None,
        read => Some(read),
    });
    let is_one = read.is_ok();
    if let Ok(Read { file, .. }) = read {
        whatever_is_refused(text, || write(&file).ok());
    }
    is_one
}

fn is_file(text: &str) -> bool {
    let numbers = Numbering::after(Id::FIRST, [text]);
    is_one(
        text,
        |text| GraphFile::read_with(text, &mut numbers.clone()),
        GraphFile::write,
    ) || is_one(
        text,
        |text| LaneFile::read_with(text, &mut numbers.clone()),
        LaneFile::write,
    ) || is_one(
        text,
        |text| GuidesFile::read_with(text, &mut numbers.clone()),
        GuidesFile::write,
    ) || is_one(
        text,
        |text| ScalesFile::read_with(text, &mut numbers.clone()),
        ScalesFile::write,
    ) || is_one(text, CanvasFile::read, CanvasFile::write)
        || is_one(text, SettingsFile::read, SettingsFile::write)
        || is_one(text, MetaFile::read, MetaFile::write)
        || is_one(text, Manifest::read, Manifest::write)
}

#[test]
fn a_song_is_read_and_written_with_any_memory() {
    assert!(SONG.into_iter().all(is_file));
    assert!(is_file(include_str!("data/song/manifest.txt")));
}

#[test]
fn the_library_is_read_with_any_memory() {
    // The melakartas are made by a rule, and the least of the files stands for all.
    for name in ["Melakartas", "Modes of Jewish music"] {
        let group = LIBRARY.iter().find(|group| group.name == name).expect("a group");
        whatever_is_refused(name, || match group.scales() {
            Err(Wrong {
                what: Fault::Memory, ..
            }) => None,
            scales => Some(scales.expect("scales")),
        });
    }
}

#[test]
fn whatever_is_changed_in_a_song_is_too() {
    let mut state = 9;
    let files = SONG.iter().cycle().take(400).filter(|text| {
        let bytes = scarce::drawn(&mut state, 16);
        let mut pairs = bytes.as_chunks().0.iter().map(|pair| u16::from_le_bytes(*pair).into());
        is_file(&properties::changed(text, &mut |limit| {
            pairs.next().unwrap_or(0) % limit
        }))
    });
    // Enough of them are still files.
    assert!(files.count() > 100);
}

/// The files of a small project, in which there is something of all that is looked at when they are put together.
const SMALL: [(&str, &[u8]); 11] = [
    (
        "graph.txt",
        b"mutos graph 1\n\n// a remark\n\nnode #1 lane name=\"a\"\nnode #2 lane x-a=1\nnode #3 lane\nnode #4 gain\n  row\n",
    ),
    ("scales.txt", b"mutos scales 1\nscale\n  up 0.0\n"),
    ("canvas.txt", b"mutos canvas 1\nlanes #1 #2 #3\nplace #4 0.0 1.0\n"),
    ("settings.txt", b"mutos settings 1\nset rate 48000\n"),
    ("meta.txt", b"mutos meta 1\ntitle \"a\" x-of=1\n  x-in #90\n"),
    ("timelines/1/guides.txt", b"mutos guides 1\ntempo\n  point 0 120.0\n"),
    ("timelines/1/lanes/1.txt", b"mutos lane 1\nlane #1 control level\npoint 0 -3\n"),
    (
        "timelines/1/lanes/2.txt",
        b"mutos lane 1\nlane #2 audio mono\nclip #5 beat 0 to=1\n  values #1\n    point 0 -6\n",
    ),
    ("timelines/1/lanes/3.txt", b"mutos lane 1\nlane #3 shapes\n"),
    ("timelines/2/guides.txt", b"mutos guides 1\n"),
    ("x-notes.txt", b"\xFF"),
];

/// That project with other files in the place of some.
fn small(changes: &[(&str, &[u8])]) -> (Manifest, Table<File, Vec<u8>>) {
    let texts = SMALL.iter().map(|(path, bytes)| {
        let change = changes.iter().find(|(own, _)| own == path);
        let bytes = change.map_or(*bytes, |(_, bytes)| *bytes);
        ((*path).to_owned(), bytes.to_vec())
    });
    let missing = "timelines/1/lanes/7.txt";
    let texts = texts.chain([(missing.to_owned(), Vec::new())]);
    let manifest = "mutos project 1\nnext #6\nx-more\n".to_owned();
    let texts = texts.collect();
    let (manifest, texts) = Parts { manifest, texts }.sealed().expect("a manifest");
    let there = texts.entries().iter().filter(|(file, _)| file.to_string() != missing);
    let texts = Table::of(there.cloned().collect()).expect("different files");
    (manifest, texts)
}

#[test]
fn a_whole_project_is_read_and_written_with_any_memory() {
    let read = |changes: &[(&str, &[u8])]| {
        let parts = small(changes);
        whatever_is_refused(&format!("{changes:?}"), || {
            let (manifest, texts) = with_all(|| parts.clone());
            match Document::read(manifest, texts) {
                Err(Unread::Memory) => None,
                read => Some(read),
            }
        })
    };
    let found = read(&[]).expect("a project");
    // Two things without a number, and one that this version does not know.
    assert_eq!((found.document.project.next.get(), found.notices.len()), (94, 1));
    whatever_is_refused("a small project", || found.document.write().ok());
    let wrong = read(&[("graph.txt", b"mutos graph 2\n"), ("meta.txt", b"\xFF")]);
    assert!(matches!(wrong, Err(Unread::Wrong(wrong)) if wrong.len() == 2));
}

/// The examples tell of things of another project. What does not fit to this one is refused, and that is told as well.
#[test]
fn what_is_done_is_told_heard_and_followed_with_any_memory() {
    let parts = small(&[]);
    let begun = || {
        with_all(|| {
            let (manifest, texts) = parts.clone();
            Document::read(manifest, texts).expect("a project").document
        })
    };
    let before = begun().write().expect("memory");
    let mut done = 0;
    for (kind, told) in documents::examples() {
        let made = format!("made \"a\" movement=1\n{told}");
        let undone = format!("undone\n{told}");
        let hear = |document: &mut Document, told: &str| match document.hear(told) {
            Err(Wrong {
                what: Fault::Memory, ..
            }) => None,
            heard => Some(heard.unwrap_or_else(|wrong| panic!("{wrong} of\n{told}"))),
        };
        let heard = whatever_is_refused(&made, || hear(&mut begun(), &made));
        let Deed::Made(step) = heard else { panic!("a step") };
        let document = begun();
        assert_eq!(whatever_is_refused(kind, || document.told(&step).ok()), made);
        for told in [&made, &undone] {
            let (is_done, _) = whatever_is_refused(told, || {
                let (mut document, mut history) = (begun(), History::default());
                let deed = with_all(|| hear(&mut document, told)).expect("memory");
                match deed.follow(&mut document, &mut history) {
                    Err(Refused::Memory) => {
                        with_all(|| assert_eq!(document.write().as_ref(), Ok(&before)));
                        None
                    }
                    followed => {
                        let undone = document.told_undone(&history).ok()?;
                        let files = with_all(|| document.write()).expect("memory");
                        Some((followed.is_ok(), (undone, files)))
                    }
                }
            });
            done += usize::from(is_done);
        }
    }
    assert!(done > 20, "{done}");
}

/// A folder whose own memory is always there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Files {
    files: BTreeMap<String, Vec<u8>>,
    /// Whether the texts get no names, as where the power fails once the manifest is replaced.
    is_cut_short: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct NoMemory;

impl From<TryReserveError> for NoMemory {
    fn from(_: TryReserveError) -> Self {
        Self
    }
}

impl From<fmt::Error> for NoMemory {
    fn from(_: fmt::Error) -> Self {
        Self
    }
}

impl Files {
    /// The names in a directory: those of its files, or of its directories.
    fn within(&self, directory: &str, are_files: bool) -> Vec<String> {
        let rest = |path: &String| match directory {
            "" => Some(path.clone()),
            _ => Some(path.strip_prefix(directory)?.strip_prefix('/')?.to_owned()),
        };
        let first = |rest: String| match rest.split_once('/') {
            Some((name, _)) => (name.to_owned(), false),
            None => (rest, true),
        };
        let mut names: Vec<_> = self.files.keys().filter_map(rest).map(first).collect();
        names.dedup();
        names.retain(|(_, is_file)| *is_file == are_files);
        names.into_iter().map(|(name, _)| name).collect()
    }
}

impl Folder for Files {
    type Error = NoMemory;

    fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>, NoMemory> {
        with_all(|| Ok(self.files.get(path).cloned()))
    }

    fn has(&mut self, path: &str) -> Result<bool, NoMemory> {
        Ok(self.files.contains_key(path))
    }

    fn names(&mut self, directory: &str) -> Result<Vec<String>, NoMemory> {
        with_all(|| Ok(self.within(directory, true)))
    }

    fn directories(&mut self, directory: &str) -> Result<Vec<String>, NoMemory> {
        with_all(|| Ok(self.within(directory, false)))
    }

    fn make(&mut self, _: &str) -> Result<(), NoMemory> {
        Ok(())
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), NoMemory> {
        with_all(|| self.files.insert(path.to_owned(), bytes.to_owned()));
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), NoMemory> {
        let is_text = |path: &str| {
            !["manifest.", "media/", "states/"]
                .iter()
                .any(|own| path.starts_with(own))
        };
        if self.is_cut_short && is_text(to) {
            return Err(NoMemory);
        }
        with_all(|| {
            let bytes = self.files.remove(from).unwrap_or_else(|| panic!("there is no {from}"));
            self.files.insert(to.to_owned(), bytes);
        });
        Ok(())
    }

    fn remove(&mut self, path: &str) -> Result<(), NoMemory> {
        with_all(|| self.files.remove(path));
        Ok(())
    }

    fn settle(&mut self, _: &str) -> Result<(), NoMemory> {
        Ok(())
    }
}

fn digest(text: &str) -> Digest {
    Digest(sha512(text.as_bytes()))
}

/// The file of a project with this path, as a manifest names it.
fn file(path: &str) -> File {
    let zeros = "0".repeat(128);
    let text = format!("mutos project 1\n\nnext #1\nfile {path} sha512-{zeros}\n");
    let text = format!("{text}end sha512-{:?}\n", digest(&text));
    let manifest = Manifest::read(&text).expect("a manifest").file;
    manifest.files.entries()[0].0.clone()
}

type Texts = Table<File, String>;

/// A project of these texts, with a medium and a state.
fn project(texts: &[(&str, &str)], medium: &str, state: &str) -> (Manifest, Texts) {
    let texts = texts.iter().map(|(path, text)| (file(path), (*text).to_owned()));
    let texts = Table::of(texts.collect()).expect("different files");
    let files = texts.entries().iter().map(|(file, text)| (file.clone(), digest(text)));
    let name = |text| Name::new(text).expect("a name");
    let own = Medium {
        kind: name("audio"),
        format: name("wav"),
        name: medium.to_owned(),
        sound: None,
    };
    let manifest = Manifest {
        next: Id::FIRST,
        files: Table::of(files.collect()).expect("different files"),
        media: Table::of(vec![(digest(medium), own)]).expect("a medium"),
        states: Table::of(vec![(digest(state), ())]).expect("a state"),
        kept: Kept::default(),
    };
    (manifest, texts)
}

fn written((manifest, texts): &(Manifest, Texts)) -> Written {
    let texts = texts.entries().iter();
    let texts = texts.map(|(file, text)| (file.clone(), text.clone().into_bytes()));
    Written {
        manifest: manifest.clone(),
        texts: Table::of(texts.collect()).expect("different files"),
        missing: vec![],
    }
}

/// Whether what has been read is this project, whole, though of some files another text may stand by their names.
fn is_whole(opened: &Opened, (manifest, texts): &(Manifest, Texts), over: &[File]) -> bool {
    let own = opened
        .texts
        .entries()
        .iter()
        .map(|(file, (bytes, _))| (file, bytes.as_slice()));
    let is_known = |(file, (_, state)): &(File, (Vec<u8>, State))| match state {
        State::Saved | State::New => true,
        State::Beside => over.contains(file),
        State::Changed => false,
    };
    opened.manifest == *manifest
        && !opened.is_from_old
        && own.eq(texts.entries().iter().map(|(file, text)| (file, text.as_bytes())))
        && opened.texts.entries().iter().all(is_known)
}

fn opened(files: &Files) -> Opened {
    open(&mut files.clone()).expect("a project")
}

const FIRST: [(&str, &str); 5] = [
    ("graph.txt", "g1"),
    ("timelines/1/guides.txt", "t1"),
    ("timelines/1/lanes/1.txt", "one"),
    ("timelines/1/lanes/2.txt", "two"),
    ("later/what-comes.txt", "l1"),
];
const SECOND: [(&str, &str); 5] = [
    ("graph.txt", "g2"),
    ("timelines/1/guides.txt", "t1"),
    ("timelines/1/lanes/1.txt", "one, changed"),
    ("timelines/2/guides.txt", "t2"),
    ("later/what-comes.txt", "l2"),
];

/// Saves the second project over the first one, whose own save was cut short or not, and whatever is refused of that.
fn is_saved_with_any_memory(is_cut_short: bool, over: &[File]) {
    let before = project(&[("graph.txt", "g0"), ("timelines/3/guides.txt", "t3")], "m0", "s0");
    let first = project(&FIRST, "m1", "s1");
    let second = project(&SECOND, "m2", "s2");
    let mut files = Files::default();
    let others = ["m0", "s0", "m1", "s1", "m2", "s2"].map(|bytes| (digest(bytes), bytes.as_bytes()));
    assert_eq!(
        save(&mut files, Last::Nothing, &written(&before), &others[..2], &[]),
        Ok(Saved::Whole)
    );
    files.is_cut_short = is_cut_short;
    let saved = save(
        &mut files,
        Last::Manifest(&before.0),
        &written(&first),
        &others[2..4],
        &[],
    );
    let expected = if is_cut_short {
        Saved::Unfinished(NoMemory)
    } else {
        Saved::Whole
    };
    assert_eq!(saved, Ok(expected));
    files.is_cut_short = false;
    if !over.is_empty() {
        // Someone else has changed what the user gives up.
        for file in over {
            files.files.insert(file.to_string(), b"by hand".to_vec());
        }
    }
    let begun = files;
    let now = written(&second);
    let end = whatever_is_refused("a save", || {
        let mut files = with_all(|| begun.clone());
        let saved = save(&mut files, Last::Manifest(&first.0), &now, &others[4..], over);
        with_all(|| match saved {
            Ok(Saved::Whole) => Some(files),
            // All that is told is that it is not finished, and then it goes on.
            Ok(Saved::Unfinished(NoMemory)) => {
                let read = opened(&files);
                assert!(is_whole(&read, &second, over));
                finish(&mut files, &read.manifest, read.old.as_ref()).expect("memory");
                // Only what the user gives up is not known to be so any more.
                let left = files.files.keys().filter(|path| path.contains(".mutos-new")).count();
                assert!(is_whole(&opened(&files), &second, over) && left <= over.len());
                None
            }
            Err(Unsaved::Failed(NoMemory)) => {
                let read = opened(&files);
                assert_eq!(read.manifest, first.0);
                // Until it is saved, what is given up is there, or what was saved before.
                let is_by_hand = |file: &File| files.files[&file.to_string()] == b"by hand";
                assert!(over.iter().any(is_by_hand) || is_whole(&read, &first, &[]));
                None
            }
            other => panic!("{other:?}"),
        })
    });
    assert!(is_whole(&opened(&end), &second, &[]));
    // What the save before this one has left is read too, and gone on with.
    let read = whatever_is_refused("what a save has left", || match open(&mut with_all(|| begun.clone())) {
        Err(Unopened::Failed(NoMemory)) => None,
        read => Some(read),
    });
    let read = read.expect("a project");
    whatever_is_refused("the end of a save", || {
        let mut files = with_all(|| begun.clone());
        finish(&mut files, &read.manifest, read.old.as_ref()).ok()?;
        Some(files)
    });
}

#[test]
fn a_folder_is_saved_and_read_with_any_memory() {
    is_saved_with_any_memory(false, &[]);
    is_saved_with_any_memory(true, &[]);
    is_saved_with_any_memory(false, &[file("graph.txt"), file("later/what-comes.txt")]);
    is_saved_with_any_memory(true, &[file("graph.txt")]);
}
