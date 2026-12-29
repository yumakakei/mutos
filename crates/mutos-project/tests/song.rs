// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A short song in the format of the project files: every file is read, is right, and written again byte by byte as it was.

use std::collections::TryReserveError;
use std::fmt::Write as _;

use mutos_edit::Moment;
use mutos_graph::{
    Constant, Constants, Domain, Entrance, Fraction, Id, Input, Interface, Kind, Kinds, Layout, Name, Node, Output,
    Parameter, Real, Role, Setting, Slot, Space, Table, Takes, Unit, Value,
};
use mutos_hash::sha512;
use mutos_project::{
    CanvasFile, Fault, File, GraphFile, GuidesFile, LaneFile, Manifest, MetaFile, Notice, Number, Numbering, Read,
    ScalesFile, SettingsFile, Wrong,
};
use mutos_timeline::{Beats, Content, Lane, Letter, Rational, Timeline};

const GRAPH: &str = include_str!("data/song/graph.txt");
const SCALES: &str = include_str!("data/song/scales.txt");
const CANVAS: &str = include_str!("data/song/canvas.txt");
const SETTINGS: &str = include_str!("data/song/settings.txt");
const META: &str = include_str!("data/song/meta.txt");
const MANIFEST: &str = include_str!("data/song/manifest.txt");
const GUIDES: &str = include_str!("data/song/timelines/1/guides.txt");
const LANES: [(u64, &str); 4] = [
    (1, include_str!("data/song/timelines/1/lanes/1.txt")),
    (2, include_str!("data/song/timelines/1/lanes/2.txt")),
    (3, include_str!("data/song/timelines/1/lanes/3.txt")),
    (59, include_str!("data/song/timelines/1/lanes/59.txt")),
];

fn id(number: u64) -> Id {
    Id::new(number).expect("a number")
}

fn name(text: &str) -> Name {
    Name::new(text).expect("a name")
}

/// What a file holds in which nothing is unknown.
fn known<T>(read: Result<Read<T>, Wrong>) -> T {
    let Read { file, notices } = read.expect("a file");
    assert_eq!(notices, []);
    file
}

fn lane(text: &str) -> LaneFile {
    known(LaneFile::read(text))
}

/// The timeline of the song.
fn timeline() -> Timeline {
    let mut lanes = Table::default();
    for (number, text) in LANES {
        let file = lane(text);
        assert_eq!((file.id, file.write().as_deref()), (id(number), Ok(text)));
        let lane = file.lane.expect("a lane of a known sort");
        lanes.insert(file.id, lane).expect("memory for a lane");
    }
    let (guides, scales) = (known(GuidesFile::read(GUIDES)), known(ScalesFile::read(SCALES)));
    assert_eq!(guides.write().as_deref(), Ok(GUIDES));
    assert_eq!(scales.write().as_deref(), Ok(SCALES));
    let canvas = known(CanvasFile::read(CANVAS));
    assert_eq!(canvas.write().as_deref(), Ok(CANVAS));
    Timeline {
        scales: scales.scales,
        steps: scales.steps,
        rows: scales.rows,
        statements: guides.statements,
        guides: guides.guides,
        goes_by: guides.goes_by,
        lanes,
        order: canvas.lanes,
    }
}

