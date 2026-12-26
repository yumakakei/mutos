// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A project is saved as a whole or not at all, whatever moment the power fails at: on a disk that forgets any of the names
//! for which no one has waited, and any part of what files hold for which no one has.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use mutos_graph::{Digest, Id, Name, Table};
use mutos_hash::sha512;
use mutos_project::folder::{Folder, Last, Opened, Saved, State, Unopened, Unsaved, finish, open, save};
use mutos_project::{File, Kept, Manifest, Number, Written};
use mutos_sys::files::Directory;
use mutos_timeline::Medium;

mod disk;

use disk::{Broken, Disk};

/// What a disk has, as far as a reader wants to see it.
fn shown(disk: &Disk) -> String {
    let line = |line: &str| line.chars().take(40).collect::<String>();
    let text = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(line)
            .collect::<Vec<_>>()
            .join(" | ")
    };
    let files = disk
        .files()
        .into_iter()
        .map(|(path, bytes)| format!("{path:.40}: {}\n", text(&bytes)));
    let opened = opened(disk).map(|opened| {
        let texts = opened.texts.entries().iter();
        let states: Vec<_> = texts.map(|(file, (_, state))| (file.to_string(), *state)).collect();
        (states, opened.missing, opened.is_from_old)
    });
    format!("{}{opened:?}", files.collect::<String>())
}

/// A project: its texts, and what else it has.
#[derive(Clone, Debug, Default)]
struct Project {
    texts: BTreeMap<String, String>,
    media: Vec<Vec<u8>>,
    states: Vec<Vec<u8>>,
}

fn digest(bytes: &[u8]) -> Digest {
    Digest(sha512(bytes))
}

/// Texts as the bytes that a file has of them.
fn bytes(texts: Table<File, String>) -> Table<File, Vec<u8>> {
    let texts = texts
        .into_entries()
        .into_iter()
        .map(|(file, text)| (file, text.into_bytes()));
    Table::of(texts.collect()).expect("different files")
}

impl Project {
    fn new(texts: &[(&str, &str)], media: &[&str], states: &[&str]) -> Self {
        let own = |all: &[&str]| all.iter().map(|bytes| bytes.as_bytes().to_vec()).collect();
        Self {
            texts: texts
                .iter()
                .map(|(file, text)| ((*file).to_owned(), (*text).to_owned()))
                .collect(),
            media: own(media),
            states: own(states),
        }
    }

    fn file(name: &str) -> File {
        match name {
            "graph" => File::Graph,
            "canvas" => File::Canvas,
            "guides" => File::Guides(Number::FIRST),
            "other guides" => File::Guides(Number::new(2).expect("a number")),
            lane => File::Lane(
                Number::FIRST,
                Id::new(lane.parse().expect("a number")).expect("a number"),
            ),
        }
    }

    fn texts(&self) -> Table<File, String> {
        let texts = self.texts.iter().map(|(name, text)| (Self::file(name), text.clone()));
        Table::of(texts.collect()).expect("different files")
    }

    fn manifest(&self) -> Manifest {
        let texts = self.texts();
        let files = texts.entries().iter().map(|(file, text)| {
            let mut file = Some(file).map(|file| match file {
                File::Graph => File::Graph,
                File::Canvas => File::Canvas,
                File::Guides(number) => File::Guides(*number),
                File::Lane(number, id) => File::Lane(*number, *id),
                _ => panic!("a file of these tests"),
            });
            (file.take().expect("a file"), digest(text.as_bytes()))
        });
        let name = |text| Name::new(text).expect("a name");
        let medium = || Medium {
            kind: name("audio"),
            format: name("wav"),
            name: String::new(),
            sound: None,
        };
        Manifest {
            next: Id::FIRST,
            files: Table::of(files.collect()).expect("different files"),
            media: Table::of(self.media.iter().map(|bytes| (digest(bytes), medium())).collect()).expect("media"),
            states: Table::of(self.states.iter().map(|bytes| (digest(bytes), ())).collect()).expect("states"),
            kept: Kept::default(),
        }
    }

    fn written(&self) -> Written {
        Written {
            manifest: self.manifest(),
            texts: bytes(self.texts()),
            missing: vec![],
        }
    }

    fn save<F: Folder>(&self, disk: &mut F, before: Option<&Manifest>) -> Result<Saved<F::Error>, Unsaved<F::Error>> {
        self.save_over(disk, before, &[])
    }

    fn save_over<F: Folder>(
        &self,
        disk: &mut F,
        before: Option<&Manifest>,
        over: &[File],
    ) -> Result<Saved<F::Error>, Unsaved<F::Error>> {
        let others: Vec<(Digest, &[u8])> = self
            .media
            .iter()
            .chain(&self.states)
            .map(|bytes| (digest(bytes), bytes.as_slice()))
            .collect();
        let last = before.map_or(Last::Nothing, Last::Manifest);
        save(disk, last, &self.written(), &others, over)
    }

