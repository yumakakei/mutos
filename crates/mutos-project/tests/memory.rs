// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Wherever memory runs out while a file is read or written, that is told, and nothing else is made of it: the files of a
//! song, as they are and with anything changed in them.

use std::fmt::Debug;

use mutos_project::{
    CanvasFile, Fault, GraphFile, GuidesFile, LIBRARY, LaneFile, Manifest, MetaFile, Numbering, Read, ScalesFile,
    SettingsFile, Wrong,
};

mod properties;
#[path = "../../mutos-graph/tests/scarce/mod.rs"]
mod scarce;

use properties::SONG;
use scarce::whatever_is_refused;

/// Whether a text is a file of a form, and whatever is refused while it is read and written.
fn is_one<T: PartialEq + Debug>(
    text: &str,
    read: impl Fn(&str) -> Result<Read<T>, Wrong>,
    write: impl Fn(&T) -> Result<String, std::fmt::Error>,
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
    let numbers = Numbering::after(mutos_graph::Id::FIRST, [text]);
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
