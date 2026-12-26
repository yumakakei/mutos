// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A journal whose file is cut off at any place, has any byte broken or has lost any part of it is read up to the last entry
//! that is whole, and whether something is lost behind that is told. What its entries tell comes back.

mod documents;

use documents::{copy_of, song};
use mutos_graph::Digest;
use mutos_hash::sha512;
use mutos_project::folder::{self, Folder as _, Last, open, save};
use mutos_project::journal::{About, End, Entries, Entry, GIVEN_UP, Imprint, Journal, Key, of_saving, of_whole};
use mutos_project::{Document, Fault, Written};

#[path = "disk/mod.rs"]
mod disk;

use disk::Disk;

const KEY: Key = Key([7; 32]);

/// The contents of some entries: one without any, a short one, and ones that look like others.
fn contents() -> Vec<Vec<u8>> {
    let mut like_an_entry = Journal::begin(KEY, [1; 64]).0;
    let entry = like_an_entry.entry(b"made \"a\"\n").expect("memory");
    vec![
        b"whole\n".to_vec(),
        Vec::new(),
        b"made \"a\"\nnodes\n".to_vec(),
        entry,
        vec![0; 40],
        b"undone\n".to_vec(),
    ]
}

/// A file with these entries, and where each of them ends.
fn file(own: u8, contents: &[Vec<u8>]) -> (Vec<u8>, Vec<usize>) {
    let (mut journal, begins) = Journal::begin(KEY, [own; 64]);
    let mut bytes = begins.to_vec();
    let mut ends = vec![bytes.len()];
    for own in contents {
        bytes.extend(journal.entry(own).expect("memory"));
        ends.push(bytes.len());
    }
    assert_eq!(journal.entries(), u64::try_from(contents.len()).expect("a few"));
    (bytes, ends)
}

/// The entries that are read of a file, and how it ends.
fn read(bytes: &[u8]) -> Option<(Vec<Vec<u8>>, End)> {
    let mut entries = Entries::new(bytes, Some(&KEY))?;
    let all = entries.by_ref().map(<[u8]>::to_vec).collect();
    Some((all, entries.end()))
}

/// Every later version is to read what this one has written. The codes are those that Python's `hmac` makes of the same bytes.
#[test]
fn the_bytes_of_a_journal_are_these() {
    let (mut journal, begins) = Journal::begin(Key([0x0B; 32]), [0x2C; 64]);
    assert_eq!(begins.split_at(16), (&b"mutos journal 1\n"[..], &[0x2C; 64][..]));
    let codes = [
        "25afd0abea213331f61a049561cc0bbc234c4acaf52db25930e632fce1b3dfaf\
         f7e20fa207f58ebbcb2094f0fd10f60c2babd1d16e8a29308a851149ae49d9db",
        "2abb9ea02e11698b617d666807ed9f9bc9c7cb2632f84283b6cd23319ca9ebdb\
         2fde3fdaaab4b164012a1801b6c56463416affc7d2298e5d82e37c0e7550a1b5",
    ];
    let contents = [&b"whole\n"[..], GIVEN_UP];
    for ((number, contents), code) in (0..).zip(contents).zip(codes) {
        let entry = journal.entry(contents).expect("memory");
        let (head, rest) = entry.split_at(16);
        let length = u8::try_from(contents.len()).expect("a short one");
        assert_eq!(head, [length, 0, 0, 0, 0, 0, 0, 0, number, 0, 0, 0, 0, 0, 0, 0]);
        let (own, made) = rest.split_last_chunk().expect("a code");
        assert_eq!((own, format!("{:?}", Digest(*made)).as_str()), (contents, code));
    }
}