    /// Whether a disk has this project, whole.
    fn is_on(&self, disk: &Disk) -> bool {
        let mut disk = disk.clone();
        let Ok(opened) = open(&mut disk) else { return false };
        let texts = opened
            .texts
            .entries()
            .iter()
            .map(|(file, (bytes, _))| (file.to_string(), bytes.clone()));
        let expected = self.texts();
        let expected = expected
            .entries()
            .iter()
            .map(|(file, text)| (file.to_string(), text.clone().into_bytes()));
        let is_known = |(_, (_, state)): &(File, (Vec<u8>, State))| matches!(state, State::Saved | State::New);
        let files = disk.files();
        let has = |path: String, bytes: &Vec<u8>| files.get(&path) == Some(bytes);
        opened.manifest == self.manifest()
            && !opened.is_from_old
            && opened.missing.is_empty()
            && opened.texts.entries().iter().all(is_known)
            && texts.eq(expected)
            && self
                .media
                .iter()
                .all(|bytes| has(format!("media/sha512-{:?}.wav", digest(bytes)), bytes))
            && self
                .states
                .iter()
                .all(|bytes| has(format!("states/sha512-{:?}", digest(bytes)), bytes))
    }
}

/// Projects that become one another: something changes, comes and goes.
fn projects() -> Vec<Project> {
    vec![
        Project::new(
            &[
                ("graph", "g1"),
                ("canvas", "c1"),
                ("guides", "t1"),
                ("1", "one"),
                ("2", "two"),
            ],
            &["m1"],
            &["s1"],
        ),
        Project::new(
            &[
                ("graph", "g2"),
                ("canvas", "c1"),
                ("guides", "t1"),
                ("1", "one, changed"),
                ("3", "three"),
            ],
            &["m1", "m2"],
            &["s2"],
        ),
        Project::new(&[("graph", "g3"), ("canvas", "c2"), ("guides", "t2")], &[], &[]),
        Project::new(
            &[
                ("graph", "g3"),
                ("canvas", "c2"),
                ("guides", "t2"),
                ("1", "one"),
                ("2", "two"),
            ],
            &["m1"],
            &["s1"],
        ),
    ]
}

fn opened(disk: &Disk) -> Result<Opened, Unopened<Broken>> {
    open(&mut disk.clone())
}

#[test]
fn whenever_the_power_fails_the_project_is_whole() {
    Disk::both().into_iter().for_each(each_moment_of_saves);
}

fn each_moment_of_saves(mut disk: Disk) {
    let mut before: Option<Project> = None;
    let mut looked = 0;
    for now in projects() {
        let manifest = before.as_ref().map(Project::manifest);
        disk.moments = Some(vec![]);
        assert_eq!(now.save(&mut disk, manifest.as_ref()), Ok(Saved::Whole));
        let moments = disk.moments.take().expect("the moments of a save");
        let mut is_saved = false;
        for (at, moment) in moments.iter().enumerate() {
            let (mut old, mut new) = (0, 0);
            for image in moment.after_a_failure() {
                looked += 1;
                let is_old = match &before {
                    Some(before) => before.is_on(&image),
                    None => opened(&image) == Err(Unopened::None),
                };
                let is_new = now.is_on(&image);
                assert!(is_old != is_new, "at {at} of {}: {:?}", moments.len(), image.files());
                (old, new) = (old + usize::from(is_old), new + usize::from(is_new));
                // Whoever opens it goes on where the save ended, and then nothing is left of that.
                let mut image = image;
                if let Ok(opened) = opened(&image) {
                    finish(&mut image, &opened.manifest, opened.old.as_ref()).expect("no failure");
                    let left: Vec<String> = image
                        .files()
                        .into_keys()
                        .filter(|path| path.contains(".mutos-new"))
                        .collect();
                    assert!(left.is_empty(), "at {at} of {}: {left:?}", moments.len());
                }
                // Then it can be saved again.
                let manifest = opened(&image).ok().map(|opened| opened.manifest);
                assert_eq!(now.save(&mut image, manifest.as_ref()), Ok(Saved::Whole));
                assert!(now.is_on(&image));
            }
            // There is one moment from which on it is saved.
            assert!(!(is_saved && old > 0), "at {at} of {}", moments.len());
            is_saved |= old == 0;
            assert!(new == 0 || old == 0 || !is_saved);
        }
        assert!(is_saved && now.is_on(&disk));
        // Nothing is left beside what the project has.
        let files = disk.files();
        let beside: Vec<&String> = files.keys().filter(|path| path.contains(".mutos-new")).collect();
        assert!(beside.is_empty(), "{beside:?}");
        before = Some(now);
    }
    println!("{looked} disks");
}

#[test]
fn whatever_fails_the_project_is_whole() {
    Disk::both().iter().for_each(each_failure_of_saves);
}

fn each_failure_of_saves(disk: &Disk) {
    for (count, now) in projects().into_iter().enumerate() {
        let (mut disk, mut before) = (disk.clone(), None::<Project>);
        for project in projects().into_iter().take(count) {
            let manifest = before.as_ref().map(Project::manifest);
            project.save(&mut disk, manifest.as_ref()).expect("no failure");
            before = Some(project);
        }
        let manifest = before.as_ref().map(Project::manifest);
        for left in 0.. {
            let mut disk = disk.clone();
            disk.left = Some(left);
            let result = now.save(&mut disk, manifest.as_ref());
            disk.left = None;
            let is_old = |disk: &Disk| match &before {
                Some(before) => before.is_on(disk),
                None => opened(disk) == Err(Unopened::None),
            };
            match result {
                Ok(Saved::Whole) => break,
                Ok(Saved::Unfinished(Broken)) => assert!(now.is_on(&disk), "{left}"),
                Err(Unsaved::Failed(Broken)) => assert!(is_old(&disk), "{left}"),
                Err(Unsaved::Unsure(Broken)) => assert!(now.is_on(&disk) || is_old(&disk), "{left}"),
                Err(other) => panic!("{left}: {other:?}"),
            }
            // The next one goes on from there.
            let manifest = opened(&disk).ok().map(|opened| opened.manifest);
            assert_eq!(now.save(&mut disk, manifest.as_ref()), Ok(Saved::Whole));
            assert!(now.is_on(&disk) && !disk.files().keys().any(|path| path.contains(".mutos-new")));
        }
    }
}

