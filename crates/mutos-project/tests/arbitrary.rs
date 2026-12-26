// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The properties that the fuzz target `files` holds (`properties::files`), on graphs and timelines that are drawn, on the
//! files of a song with anything changed in them or put into them, on the target's seeds and on the inputs that once failed;
//! and those of the target `folders` (`folders::saves`), on what is drawn of saves and of changes by someone else.

use std::path::Path;

use mutos_project::{CanvasFile, GraphFile, GuidesFile, Kept, LaneFile, MetaFile, Notice, ScalesFile, SettingsFile};

mod folders;
mod properties;

use properties::SONG;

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
fn graphs_come_back_from_their_file() {
    let mut state = 1;
    (0..5_000).for_each(|_| properties::any_graph(&bytes(&mut state, 40)));
}

#[test]
fn timelines_come_back_from_their_files() {
    let mut state = 2;
    for _ in 0..5_000 {
        let mut bytes = bytes(&mut state, 160);
        bytes.insert(0, 4);
        properties::any_timeline(&bytes);
    }
}

#[test]
fn whatever_can_be_read_is_written_in_one_form() {
    let mut state = 3;
    let mut read = 0;
    for text in SONG.iter().cycle().take(24_000) {
        let changed = properties::changed(text, &mut |limit| below(&mut state, limit));
        read += usize::from(properties::any_text(&changed));
    }
    // Enough of them are still files.
    assert!(read > 8_000, "{read}");
}

/// What a later version might write into a file, or a user: lines with others below them, and attributes. The text with them,
/// how many this version has to tell of, and how many of these are vital.
fn with_later_things(text: &str, state: &mut u64) -> (String, Vec<String>, usize, usize) {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |line: &str| line.len() - line.trim_start().len();
    let (mut all, mut put, mut told, mut vital) = (Vec::new(), Vec::new(), 0, 0);
    // The first two lines are the heading and an empty one, and the third may have comments before it that go with it.
    for (at, line) in lines.iter().enumerate() {
        let mut line = (*line).to_owned();
        let is_last = at + 1 == lines.len();
        // The plugin of the song has attributes already of which this version knows nothing, and which it tells together.
        if at > 1 && !line.is_empty() && !line.contains("vst3") && below(state, 8) == 0 {
            let number = put.len();
            let sort = below(state, 3);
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
        all.push(line);
        // What stands further in than a line of its own belongs to it: so it stands no further out than the next one.
        let next = lines.get(at + 1).map_or(0, |next| indent(next));
        if at > 1 && !is_last && !lines[at + 1].is_empty() && below(state, 6) == 0 {
            let depth = next + 2 * below(state, 2);
            let number = put.len();
            let sort = below(state, 3);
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
                .take(1 + below(state, 3))
            {
                all.push(format!("{:1$}{text}", "", depth + further));
                put.push((*text).clone());
            }
        }
    }
    (all.join("\n") + "\n", put, told, vital)
}

/// Whether a file with things of a later version holds the same as before, and keeps all of these.
fn is_the_same<T: PartialEq + std::fmt::Debug>(
    (before, after): (T, T),
    (own, notices): (&[Notice], &[Notice]),
    written: &str,
    (text, put, told, vital): &(String, Vec<String>, usize, usize),
) {
    assert_eq!(after, before, "{text}");
    for piece in put {
        assert!(
            written.contains(piece.as_str()),
            "{piece} is lost of\n{text}\nin\n{written}"
        );
    }
    assert_eq!(notices.len(), own.len() + told, "{notices:?} of\n{text}");
    assert_eq!(
        notices.iter().filter(|notice| notice.is_vital).count(),
        *vital,
        "{notices:?} of\n{text}"
    );
}

macro_rules! holds_the_same {
    ($file:ty, $text:expr, $state:expr) => {
        for _ in 0..500 {
            let later = with_later_things($text, $state);
            let own = <$file>::read($text).expect("a file of the song");
            let read = <$file>::read(&later.0).unwrap_or_else(|wrong| panic!("{wrong} of\n{}", later.0));
            let written = read.file.write().expect("memory");
            assert!(properties::any_text(&later.0));
            let (mut before, mut after) = (own.file, read.file);
            (before.kept, after.kept) = (Kept::default(), Kept::default());
            is_the_same((before, after), (&own.notices, &read.notices), &written, &later);
        }
    };
}

#[test]
fn what_a_later_version_puts_in_changes_nothing_else() {
    let mut state = 4;
    holds_the_same!(GraphFile, SONG[3], &mut state);
    holds_the_same!(ScalesFile, SONG[4], &mut state);
    holds_the_same!(CanvasFile, SONG[5], &mut state);
    holds_the_same!(SettingsFile, SONG[2], &mut state);
    holds_the_same!(GuidesFile, SONG[6], &mut state);
    for lane in &SONG[7..] {
        holds_the_same!(LaneFile, lane, &mut state);
    }
    // The lines of the work keep their attributes with them.
    let text = "mutos meta 1\n\ntitle \"a\" later=1\n  x-what 1\n!new 1\n";
    let read = MetaFile::read(text).expect("a file");
    assert_eq!((read.notices.len(), read.file.write().as_deref()), (2, Ok(text)));
}

/// Does something with each input that is kept for a fuzz target.
fn each_input_of(target: &str, act: impl Fn(&[u8])) {
    for kind in ["seeds", "regressions"] {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/{target}"));
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries {
            act(&std::fs::read(entry.expect("a directory entry").path()).expect("an input"));
        }
    }
}

#[test]
fn the_seeds_and_the_inputs_that_once_failed_are_too() {
    for text in SONG {
        assert!(properties::any_text(text));
    }
    each_input_of("files", properties::files);
    each_input_of("folders", |input| _ = folders::saves(input));
}

#[test]
fn a_folder_is_whole_whoever_changes_it() {
    let mut state = std::env::var("STATE").map_or(5, |state| state.parse().expect("a number"));
    let mut counts = folders::Counts::default();
    let some = if folders::disk::ALL { 6_000 } else { 300 };
    for _ in 0..some {
        let more = folders::saves(&bytes(&mut state, 60));
        counts.changes += more.changes;
        counts.saved += more.saved;
        counts.failed += more.failed;
        counts.cut_short += more.cut_short;
        counts.refused += more.refused;
        counts.given_up += more.given_up;
    }
    println!("{counts:?}");
    let all = [
        counts.changes,
        counts.saved,
        counts.failed,
        counts.cut_short,
        counts.refused,
        counts.given_up,
    ];
    assert!(all.iter().all(|count| *count > some / 20), "{counts:?}");
}