#[test]
fn a_journal_that_is_cut_off_is_whole_up_to_there() {
    let all = contents();
    let (bytes, ends) = file(1, &all);
    for length in 0..=bytes.len() {
        let read = read(&bytes[..length]);
        let whole = ends.iter().filter(|end| **end <= length).count();
        if whole == 0 {
            assert_eq!(read, None, "{length}");
            continue;
        }
        let end = if ends.contains(&length) {
            End::Whole
        } else {
            End::CutOff
        };
        let (own, told) = read.expect("a journal");
        assert_eq!(own, all[..whole - 1], "{length}");
        // What is left of an entry may be nothing but zeros, as those with which its length ends.
        let rest = &bytes[ends[whole - 1]..length];
        let is_nothing = rest.iter().all(|byte| *byte == 0);
        assert_eq!(told, if is_nothing { End::Whole } else { end }, "{length}");
    }
    // Room that has been made for what is to come is no entry.
    let mut longer = bytes.clone();
    longer.resize(bytes.len() + 1000, 0);
    assert_eq!(read(&longer), Some((all, End::Whole)));
}

#[test]
fn a_byte_that_is_broken_ends_what_is_read_right_before_it() {
    let all = contents();
    let (bytes, ends) = file(1, &all);
    for at in 0..bytes.len() {
        for bit in [1, 0x80] {
            let mut broken = bytes.clone();
            broken[at] ^= bit;
            let Some((own, end)) = read(&broken) else {
                assert!(at < 16, "{at}");
                continue;
            };
            // That of the identity breaks the first entry.
            let whole = ends[1..].iter().filter(|end| **end <= at).count();
            assert_eq!(own, all[..whole], "{at}");
            let is_last = whole + 1 == all.len();
            let expected = if is_last { End::CutOff } else { End::Broken };
            assert_eq!(end, expected, "{at}");
        }
    }
}

/// SplitMix64, by which parts of the file are chosen.
fn next(state: &mut u64) -> usize {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    usize::try_from((z ^ (z >> 31)) >> 33).expect("a number of 31 bits")
}

/// Where the power fails, any part of what no one has waited for may be on the medium, and nothing where the others would be.
#[test]
fn whatever_is_lost_the_rest_is_whole_up_to_there() {
    let all: Vec<Vec<u8>> = (0..40_u8).map(|own| vec![own; usize::from(own) * 7]).collect();
    let (bytes, ends) = file(1, &all);
    // What another journal has left on the same place, which began with the same project and went on alike.
    let (other, _) = file(2, &all);
    let mut state = 1;
    let mut counts = [0; 3];
    let rounds = if cfg!(debug_assertions) { 3_000 } else { 60_000 };
    for _ in 0..rounds {
        let part = [8, 64, 512][next(&mut state) % 3];
        let kept = next(&mut state) % ends.len();
        let mut found = bytes.clone();
        let mut first = found.len();
        for (at, own) in found.chunks_mut(part).enumerate() {
            let from = at * part;
            if from < ends[kept] || next(&mut state) % 4 > 0 {
                continue;
            }
            let before = own.to_vec();
            if next(&mut state) % 2 == 0 {
                own.fill(0);
            } else {
                own.copy_from_slice(&other[from..][..own.len()]);
            }
            let differs = before.iter().zip(&*own).position(|(a, b)| a != b);
            first = first.min(differs.map_or(first, |at| from + at));
        }
        let (own, end) = read(&found).expect("the beginning is kept");
        let whole = ends[1..].iter().filter(|end| **end <= first).count();
        assert_eq!(own, all[..whole], "{first} of {}", bytes.len());
        assert!(whole >= kept);
        counts[match end {
            End::Whole => 0,
            End::CutOff => 1,
            End::Broken => 2,
        }] += 1;
        // Nothing is said to be whole of which something is lost, but where nothing at all stands behind it.
        let rest = &found[ends[whole]..];
        assert_eq!(end == End::Whole, rest.iter().all(|byte| *byte == 0));
    }
    assert!(counts.iter().all(|count| *count > rounds / 40), "{counts:?}");
}