/// Numbers that are drawn, by `SplitMix64`.
struct Drawn(u64);

impl Drawn {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let limit = u64::try_from(limit).expect("a small number");
        usize::try_from((z ^ (z >> 31)) % limit).expect("a small number")
    }

    /// A project of a few files, many of which another one has too.
    fn project(&mut self) -> Project {
        let mut texts = BTreeMap::new();
        for name in ["graph", "canvas", "guides", "1", "2", "3"] {
            if self.below(4) > 0 {
                texts.insert(name.to_owned(), format!("{name} {}", self.below(3)));
            }
        }
        let mut some = |what: &str| -> Vec<Vec<u8>> {
            let own = (0..3).filter(|_| self.below(3) == 0);
            own.map(|which| format!("{what} {which}").into_bytes()).collect()
        };
        let (media, states) = (some("medium"), some("state"));
        Project { texts, media, states }
    }
}

/// Which of two projects a disk has; none stands for no project at all.
fn which<'p>(disk: &Disk, projects: [Option<&'p Project>; 2]) -> Option<&'p Project> {
    let is_on = |project: Option<&Project>| match project {
        Some(project) => project.is_on(disk),
        None => opened(disk) == Err(Unopened::None),
    };
    let found = projects.into_iter().find(|project| is_on(*project));
    found.unwrap_or_else(|| panic!("neither of {projects:?}\non {}", shown(disk)))
}

#[test]
fn any_saves_and_failures_one_after_the_other_leave_a_project() {
    let mut drawn = Drawn(std::env::var("STATE").map_or(1, |state| state.parse().expect("a number")));
    let mut ends = [0; 2];
    let folders = if disk::ALL { 600 } else { 100 };
    for _ in 0..folders {
        let mut disk = Disk::new();
        disk.is_other = drawn.below(2) == 0;
        let mut before = None::<Project>;
        for _ in 0..5 {
            let now = drawn.project();
            // Someone may open it first, who goes on where the last save ended, and even that may be cut short.
            if let (0, Ok(opened)) = (drawn.below(3), opened(&disk)) {
                disk.moments = Some(vec![]);
                finish(&mut disk, &opened.manifest, opened.old.as_ref()).expect("no failure");
                let moments = disk.moments.take().expect("the moments");
                if drawn.below(2) == 0 && !moments.is_empty() {
                    disk = moments[drawn.below(moments.len())].after(|ways| drawn.below(ways));
                }
                assert!(before.as_ref().is_some_and(|before| before.is_on(&disk)));
            }
            let manifest = before.as_ref().map(Project::manifest);
            disk.moments = Some(vec![]);
            disk.left = (drawn.below(3) == 0).then(|| drawn.below(60));
            let result = now.save(&mut disk, manifest.as_ref());
            disk.left = None;
            let moments = disk.moments.take().expect("the moments of a save");
            // The power fails some time, or not.
            if drawn.below(2) == 0 && !moments.is_empty() {
                disk = moments[drawn.below(moments.len())].after(|ways| drawn.below(ways));
            } else if let Ok(saved) = result {
                // No text is left that this project has not, as no one else puts any there.
                let files = disk.files();
                let texts = files.keys().filter(|path| {
                    !["media/", "states/", "manifest."]
                        .iter()
                        .any(|own| path.starts_with(own))
                });
                let expected = now.texts();
                let expected: std::collections::BTreeSet<_> =
                    expected.entries().iter().map(|(file, _)| file.to_string()).collect();
                assert!(saved != Saved::Whole || texts.eq(&expected), "{}", shown(&disk));
                assert!(now.is_on(&disk), "{saved:?}: {now:?} over {before:?}\n{}", shown(&disk));
                // It is on the medium by now, whatever happens.
                let last = disk.clone();
                disk = last.after(|ways| drawn.below(ways));
                assert!(
                    now.is_on(&disk),
                    "{saved:?}: {now:?} over {before:?}\n{}\nfrom\n{}",
                    shown(&disk),
                    shown(&last)
                );
            }
            let found = which(&disk, [Some(&now), before.as_ref()]).cloned();
            ends[usize::from(
                found
                    .as_ref()
                    .is_some_and(|found| found.is_on(&disk) && now.is_on(&disk)),
            )] += 1;
            before = found;
        }
    }
    println!("{ends:?}");
    assert!(ends.iter().all(|count| *count > folders / 2), "{ends:?}");
}

/// A save fails anywhere, the next one goes on from there, and the power fails anywhere in that: on a project that is there, and
/// in an empty folder.
#[test]
fn a_save_after_one_that_has_failed_is_whole_too() {
    Disk::both().iter().for_each(each_moment_after_a_failure);
}

