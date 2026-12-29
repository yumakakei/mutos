// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the files of a project keep, whatever they are made of, for the tests, which draw bytes, and for the fuzz target,
//! which is given any. Whatever can be read comes to the same when it is written and read again, and is written as the same
//! bytes. Nothing of it is lost that is not known. A graph and a timeline that are right come back from their files as they
//! were.

#![allow(dead_code, reason = "the fuzz target and each file of tests take what they need")]

use std::collections::{HashMap, HashSet};
use std::fmt::Debug;

use mutos_graph::{Graph, Id, Table};
use mutos_project::{
    CanvasFile, GraphFile, GuidesFile, Kept, LaneFile, Manifest, MetaFile, Numbering, Read, ScalesFile, SettingsFile,
    Wrong,
};
use mutos_timeline::Timeline;

#[path = "../../../mutos-edit/tests/properties/mod.rs"]
pub mod edits;

use edits::{graphs, is_same, timelines};

/// The kinds of lines that some file knows.
const KINDS: [&str; 44] = [
    "node",
    "row",
    "set",
    "edge",
    "definition",
    "input",
    "output",
    "parameter",
    "numbers",
    "point",
    "scale",
    "up",
    "down",
    "steps",
    "value",
    "by",
    "tempo",
    "metres",
    "metre",
    "group",
    "harmony",
    "notes",
    "tuning",
    "tuned",
    "signs",
    "sign",
    "statement",
    "lane",
    "layer",
    "note",
    "own",
    "mark",
    "control",
    "use",
    "clip",
    "take",
    "levels",
    "values",
    "lanes",
    "place",
    "created",
    "next",
    "file",
    "medium",
];

const BLANKS: [char; 3] = [' ', '\t', '\r'];

/// How often each line comes in a text whose first word no file knows, or which is a comment. The file of the work knows
/// whatever says something.
pub fn strangers(text: &str) -> HashMap<&str, usize> {
    let mut strangers = HashMap::new();
    let is_of_work = text.split_whitespace().nth(1) == Some("meta");
    let says = |line: &str| {
        let line = line.strip_prefix('!').unwrap_or(line);
        let rest = line.split_once(BLANKS).map_or("", |(_, rest)| rest.trim_start());
        rest.starts_with('"') && line.starts_with(|c: char| c.is_ascii_alphabetic())
    };
    let lines = text.lines().skip(1).map(str::trim);
    for line in lines.filter(|line| !(is_of_work && says(line))) {
        let kind = line.split(BLANKS).next().unwrap_or_default();
        let kind = kind.strip_prefix('!').unwrap_or(kind);
        let is_known = KINDS.contains(&kind) || matches!(kind, "" | "state" | "end");
        if !is_known {
            *strangers.entry(line).or_default() += 1;
        }
    }
    strangers
}

/// A file that is read is written so that it comes back, and then always in the same bytes, with all that is not known.
fn settles<T: PartialEq + Debug>(
    text: &str,
    read: impl Fn(&str) -> Result<Read<T>, Wrong>,
    write: impl Fn(&T) -> Result<String, std::fmt::Error>,
) -> bool {
    let Ok(Read { file, notices }) = read(text) else {
        return false;
    };
    let written = write(&file).expect("memory for a small file");
    // What cannot be read stands there still, but for how many blanks are between its words.
    let without_blanks = |line: &str| line.split(BLANKS).collect::<String>();
    let lines: HashSet<String> = written.lines().map(without_blanks).collect();
    for notice in notices.iter().filter(|notice| notice.why.is_some()) {
        let line = text.lines().nth(notice.line - 1).expect("a line of the file");
        assert!(
            lines.contains(&without_blanks(line)),
            "{line}\nis lost of\n{text}\nin\n{written}"
        );
    }
    let again = read(&written).unwrap_or_else(|wrong| panic!("{wrong} of\n{written}\nfrom\n{text}"));
    let twice = write(&again.file).expect("memory for a small file");
    assert_eq!(twice, written, "from\n{text}");
    assert_eq!(again.file, file, "{written}\nfrom\n{text}");
    assert_eq!(again.notices.len(), notices.len(), "{written}\nfrom\n{text}");
    let kept = strangers(&written);
    for (line, times) in strangers(text) {
        assert!(
            kept.get(line).is_some_and(|kept| *kept >= times),
            "{line}\nis lost of\n{text}\nin\n{written}"
        );
    }
    true
}