#[test]
fn entries_count_only_in_their_order_and_their_journal() {
    let all = contents();
    let (bytes, ends) = file(1, &all);
    let (other, _) = file(2, &all);
    let part = |bytes: &[u8], which: usize| bytes[ends[which]..ends[which + 1]].to_vec();
    let with = |parts: &[Vec<u8>]| read(&[&bytes[..ends[0]], &parts.concat()].concat()).expect("a journal");
    let own = |which: usize| part(&bytes, which);
    assert_eq!(with(&[own(0), own(2), own(1)]), (all[..1].to_vec(), End::CutOff));
    assert_eq!(with(&[own(0), own(0), own(1)]), (all[..1].to_vec(), End::Broken));
    assert_eq!(with(&[own(0), own(2), own(3)]), (all[..1].to_vec(), End::Broken));
    assert_eq!(
        with(&[own(0), part(&other, 1), own(2)]),
        (all[..1].to_vec(), End::Broken)
    );
    // Another key makes other codes. Without any, no one can tell.
    let mut entries = Entries::new(&bytes, Some(&Key([8; 32]))).map(Iterator::count);
    assert_eq!(entries.take(), Some(0));
    let mut entries = Entries::new(&bytes, None).expect("a journal");
    assert_eq!((entries.by_ref().count(), entries.end()), (all.len(), End::Whole));
    assert_eq!(format!("{KEY:?}"), "Key(..)");
}

/// Whoever makes a file of nothing but what looks like entries keeps no one waiting.
#[test]
fn a_file_of_many_false_entries_is_looked_at_in_little_time() {
    let mut bytes = Journal::begin(KEY, [1; 64]).1.to_vec();
    let length = 1 << 17;
    for at in 0..length / 16_u64 {
        bytes.extend((length / 2).to_le_bytes());
        bytes.extend((1 + at % 7).to_le_bytes());
    }
    let begun = std::time::Instant::now();
    let (own, end) = read(&bytes).expect("a journal");
    assert_eq!((own.len(), end), (0, End::Broken));
    // All of the false entries have 250 million bytes together, which takes minutes in the dev profile.
    assert!(begun.elapsed().as_secs() < 20, "{:?}", begun.elapsed());
}

fn the_song() -> Document {
    let (manifest, texts) = song().sealed().expect("a manifest");
    Document::read(manifest, texts).expect("a project").document
}