fn each_moment_after_a_failure(disk: &Disk) {
    let texts = |lane| [("graph", "g"), ("guides", "t"), ("1", lane)];
    let first = Project::new(&texts("one"), &[], &["s1"]);
    let second = Project::new(&texts("two"), &["m1"], &["s1"]);
    let third = Project::new(&texts("three"), &["m1"], &["s2"]);
    let mut looked = 0;
    for first in [Some(&first), None] {
        let before = first.map(Project::manifest);
        for left in 0.. {
            let mut disk = disk.clone();
            if let Some(first) = first {
                first.save(&mut disk, None).expect("no failure");
            }
            disk.left = Some(left);
            let result = second.save(&mut disk, before.as_ref());
            disk.left = None;
            let last = which(&disk, [first, Some(&second)]);
            // Whoever opens it goes on where that save ended, and the power fails in the middle of it.
            let mut other = disk.clone();
            other.moments = Some(vec![]);
            if let Ok(read) = opened(&other) {
                finish(&mut other, &read.manifest, read.old.as_ref()).expect("no failure");
            }
            for moment in other.moments.take().expect("the moments") {
                for image in moment.after_a_failure() {
                    which(&image, [first, Some(&second)]);
                    looked += 1;
                }
            }
            disk.moments = Some(vec![]);
            let saved = third.save(&mut disk, last.map(Project::manifest).as_ref());
            assert_eq!(saved, Ok(Saved::Whole));
            for moment in disk.moments.take().expect("the moments of a save") {
                for image in moment.after_a_failure() {
                    // What was not on the medium when the one before failed may go back to the project before that.
                    let is_first = first.is_some_and(|first| first.is_on(&image));
                    which(&image, [Some(&third), if is_first { first } else { last }]);
                    looked += 1;
                }
            }
            assert!(third.is_on(&disk));
            if result == Ok(Saved::Whole) {
                break;
            }
        }
    }
    println!("{looked} disks");
}

#[test]
fn what_something_else_changes_is_not_lost() {
    let [first, second, ..] = <[Project; 4]>::try_from(projects()).expect("four projects");
    let mut disk = Disk::new();
    first.save(&mut disk, None).expect("no failure");
    let manifest = first.manifest();
    let edit = |disk: &mut Disk, path: &str, text: &str| disk.write(path, text.as_bytes()).expect("no failure");
    // A file that MUTOS would replace, one that it would take away, and one that would come in the place of another.
    for path in ["graph.txt", "timelines/1/lanes/2.txt", "timelines/1/lanes/3.txt"] {
        let mut disk = disk.clone();
        edit(&mut disk, path, "by hand");
        let files = disk.files();
        let Err(Unsaved::Changed(changed)) = second.save(&mut disk, Some(&manifest)) else {
            panic!("{path} is replaced");
        };
        assert_eq!(changed.iter().map(File::to_string).collect::<Vec<_>>(), [path]);
        assert_eq!(disk.files(), files);
    }
    // A copy that a user has made stays, whatever its name.
    let mut other = disk.clone();
    for path in [
        "graph.txt.new",
        "graph.txt.bak",
        "timelines/1/lanes/2.txt.new",
        "notes.txt",
    ] {
        edit(&mut other, path, "of the user");
    }
    assert_eq!(second.save(&mut other, Some(&manifest)), Ok(Saved::Whole));
    let files = other.files();
    assert_eq!(files.values().filter(|bytes| *bytes == b"of the user").count(), 4);
    assert!(second.is_on(&other));
    // One that MUTOS leaves as it is stays as it was changed, and whoever opens the project is told.
    let mut other = disk.clone();
    edit(&mut other, "canvas.txt", "by hand");
    assert_eq!(second.save(&mut other, Some(&manifest)), Ok(Saved::Whole));
    let read = opened(&other).expect("a project");
    let canvas = read.texts.get(&File::Canvas).expect("a canvas");
    assert_eq!(canvas, &(b"by hand".to_vec(), State::Changed));
    // One that is gone, which MUTOS has not changed, is written again.
    let mut other = disk.clone();
    other.remove("canvas.txt").expect("no failure");
    assert_eq!(second.save(&mut other, Some(&manifest)), Ok(Saved::Whole));
    assert!(second.is_on(&other));
    // Another project in the same folder is not written over.
    let mut other = disk.clone();
    second.save(&mut other, Some(&manifest)).expect("no failure");
    let files = other.files();
    assert_eq!(first.save(&mut other, Some(&manifest)), Err(Unsaved::Another));
    assert_eq!(first.save(&mut other, None), Err(Unsaved::Another));
    assert_eq!(other.files(), files);
    // What is changed after the power has failed and before the files had their names: both are there.
    disk.moments = Some(vec![]);
    second.save(&mut disk, Some(&manifest)).expect("no failure");
    let moments = disk.moments.take().expect("the moments of a save");
    let mut images = moments
        .iter()
        .flat_map(Disk::after_a_failure)
        .collect::<Vec<_>>()
        .into_iter();
    let is_between = |disk: &Disk| second.is_on(disk) && disk.files().contains_key("graph.txt.mutos-new");
    let mut between = images.rfind(is_between).expect("a moment between");
    edit(&mut between, "graph.txt", "by hand");
    // A lane that the project has no more, too.
    edit(&mut between, "timelines/1/lanes/2.txt", "by hand");
    let read = opened(&between).expect("a project");
    assert_eq!(read.texts.get(&File::Graph), Some(&(b"g2".to_vec(), State::Beside)));
    finish(&mut between, &read.manifest, read.old.as_ref()).expect("no failure");
    let files = between.files();
    let hold = |path: &str| String::from_utf8_lossy(&files[path]).into_owned();
    let paths = ["graph.txt", "graph.txt.mutos-new", "timelines/1/lanes/2.txt"];
    assert_eq!(paths.map(hold), ["by hand", "g2", "by hand"]);
}

