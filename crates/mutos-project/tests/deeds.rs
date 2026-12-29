// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What is done to a project, told in lines: a copy that hears of it and follows has the same files after each step, whatever is
//! done. And the form of the lines, by an example of each table.

use std::path::Path;

mod documents;

use documents::edits::graphs::kinds::TestKinds;
use documents::{Counts, Hand, Parts, begun, copy_of, examples, files, follow, song};
use mutos_edit::{Changes, Edit, History, Refused, Step, Work};
use mutos_graph::{Digest, Id, Name, Role, Sink, Table};
use mutos_project::{Deed, Document, Fault, Heard, Manifest, Written};
use mutos_timeline::Content;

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

/// The song, into whose files a later version and users have put things that this one does not know.
fn song_of_later(state: &mut u64) -> Document {
    let mut parts = song();
    for (_, text) in &mut parts.texts {
        let plain = String::from_utf8(text.clone()).expect("a text");
        *text = files::with_later_things(&plain, &mut |limit| below(state, limit))
            .0
            .into_bytes();
    }
    let (manifest, texts) = parts.sealed().expect("a manifest");
    Document::read(manifest, texts).expect("a project").document
}

#[test]
fn a_copy_that_hears_what_is_done_has_the_same_files() {
    let mut state = std::env::var("STATE").map_or(1, |state| state.parse().expect("a number"));
    let mut counts = Counts::default();
    for round in 0..200 {
        let mut document = if round % 2 == 0 {
            begun()
        } else {
            song_of_later(&mut state)
        };
        let more = follow(&mut document, &mut Hand::new(&bytes(&mut state, 60)));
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

fn id(number: u64) -> Id {
    Id::new(number).expect("a number")
}

fn name(text: &str) -> Name {
    Name::new(text).expect("a name")
}

fn the_song() -> Document {
    let (manifest, texts) = song().sealed().expect("a manifest");
    Document::read(manifest, texts).expect("a project").document
}

/// What some lines tell of.
fn heard(told: &str) -> Result<Deed, (usize, Fault)> {
    let heard = Heard::read(told).map_err(|wrong| (wrong.line, wrong.what));
    heard.map(|heard| heard.deed)
}

fn edits(deed: Deed) -> Vec<Edit> {
    match deed {
        Deed::Made(step) => step.edits,
        Deed::Undone(edits) | Deed::Redone(edits) => edits,
    }
}

#[test]
fn every_table_has_lines_of_its_own() {
    let mut all = String::from("made \"「何か」 \\\"a\\\"\" movement=7\n");
    let mut kinds = Vec::new();
    for (kind, told) in examples() {
        let own = heard(&format!("undone\n{told}")).unwrap_or_else(|wrong| panic!("{wrong:?} of\n{told}"));
        assert!(matches!(&own, Deed::Undone(edits) if edits.len() == 1), "{own:?}");
        all += &told;
        kinds.push(kind);
    }
    let Ok(Deed::Made(step)) = heard(&all) else {
        panic!("{:?} of\n{all}", heard(&all));
    };
    assert_eq!((step.name.as_str(), step.movement), ("「何か」 \"a\"", Some(7)));
    let told: Vec<String> = step.edits.iter().map(|edit| format!("{edit:?}")).collect();
    let told: Vec<&str> = told
        .iter()
        .map(|told| told.split('(').next().unwrap_or_default())
        .collect();
    assert_eq!(told, kinds);
    // Nothing at all may be done as well.
    assert_eq!(heard("redone\n").map(edits), Ok(vec![]));
}

#[test]
fn whatever_is_changed_in_lines_is_refused_or_done() {
    let mut state = 3;
    let examples = examples();
    let mut done = 0;
    for _ in 0..3_000 {
        // Some edits, one after the other, with anything changed in their lines.
        let mut told = ["undone\n", "redone\n", "made \"a\"\n"][below(&mut state, 3)].to_owned();
        for _ in 0..=below(&mut state, 3) {
            told += &examples[below(&mut state, examples.len())].1;
        }
        let told = if below(&mut state, 4) == 0 {
            told
        } else {
            files::changed(&told, &mut |limit| below(&mut state, limit))
        };
        let mut song = the_song();
        done += usize::from(documents::hear(&mut song, &told));
    }
    println!("{done}");
    assert!(done > 100, "{done}");
}

#[test]
fn lines_that_are_told_otherwise_are_refused() {
    for (told, line, what) in [
        ("", 1, Fault::End),
        ("made \"a\"", 1, Fault::End),
        ("made a\n", 1, Fault::Text),
        ("made \"a\" x=1\n", 1, Fault::Surplus),
        ("done\n", 1, Fault::Word),
        ("undone \"a\"\n", 1, Fault::Surplus),
        ("undone\nthings\n", 2, Fault::Word),
        ("undone\n\n", 2, Fault::Missing),
        ("undone\nnodes\n+node #1 lane", 3, Fault::End),
        ("undone\nnodes of=#40 of=#41\n", 2, Fault::Twice),
        ("undone\nnodes x=1\n", 2, Fault::Surplus),
        ("undone\nnodes #40\n", 2, Fault::Surplus),
        // Each number has one form, and each entry its place.
        ("undone\npoints #2\n+point 0 0800.0\n", 3, Fault::Word),
        ("undone\npoints #2\n+ point 0 800.0\n", 3, Fault::Word),
        ("undone\npoints #2\n+point 4 800.0\n+point 0 800.0\n", 3, Fault::Word),
        ("undone\npoints #2\n+point 0 800.0\n-point 0\n", 2, Fault::Twice),
        ("undone\npoints #2\n-point 0 800.0\n", 2, Fault::Surplus),
        ("undone\npoints #2\n-note #1\n", 2, Fault::Word),
        // What is not of the table comes from nowhere.
        ("undone\nnodes\n+edge #1.out #6.in\n", 3, Fault::Word),
        ("undone\nnodes\n+node #64 gain\n+definition #65\n", 4, Fault::Word),
        (
            "undone\nnodes of=#40\n+  node #64 gain\n+definition #65\n",
            4,
            Fault::Word,
        ),
        (
            "undone\nsettings #8\n+  set level 0.0\n+node #64 gain\n",
            4,
            Fault::Word,
        ),
        ("undone\nnotes #1 #11\n+layer #64\n", 3, Fault::Word),
        ("undone\nscales\n+x-of #1\n", 3, Fault::Word),
        ("undone\nby\n+by tempo #64\nnodes\n+later 1\n", 5, Fault::Word),
        ("undone\nlanes\n+mutos lane 1\n", 3, Fault::Word),
        (
            "undone\nlanes\n=lane #64\n+mutos lane 1\n+\n+lane #65 notes\n",
            2,
            Fault::Lane,
        ),
        (
            "undone\nlanes\n=lane #64\n+mutos lane 1\n+\n+lane #64 shapes\n",
            2,
            Fault::Word,
        ),
        ("undone\nlane-name #1\n+lane name=\"\"\n", 3, Fault::Word),
        ("undone\nlane-name #1\n", 2, Fault::Missing),
        ("undone\nwork\n+title \"a\"\n-title \"b\"\n", 4, Fault::Word),
    ] {
        assert_eq!(heard(told).map(edits), Err((line, what)), "{told}");
    }
}

/// Files in which something stands with each thing that this version does not know: a comment before it, attributes at the end of
/// its lines, and lines below them.
const WITH_MORE: [(&str, &str); 7] = [
    (
        "graph.txt",
        "mutos graph 1\n\n// of a lane\nnode #1 lane x-a=1\n  x-in 1\n// of a node\nnode #2 gain name=\"a\" x-b=2\n  \
         // of a row\n  row #9 x-c=1\n    x-row 1\n  by tempo #7 x-i=1\n    x-by 1\n  set level 0.5 x-d=3\n    x-set 1\n  later 1\nedge #1.out #2.in x-e=4\n  \
         x-edge 1\n\n// of a definition\ndefinition #3 x-f=5\n  input in audio x-g=6\n    x-input 1\n  node #10 gain x-h=1\n  \
         x-definition 1\n",
    ),
    (
        "scales.txt",
        "mutos scales 1\n\n// of a scale\nscale #4 x-a=1\n  up 0.0 x-b=2\n    x-up 1\n  x-in 1\n// of steps\nsteps #5 level x-c=1\n  \
         value 0.0 x-d=1\n// of a row\nrow #6 #4 0 x-e=1\n  x-row 1\n",
    ),
    (
        "canvas.txt",
        "mutos canvas 1\n\nlanes #1 x-a=1\n  x-lanes 1\n// of a place\nplace #2 0.0 1.0 x-b=1\n  x-place 1\n",
    ),
    ("settings.txt", "mutos settings 1\n\nset rate 48000 x-a=1\n  x-set 1\n"),
    (
        "meta.txt",
        "mutos meta 1\n\ntitle \"a\" x-a=1\n  x-in 1\ncreated 1999-12-31T23:59:59Z x-b=1\n  x-created 1\n",
    ),
    (
        "timelines/1/guides.txt",
        "mutos guides 1\n\nby tempo #7 x-a=1\n  x-by 1\n// of a tempo\ntempo #7 x-b=1\n  point 0 120.0 x-c=1\n    x-point 1\n  \
         x-in 1\n// of a statement\nstatement #8 #6 x-d=1\n  x-statement 1\n",
    ),
    (
        "timelines/1/lanes/1.txt",
        "mutos lane 1\n\n// of all\n\n// of the lane\nlane #1 notes x-a=1\n  x-lane 1\nlayer #11 x-b=1\n  // of a note\n  \
         note #12 0 1 C4 velocity=0.5 x-c=1\n    x-note 1\nx-behind 1\n",
    ),
];

/// A user takes everything away. A copy that is read then knows nothing of it. When all is back, it has the same files as before.
#[test]
fn what_is_not_known_of_a_thing_comes_back_with_it() {
    let own = Digest([7; 64]);
    let manifest = format!(
        "mutos project 1\n\nnext #13\nmedium sha512-{own:?} audio/wav name=\"a\" x-a=1\n  x-medium 1\nstate sha512-{own:?} x-b=1\n  \
         x-state 1\n"
    );
    let texts = WITH_MORE
        .iter()
        .map(|(path, text)| ((*path).to_owned(), text.as_bytes().to_vec()))
        .collect();
    let (manifest, texts) = Parts { manifest, texts }.sealed().expect("a manifest");
    let mut document = Document::read(manifest.clone(), texts.clone())
        .expect("a project")
        .document;
    let begun = document.write().expect("memory");
    assert_eq!((&begun.manifest, &begun.texts), (&manifest, &texts));
    let edits = vec![
        Edit::Names(Changes::one(id(2), None)),
        Edit::Edges(None, Changes::one(Sink::Node(id(2), name("in").into()), None)),
        Edit::Nodes(
            None,
            Changes::new(vec![(id(1), None), (id(2), None)]).expect("two nodes"),
        ),
        Edit::Definitions(Changes::one(id(3), None)),
        Edit::Scales(Changes::one(id(4), None)),
        Edit::Steps(Changes::one(id(5), None)),
        Edit::Rows(Changes::one(id(6), None)),
        Edit::Statements(Changes::one(id(8), None)),
        Edit::Guides(Changes::one(id(7), None)),
        Edit::GoesBy(Changes::one(Role::Tempo, None)),
        Edit::Order(vec![]),
        Edit::Lanes(Changes::one(id(1), None)),
        Edit::Places(Changes::one(id(2), None)),
        Edit::Project(Changes::one(name("rate"), None)),
        Edit::Media(Changes::one(own, None)),
        Edit::States(Changes::one(own, None)),
        Edit::Work(Work::default()),
    ];
    let mut history = History::default();
    let step = Step {
        name: String::new(),
        edits,
        movement: None,
    };
    let made = history.make(&mut document.project, step, &TestKinds);
    assert!(made.is_ok(), "{made:?}");
    let mut copy = copy_of(&document);
    for (_, text) in copy.write().expect("memory").texts.entries() {
        let text = String::from_utf8(text.clone()).expect("a text");
        // What stands with the order of the lanes stays, as there always is one, though it may be of none.
        assert!(text.lines().skip(2).all(|line| line.contains("lanes")), "{text}");
    }
    let told = document.told_undone(&history).expect("memory").expect("a step");
    history.undo(&mut document.project).expect("a step");
    let deed = Heard::read(&told).unwrap_or_else(|wrong| panic!("{wrong} of\n{told}"));
    deed.follow(&mut copy, &mut History::default()).expect("the same step");
    let ended = copy.write().expect("memory");
    assert_eq!(document.write().as_ref(), Ok(&begun));
    for (file, text) in begun.texts.entries() {
        let ended = ended.texts.get(file).map(|text| String::from_utf8_lossy(text));
        assert_eq!(ended, Some(String::from_utf8_lossy(text)), "{file}");
    }
    assert_eq!(ended, begun);
}

/// Someone does something else than what is told, or than what has been done last.
#[test]
fn what_is_undone_elsewhere_is_done_though_the_history_does_not_know_it() {
    let level = |song: &Document| {
        let nodes = &song.project.graph.network.nodes;
        let setting = nodes
            .get(&id(6))
            .and_then(|node| node.settings.get(&name("drive").into()));
        format!("{setting:?}")
    };
    let told = |how: &str, place: &str, x: &str| {
        format!("{how}\nsettings #6\n+  set drive {x}\nplaces\n+place #6 {place} 0.0\n")
    };
    let mut song = the_song();
    let mut history = History::default();
    let mut hear = |song: &mut Document, told: String| {
        let deed = Heard::read(&told).unwrap_or_else(|wrong| panic!("{wrong} of\n{told}"));
        deed.follow(song, &mut history).expect("a node");
        (history.next_to_undo().is_some(), history.next_to_redo().is_some())
    };
    assert_eq!(hear(&mut song, told("made \"a\"", "1.0", "-1.0")), (true, false));
    // That is not how the last step is undone. It is done all the same, and nothing can be undone any more.
    assert_eq!(hear(&mut song, told("undone", "2.0", "-2.0")), (false, false));
    assert!(level(&song).contains("-2.0"), "{}", level(&song));
    // This is.
    assert_eq!(hear(&mut song, told("made \"b\"", "3.0", "-3.0")), (true, false));
    let back = "undone\nplaces\n+place #6 2.0 0.0\nsettings #6\n+  set drive -2.0\n";
    assert_eq!(hear(&mut song, back.to_owned()), (false, true));
    assert!(level(&song).contains("-2.0"), "{}", level(&song));
    // Likewise of what is made again.
    assert_eq!(hear(&mut song, told("redone", "4.0", "-4.0")), (false, false));
    assert!(level(&song).contains("-4.0"), "{}", level(&song));
}

/// The lanes of a new project have come from no file.
#[test]
fn what_comes_to_a_new_lane_brings_what_is_not_known_of_it() {
    let mut document = begun();
    let told = "made \"a\"\nnotes #1 #8\n+  note #64 0 1 C4 velocity=0.5 x-a=1\n";
    let deed = Heard::read(told).expect("a note");
    deed.follow(&mut document, &mut History::default()).expect("a note");
    let texts = document.write().expect("memory").texts;
    let lane = texts
        .entries()
        .iter()
        .find(|(file, _)| file.to_string().ends_with("lanes/1.txt"));
    let own = String::from_utf8_lossy(&lane.expect("a lane").1).into_owned();
    assert!(own.contains("note #64 0 1 C4 velocity=0.5 x-a=1\n"), "{own}");
}

#[test]
fn no_number_is_given_to_a_second_thing() {
    let song = the_song();
    let [graph, timeline] = documents::edits::numbers(&song.project);
    let mut looked = 0;
    let scale: fn(Id) -> String = |id| format!("made \"a\"\nscales\n+scale #{id} name=\"a\"\n");
    let node: fn(Id) -> String = |id| format!("made \"a\"\nnodes\n+node #{id} gain\n");
    let (scales, nodes) = (&song.project.timeline.scales, &song.project.graph.network.nodes);
    let of_timeline = timeline
        .into_iter()
        .filter(|id| scales.get(id).is_none())
        .map(|id| (id, scale));
    let of_graph = graph
        .into_iter()
        .filter(|id| nodes.get(id).is_none())
        .map(|id| (id, node));
    for (id, told) in of_timeline.chain(of_graph) {
        let mut song = the_song();
        let deed = Heard::read(&told(id)).expect("a thing");
        let followed = deed.follow(&mut song, &mut History::default()).map(|_| ());
        assert_eq!(followed, Err(Refused::Number(id)), "{id}");
        looked += 1;
    }
    assert!(looked > 30, "{looked}");
}

/// Someone has copied a lane by hand, with the numbers of its notes. What tells of these can be followed, but none comes to be there
/// once more.
/// A lane may come back whose file is missing here, or is one that this version does not know. Then that file makes way.
#[test]
fn a_lane_takes_the_place_of_a_file_of_its_number() {
    let path = "timelines/1/lanes/2.txt";
    let (manifest, texts) = song().sealed().expect("a manifest");
    for is_missing in [true, false] {
        let texts = texts
            .entries()
            .iter()
            .filter(|(file, _)| !is_missing || file.to_string() != path);
        let texts = texts.map(|(file, bytes)| {
            let bytes = if file.to_string() == path {
                b"mutos lane 1\n\nlane #2 shapes\n".to_vec()
            } else {
                bytes.clone()
            };
            (file.clone(), bytes)
        });
        let texts = Table::of(texts.collect()).expect("different files");
        let mut document = Document::read(manifest.clone(), texts).expect("a project").document;
        assert!(document.project.timeline.lanes.get(&id(2)).is_none());
        let told = "made \"a\"\nlanes\n=lane #2\n+mutos lane 1\n+\n+lane #2 control level\n+point 0 -3.0\n";
        let deed = Heard::read(told).expect("a lane");
        deed.follow(&mut document, &mut History::default())
            .expect("a lane that is not there");
        let written = document.write().expect("one file of this path");
        let own = written
            .texts
            .entries()
            .iter()
            .filter(|(file, _)| file.to_string() == path);
        let own: Vec<_> = own
            .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
            .collect();
        assert_eq!(own, ["mutos lane 1\n\nlane #2 control level\npoint 0 -3.0\n"]);
        assert_eq!(written.missing.len(), 0);
        let read = Document::read(written.manifest.clone(), written.texts.clone()).expect("a project");
        assert_eq!(read.document.write().expect("memory"), written);
    }
}

/// What the files would lose, no copy follows to.
#[test]
fn a_name_without_a_thing_is_not_followed() {
    let mut document = the_song();
    let before = document.write().expect("memory");
    let own = document.project.next;
    let deed = Heard::read(&format!("made \"a\"\nnames\n+name #{own} \"a\"\n")).expect("an edit");
    let mut history = History::default();
    assert_eq!(deed.follow(&mut document, &mut history), Err(Refused::Name(own)));
    assert_eq!(
        (document.write().expect("memory"), history.next_to_undo()),
        (before, None)
    );
    // With the thing it is right, in one step.
    let told = format!("made \"a\"\nnodes\n+node #{own} gain\nnames\n+name #{own} \"a\"\n");
    let deed = Heard::read(&told).expect("two edits");
    deed.follow(&mut document, &mut history).expect("a node and its name");
    assert_eq!(document.project.names.get(&own).map(String::as_str), Some("a"));
}

/// A line that this version does not know may tell of a thing that has a number. Nothing else gets that one, be the line heard or
/// read.
#[test]
fn the_number_of_an_unknown_line_is_not_given_again() {
    for ahead in [1, 2, 50] {
        let mut document = the_song();
        let lane = document.project.next.get();
        let own = lane + ahead;
        let told =
            format!("made \"a\"\nlanes\n=lane #{lane}\n+mutos lane 1\n+\n+lane #{lane} control level\n+later #{own}\n");
        let deed = Heard::read(&told).expect("a new lane");
        deed.follow(&mut document, &mut History::default())
            .expect("a lane that is not there");
        assert_eq!(document.project.next, id(own + 1));
        let Written { manifest, texts, .. } = document.write().expect("memory");
        let manifest = Manifest {
            next: id(lane + 1),
            ..manifest
        };
        let read = Document::read(manifest, texts).expect("a project").document;
        assert_eq!(read.project.next, id(own + 1));
    }
    // Where no number is left behind it, the line is refused.
    let (lane, last) = (the_song().project.next, u64::MAX);
    let told =
        format!("made \"a\"\nlanes\n=lane #{lane}\n+mutos lane 1\n+\n+lane #{lane} control level\n+later #{last}\n");
    assert_eq!(heard(&told).map(|_| ()), Err((2, Fault::Number)));
}

#[test]
fn a_number_that_a_hand_has_given_twice_stays_so() {
    let lane = |id: u64, layer: u64| {
        let text = format!("mutos lane 1\n\nlane #{id} notes\nlayer #{layer}\n  note #12 0 1 C4 velocity=0.5\n");
        (format!("timelines/1/lanes/{id}.txt"), text.into_bytes())
    };
    let manifest = "mutos project 1\nnext #20\n".to_owned();
    let texts = vec![lane(1, 11), lane(2, 13)];
    let (manifest, texts) = Parts { manifest, texts }.sealed().expect("a manifest");
    let mut document = Document::read(manifest, texts).expect("a project").document;
    let mut hear = |told: &str| {
        let deed = Heard::read(told).unwrap_or_else(|wrong| panic!("{wrong} of\n{told}"));
        deed.follow(&mut document, &mut History::default()).map(|_| ())
    };
    assert_eq!(
        hear("made \"a\"\nnotes #1 #11\n+  note #12 1 1 D4 velocity=0.5\n"),
        Ok(())
    );
    let again = "made \"a\"\nlayers #1\n+layer #20\n+  note #12 1 1 D4 velocity=0.5\n";
    assert_eq!(hear(again), Err(Refused::Number(id(12))));
}

/// The lines of a deed that is not done have told of nothing, and least of all of what has the number here.
#[test]
fn a_deed_that_is_not_done_leaves_nothing() {
    let mut document = the_song();
    let before = document.write().expect("memory");
    for told in [
        "made \"a\"\ndefinitions\n+definition #6\n+  input in what\n",
        "made \"a\"\nnodes\n+node #10 gain\n+  later #900\nnodes\n+node #10 gain\n+node #6 gain\n",
        "undone\nnotes #1 #99\n+  note #12 0 1 C4 velocity=0.5 x-a=1\n",
    ] {
        assert!(!documents::hear(&mut document, told), "{told}");
        assert_eq!(document.write().as_ref(), Ok(&before), "{told}");
    }
}

/// What stands with a thing that this version cannot read, may stand in no other thing of its number.
#[test]
fn what_is_not_known_goes_to_nothing_else_of_its_number() {
    let own = the_song().project.next;
    for (told, left) in [
        (
            format!(
                "nodes\n+node #{own} gain\n+  set level what\nnodes\n-node #{own}\ndefinitions\n+definition #{own}\n"
            ),
            format!("definition #{own}\n"),
        ),
        (
            format!("guides\n+tempo #{own}\n+  point 0 what\nguides\n+metres #{own}\n"),
            format!("metres #{own}\n"),
        ),
        (
            format!("steps\n+steps #{own} level\n+  value #1\nsteps\n-steps #{own}\nscales\n+scale #{own}\n"),
            format!("scale #{own}\n"),
        ),
    ] {
        let mut document = the_song();
        let heard = Heard::read(&format!("made \"a\"\n{told}")).unwrap_or_else(|wrong| panic!("{wrong} of\n{told}"));
        let mut history = History::default();
        heard.follow(&mut document, &mut history).expect("a step");
        let written = document.write().expect("memory");
        let texts = written.texts.entries().iter();
        let all: String = texts.map(|(_, text)| String::from_utf8_lossy(text)).collect();
        assert!(all.contains(&left) && !all.contains("what"), "{all}");
        let again =
            Document::read(written.manifest, written.texts).unwrap_or_else(|wrong| panic!("{wrong:?} of\n{all}"));
        // The song itself has one line with something that this version does not know.
        assert_eq!(again.notices.len(), 1, "{all}");
    }
    // A lane of another sort takes the place of one, and makes way for it again.
    let (manifest, texts) = song().sealed().expect("a manifest");
    let texts = texts.into_entries().into_iter().map(|(file, mut text)| {
        if file.to_string().ends_with("lanes/1.txt") {
            text.extend(b"layer what\n");
        }
        (file, text)
    });
    let texts = Table::of(texts.collect()).expect("different files");
    let mut document = Document::read(manifest, texts).expect("a project").document;
    let before = document.write().expect("memory");
    let lane = begun().project.timeline.lanes.into_entries().into_iter();
    let control = lane
        .map(|(_, lane)| lane)
        .find(|lane| matches!(lane.content, Content::Control(_)));
    let step = Step {
        name: String::new(),
        edits: vec![Edit::Lanes(Changes::one(id(1), control))],
        movement: None,
    };
    let mut history = History::default();
    history.make(&mut document.project, step, &TestKinds).expect("a lane");
    let written = document.write().expect("memory");
    assert!(Document::read(written.manifest, written.texts).is_ok());
    history.undo(&mut document.project).expect("a step");
    document.project.next = before.manifest.next;
    assert_eq!(document.write(), Ok(before));
}

/// What cannot be read, and what is needed for the sound, goes with what is told of a deed.
#[test]
fn what_cannot_be_read_and_what_is_marked_is_heard_as_it_is_told() {
    let told = "made \"a\"\nsettings #7\n+  !set later 5:5 x-a=1\n+  set level#8 table:1\n+    cells 1\ndefinitions\n\
                +!definition #900\n+  !input a scene\n+    cells 2\n+  parameter a tables default=1\n";
    let mut song = the_song();
    let mut history = History::default();
    let heard = Heard::read(told).unwrap_or_else(|wrong| panic!("{wrong} of\n{told}"));
    heard.follow(&mut song, &mut history).expect("two edits");
    let texts = song.write().expect("memory").texts;
    let graph = texts.entries().iter().find(|(file, _)| file.to_string() == "graph.txt");
    let graph = String::from_utf8_lossy(&graph.expect("the graph").1).into_owned();
    for piece in [
        "\n  !set later 5:5 x-a=1\n",
        "\n  set level#8 table:1\n    cells 1\n",
        "\n!definition #900\n  !input a scene\n    cells 2\n  parameter a tables default=1\n",
    ] {
        assert!(graph.contains(piece), "{piece} in\n{graph}");
    }
    assert_eq!(copy_of(&song).write(), song.write());
    // It goes and comes back as a whole.
    let undone = song.told_undone(&history).expect("memory").expect("a step");
    history.undo(&mut song.project).expect("a step");
    let redone = song.told_redone(&history).expect("memory").expect("a step");
    assert!(
        undone.contains("-set later\n") && redone.contains("+  !set later 5:5 x-a=1\n"),
        "{undone}{redone}"
    );
}

/// A number that stands for one with a point is told as it is, and a copy has it so.
#[test]
fn a_value_is_heard_as_it_is_told() {
    let mut song = the_song();
    let mut copy = copy_of(&song);
    let mut history = History::default();
    let told =
        "made \"a\"\npoints #2\n+point 1 800 line 900\ndefinitions\n+definition #900\n+  input in level default=-3\n";
    for document in [&mut song, &mut copy] {
        let heard = Heard::read(told).expect("two edits");
        heard.follow(document, &mut history).expect("a step");
    }
    let written = song.write().expect("memory");
    assert_eq!(copy.write().as_ref(), Ok(&written));
    let texts = written.texts.entries().iter();
    let all: String = texts.map(|(_, text)| String::from_utf8_lossy(text)).collect();
    assert!(
        all.contains("\npoint 1 800 line 900\n") && all.contains("  input in level default=-3\n"),
        "{all}"
    );
    assert_eq!(copy_of(&song), song);
}

/// Someone else may know other things of it.
#[test]
fn what_is_told_of_a_whole_lane_takes_the_place_of_what_was_known() {
    let mut song = the_song();
    for more in [
        "// one\n+\n+lane #2 control level x-a=1\n+  x-in 1\n",
        "// two\n+\n+lane #2 control level\n",
    ] {
        let told = format!("undone\nlanes\n=lane #2\n+mutos lane 1\n+\n+{more}");
        let deed = Heard::read(&told).unwrap_or_else(|wrong| panic!("{wrong} of\n{told}"));
        deed.follow(&mut song, &mut History::default()).expect("a lane");
        let texts = song.write().expect("memory").texts;
        let lane = texts
            .entries()
            .iter()
            .find(|(file, _)| file.to_string().ends_with("lanes/2.txt"));
        let own = String::from_utf8_lossy(&lane.expect("a lane").1).into_owned();
        assert_eq!(own, format!("mutos lane 1\n\n{more}").replace("\n+", "\n"));
    }
}

/// Of a step whose edits build upon one another: the values of a lane that the step has made itself.
#[test]
fn a_step_tells_of_what_it_has_made_itself() {
    let lane = |id, rest: &str| format!("=lane #{id}\n+mutos lane 1\n+\n+lane #{id} {rest}\n");
    // The lane 64 is of levels at first, and then goes and comes again.
    let told = format!(
        "made \"a\"\nnodes\n+node #64 lane\n+node #65 lane\nlanes\n{}lanes\n-lane #64\nlanes\n{}lanes\n{}+clip #66 beat 0 \
         anchor=0 from=0 to=1 level=0.0\n+  values #64\n+    point 0 inf\norder\n+lanes #59 #1 #3 #2 #64 #65\npoints #64\n\
         +point 0 inf\n+point 4 on\nclip-controls #3 #30\n+  values #64\n+    point 0 on\n",
        lane(64, "control level"),
        lane(64, "control choice(inf,on)"),
        lane(65, "audio mono"),
    );
    let mut song = the_song();
    let deed = Heard::read(&told).unwrap_or_else(|wrong| panic!("{wrong} of\n{told}"));
    let mut history = History::default();
    deed.follow(&mut song, &mut history).expect("a step");
    assert_eq!(copy_of(&song), song);
    let undone = song.told_undone(&history).expect("memory").expect("a step");
    assert_eq!(heard(&undone).map(|_| ()), Ok(()));
}

#[test]
fn the_seeds_and_the_inputs_that_once_failed_hold_it_too() {
    for kind in ["seeds", "regressions"] {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/deeds"));
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries {
            let entry = entry.expect("a directory entry");
            let is_done = documents::deeds(&std::fs::read(entry.path()).expect("an input"));
            // What each seed tells is done, but for the one that tells of nothing.
            let is_wrong = entry.file_name() == "lines-that-tell-of-nothing";
            assert!(kind != "seeds" || is_done != is_wrong, "{}", entry.path().display());
        }
    }
}