#[test]
fn what_an_entry_tells_comes_back() {
    let document = the_song();
    let now = document.write().expect("memory");
    let imprint = now.imprint().expect("memory");
    let place = "/home/a \"b\"/「歌」\n.mutos";
    let other = Imprint {
        fingerprint: Digest([1; 64]),
        manifest: Digest([2; 64]),
    };
    for about in [
        About::default(),
        About {
            place: Some(place),
            based: Some(imprint),
            standing: &[other, imprint],
            is_changed: true,
        },
        About {
            based: Some(imprint),
            standing: &[other],
            ..About::default()
        },
    ] {
        let contents = of_whole(&now, &about).expect("memory");
        let Ok(Entry::Whole(whole)) = Entry::read(&contents) else {
            panic!("a whole project");
        };
        assert_eq!(
            (whole.place.as_deref(), whole.based, whole.is_changed),
            (about.place, about.based, about.is_changed)
        );
        assert_eq!(whole.standing, about.standing);
        let read = Document::read(whole.manifest, whole.texts).expect("a project").document;
        assert_eq!(read, document);
        // One that is cut off is none.
        for length in (0..contents.len()).step_by(97) {
            assert!(
                !matches!(Entry::read(&contents[..length]), Ok(Entry::Whole(_))),
                "{length}"
            );
        }
    }
    let saving = of_saving(imprint).expect("memory");
    assert_eq!(Entry::read(&saving), Ok(Entry::Saving(imprint)));

    assert_eq!(Entry::read(GIVEN_UP), Ok(Entry::GivenUp));
    let deed = "made \"a\"\nnodes\n-node #1\n";
    assert_eq!(Entry::read(deed.as_bytes()), Ok(Entry::Deed(deed)));
    let own = format!("sha512-{}", "0a".repeat(64));
    for (wrong, what) in [
        (String::new(), Fault::End),
        ("\n".to_owned(), Fault::Missing),
        ("saving\n".to_owned(), Fault::Missing),
        (format!("saving fingerprint={own}\n"), Fault::Missing),
        (
            format!("saving fingerprint={own} manifest={own} place=\"a\"\n"),
            Fault::Surplus,
        ),
        (format!("saving fingerprint={own} manifest={own}\nx\n"), Fault::Surplus),
        ("whole\n".to_owned(), Fault::Missing),
        ("whole later=1\n".to_owned(), Fault::Surplus),
        ("whole\nstanding\n".to_owned(), Fault::Missing),
        (
            format!("whole\nstanding fingerprint={own} manifest={own}\n"),
            Fault::Missing,
        ),
        (format!("whole manifest={own}\n"), Fault::Missing),
        ("whole\nfile graph.txt 0\n".to_owned(), Fault::Missing),
        ("whole\nfile manifest.txt 100\n".to_owned(), Fault::End),
        ("whole\nfile manifest.txt -1\n".to_owned(), Fault::Number),
        ("whole\nfile manifest.txt\n".to_owned(), Fault::Missing),
        ("whole\nmanifest.txt 0\n".to_owned(), Fault::Word),
    ] {
        assert_eq!(Entry::read(wrong.as_bytes()).err(), Some(what), "{wrong}");
    }
    assert_eq!(Entry::read(b"made \xFF\n").err(), Some(Fault::Text));
}

/// By what a save says that it will be, the project in the folder is known, and any change of a file is told from it.
#[test]
fn a_project_in_a_folder_is_known_again() {
    let mut document = the_song();
    let state = b"a state".to_vec();
    let own = Digest(sha512(&state));
    document.project.states = mutos_graph::Table::of(vec![(own, ())]).expect("a state");
    let now = document.write().expect("memory");
    let expected = now.imprint().expect("memory");
    let mut disk = Disk::new();
    save(&mut disk, Last::Nothing, &now, &[(own, &state)], &[]).expect("no failure");
    let imprint = |disk: &Disk| -> Imprint {
        let mut disk = disk.clone();
        let opened = open(&mut disk).expect("a project");
        folder::imprint(&mut disk, &opened).expect("no failure")
    };
    assert_eq!(imprint(&disk), expected);
    // As sha512sum would tell it.
    let mut lines: Vec<String> = disk
        .files()
        .iter()
        .map(|(path, bytes)| format!("{:?}  {path}\n", Digest(sha512(bytes))))
        .collect();
    lines.sort_unstable_by(|a, b| a[128..].cmp(&b[128..]));
    assert_eq!(expected.fingerprint, Digest(sha512(lines.concat().as_bytes())));
    let mut looked = 0;
    for path in disk.files().into_keys() {
        let mut disk = disk.clone();
        if path == "manifest.txt" {
            continue;
        }
        disk.write(&path, b"mutos graph 1\n").expect("no failure");
        let found = imprint(&disk);
        assert_eq!(found.manifest, expected.manifest);
        assert_ne!(found.fingerprint, expected.fingerprint, "{path}");
        // Nothing else can come in the place of a state that is missing.
        disk.remove(&path).expect("no failure");
        let is_known = imprint(&disk).fingerprint == expected.fingerprint;
        assert_eq!(is_known, path.starts_with("states/"), "{path}");
        looked += 1;
    }
    assert!(looked > 10, "{looked}");
    let Written { manifest, .. } = copy_of(&document).write().expect("memory");
    assert_eq!(
        Digest(sha512(manifest.write().expect("memory").as_bytes())),
        expected.manifest
    );
}