/// Any text: of which form it is, its heading tells.
pub fn any_text(text: &str) -> bool {
    settles(text, GraphFile::read, GraphFile::write)
        || settles(text, LaneFile::read, LaneFile::write)
        || settles(text, GuidesFile::read, GuidesFile::write)
        || settles(text, ScalesFile::read, ScalesFile::write)
        || settles(text, by_hand(text, GraphFile::read_with), GraphFile::write)
        || settles(text, by_hand(text, LaneFile::read_with), LaneFile::write)
        || settles(text, by_hand(text, GuidesFile::read_with), GuidesFile::write)
        || settles(text, by_hand(text, ScalesFile::read_with), ScalesFile::write)
        || settles(text, CanvasFile::read, CanvasFile::write)
        || settles(text, SettingsFile::read, SettingsFile::write)
        || settles(text, MetaFile::read, MetaFile::write)
        || settles(&sealed(text), Manifest::read, Manifest::write)
}

/// The reading of a file that may lack numbers, which gives them as it comes to the things: always the same ones.
fn by_hand<T>(
    text: &str,
    read: fn(&str, &mut Numbering) -> Result<Read<T>, Wrong>,
) -> impl Fn(&str) -> Result<Read<T>, Wrong> {
    let numbers = Numbering::after(Id::FIRST, [text]);
    move |text| read(text, &mut numbers.clone())
}

/// The text with a last line that has the digest of all before it, as nothing else gets beyond that.
pub fn sealed(text: &str) -> String {
    let all = text.rfind("end sha512-").map_or(text, |at| &text[..at]);
    let digest = mutos_graph::Digest(mutos_hash::sha512(all.as_bytes()));
    format!("{all}end sha512-{digest:?}\n")
}

/// The names that some things of a graph get: texts of any characters.
fn names(graph: &Graph, bytes: &[u8]) -> Table<Id, String> {
    let mut names = Table::default();
    let networks = graph
        .definitions
        .entries()
        .iter()
        .map(|(_, definition)| &definition.network);
    let nodes = networks
        .chain([&graph.network])
        .flat_map(|network| network.nodes.entries());
    for ((id, _), part) in nodes.zip(bytes.chunks(5)) {
        let name = String::from_utf8_lossy(part).into_owned();
        // Without any name, a thing has none.
        if part[0] < 128 && !name.is_empty() {
            names.insert(*id, name).expect("memory for a name");
        }
    }
    names
}

/// How many ports, parameters and constants there are that this version cannot read. Of each, a file tells in a line of its own.
pub fn unknowns<T: Debug>(all: &T) -> usize {
    let told = format!("{all:?}").replace(", default: Unknown(\"\")", "");
    told.matches("Unknown(").count()
}

pub fn any_graph(bytes: &[u8]) {
    let graph = graphs::made_of(bytes);
    let is_right = graph.check(&graphs::kinds::TestKinds).is_ok();
    let file = GraphFile {
        names: names(&graph, bytes),
        graph,
        kept: Kept::default(),
    };
    let written = file.write().expect("memory for a small file");
    let read = GraphFile::read(&written);
    if is_right {
        let read = read.as_ref().unwrap_or_else(|wrong| panic!("{wrong} of\n{written}"));
        assert!(
            is_same(&read.file, &file) && read.notices.len() == unknowns(&file),
            "{read:?}\nis not\n{file:?}\n{written}"
        );
        // Whole numbers, as people write them, stand for the others.
        let by_hand = GraphFile::read(&written.replace(".0\n", "\n")).expect("the same file but for a few points");
        assert!(by_hand.file.graph.check(&graphs::kinds::TestKinds).is_ok(), "{written}");
    }
    assert!(settles(&written, GraphFile::read, GraphFile::write) || read.is_err());
}

/// What a file holds, where nothing in it is unknown.
fn plain<T>(read: Result<Read<T>, Wrong>, written: &str) -> T {
    let read = read.unwrap_or_else(|wrong| panic!("{wrong} of\n{written}"));
    assert_eq!(read.notices, [], "{written}");
    read.file
}