#[test]
fn what_a_save_has_left_that_failed_is_no_part_of_the_project() {
    let [first, second, ..] = <[Project; 4]>::try_from(projects()).expect("four projects");
    let mut disk = Disk::new();
    first.save(&mut disk, None).expect("no failure");
    let mut left = disk.clone();
    left.write("graph.txt.mutos-new", b"g2").expect("no failure");
    // The graph is changed by hand, or taken away: what was not saved does not come in its place.
    let mut changed = left.clone();
    changed.write("graph.txt", b"by hand").expect("no failure");
    let read = opened(&changed).expect("a project");
    assert_eq!(
        read.texts.get(&File::Graph),
        Some(&(b"by hand".to_vec(), State::Changed))
    );
    left.remove("graph.txt").expect("no failure");
    let read = opened(&left).expect("a project");
    assert_eq!((read.missing.len(), read.texts.get(&File::Graph)), (1, None));
    finish(&mut left, &read.manifest, None).expect("no failure");
    assert!(!left.files().keys().any(|path| path.starts_with("graph")));
    // One that holds the same as what is there, and may not be on the medium, does not take its place either.
    second.save(&mut disk, Some(&first.manifest())).expect("no failure");
    disk.left = Some(0);
    assert_eq!(disk.write("graph.txt.mutos-new", b"g2"), Err(Broken));
    disk.left = None;
    disk.moments = Some(vec![]);
    finish(&mut disk, &second.manifest(), Some(&first.manifest())).expect("no failure");
    let moments = disk.moments.take().expect("the moments");
    assert!(
        moments
            .iter()
            .flat_map(Disk::after_a_failure)
            .all(|image| second.is_on(&image))
    );
}

#[test]
fn without_its_manifest_a_project_is_found_by_the_one_before() {
    let [first, second, ..] = <[Project; 4]>::try_from(projects()).expect("four projects");
    let mut disk = Disk::new();
    first.save(&mut disk, None).expect("no failure");
    second.save(&mut disk, Some(&first.manifest())).expect("no failure");
    disk.write("manifest.txt", b"mutos project 1\n").expect("no failure");
    let read = opened(&disk).expect("a project");
    assert!(read.is_from_old && read.manifest == first.manifest());
    // The texts are those that are there, which are newer than this manifest, and that is told.
    let graph = read.texts.get(&File::Graph).expect("a graph");
    assert_eq!(graph, &(b"g2".to_vec(), State::Changed));
    assert_eq!(
        read.missing.iter().map(File::to_string).collect::<Vec<_>>(),
        ["timelines/1/lanes/2.txt"]
    );
    // What is saved then is whole again.
    let third = projects().swap_remove(2);
    let last = Last::Broken(&read.manifest);
    let saved = save(&mut disk, last, &third.written(), &[], &[]);
    assert!(matches!(saved, Err(Unsaved::Changed(_))));
}

#[test]
fn what_the_user_gives_up_is_written_over() {
    Disk::both().into_iter().for_each(what_is_given_up);
}

fn what_is_given_up(mut disk: Disk) {
    let [first, second, ..] = <[Project; 4]>::try_from(projects()).expect("four projects");
    first.save(&mut disk, None).expect("no failure");
    let manifest = first.manifest();
    // Two files that MUTOS replaces or takes away, one that it brings, and one that it leaves as it was.
    let paths = [
        "graph.txt",
        "timelines/1/lanes/2.txt",
        "timelines/1/lanes/3.txt",
        "canvas.txt",
    ];
    let file = |at: usize| Project::file(["graph", "2", "3", "canvas"][at]);
    for path in paths {
        disk.write(path, b"by hand").expect("no failure");
    }
    // That was long ago.
    for directory in ["", "timelines/1/lanes"] {
        disk.settle(directory).expect("no failure");
    }
    // Only of the others it is told that they are changed.
    let mut other = disk.clone();
    let Err(Unsaved::Changed(changed)) = second.save_over(&mut other, Some(&manifest), &[file(0)]) else {
        panic!("two files are replaced");
    };
    assert_eq!(
        changed.iter().map(File::to_string).collect::<Vec<_>>(),
        [paths[2], paths[1]]
    );
    assert_eq!(other.files(), disk.files());
    // One stays where MUTOS has not changed it, unless it is given up too.
    let mut other = disk.clone();
    let over = [0, 1, 2].map(file);
    assert_eq!(second.save_over(&mut other, Some(&manifest), &over), Ok(Saved::Whole));
    assert_eq!(other.files().get("canvas.txt"), Some(&b"by hand".to_vec()));
    // Whenever the power fails, all that something else has written is there, or the project is as it is saved.
    let all = [0, 1, 2, 3].map(file);
    let given = disk.files();
    disk.moments = Some(vec![]);
    assert_eq!(second.save_over(&mut disk, Some(&manifest), &all), Ok(Saved::Whole));
    assert!(second.is_on(&disk));
    // The lane that MUTOS takes away is gone, though someone else had changed it.
    assert!(!disk.files().contains_key(paths[1]));
    let mut looked = [0, 0];
    for image in disk
        .moments
        .take()
        .expect("the moments of a save")
        .iter()
        .flat_map(Disk::after_a_failure)
    {
        let read = opened(&image).expect("a project");
        let is_saved = read.manifest == second.manifest();
        looked[usize::from(is_saved)] += 1;
        for (at, path) in paths.iter().enumerate() {
            let own = image.files().remove(*path);
            let is_given = own.as_ref() == given.get(*path);
            if is_saved {
                // What is saved can be read, though not all of it may have its name yet.
                let saved = second.texts().get(&file(at)).map(|text| text.clone().into_bytes());
                let is_there = read.texts.get(&file(at)).map(|(bytes, _)| bytes.clone());
                assert_eq!(is_there, saved, "{path}");
            } else {
                assert!(is_given, "{path} is gone before the project is saved");
            }
        }
    }
    assert!(looked[0] > 10 && looked[1] > 10, "{looked:?}");
}