#[test]
fn every_file_of_a_song_comes_back() {
    let timeline = timeline();
    assert_eq!(timeline.check().map(|_| ()), Ok(()));
    let graph = GraphFile::read(GRAPH).expect("a graph");
    // The attributes of the plugin, of which this version knows nothing, are told together.
    let (line, why, is_vital) = (6, None, false);
    assert_eq!(graph.notices, [Notice { line, why, is_vital }]);
    let graph = graph.file;
    assert_eq!(graph.write().as_deref(), Ok(GRAPH));
    // The nodes of the lanes are those of the timeline, but for the marks, which are not heard.
    for (id, lane) in timeline.lanes.entries() {
        assert_eq!(
            graph.graph.network.nodes.get(id).is_some(),
            lane.output().is_some(),
            "{id}"
        );
    }
    let named = |number| graph.names.get(&id(number)).map(String::as_str);
    assert_eq!(
        [named(6), named(8), named(10)],
        [Some("歌の処理"), Some("ピアノ"), None]
    );
    let meta = known(MetaFile::read(META));
    assert_eq!(meta.write().as_deref(), Ok(META));
    assert_eq!(meta.work.created.map(Moment::seconds), Some(1_798_167_600));
    let of = |what: &str| {
        let entries = meta.work.entries.iter().filter(|entry| entry.name.as_str() == what);
        entries.map(|entry| entry.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!(
        (of("title"), of("author").len()),
        (vec!["夕立".to_owned(), "Evening shower".to_owned()], 2)
    );
    let settings = known(SettingsFile::read(SETTINGS));
    assert_eq!(settings.write().as_deref(), Ok(SETTINGS));
    let rate = Constant::Value(Value::Whole(48_000));
    assert_eq!(settings.settings.get(&name("rate")), Some(&rate));
}

#[test]
fn the_song_means_what_it_says() {
    let timeline = timeline();
    let lane = timeline.lanes.get(&id(1)).expect("a lane");
    let Content::Notes(notes) = &lane.content else {
        panic!("a lane of notes");
    };
    let note = |number| {
        let mut all = notes
            .layers
            .entries()
            .iter()
            .flat_map(|(_, layer)| layer.notes.entries());
        &all.find(|(own, _)| *own == id(number)).expect("a note").1
    };
    // A note that tells a number and no name is written as the key of the song has it: by B♭ in D minor, a little lower than
    // that, as D lies higher in the tuning of the lane than in equal semitones.
    let written = timeline.spelling(lane, note(17)).expect("a spelling");
    assert_eq!(written.letter(), Letter::B);
    assert!((-1.1..-1.0).contains(&written.alteration()), "{written:?}");
    // Names go with the tuning of the lane, in which A has 442 Hz and thirds are pure, and numbers do not.
    let height = |number| timeline.height(lane, note(number)).expect("a height").hi;
    assert!((height(21) - 69.0 - 12.0 * (442.0_f64 / 440.0).log2()).abs() < 1e-12);
    assert!((height(16) - 69.0).abs() < 1e-12);
    assert_eq!(note(58).pitch, None);
    // The first note is the last but one of the row, which is turned and read backwards.
    assert_eq!(timeline.number_of(note(12).rows[0]), Some(3));
    assert_eq!(timeline.goes_by.get(&Role::Key), Some(&id(54)));
    // What there is to say of scales.
    let about = |number| &timeline.scales.get(&id(number)).expect("a scale").about;
    assert!(about(47).names().eq(["メジャー", "イオニア旋法"]) && about(47).source.is_empty());
    assert_eq!(
        (about(48).source.as_str(), about(48).names().count()),
        ("MaqamWorld", 0)
    );
    assert!(about(48).note.starts_with("第 7 音"));
    // Of a list and of a row nothing is told but their names: what else stands there is of a later version.
    let file = "mutos scales 1\n\nsteps #1 linear/beats source=\"a\"\n  value 1.0\nrow #2 #1 0 also=\"b\" note=\"c\"\n";
    let read = ScalesFile::read(file).expect("scales");
    assert_eq!((read.file.write().as_deref(), read.notices.len()), (Ok(file), 2));
}

/// The kinds of nodes of the song: what they take and give. The instrument is a plugin, of which this version knows nothing.
struct SongKinds(Table<Id, Lane>);

impl Kinds for SongKinds {
    fn serves(&self, guide: Id, role: &Role) -> bool {
        timeline().serves(role, guide)
    }

    fn interface(&self, id: Id, node: &Node, set: Constants<'_>) -> Result<Option<Interface>, TryReserveError> {
        let slot = |text| Slot::from(name(text));
        let of_row = |text, row: &Id| Slot {
            row: Some(*row),
            ..slot(text)
        };
        let audio = || Input::Audio(Takes::Own);
        let level = || Input::Control {
            space: Space::Decibels,
            default: Value::Number(Real::ZERO),
        };
        let frequency = || Input::Control {
            space: Space::Logarithmic(Unit::Hertz),
            default: Value::Number(Real::new(1000.0).expect("a number")),
        };
        let parameter = |domain, default| Parameter { domain, default };
        let order = parameter(
            Domain::Values(Space::Whole(Unit::One)),
            Constant::Value(Value::Whole(2)),
        );
        let stereo = Layout::named("stereo")?.expect("a layout");
        let layout = parameter(Domain::Layouts, Constant::Layout(stereo));
        let shape = parameter(Domain::Curves, Constant::Value(Value::Choice(name("none"))));
        let own = || vec![(slot("out"), Output::Audio(None))];
        let kind = match &node.kind {
            Kind::BuiltIn(kind) => kind.as_str(),
            Kind::Lane | Kind::Subgraph(_) => "lane",
        };
        let (inputs, outputs, parameters) = match kind {
            "lane" => match self.0.get(&id).and_then(Lane::output) {
                Some(output) => (vec![], vec![(slot("out"), output)], vec![]),
                None => return Ok(None),
            },
            "lowpass" | "highpass" => {
                let inputs = vec![(slot("in"), audio()), (slot("cutoff"), frequency())];
                (inputs, own(), vec![(slot("order"), order)])
            }
            "waveshaper" => {
                let inputs = vec![(slot("in"), audio()), (slot("drive"), level())];
                (inputs, own(), vec![(slot("shape"), shape)])
            }
            "mixer" => {
                let rows = node.rows.iter();
                let inputs = rows.flat_map(|row| [(of_row("in", row), audio()), (of_row("level", row), level())]);
                (inputs.collect(), own(), vec![])
            }
            "upmix" => {
                let Constant::Layout(to) = set.of(&slot("layout"), &layout) else {
                    panic!("a layout is no layout");
                };
                (
                    vec![(slot("in"), audio())],
                    vec![(slot("out"), Output::Audio(Some(to)))],
                    vec![(slot("layout"), layout)],
                )
            }
            "device-output" => (vec![(slot("in"), audio())], vec![], vec![]),
            _ => return Ok(None),
        };
        Ok(Some(Interface {
            inputs: Table::of(inputs).expect("ports of different names"),
            outputs: Table::of(outputs).expect("ports of different names"),
            parameters: Table::of(parameters).expect("parameters of different names"),
            goes_by: Table::default(),
        }))
    }
}

#[test]
fn the_graph_of_the_song_is_right() {
    let kinds = SongKinds(timeline().lanes);
    let graph = |text: &str| GraphFile::read(text).expect("a graph").file.graph;
    let song = graph(GRAPH);
    let checked = song.check(&kinds).expect("no problem");
    let nodes = checked.expand().expect("memory for a few nodes");
    // The three lanes, the nodes of the uppermost network but for the instance, and the two within that.
    assert_eq!(nodes.nodes().len(), 10);
    let mono = nodes.nodes().iter().position(|leaf| leaf.id.get() == 41);
    let expected = Layout::named("mono").expect("memory for a channel");
    assert_eq!(mono.and_then(|at| nodes.layout(at)), expected.as_ref());
    // Without the node that makes stereo of the voice, a mixer would get both.
    let stereo = GRAPH
        .replace("node #4 vst3", "node #4 upmix")
        .replace("edge #1.out #4.notes\n", "");
    assert!(graph(&stereo).check(&kinds).is_ok());
    let straight = stereo.replace("edge #43.out #7.in#9", "edge #6.out #7.in#9");
    assert!(graph(&straight).check(&kinds).is_err());
}

fn sealed(all: &str) -> String {
    format!("{all}end sha512-{:?}\n", mutos_graph::Digest(sha512(all.as_bytes())))
}

#[test]
fn the_manifest_has_the_digest_of_every_file_and_its_own() {
    let manifest = known(Manifest::read(MANIFEST));
    assert_eq!(manifest.write().as_deref(), Ok(MANIFEST));
    let files = [
        (File::Graph, GRAPH),
        (File::Scales, SCALES),
        (File::Canvas, CANVAS),
        (File::Settings, SETTINGS),
        (File::Meta, META),
        (File::Guides(Number::FIRST), GUIDES),
    ];
    let lanes = LANES.map(|(number, text)| (File::Lane(Number::FIRST, id(number)), text));
    let digests = files.into_iter().chain(lanes);
    let digests = digests.map(|(file, text)| (file, mutos_graph::Digest(sha512(text.as_bytes()))));
    assert_eq!(manifest.files.entries(), digests.collect::<Vec<_>>());
    // Every medium of the clips is there, and one that is no sound.
    let Some(Content::Audio(audio)) = lane(LANES[2].1).lane.map(|lane| lane.content) else {
        panic!("a lane of audio");
    };
    let takes = audio.clips.entries().iter().flat_map(|(_, clip)| clip.takes.entries());
    for (id, take) in takes {
        let medium = manifest.media.get(&take.medium).expect("a medium");
        assert!(medium.kind.as_str() == "audio" && medium.sound.is_some(), "{id}");
    }
    let mut media = manifest.media.entries().iter().map(|(_, medium)| medium);
    assert!(media.any(|medium| medium.kind.as_str() == "image" && medium.sound.is_none()));
    let last = MANIFEST.lines().count();
    let wrong = |text: &str| Manifest::read(text).map_err(|wrong| (wrong.line, wrong.what)).err();
    let changed = MANIFEST.replace("next #64", "next #65");
    assert_eq!(wrong(&changed), Some((last, Fault::Digest)));
    assert_eq!(wrong(&MANIFEST[..MANIFEST.len() - 1]), Some((last, Fault::End)));
    let (cut, _) = MANIFEST.rsplit_once("end ").expect("a last line");
    assert_eq!(wrong(cut), Some((last - 1, Fault::End)));
}

#[test]
fn a_manifest_passes_over_nothing_that_it_knows() {
    let digest = "0".repeat(128);
    let read = |line: &str| Manifest::read(&sealed(&format!("mutos project 1\nnext #1\n{line}\n")));
    for (line, what) in [
        (format!("file ../graph.txt sha512-{digest}"), Fault::Word),
        (format!("file graph sha512-{digest}"), Fault::Word),
        (format!("file media/x.txt sha512-{digest}"), Fault::Word),
        // A digest has one form, as the names of files on some systems do not tell capitals from others.
        (format!("file graph.txt sha512-{}", "A".repeat(128)), Fault::Word),
        (format!("medium sha512-{digest} wav"), Fault::Word),
        (format!("medium sha512-{digest} audio/wav channels=2"), Fault::Missing),
        (
            format!("medium sha512-{digest} audio/wav channels=2 frames=1 rate=0"),
            Fault::Number,
        ),
        ("next #2".to_owned(), Fault::Twice),
    ] {
        assert_eq!(read(&line).err(), Some(Wrong { line: 3, what }), "{line}");
    }
    // A file of another name is kept, and so is a line of another kind.
    let line = format!("file x-notes/today.txt sha512-{digest}");
    let manifest = known(read(&line));
    assert_eq!(manifest.files.entries()[0].0.to_string(), "x-notes/today.txt");
    let later = read(&format!("!archive sha512-{digest}")).expect("a manifest");
    let (line, why, is_vital) = (3, None, true);
    assert_eq!(later.notices, [Notice { line, why, is_vital }]);
}

#[test]
fn what_is_written_by_hand_needs_no_numbers() {
    let file = "mutos lane 1\nlane #1 notes\nlayer\nnote 0 1 C4\nnote #7 1 1 D4\nnote 2 1 E4\nuse 0 #3\n";
    // Above all that the files have, and from the project's next one on.
    let mut numbers = Numbering::after(id(5), [file, "mutos graph 1\nnode #1 lane\n"]);
    assert_eq!(numbers.next(), Some(id(8)));
    let lane = known(LaneFile::read_with(file, &mut numbers));
    let numbered = "mutos lane 1\n\n\
                    lane #1 notes\n\
                    layer #8\n\
                    \x20 note #7 1 1 D4 velocity=0.5\n\
                    \x20 note #9 0 1 C4 velocity=0.5\n\
                    \x20 note #10 2 1 E4 velocity=0.5\n\
                    use 0 #3\n";
    assert_eq!(lane.write().as_deref(), Ok(numbered));
    assert_eq!(numbers.next(), Some(id(11)));
    let graph = "mutos graph 1\nnode #1 mixer\nrow name=\"a\"\n";
    let graph = known(GraphFile::read_with(graph, &mut numbers));
    assert_eq!(graph.names.get(&id(11)).map(String::as_str), Some("a"));
    // Behind the last number that there is, there are none to give.
    let after = |file| Numbering::after(id(1), [file]).next();
    assert_eq!(
        [after("#18446744073709551615"), after("#99999999999999999999 #a #")],
        [None, Some(id(1))]
    );
}

#[test]
fn what_is_not_known_stays_with_all_that_belongs_to_it() {
    let file = "mutos lane 1\n\n\
                // whose lane it is\n\n\
                lane #1 notes name=\"a\" colour=red\n\
                layer #2\n\
                \x20 // the first note\n\
                \x20 note #3 0 1 C4 velocity=1.0 lyric=\"la la\" colour=red\n\
                \x20   own pitch glide=on\n\
                \x20     point 0 1.0 soft=1\n\
                \x20       why \"it sounds better\"\n\
                \x20     point 1 1.0 spline 0.5 2.0\n\
                \x20   ornament trill 1/2\n\
                \x20     note #3 this is no note\n\
                \x20       own of the ornament\n\
                \x20 swing 2/3\n\
                use 0 #2\n\
                marker 4 \"B\"\n\
                // the end\n";
    let read = LaneFile::read(file).expect("a lane");
    assert_eq!(read.file.write().as_deref(), Ok(file));
    let told: Vec<(usize, Option<Fault>)> = read.notices.iter().map(|notice| (notice.line, notice.why)).collect();
    let expected = [
        (5, None),
        (8, None),
        (9, None),
        (10, None),
        (11, None),
        (12, Some(Fault::Word)),
        (13, None),
        (16, None),
        (18, None),
    ];
    assert_eq!(told, expected);
    // It comes to where it belongs, however it stood.
    let mixed = "mutos lane 1\r\nmarker 4 \"B\"\nlane   #1\tnotes colour=red name=\"a\"\n// one\nlayer #2\n\nnote #3 0 2/2 C4\n";
    let lane = LaneFile::read(mixed).expect("a lane").file.write().expect("memory");
    let expected = "mutos lane 1\n\nlane #1 notes name=\"a\" colour=red\n// one\nlayer #2\n  note #3 0 1 C4 velocity=0.5\nmarker 4 \"B\"\n";
    assert_eq!(lane, expected);
}

#[test]
fn an_empty_line_parts_comments_but_no_line_from_its_parts() {
    let file = "mutos graph 1\n\n\
                node #1 lane\n\
                // of nobody\n\n\
                // of the second one\n\
                node #2 lane\n";
    let written = "mutos graph 1\n\n\
                   node #1 lane\n\
                   // of the second one\n\
                   node #2 lane\n\
                   // of nobody\n";
    let read = known(GraphFile::read(file));
    assert_eq!(read.write().as_deref(), Ok(written));
    // What stands further in than a line that is not known is a part of it, though it looks like a note.
    let file = "mutos lane 1\n\n\
                lane #1 notes\n\
                layer #2\n\
                \x20 ornament trill\n\n\
                \x20   note #3 0 1 C4\n";
    let read = LaneFile::read(file).expect("a lane").file;
    assert_eq!(read.write(), Ok(file.replace("trill\n\n", "trill\n")));
    let Some(Content::Notes(notes)) = read.lane.map(|lane| lane.content) else {
        panic!("a lane of notes");
    };
    assert!(notes.layers.entries()[0].1.notes.is_empty());
}

/// Whoever takes a line out by making a comment of it may write that at the margin. It ends nothing there, and what stands
/// below it is no part of it.
#[test]
fn a_comment_ends_nothing_and_has_no_parts() {
    let graph = "mutos graph 1\n\n\
                 node #1 filter\n\
                 \x20 set taps numbers:2\n\
                 \x20   numbers 0.0 0.5\n\
                 //  numbers 1.0 0.25\n\
                 \x20   // the last one\n\
                 \x20     numbers 2.0 0.5\n\
                 // of the next node\n\
                 node #2 gain\n";
    let expected = "mutos graph 1\n\n\
                    node #1 filter\n\
                    \x20 set taps numbers:2\n\
                    \x20   numbers 0.0 0.5\n\
                    \x20   numbers 2.0 0.5\n\
                    \x20   //  numbers 1.0 0.25\n\
                    \x20   // the last one\n\
                    // of the next node\n\
                    node #2 gain\n";
    for file in [graph, expected] {
        assert_eq!(known(GraphFile::read(file)).write().as_deref(), Ok(expected), "{file}");
    }
    // An empty line parts it from what comes next, and one below a list that is kept as a whole is no part of that either.
    let both = graph.replace("the next node\n", "both\n\n");
    let written = known(GraphFile::read(&both)).write().expect("memory");
    assert!(written.ends_with("node #2 gain\n// of both\n"), "{written}");
    let strange = graph.replace("2.0 0.5", "2.0 what");
    let read = GraphFile::read(&strange).expect("a graph");
    let written = read.file.write().expect("memory");
    assert_eq!(read.notices.len(), 1);
    assert!(
        written.ends_with("      numbers 2.0 what\n// of the next node\nnode #2 gain\n"),
        "{written}"
    );
    // Nor has a line that is not known what comes behind another one of the list.
    let file = "mutos settings 1\n\nset shape curve:\n  later 1\n  point 0.0 0.0\n      set rate 1\n";
    let read = SettingsFile::read(file).expect("settings");
    assert_eq!((read.file.settings.len(), read.notices.len()), (2, 1));
    // The same in a curve and in a metre whose groups have lines of their own.
    let settings =
        "mutos settings 1\n\nset shape curve:\n  point 0.0 0.0\n//point 0.5 0.0\n  point 1.0 1.0\n// all\nset rate 1\n";
    let expected = "mutos settings 1\n\nset rate 1\nset shape curve:\n  point 0.0 0.0\n  point 1.0 1.0\n  //point 0.5 0.0\n// all\n";
    assert_eq!(known(SettingsFile::read(settings)).write().as_deref(), Ok(expected));
    let metres = "mutos guides 1\n\nmetres #1\n  metre 0\n    group 3/8 name=\"a\"\n// group 2/8\n    group 2/4\n// two\nmetres #2\n";
    let expected = "mutos guides 1\n\nmetres #1\n  metre 0\n    group 3/8 name=\"a\"\n    group 2/4\n    // group 2/8\n// two\nmetres #2\n";
    assert_eq!(known(GuidesFile::read(metres)).write().as_deref(), Ok(expected));
}

/// What stands further in than a line that this version does not know is a part of it, and stays one where a comment comes
/// between them. That is one of its parts then.
#[test]
fn a_comment_parts_no_unknown_line_from_its_parts() {
    let graph = "mutos graph 1\n\n\
                 node #1 filter\n\
                 \x20 set gain 1.0\n\
                 later 1\n\
                 //  more 2\n\
                 // and\n\
                 \x20   more 3\n\
                 // of the next node\n\
                 node #2 gain\n";
    let expected = "mutos graph 1\n\n\
                    node #1 filter\n\
                    \x20 set gain 1.0\n\
                    // of the next node\n\
                    node #2 gain\n\
                    later 1\n\
                    \x20//  more 2\n\
                    \x20// and\n\
                    \x20   more 3\n";
    for file in [graph, expected] {
        let read = GraphFile::read(file).expect("a graph");
        assert_eq!(
            (read.file.write().as_deref(), read.notices.len()),
            (Ok(expected), 1),
            "{file}"
        );
    }
    // An empty line parts the comment from what comes next, but not the lines from one another.
    let parted = graph.replace("// and\n", "// and\n\n");
    let written = GraphFile::read(&parted).expect("a graph").file.write().expect("memory");
    let kept = "later 1\n    more 3\n//  more 2\n// and\n";
    assert!(written.ends_with(kept), "{written}");
    // The same among the lines of a list.
    let settings = "mutos settings 1\n\n\
                    set shape curve:\n\
                    \x20 point 0.0 0.0\n\
                    \x20 later 1\n\
                    //  more 2\n\
                    \x20 // and\n\
                    \x20   more 3\n\
                    \x20 point 1.0 1.0\n";
    let expected = "mutos settings 1\n\n\
                    set shape curve:\n\
                    \x20 point 0.0 0.0\n\
                    \x20 point 1.0 1.0\n\
                    \x20 later 1\n\
                    \x20  //  more 2\n\
                    \x20  // and\n\
                    \x20   more 3\n";
    for file in [settings, expected] {
        let read = SettingsFile::read(file).expect("settings");
        assert_eq!(
            (read.file.write().as_deref(), read.notices.len()),
            (Ok(expected), 1),
            "{file}"
        );
    }
}

/// Of a graph whose uppermost network has nothing in it, what stands by itself comes before all else.
#[test]
fn a_comment_stands_still_before_the_first_definition() {
    let expected = "mutos graph 1\n\n// a\n\ndefinition #40\n  input in audio\n";
    for file in [
        "mutos graph 1\ndefinition #40\n  input in audio\n// a\n",
        "mutos graph 1\n  // a\ndefinition #40\ninput in audio\n",
        expected,
    ] {
        let read = known(GraphFile::read(file));
        assert_eq!(read.write().as_deref(), Ok(expected), "{file}");
        assert_eq!(known(GraphFile::read(expected)), read, "{file}");
    }
    // One before a line that this version does not know stays with it. That line is no comment, and its number is not given
    // again.
    let file = "mutos graph 1\n\n// a\nlater #41\n\ndefinition #40\n";
    let read = GraphFile::read(file).expect("a graph").file;
    assert_eq!(read.write().as_deref(), Ok(file));
    assert_eq!(read.kept.numbers().collect::<Vec<_>>(), [id(41)]);
    // Before the line of a lane, one may stand further in than that.
    let file = "mutos lane 1\n  // a\nlane #1 marks\n// b\nmark #2 0 1 a 1\n";
    let expected = "mutos lane 1\n\nlane #1 marks\n// b\nmark #2 0 1 a 1\n// a\n";
    for file in [file, expected] {
        assert_eq!(lane(file).write().as_deref(), Ok(expected), "{file}");
    }
}

/// What a node is set to where this version cannot read it.
fn unknown(node: &Node, slot: &str) -> Option<String> {
    match node.settings.get(&name(slot).into()) {
        Some(Setting::Constant(Constant::Unknown(text))) => Some(text.to_string()),
        _ => None,
    }
}

/// What this version cannot read is no less there: a node is set to something that it does not know, and a definition has a port
/// of which it does not know what goes through. All that stands further in belongs to that, whatever its kind.
#[test]
fn what_cannot_be_read_is_there_as_it_is_told() {
    let file = "mutos graph 1\n\n\
                node #1 filter\n\
                \x20 set gain ratio 5  4 x-a=1\n\
                \x20 set shape table:2 !later=1\n\
                \x20     cells 1 2\n\
                \x20   // what follows is no parameter of the node\n\
                \x20   set gain 1.0\n\
                \x20 !set taps @what?\n\
                \n\
                definition #2\n\
                \x20 input a scene objects=5\n\
                \x20   node #9 gain\n\
                \x20 input b level\n\
                \x20 input c\n\
                \x20 !output a scene\n\
                \x20 output b audio stereo 7\n\
                \x20 parameter a tables !default=5\n\
                \x20 parameter b linear default=what?\n";
    let Read { file: read, notices } = GraphFile::read(file).expect("a graph");
    assert_eq!(read.write().as_deref(), Ok(file));
    let told: Vec<(usize, bool, bool)> = notices
        .iter()
        .map(|notice| (notice.line, notice.why.is_some(), notice.is_vital))
        .collect();
    let of_lines = [4, 5, 5, 9, 12, 14, 15, 16, 17, 18, 19];
    assert_eq!(told.iter().map(|(line, ..)| *line).collect::<Vec<_>>(), of_lines);
    // Those that are marked, and those with such an attribute.
    let vital = told.iter().filter(|(.., is_vital)| *is_vital).map(|(line, ..)| *line);
    assert_eq!(vital.collect::<Vec<_>>(), [5, 9, 16, 18]);
    let node = read.graph.network.nodes.get(&id(1)).expect("a node");
    for (slot, text) in [
        ("gain", "ratio 5  4"),
        (
            "shape",
            "table:2\n    cells 1 2\n  // what follows is no parameter of the node\n  set gain 1.0",
        ),
        ("taps", "@what?"),
    ] {
        assert_eq!(unknown(node, slot).as_deref(), Some(text), "{slot}");
    }
    let definition = read.graph.definitions.get(&id(2)).expect("a definition");
    let inputs = definition.inputs.entries().iter().map(|(_, input)| match input {
        Entrance::Unknown(text) => text.as_str(),
        other => panic!("{other:?}"),
    });
    assert!(inputs.eq(["scene objects=5\n  node #9 gain", "level", ""]));
    let outputs = definition.outputs.entries().iter().map(|(_, output)| match output {
        Output::Unknown(text) => text.as_str(),
        other => panic!("{other:?}"),
    });
    assert!(outputs.eq(["scene", "audio stereo 7"]));
    let parameters = definition
        .parameters
        .entries()
        .iter()
        .map(|(_, own)| match &own.domain {
            Domain::Unknown(text) => text.as_str(),
            other => panic!("{other:?}"),
        });
    assert!(parameters.eq(["tables !default=5", "linear default=what?"]));
    // Once it is told otherwise, nothing is left of it but for what stands beside it.
    let mut changed = read;
    let node = changed.graph.network.nodes.get_mut(&id(1)).expect("a node");
    let one = || Setting::Constant(Constant::Value(Value::Whole(1)));
    for slot in ["gain", "shape", "taps"] {
        node.settings.insert(name(slot).into(), one()).expect("memory");
    }
    let written = changed.write().expect("memory");
    let expected = "node #1 filter\n  set gain 1 x-a=1\n  set shape 1 !later=1\n  !set taps 1\n\n";
    assert!(written.contains(expected), "{written}");
    // A row of a list may be marked, and one that cannot be read may stand no further in than the list.
    let file = "mutos settings 1\n\nset taps numbers:1\n  numbers 0.5\n  !numbers 1.0 later=1\n";
    assert_eq!(
        SettingsFile::read(file).map(|read| read.file.write()),
        Ok(Ok(file.to_owned()))
    );
    let file = "mutos settings 1\n\nset taps numbers:1\nnumbers 0.5\nnumbers half\n//numbers 1\nnumbers 2.0\n";
    let expected = "mutos settings 1\n\nset taps numbers:1\n numbers 0.5\n numbers half\n //numbers 1\n numbers 2.0\n";
    for file in [file, expected] {
        assert_eq!(
            SettingsFile::read(file).map(|read| read.file.write()),
            Ok(Ok(expected.to_owned()))
        );
    }
    // The same of a setting of the project, and of what a mark says.
    for file in [
        "mutos settings 1\n\nset rate 1:2\nset shape curve:\n  point 0.0 what\n",
        "mutos lane 1\n\nlane #1 marks\nmark #2 0 1 picture 5:5\n  what 1\n",
    ] {
        let written = SettingsFile::read(file).map(|read| read.file.write());
        let written = written.or_else(|_| LaneFile::read(file).map(|read| read.file.write()));
        assert_eq!(written, Ok(Ok(file.to_owned())));
    }
}

#[test]
fn a_line_that_cannot_be_read_is_kept_where_its_kind_belongs() {
    // A note of a later version, whose pitch this one cannot read, with its own controls. It takes no other note with it.
    let file = "mutos lane 1\n\n\
                lane #1 notes\n\
                layer #2\n\
                \x20 note #3 0 1 C4 velocity=0.5\n\
                \x20 note #5 2 1 E4 velocity=0.5\n\
                \x20 note #4 1 1 between(C4,D4)\n\
                \x20   own pitch\n\
                \x20     point 0 0.0\n";
    let read = LaneFile::read(file).expect("a lane");
    assert_eq!(read.file.write().as_deref(), Ok(file));
    let (line, why, is_vital) = (7, Some(Fault::Number), false);
    assert_eq!(read.notices, [Notice { line, why, is_vital }]);
    assert_eq!(read.file.kept.numbers().collect::<Vec<_>>(), [id(4)]);
    // Whatever its number is, that of a note that can be read is no other's.
    let again = file.replace("note #5", "note #4");
    assert_eq!(LaneFile::read(&again).err(), None);
    let twice = again.replace("between(C4,D4)", "D4");
    let (line, what) = (7, Fault::Twice);
    assert_eq!(LaneFile::read(&twice).err(), Some(Wrong { line, what }));
    // What stands no further in than such a line belongs to nothing.
    let flat = "mutos lane 1\nlane #1 notes\nlayer #2\nnote #3 0 1 what\nown pitch\npoint 0 0.0\n";
    let (line, what) = (5, Fault::Place);
    assert_eq!(LaneFile::read(flat).err(), Some(Wrong { line, what }));
    // A list with a row that cannot be read is kept as a whole, and not without that row.
    let file = "mutos graph 1\n\n\
                node #1 filter\n\
                \x20 set gain 1.0\n\
                \x20 set taps numbers:2\n\
                \x20   numbers 0.0 0.5\n\
                \x20   numbers 1.0 half\n\
                \x20   numbers 2.0 0.5\n";
    let read = GraphFile::read(file).expect("a graph");
    assert_eq!(read.file.write().as_deref(), Ok(file));
    let node = read.file.graph.network.nodes.get(&id(1)).expect("a node");
    let taps = "numbers:2\n  numbers 0.0 0.5\n  numbers 1.0 half\n  numbers 2.0 0.5";
    assert_eq!(unknown(node, "taps").as_deref(), Some(taps));
    let (line, why, is_vital) = (5, Some(Fault::Number), false);
    assert_eq!(read.notices, [Notice { line, why, is_vital }]);
    // Two short rows do not make a whole one.
    let file = "mutos graph 1\n\n\
                node #1 filter\n\
                \x20 set taps numbers:2\n\
                \x20   numbers 0.0\n\
                \x20   numbers 1.0\n";
    let read = GraphFile::read(file).expect("a graph");
    assert_eq!((read.file.write().as_deref(), read.notices.len()), (Ok(file), 1));
    // Of several faults, the first one is told.
    for (points, why) in [
        ("point 0.0\n  point 0.5 1.0 what", Fault::Missing),
        ("point 0.5 1.0 what\n  point 0.0", Fault::Word),
    ] {
        let file = format!("mutos settings 1\n\nset shape curve:\n  {points}\n");
        let notices = SettingsFile::read(&file).expect("settings").notices;
        assert_eq!(
            notices.iter().map(|notice| notice.why).collect::<Vec<_>>(),
            [Some(why)],
            "{file}"
        );
    }
    // Where no harmony begins, nothing is its lowest note.
    let file = "mutos guides 1\n\nharmony #1\n\x20 notes 0 none bass=A3\n";
    let read = GuidesFile::read(file).expect("guides");
    assert_eq!(read.file.write().as_deref(), Ok(file));
    let (line, why, is_vital) = (4, Some(Fault::Surplus), false);
    assert_eq!(read.notices, [Notice { line, why, is_vital }]);
    // It belongs to what the line before it does, and not to that line.
    let lanes = [
        "lane #1 control level\npoint 0 1.0\npoint what\n",
        "lane #1 notes\nlayer #2\n  note #3 0 1 C4 velocity=0.5\n    mark a 1\n    mark b\n",
        "lane #1 notes\nlayer #2\n  control sustain\n    point 0 1.0\n    point what\n",
    ];
    for lane in lanes {
        let file = format!("mutos lane 1\n\n{lane}");
        let read = LaneFile::read(&file).expect("a lane");
        assert_eq!(read.notices.len(), 1, "{file}");
        assert_eq!(read.file.write().as_deref(), Ok(file.as_str()));
    }
}

#[test]
fn a_lane_of_another_sort_stays_as_it_is() {
    let file = "mutos lane 1\n// a film\n\nlane #7 video 1920x1080 name=\"b\"\nlayer #8\nnote #9 0 1 what this is\n";
    let read = LaneFile::read(file).expect("a lane");
    assert_eq!((read.file.id, read.file.lane.is_none()), (id(7), true));
    assert_eq!(read.file.write().as_deref(), Ok(file));
    let (line, why, is_vital) = (4, Some(Fault::Word), true);
    assert_eq!(read.notices, [Notice { line, why, is_vital }]);
    // One that is cut is none, whatever its sort.
    let (line, what) = (6, Fault::End);
    let cut = LaneFile::read(file.trim_end()).map(|_| ());
    assert_eq!(cut, Err(Wrong { line, what }));
}

#[test]
fn what_is_vital_and_what_is_a_users_is_told_apart() {
    let file = "mutos lane 1\n\n\
                lane #1 notes x-colour=red\n\
                layer #2\n\
                \x20 note #3 0 1 C4 velocity=0.5 !tie=#4 x-seen=on\n\
                \x20 x-remark on\n\
                !warp 4 2/3\n";
    let read = LaneFile::read(file).expect("a lane");
    assert_eq!(read.file.write().as_deref(), Ok(file));
    let vital: Vec<(usize, bool)> = read
        .notices
        .iter()
        .map(|notice| (notice.line, notice.is_vital))
        .collect();
    assert_eq!(vital, [(5, true), (7, true)]);
    // A later version may mark something so that this one knows: it is that. The mark of a line stays, for others.
    let known_here = "mutos lane 1\n!lane #1 notes\n!layer #2\nnote #3 0 1 C4 !velocity=1.0\n";
    let lane = known(LaneFile::read(known_here));
    let expected = "mutos lane 1\n\n!lane #1 notes\n!layer #2\n  note #3 0 1 C4 velocity=1.0\n";
    assert_eq!(lane.write().as_deref(), Ok(expected));
}

/// A value is told by its looks alone, and stays as it is told. What it is meant for, its space tells whoever computes with it.
#[test]
fn whole_numbers_stand_for_others_and_stay_as_they_are() {
    let control = "mutos lane 1\n\nlane #1 control log/Hz\npoint 0 440 line 880\npoint 4 880.0\n";
    let read = lane(control);
    assert_eq!(read.write().as_deref(), Ok(control));
    let mut timeline = Timeline::default();
    let own = read.lane.expect("a lane");
    let Content::Control(control) = &own.content else {
        panic!("{own:?}")
    };
    let at = |beat| control.points.value_at(&control.space, Beats(Rational::from(beat)));
    let hertz = |x| Some(Value::Number(Real::new(x).expect("a number")));
    assert_eq!((at(0), at(4)), (hertz(440.0), hertz(880.0)));
    timeline.lanes.insert(read.id, own).expect("memory");
    timeline.order = vec![read.id];
    assert!(timeline.check().is_ok(), "{:?}", timeline.check());
    let graph =
        "mutos graph 1\n\ndefinition #1\n  input in log/Hz default=440\n  parameter length linear/s default=1\n";
    let read = known(GraphFile::read(graph));
    assert_eq!(read.write().as_deref(), Ok(graph));
    assert!(read.graph.check(&SongKinds(Table::EMPTY)).is_ok());
    let steps = "mutos scales 1\n\nsteps #1 linear/beats\n  value 1\n";
    assert_eq!(known(ScalesFile::read(steps)).write().as_deref(), Ok(steps));
    // Where a place on the screen lies, nothing but a number can tell.
    let canvas = known(CanvasFile::read("mutos canvas 1\nplace #7 12 -3.5\n"));
    assert_eq!(canvas.write().as_deref(), Ok("mutos canvas 1\n\nplace #7 12.0 -3.5\n"));
}

#[test]
fn things_in_any_order_take_no_longer() {
    // The last note first, each with two points that go back: inserted one by one, they would move all others each time.
    let count = 40_000;
    let mut file = "mutos lane 1\nlane #1 notes\nlayer #2\n".to_owned();
    for number in (3..3 + count).rev() {
        let beat = number - 3;
        writeln!(
            file,
            "note #{number} {beat} 1 60\nown pressure\npoint 1 0.0\npoint 0 0.5"
        )
        .expect("memory");
    }
    let read = lane(&file);
    let written = read.write().expect("memory for a file");
    assert_eq!(lane(&written), read);
    assert!(written.starts_with("mutos lane 1\n\nlane #1 notes\nlayer #2\n  note #3 0 1 60.0 velocity=0.5\n    own pressure\n      point 0 0.5\n"));
    // A place that comes twice is told by its own line, however far the two stand from one another.
    let twice = "mutos lane 1\nlane #1 control level\npoint 4 1.0\npoint 0 1.0\npoint 4 2.0\npoint 8 0.0\n";
    let (line, what) = (5, Fault::Twice);
    assert_eq!(LaneFile::read(twice), Err(Wrong { line, what }));
}

#[test]
fn lines_that_belong_nowhere_and_what_comes_twice_are_told() {
    let told = |read: Result<(), Wrong>, all: &str, what| {
        let line = 1 + all.lines().count();
        assert_eq!(read, Err(Wrong { line, what }), "{all}");
    };
    for (line, what) in [
        ("row #2", Fault::Place),
        ("set level 1.0", Fault::Place),
        ("node #1 gain\nset level 1.0\nset level 2.0", Fault::Twice),
        ("node #1 delay\nby tempo #2\nby tempo none", Fault::Twice),
        ("by tempo #2", Fault::Place),
        ("node #1 gain\nnode #1 gain", Fault::Twice),
        ("node #1 mixer\nrow #1", Fault::Twice),
        ("node #1 gain name=\"a\" name=\"b\"", Fault::Twice),
        ("input in audio", Fault::Place),
        ("definition\nnode #1 gain", Fault::Place),
        ("numbers 1.0", Fault::Place),
    ] {
        told(
            GraphFile::read(&format!("mutos graph 1\n{line}\n")).map(|_| ()),
            line,
            what,
        );
    }
    for (line, what) in [
        ("layer #1", Fault::Place),
        ("lane #1 notes\nnote #2 0 1 60", Fault::Place),
        ("lane #1 notes\nlane #2 notes", Fault::Twice),
        ("lane #1 notes\nclip #2 beat 0 to=1", Fault::Place),
        ("lane #1 control level\npoint 0 1.0\npoint 0/3 1.0", Fault::Twice),
        ("lane #1 notes\nby key none\nby key #2", Fault::Twice),
        ("lane #1 marks\nlayer #2", Fault::Place),
        (
            "lane #1 audio mono\nclip #2 beat 0 to=1\nlevels\npoint 0 0.0\nlevels",
            Fault::Twice,
        ),
    ] {
        told(
            LaneFile::read(&format!("mutos lane 1\n{line}\n")).map(|_| ()),
            line,
            what,
        );
    }
    for (line, what) in [
        ("point 0 120.0", Fault::Place),
        ("tempo #1\nmetre 0 3/4", Fault::Place),
        ("metres #1\ngroup 3/4", Fault::Place),
        ("tempo #1\nby tempo #1\npoint 0 120.0", Fault::Place),
        ("harmony #1\nnotes 0 none\nnotes 0 none", Fault::Twice),
    ] {
        told(
            GuidesFile::read(&format!("mutos guides 1\n{line}\n")).map(|_| ()),
            line,
            what,
        );
    }
    let read = ScalesFile::read("mutos scales 1\nsteps #1 level\nup 0.0\n").map(|_| ());
    told(read, "steps #1 level\nup 0.0", Fault::Place);
    for lines in ["lanes #1\nlanes #2", "place #1 0 0\nplace #1 1 1"] {
        let read = CanvasFile::read(&format!("mutos canvas 1\n{lines}\n"));
        told(read.map(|_| ()), lines, Fault::Twice);
    }
    let lines = "set rate 48000\nset rate 96000";
    let read = SettingsFile::read(&format!("mutos settings 1\n{lines}\n"));
    told(read.map(|_| ()), lines, Fault::Twice);
    let lines = "created 1999-12-31T23:59:59Z\ncreated 2000-01-01T00:00:00Z";
    let read = MetaFile::read(&format!("mutos meta 1\n{lines}\n"));
    told(read.map(|_| ()), lines, Fault::Twice);
}

/// One whose words cannot be read stands where one that can be read could stand, and nowhere else.
#[test]
fn lines_that_cannot_be_read_belong_somewhere_too() {
    let is_refused = |read: Result<(), Wrong>, all: &str| {
        let (line, what) = (1 + all.lines().count(), Fault::Place);
        assert_eq!(read, Err(Wrong { line, what }), "{all}");
    };
    for lines in [
        "row what",
        "set what",
        "node #1 gain\nedge #1.out #1.in\nset what",
        "input what",
        "node #1 gain\noutput what",
        "node #1 gain\nparameter what",
        "node #1 gain\nnumbers what",
        "definition what\nnode what",
    ] {
        is_refused(GraphFile::read(&format!("mutos graph 1\n{lines}\n")).map(|_| ()), lines);
    }
    for (sort, kinds) in [
        ("notes", ["clip", "take", "note", "own", "mark", "point"]),
        ("notes\nlayer #2", ["own", "mark", "point", "levels", "values", "clip"]),
        ("audio mono", ["layer", "use", "take", "levels", "values", "mark"]),
        ("marks", ["layer", "use", "clip", "point", "note", "control"]),
        ("control level", ["layer", "use", "clip", "own", "note", "mark"]),
    ] {
        for kind in kinds {
            let lines = format!("lane #1 {sort}\n{kind} what");
            is_refused(LaneFile::read(&format!("mutos lane 1\n{lines}\n")).map(|_| ()), &lines);
        }
    }
    let entries = ["point", "metre", "notes", "tuned", "sign"];
    for (at, guide) in ["tempo", "metres", "harmony", "tuning", "signs"]
        .into_iter()
        .enumerate()
    {
        for (other, kind) in entries.into_iter().enumerate() {
            let lines = format!("{guide} #1\n{kind} what");
            let read = GuidesFile::read(&format!("mutos guides 1\n{lines}\n"));
            if at == other {
                assert_eq!(read.map(|read| read.notices.len()), Ok(1), "{lines}");
            } else {
                is_refused(read.map(|_| ()), &lines);
            }
        }
    }
    for lines in [
        "up what",
        "value what",
        "steps #1 level\ndown what",
        "scale #1\nvalue what",
        "row #1 #2 0\nup what",
    ] {
        is_refused(
            ScalesFile::read(&format!("mutos scales 1\n{lines}\n")).map(|_| ()),
            lines,
        );
    }
}

/// A parameter of a definition can take constants of any sort.
#[test]
fn parameters_of_all_sorts_come_back() {
    let digest = "0f".repeat(64);
    let file = format!(
        "mutos graph 1\n\n\
         definition #1\n\
         \x20 parameter a curves default=curve:\n\
         \x20   point 0.0 1.0\n\
         \x20 parameter b layouts default=layout:stereo\n\
         \x20 parameter c media default=sha512-{digest}\n\
         \x20 parameter d numbers default=numbers:1\n\
         \x20   numbers 0.5\n\
         \x20   numbers 0.25\n\
         \x20 parameter e numbers/2 default=numbers:2\n\
         \x20   numbers 0.0 1.0\n\
         \x20 parameter f spaces default=space:log/Hz\n\
         \x20 parameter g texts default=\"a b\"\n\
         \x20 parameter h things default=#1\n\
         \x20 parameter i linear/s default=0.5\n\
         \x20 parameter j things default=none\n\
         \x20 parameter k linear/s default=1/3\n\
         \x20 node #2 delay\n\
         \x20   set seconds @k\n\
         \x20   set tempo @j\n\
         \x20 node #3 delay\n\
         \x20   set seconds -2/3\n\
         \x20   set tempo none\n"
    );
    let read = known(GraphFile::read(&file));
    assert_eq!(read.write().as_deref(), Ok(file.as_str()));
    let definition = &read.graph.definitions.entries()[0].1;
    let default = |name: &str| definition.parameters.get(&self::name(name)).map(|own| &own.default);
    assert!(default("j").is_some_and(Constant::is_none) && !default("k").is_some_and(Constant::is_none));
    let third = Fraction::new(1, 3).map(Value::Fraction).map(Constant::Value);
    assert_eq!(default("k"), third.as_ref());
    // Notes and audio have no value to begin with, and a line that tells one is of a later version.
    for sort in ["notes", "audio stereo"] {
        let file = format!("mutos graph 1\n\ndefinition #1\n  input a {sort} default=1.0\n");
        let read = GraphFile::read(&file).expect("a graph");
        assert_eq!(
            (read.file.write().as_deref(), read.notices.len()),
            (Ok(file.as_str()), 1)
        );
        let inputs = read.file.graph.definitions.entries()[0].1.inputs.entries();
        let told = format!("{sort} default=1.0");
        assert!(
            matches!(inputs, [(_, Entrance::Unknown(text))] if **text == told),
            "{inputs:?}"
        );
    }
    // Settings can be lists too.
    for lines in [
        "set taps numbers:2\n  numbers 0.0 1.0\n  numbers 0.5 0.25\n",
        "set clip-basis second\nset flush-below 3.054936363499605e-151\nset nonfinite-state carry\nset rate 48000000/1001\n",
    ] {
        let file = format!("mutos settings 1\n\n{lines}");
        assert_eq!(known(SettingsFile::read(&file)).write().as_deref(), Ok(file.as_str()));
    }
}

/// A note may be told to be played just as it is written, which is not the same as nothing told.
#[test]
fn a_note_that_is_played_as_written_is_told_to_be() {
    let file = "mutos lane 1\n\n\
                lane #1 notes\n\
                layer #2\n\
                \x20 note #3 0 1 C4 late=0 velocity=0.5\n\
                \x20 note #4 1 1 C4 held=1/2 velocity=0.5\n\
                \x20 note #5 2 1 C4 late=1/100s velocity=0.5\n\
                \x20 note #6 3 1 C4 velocity=0.5\n";
    let read = lane(file);
    assert_eq!(read.write().as_deref(), Ok(file));
    let Some(Content::Notes(notes)) = read.lane.map(|lane| lane.content) else {
        panic!("a lane of notes");
    };
    let notes = notes.layers.entries()[0].1.notes.entries();
    assert_eq!(
        notes.iter().map(|(_, note)| note.played.is_some()).collect::<Vec<_>>(),
        [true, true, true, false]
    );
}

#[test]
fn a_sign_may_be_drawn_with_several_glyphs() {
    let file = "mutos guides 1\n\nsigns #1\n\x20 sign up-and-flat -0.5 accidentalFlat accidentalArrowUp\n";
    assert_eq!(known(GuidesFile::read(file)).write().as_deref(), Ok(file));
}