/// The lanes of a timeline, each through its file, and what they go by and the scales through theirs. One that is right comes
/// back.
pub fn any_timeline(bytes: &[u8]) {
    let Some(timeline) = timelines::lanes::made_of(bytes) else {
        return;
    };
    let is_right = timeline.check().is_ok();
    let mut lanes = Table::default();
    for (id, lane) in timeline.lanes.entries() {
        let written = LaneFile::new(*id, lane.clone())
            .write()
            .expect("memory for a small file");
        let settled = settles(&written, LaneFile::read, LaneFile::write);
        assert!(settled || !is_right, "{written}");
        if is_right {
            let read = plain(LaneFile::read(&written), &written);
            let lane = read.lane.expect("a lane of a known sort");
            lanes.insert(read.id, lane).expect("memory for a lane");
        }
    }
    let guides = GuidesFile {
        goes_by: timeline.goes_by.clone(),
        guides: timeline.guides.clone(),
        statements: timeline.statements.clone(),
        kept: Kept::default(),
    };
    let guides = guides.write().expect("memory for a small file");
    assert!(
        settles(&guides, GuidesFile::read, GuidesFile::write) || !is_right,
        "{guides}"
    );
    let scales = ScalesFile {
        scales: timeline.scales.clone(),
        steps: timeline.steps.clone(),
        rows: timeline.rows.clone(),
        kept: Kept::default(),
    };
    let scales = scales.write().expect("memory for a small file");
    assert!(
        settles(&scales, ScalesFile::read, ScalesFile::write) || !is_right,
        "{scales}"
    );
    if is_right {
        let of_scales = plain(ScalesFile::read(&scales), &scales);
        let of_guides = plain(GuidesFile::read(&guides), &guides);
        let read = Timeline {
            scales: of_scales.scales,
            steps: of_scales.steps,
            rows: of_scales.rows,
            statements: of_guides.statements,
            guides: of_guides.guides,
            goes_by: of_guides.goes_by,
            lanes,
            order: timeline.order.clone(),
        };
        assert!(
            is_same(&read, &timeline),
            "{read:?}\nis not\n{timeline:?}\n{scales}\n{guides}"
        );
    }
}

/// The files of the song that the tests have.
pub const SONG: [&str; 11] = [
    include_str!("../data/song/manifest.txt"),
    include_str!("../data/song/meta.txt"),
    include_str!("../data/song/settings.txt"),
    include_str!("../data/song/graph.txt"),
    include_str!("../data/song/scales.txt"),
    include_str!("../data/song/canvas.txt"),
    include_str!("../data/song/timelines/1/guides.txt"),
    include_str!("../data/song/timelines/1/lanes/1.txt"),
    include_str!("../data/song/timelines/1/lanes/2.txt"),
    include_str!("../data/song/timelines/1/lanes/3.txt"),
    include_str!("../data/song/timelines/1/lanes/59.txt"),
];

/// A text to which one to four things are done that a hand might do to it, or that none would. What is drawn below a number
/// chooses them.
pub fn changed(text: &str, below: &mut impl FnMut(usize) -> usize) -> String {
    const PIECES: [&str; 34] = [
        " ",
        "  ",
        "\n",
        "\n\n",
        "\"",
        "\\",
        "=",
        "#",
        "#1",
        "/",
        ",",
        "// a remark",
        "0",
        "-",
        "1/3",
        "4",
        "x",
        "\u{0}",
        "(",
        ")",
        "\t",
        "later=\"on\" ",
        "\r\n",
        "line 2.0",
        "C(0.5)4",
        "61.5",
        " C#@60.7 ",
        ".5",
        "!",
        "x-",
        " none ",
        " swell -3.0",
        "numbers:2",
        "curve:",
    ];
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    for _ in 0..=below(4) {
        if lines.is_empty() {
            break;
        }
        let at = below(lines.len());
        let other = below(lines.len());
        match below(7) {
            6 => {
                // The first number of the line.
                let number = lines[at]
                    .split(' ')
                    .find(|word| word.starts_with('#'))
                    .map(str::to_owned);
                lines[at] = lines[at].replacen(&format!("{} ", number.unwrap_or_default()), "", 1);
            }
            0 => _ = lines.remove(at),
            1 => lines.swap(at, other),
            2 => lines.insert(at, lines[other].clone()),
            3 => lines[at] = format!("{}{}", "  ".repeat(below(4)), lines[at].trim_start()),
            _ => {
                let line = &mut lines[at];
                let places: Vec<usize> = line
                    .char_indices()
                    .map(|(place, _)| place)
                    .chain([line.len()])
                    .collect();
                let place = places[below(places.len())];
                let end = places[below(places.len())];
                if place < end && below(2) == 0 {
                    line.replace_range(place..end, "");
                } else {
                    line.insert_str(place, PIECES[below(PIECES.len())]);
                }
            }
        }
    }
    lines.join("\n") + "\n"
}