#[test]
fn a_text_that_is_not_what_the_manifest_tells_is_not_written() {
    let [first, second, ..] = <[Project; 4]>::try_from(projects()).expect("four projects");
    let (manifest, now) = (first.manifest(), second.manifest());
    let mut disk = Disk::new();
    first.save(&mut disk, None).expect("no failure");
    // One that has changed, one that is new, and one that is as it was and is given up.
    for (name, over) in [("graph", None), ("3", None), ("canvas", Some(Project::file("canvas")))] {
        for text in [None, Some("another")] {
            let mut disk = disk.clone();
            disk.write("canvas.txt", b"by hand").expect("no failure");
            let mut unfit = second.clone();
            match text {
                Some(text) => _ = unfit.texts.insert(name.to_owned(), text.to_owned()),
                None => _ = unfit.texts.remove(name),
            }
            let saved = save(
                &mut disk,
                Last::Manifest(&manifest),
                &Written {
                    manifest: now.clone(),
                    ..unfit.written()
                },
                &[],
                over.as_slice(),
            );
            assert_eq!(saved, Err(Unsaved::Unfit(Project::file(name))), "{text:?}");
            let read = opened(&disk).expect("a project");
            assert_eq!(read.manifest, manifest);
            assert_eq!(read.texts.get(&File::Graph), Some(&(b"g1".to_vec(), State::Saved)));
            // The next one that is right clears away what is left of it.
            let over = [Project::file("canvas")];
            assert_eq!(second.save_over(&mut disk, Some(&manifest), &over), Ok(Saved::Whole));
            assert!(second.is_on(&disk) && !disk.files().keys().any(|path| path.contains(".mutos-new")));
        }
    }
    // One that is missing, whose text no one has any more, is missing still, and nothing takes its place.
    disk.remove("canvas.txt").expect("no failure");
    let mut without = second.clone();
    without.texts.remove("canvas");
    let without = Written {
        manifest: now.clone(),
        missing: vec![File::Canvas],
        ..without.written()
    };
    let saved = save(&mut disk, Last::Manifest(&manifest), &without, &[], &[]);
    assert_eq!(saved, Ok(Saved::Whole));
    let read = opened(&disk).expect("a project");
    assert_eq!(
        (read.missing.as_slice(), &read.manifest),
        ([File::Canvas].as_slice(), &now)
    );
    assert!(!disk.files().keys().any(|path| path.starts_with("canvas")));
}

/// A save is cut short before the files have their names. Someone changes one of them by hand, the user gives that up, and the power
/// fails while the project is saved again.
#[test]
fn what_was_saved_is_there_until_the_next_is_saved() {
    let texts = |graph, lane| [("graph", graph), ("canvas", "c1"), ("guides", "t1"), ("1", lane)];
    let [first, second, third] = [("g1", "one"), ("g2", "two"), ("g3", "three")]
        .map(|(graph, lane)| Project::new(&texts(graph, lane), &[], &[]));
    let mut looked = 0;
    for mut disk in Disk::both() {
        first.save(&mut disk, None).expect("no failure");
        disk.moments = Some(vec![]);
        second.save(&mut disk, Some(&first.manifest())).expect("no failure");
        let moments = disk.moments.take().expect("the moments of a save");
        let mut images = moments.iter().flat_map(Disk::after_a_failure);
        let is_between = |disk: &Disk| second.is_on(disk) && disk.files().contains_key("graph.txt.mutos-new");
        let mut disk = images.find(is_between).expect("a moment between");
        disk.write("graph.txt", b"by hand").expect("no failure");
        disk.settle("").expect("no failure");
        // Another file is changed too, of which the user has not been asked yet: all is as it was.
        let mut other = disk.clone();
        other.write("timelines/1/lanes/1.txt", b"by hand").expect("no failure");
        let refused = third.save_over(&mut other, Some(&second.manifest()), &[File::Graph]);
        assert!(matches!(refused, Err(Unsaved::Changed(files)) if files.len() == 1));
        assert_eq!(other.files()["graph.txt"], b"by hand");
        // Without the user's word nothing is written over, though what was saved is beside it.
        let refused = third.save(&mut disk.clone(), Some(&second.manifest()));
        assert_eq!(refused, Err(Unsaved::Changed(vec![File::Graph])));
        disk.moments = Some(vec![]);
        let saved = third.save_over(&mut disk, Some(&second.manifest()), &[File::Graph]);
        assert_eq!(saved, Ok(Saved::Whole));
        assert!(third.is_on(&disk));
        for moment in disk.moments.take().expect("the moments of a save") {
            for image in moment.after_a_failure() {
                let read = opened(&image).expect("a project");
                let saved = [&second, &third]
                    .into_iter()
                    .find(|project| project.manifest() == read.manifest);
                let saved = saved.expect("one of the two").texts();
                for (file, text) in saved.entries() {
                    let bytes = read.texts.get(file).map(|(bytes, _)| bytes.as_slice());
                    assert_eq!(bytes, Some(text.as_bytes()), "{file}\n{}", shown(&image));
                }
                looked += 1;
            }
        }
    }
    println!("{looked} disks");
}

/// A large medium takes long to write.
#[test]
fn what_the_project_has_is_not_written_again() {
    let [first, second, ..] = <[Project; 4]>::try_from(projects()).expect("four projects");
    let mut disk = Disk::new();
    first.save(&mut disk, None).expect("no failure");
    disk.moments = Some(vec![]);
    second.save(&mut disk, Some(&first.manifest())).expect("no failure");
    let mut written: Vec<String> = disk
        .moments
        .iter()
        .flatten()
        .flat_map(|moment| moment.files().into_keys())
        .collect();
    written.retain(|path| path.ends_with(".mutos-new"));
    written.sort();
    written.dedup();
    let new = [
        "graph.txt.mutos-new".to_owned(),
        "manifest.old.txt.mutos-new".to_owned(),
        "manifest.txt.mutos-new".to_owned(),
        format!("media/sha512-{:?}.wav.mutos-new", digest(b"m2")),
        format!("states/sha512-{:?}.mutos-new", digest(b"s2")),
        "timelines/1/lanes/1.txt.mutos-new".to_owned(),
        "timelines/1/lanes/3.txt.mutos-new".to_owned(),
    ];
    assert_eq!(written, new);
}

/// A save fails, the next one is cut short, and then a medium may have its name and nothing in it, though no manifest tells of it.
#[test]
fn a_medium_that_no_manifest_tells_of_is_not_trusted() {
    let project = Project::new(&[("graph", "g")], &["m1"], &["s1"]);
    let mut looked = 0;
    for empty in Disk::both() {
        for left in 0.. {
            let mut disk = empty.clone();
            disk.left = Some(left);
            let result = project.save(&mut disk, None);
            disk.left = None;
            if result == Ok(Saved::Whole) {
                break;
            }
            if opened(&disk) != Err(Unopened::None) {
                continue;
            }
            disk.moments = Some(vec![]);
            assert_eq!(project.save(&mut disk, None), Ok(Saved::Whole));
            let moments = disk.moments.take().expect("the moments of a save");
            for mut image in moments.iter().flat_map(Disk::after_a_failure) {
                let is_empty = |(path, bytes): (String, Vec<u8>)| path.starts_with("media/") && bytes.is_empty();
                if opened(&image) != Err(Unopened::None) || !image.files().into_iter().any(is_empty) {
                    continue;
                }
                assert_eq!(project.save(&mut image, None), Ok(Saved::Whole));
                assert!(project.is_on(&image.after(|_| 0)), "{}", shown(&image));
                looked += 1;
            }
        }
    }
    assert!(looked > 0);
}

/// A timeline goes, and with it the only directory of which neither the project nor the next one has a file.
#[test]
fn what_is_taken_away_does_not_come_back() {
    let other = "timelines/2/guides.txt";
    for mut disk in Disk::both() {
        let first = Project::new(&[("graph", "g1"), ("other guides", "t2")], &[], &[]);
        let [second, third] = ["g2", "g3"].map(|graph| Project::new(&[("graph", graph)], &[], &[]));
        first.save(&mut disk, None).expect("no failure");
        assert!(disk.files().contains_key(other));
        second.save(&mut disk, Some(&first.manifest())).expect("no failure");
        assert!(!disk.files().contains_key(other));
        // Its name may come back until the next save, which waits for it, as nothing tells later that it was MUTOS's own.
        assert!(disk.after_a_failure().any(|image| image.files().contains_key(other)));
        third.save(&mut disk, Some(&second.manifest())).expect("no failure");
        assert!(!disk.after_a_failure().any(|image| image.files().contains_key(other)));
    }
}

#[test]
fn a_manifest_that_someone_changes_is_asked_about() {
    let [first, second, third, ..] = <[Project; 4]>::try_from(projects()).expect("four projects");
    let mut disk = Disk::new();
    first.save(&mut disk, None).expect("no failure");
    second.save(&mut disk, Some(&first.manifest())).expect("no failure");
    let last = second.manifest();
    // Git has left the signs of a conflict in it, while the project is open.
    let mut other = disk.clone();
    let mut conflict = b"<<<<<<< HEAD\n".to_vec();
    conflict.extend(disk.files().remove("manifest.txt").expect("a manifest"));
    other.write("manifest.txt", &conflict).expect("no failure");
    let files = other.files();
    assert_eq!(third.save(&mut other, Some(&last)), Err(Unsaved::Another));
    assert_eq!(other.files(), files);
    // Where it was not whole when the project was read, and the one before it was, that one is gone on from.
    let read = opened(&other).expect("a project");
    assert!(read.is_from_old && read.manifest == first.manifest());
    let changed: Vec<File> = third
        .texts()
        .entries()
        .iter()
        .chain(second.texts().entries())
        .map(|(file, _)| file.clone())
        .collect();
    // Meanwhile that one may have become another one too.
    let mut third_party = other.clone();
    let another = projects().swap_remove(3).manifest().write().expect("memory");
    third_party
        .write("manifest.old.txt", another.as_bytes())
        .expect("no failure");
    let files = third_party.files();
    let broken = Last::Broken(&read.manifest);
    let saved = save(&mut third_party, broken, &third.written(), &[], &changed);
    assert_eq!((saved, third_party.files()), (Err(Unsaved::Another), files));
    let saved = save(
        &mut other,
        Last::Broken(&read.manifest),
        &third.written(),
        &[],
        &changed,
    );
    assert_eq!(saved, Ok(Saved::Whole));
    assert_eq!(opened(&other).expect("a project").manifest, third.manifest());
    // One that has been put right since is another one.
    let mut other = disk.clone();
    let saved = save(
        &mut other,
        Last::Broken(&first.manifest()),
        &third.written(),
        &[],
        &changed,
    );
    assert_eq!(saved, Err(Unsaved::Another));
    // One that is gone leaves the project all the same, by the one before it, so that no new one comes in its place.
    disk.remove("manifest.txt").expect("no failure");
    let files = disk.files();
    assert_eq!(third.save(&mut disk, None), Err(Unsaved::Another));
    assert_eq!(disk.files(), files);
    // Whoever has it open can save it.
    assert_eq!(second.save(&mut disk, Some(&last)), Ok(Saved::Whole));
    assert!(second.is_on(&disk));
}