/// What a later version might write into a file, or a user: lines with others below them, and attributes. The text with them,
/// how many this version has to tell of, and how many of these are vital.
pub fn with_later_things(text: &str, below: &mut impl FnMut(usize) -> usize) -> (String, Vec<String>, usize, usize) {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |line: &str| line.len() - line.trim_start().len();
    let (mut all, mut put, mut told, mut vital) = (Vec::new(), Vec::new(), 0, 0);
    // The first two lines are the heading and an empty one, and the third may have comments before it that go with it.
    for (at, line) in lines.iter().enumerate() {
        let mut line = (*line).to_owned();
        let is_last = at + 1 == lines.len();
        // The plugin of the song has attributes already of which this version knows nothing, and which it tells together.
        if at > 1 && !line.is_empty() && !line.contains("vst3") && below(8) == 0 {
            let number = put.len();
            let sort = below(3);
            let attribute = [
                format!("later{number}=\"a b\""),
                format!("!vital{number}=1/2"),
                format!("x-own{number}=red"),
            ][sort]
                .clone();
            line = format!("{line} {attribute}");
            (told, vital) = (told + usize::from(sort < 2), vital + usize::from(sort == 1));
            put.push(attribute);
        }
        // Whatever stands in a line, a later version may tell that nothing sounds right without it.
        if at > 1 && !line.is_empty() && !line.contains("//") && below(8) == 0 {
            line.insert(indent(&line), '!');
            put.push(line.split_whitespace().take(2).collect::<Vec<_>>().join(" "));
        }
        all.push(line);
        // What stands further in than a line of its own belongs to it: so it stands no further out than the next one.
        let next = lines.get(at + 1).map_or(0, |next| indent(next));
        if at > 1 && !is_last && !lines[at + 1].is_empty() && below(6) == 0 {
            let depth = next + 2 * below(2);
            let number = put.len();
            let sort = below(3);
            let first = [
                format!("later-{number} #7 1/2 \"text # =\""),
                format!("!vital-{number} on"),
                format!("x-own-{number}"),
            ][sort]
                .clone();
            (told, vital) = (told + usize::from(sort < 2), vital + usize::from(sort == 1));
            let below_it = [format!("note #{number} what it has"), format!("point {number}")];
            for (further, text) in [(0, &first), (2, &below_it[0]), (4, &below_it[1])]
                .iter()
                .take(1 + below(3))
            {
                all.push(format!("{:1$}{text}", "", depth + further));
                put.push((*text).clone());
            }
        }
    }
    (all.join("\n") + "\n", put, told, vital)
}

/// The property that the fuzz target holds: the first byte chooses among a text, a graph, a timeline and a file of the song
/// that is changed, and the rest makes it up.
pub fn files(bytes: &[u8]) {
    let (first, rest) = bytes.split_first().map_or((0, bytes), |(first, rest)| (*first, rest));
    match first {
        b'g' => any_graph(rest),
        b't' => any_timeline(rest),
        b's' => {
            // Two bytes for each choice, and 0 where none are left.
            let mut pairs = rest
                .chunks(2)
                .map(|pair| pair.iter().fold(0, |all, byte| 256 * all + usize::from(*byte)));
            let mut below = |limit: usize| pairs.next().unwrap_or(0) % limit;
            let text = SONG[below(SONG.len())];
            _ = any_text(&changed(text, &mut below));
        }
        _ => _ = any_text(&String::from_utf8_lossy(bytes)),
    }
}