/// A save is cut short before the files have their names, and then someone takes the manifest away. What was saved is there still
/// while the next save is made.
#[test]
fn without_its_manifest_the_last_save_is_gone_on_with() {
    let texts = |graph, lane| [("graph", graph), ("guides", "t"), ("1", lane)];
    let [first, second, third] = [("g1", "one"), ("g2", "two"), ("g3", "three")]
        .map(|(graph, lane)| Project::new(&texts(graph, lane), &[], &[]));
    for mut disk in Disk::both() {
        first.save(&mut disk, None).expect("no failure");
        disk.moments = Some(vec![]);
        second.save(&mut disk, Some(&first.manifest())).expect("no failure");
        let moments = disk.moments.take().expect("the moments of a save");
        let is_between = |disk: &Disk| second.is_on(disk) && disk.files().contains_key("graph.txt.mutos-new");
        let mut disk = moments
            .iter()
            .flat_map(Disk::after_a_failure)
            .find(is_between)
            .expect("a moment between");
        disk.remove("manifest.txt").expect("no failure");
        disk.settle("").expect("no failure");
        disk.moments = Some(vec![]);
        assert_eq!(third.save(&mut disk, Some(&second.manifest())), Ok(Saved::Whole));
        assert!(third.is_on(&disk));
        for image in disk
            .moments
            .take()
            .expect("the moments")
            .iter()
            .flat_map(Disk::after_a_failure)
        {
            let read = opened(&image).expect("a project");
            let whole = [&second, &third]
                .into_iter()
                .find(|project| project.manifest() == read.manifest);
            // Before the last manifest but one is replaced, that is the only one there.
            let Some(whole) = whole else {
                assert_eq!(read.manifest, first.manifest());
                continue;
            };
            let texts = whole.texts();
            let texts = texts.entries().iter().map(|(file, text)| (file, text.as_bytes()));
            let own = read
                .texts
                .entries()
                .iter()
                .map(|(file, (bytes, _))| (file, bytes.as_slice()));
            assert!(own.eq(texts), "{}", shown(&image));
        }
    }
}

/// All files in a folder of the system, by their paths below it.
fn files_in(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut open = vec![folder.to_owned()];
    while let Some(directory) = open.pop() {
        for entry in fs::read_dir(directory).expect("a directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                open.push(path);
                continue;
            }
            let own = path.strip_prefix(folder).expect("a path below the folder");
            let words: Vec<_> = own.iter().map(|word| word.to_string_lossy()).collect();
            files.insert(words.join("/"), fs::read(&path).expect("a file"));
        }
    }
    files
}

/// An empty folder with these files.
fn folder_of(path: &Path, files: &BTreeMap<String, Vec<u8>>) -> Directory {
    if path.exists() {
        fs::remove_dir_all(path).expect("an earlier folder");
    }
    fs::create_dir_all(path).expect("a folder");
    for (own, bytes) in files {
        let file = path.join(own);
        fs::create_dir_all(file.parent().expect("a directory")).expect("a directory");
        fs::write(file, bytes).expect("a file");
    }
    Directory::open(path, 1 << 20).expect("the folder")
}

/// A folder of the system comes to hold what the model does, after whole saves and after what a failure of the power has left of one.
#[test]
fn a_folder_of_the_system_is_saved_alike() {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("saving");
    let mut drawn = Drawn(7);
    let mut cut = 0;
    for _ in 0..6 {
        let mut disk = Disk::new();
        disk.is_other = true;
        let mut folder = folder_of(&path, &BTreeMap::new());
        let mut before = None::<Project>;
        for _ in 0..4 {
            let now = drawn.project();
            let manifest = before.as_ref().map(Project::manifest);
            disk.moments = Some(vec![]);
            assert_eq!(now.save(&mut disk, manifest.as_ref()), Ok(Saved::Whole));
            let saved = now.save(&mut folder, manifest.as_ref());
            assert!(matches!(saved, Ok(Saved::Whole)), "{saved:?}");
            assert_eq!(files_in(&path), disk.files());
            assert_eq!(open(&mut folder).ok(), opened(&disk).ok());
            let moments = disk.moments.take().expect("the moments of a save");
            before = Some(now);
            if drawn.below(2) == 0 {
                // The model is cut short, the folder gets what is left there, and the next save goes on from that.
                let last = moments[moments.len() - 1 - drawn.below(moments.len() / 3)].after(|ways| drawn.below(ways));
                if before.as_ref().is_some_and(|now| now.is_on(&last)) {
                    cut += usize::from(last.files().keys().any(|own| own.contains(".mutos-new")));
                    // Windows keeps the name of a directory that is open.
                    drop(folder);
                    folder = folder_of(&path, &last.files());
                    assert_eq!(open(&mut folder).ok(), opened(&last).ok());
                    disk = last;
                }
            }
        }
    }
    assert!(cut > 2, "{cut}");
}
