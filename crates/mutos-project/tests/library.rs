// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The library of scales: every file is whole and tells where its scales are from, and wherever a height, a mode or a sign
//! follows from something else that is told, it is that.

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::path::Path;

use mutos_graph::{Id, Table};
use mutos_math::dd::DoubleDouble;
use mutos_math::elementary::log2_dd;
use mutos_project::{LIBRARY, ScalesFile};
use mutos_timeline::{Degree, Interval, Letter, Scale, Spelling};

fn group(name: &str) -> Table<Id, Scale> {
    let group = LIBRARY.iter().find(|group| group.name == name);
    group.expect("a group").scales().expect("memory for a group")
}

fn all() -> impl Iterator<Item = (&'static str, Scale)> {
    LIBRARY.iter().flat_map(|group| {
        let scales = group.scales().expect("memory for a group");
        let scales: Vec<Scale> = scales.entries().iter().map(|(_, scale)| scale.clone()).collect();
        scales.into_iter().map(|scale| (group.name, scale))
    })
}

fn called<'a>(scales: &'a Table<Id, Scale>, name: &str) -> &'a Scale {
    let mut scales = scales.entries().iter().map(|(_, scale)| scale);
    scales
        .find(|scale| scale.name == name)
        .unwrap_or_else(|| panic!("{name}"))
}

fn heights(notes: &[Degree]) -> Vec<f64> {
    notes.iter().map(|note| note.height.get()).collect()
}

/// The semitones of a ratio.
fn semitones(numerator: u32, denominator: u32) -> f64 {
    let [above, below] = [numerator, denominator].map(|number| log2_dd(DoubleDouble::from_f64(number.into())));
    (above - below).mul_f64(12.0).to_f64()
}

fn ratio(text: &str) -> Option<(u32, u32)> {
    let (numerator, denominator) = text.split_once('/')?;
    Some((numerator.parse().ok()?, denominator.parse().ok()?))
}

/// Whether two heights are the same but for the rounding of the nearest binary64 number, of which the library's have the
/// fewest digits.
fn is_same(one: f64, other: f64) -> bool {
    (one - other).abs() <= f64::EPSILON * one.abs()
}

#[test]
fn every_file_comes_back_and_tells_where_its_scales_are_from() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/library");
    let mut files = 0;
    for entry in std::fs::read_dir(directory).expect("the files of the library") {
        let text = std::fs::read_to_string(entry.expect("a file").path()).expect("a text");
        let read = ScalesFile::read(&text).expect("a file of scales");
        assert_eq!(read.notices, []);
        let written = read.file.write().expect("memory for a file");
        let other = written
            .lines()
            .zip(text.lines())
            .find(|(written, line)| written != line);
        assert!(other.is_none() && written == text, "{other:?}");
        for (_, scale) in read.file.scales.entries() {
            let told = format!("\n// {}: ", scale.about.source);
            assert!(text.contains(&told), "the source of {}", scale.name);
        }
        let mut groups = LIBRARY.iter();
        assert!(groups.any(|group| group.scales().as_ref() == Ok(&read.file.scales)));
        files += 1;
    }
    // The melakartas have no file.
    assert_eq!(files + 1, LIBRARY.len());
}

#[test]
fn every_scale_is_right() {
    let mut names = BTreeSet::new();
    for (group, scale) in all() {
        let what = format!("{} of {group}", scale.name);
        assert_eq!(scale.fault(), None, "{what}");
        assert!(!scale.name.is_empty() && !scale.about.source.is_empty(), "{what}");
        assert!(scale.about.names().all(|name| name != scale.name), "{what}");
        assert!(names.insert((group, scale.name.clone())), "{what} comes twice");
        let period = scale.period.map_or(
            f64::INFINITY,
            |period| if group == "Chords" { 36.0 } else { period.get() },
        );
        let (up, down) = (heights(&scale.up), heights(&scale.down));
        assert!(
            up[0].to_bits() == 0 && up.iter().all(|height| (0.0..period).contains(height)),
            "{what}"
        );
        // All rise, but for the ragas that turn on their way, which is told, and fall likewise, to the root.
        let turns = |way: &str| scale.about.note.contains("It turns") && scale.about.note.contains(way);
        assert!(up.is_sorted_by(|a, b| a < b) != turns("way up"), "{what}: {up:?}");
        assert!(down.is_empty() || down.ends_with(&[0.0]), "{what}: {down:?}");
        let falls = down.is_sorted_by(|a, b| a > b);
        assert!(falls != (turns("down") && !down.is_empty()), "{what}: {down:?}");
        // Letters write each within little more than a quarter tone of how high it is, but for a piano whose keys are tuned far
        // from their names.
        let most = if scale.name.ends_with("The Well-Tuned Piano") {
            0.8
        } else {
            0.6
        };
        for degree in scale.up.iter().chain(&scale.down) {
            let off = |written: &Interval| (written.semitones() - degree.height.get()).abs();
            assert!(
                degree.written.as_ref().is_none_or(|written| off(written) < most),
                "{what}: {degree:?}"
            );
        }
    }
    assert!(names.len() > 500, "{}", names.len());
}

#[test]
fn what_ratios_name_is_as_high_as_they_are() {
    let mut count = 0;
    for (group, scale) in all() {
        for degree in &scale.up {
            if let Some((numerator, denominator)) = degree.name.as_deref().and_then(ratio) {
                let height = semitones(numerator, denominator);
                assert!(
                    is_same(degree.height.get(), height),
                    "{} of {group}: {degree:?}",
                    scale.name
                );
                count += 1;
            }
        }
        // Of the genera of the Greeks, the steps of the tetrachord are told, which comes twice, a tone apart.
        let steps = scale.about.note.split_once("Tetrachord ").map(|(_, told)| told);
        let steps: Vec<_> = steps
            .into_iter()
            .flat_map(|told| told.split(' '))
            .filter_map(ratio)
            .take(3)
            .collect();
        if let [first, second, _] = steps[..] {
            let two = (first.0 * second.0, first.1 * second.1);
            let lower = [(1, 1), first, two];
            let expected = lower
                .into_iter()
                .chain([(4, 3)])
                .chain(lower.map(|(a, b)| (3 * a, 2 * b)));
            for (own, (a, b)) in heights(&scale.up).into_iter().zip(expected) {
                assert!(is_same(own, semitones(a, b)), "{}: {own} for {a}/{b}", scale.name);
            }
            count += 7;
        }
    }
    assert!(count > 500, "{count}");
}

#[test]
fn modes_are_the_notes_of_their_scales_from_another_one_on() {
    let (modes, jazz) = (group("Modes, scales of five notes and blues"), group("Scales of jazz"));
    let find = |name: &str| {
        let in_jazz = jazz.entries().iter().any(|(_, scale)| scale.name == name);
        called(if in_jazz { &jazz } else { &modes }, name)
    };
    for (scale, others) in [
        (
            "Major",
            &["Dorian", "Phrygian", "Lydian", "Mixolydian", "Natural minor", "Locrian"][..],
        ),
        (
            "Harmonic minor",
            &[
                "Locrian ♮6",
                "Ionian ♯5",
                "Dorian ♯4",
                "Phrygian dominant",
                "Lydian ♯2",
                "Super-Locrian ♭♭7",
            ],
        ),
        (
            "Jazz minor",
            &[
                "Dorian ♭2",
                "Lydian augmented",
                "Lydian dominant",
                "Mixolydian ♭6",
                "Locrian ♮2",
                "Super-Locrian",
            ],
        ),
        (
            "Harmonic major",
            &[
                "Dorian ♭5",
                "Phrygian ♭4",
                "Lydian ♭3",
                "Mixolydian ♭2",
                "Lydian ♯2 ♯5",
                "Locrian ♭♭7",
            ],
        ),
        (
            "Major pentatonic",
            &[
                "Suspended pentatonic",
                "Blues minor pentatonic",
                "Blues major pentatonic",
                "Minor pentatonic",
            ],
        ),
    ] {
        for (first, name) in (1..).zip(others) {
            let mode = find(scale).mode(first, String::new()).expect("a mode");
            assert_eq!(mode.up, find(name).up, "{name} of {scale}");
        }
    }
    assert_eq!(heights(&find("Altered").up), heights(&find("Super-Locrian").up));
}

#[test]
fn tunings_by_fifths_are_as_high_as_these_lead() {
    let temperaments = group("Temperaments");
    let count = NonZeroU32::MIN.saturating_add(11);
    let (pure, comma) = (semitones(3, 2), semitones(81, 80));
    for (name, part) in [
        ("Quarter-comma meantone", 1.0 / 4.0),
        ("Third-comma meantone", 1.0 / 3.0),
        ("2/7-comma meantone", 2.0 / 7.0),
        ("Fifth-comma meantone", 1.0 / 5.0),
        ("Sixth-comma meantone", 1.0 / 6.0),
        ("Pythagorean", 0.0),
    ] {
        let rule = Scale::of_fifths(String::new(), pure - part * comma, -3, count).expect("a tuning");
        let mut rule = rule.up;
        rule.sort_by_key(|degree| degree.height);
        for (own, rule) in called(&temperaments, name).up.iter().zip(rule) {
            // The fifth is rounded twice, by half a unit in the last place of 7 each, and eight of them add up.
            let off = (own.height.get() - rule.height.get()).abs();
            assert!(
                off <= 8.0 * 8.0 * f64::EPSILON && own.written == rule.written,
                "{name}: {own:?} {rule:?}"
            );
        }
    }
    // Round the circle of a temperament, twelve fifths come to seven octaves, and none is far from pure.
    for (_, scale) in temperaments.entries() {
        let own = heights(&scale.up);
        let fifth = |at: usize| (own[(at + 7) % 12] - own[at] + 12.0) % 12.0;
        let (least, most) = (0..12)
            .map(fifth)
            .fold((12.0, 0.0), |(least, most), fifth| (fifth.min(least), fifth.max(most)));
        assert!(least > 6.7 && most < 7.7, "{}: {least} to {most}", scale.name);
    }
}

#[test]
fn ragas_have_the_notes_of_their_melakartas() {
    let (melakartas, modes) = (group("Melakartas"), group("Modes, scales of five notes and blues"));
    let melakartas: Vec<&Scale> = melakartas.entries().iter().map(|(_, scale)| scale).collect();
    let all: BTreeSet<Vec<u64>> = melakartas
        .iter()
        .map(|scale| heights(&scale.up).into_iter().map(f64::to_bits).collect())
        .collect();
    assert_eq!(all.len(), 72);
    for (number, name, own) in [
        (8, "Hanumatodi", "Phrygian"),
        (20, "Natabhairavi", "Natural minor"),
        (21, "Kiravani", "Harmonic minor"),
        (22, "Kharaharapriya", "Dorian"),
        (28, "Harikambhoji", "Mixolydian"),
        (29, "Dhirashankarabharanam", "Major"),
        (65, "Mechakalyani", "Lydian"),
    ] {
        let scale = melakartas[number - 1];
        assert_eq!(scale.name, name);
        assert_eq!(heights(&scale.up), heights(&called(&modes, own).up), "{name}");
    }
    let named: Vec<&str> = melakartas[55]
        .up
        .iter()
        .filter_map(|degree| degree.name.as_deref())
        .collect();
    assert_eq!(named, ["S", "R2", "G2", "M2", "P", "D1", "N2"]);
    // What is told of a raga leads to its melakarta. Two ragas have a note beside, for which they are known.
    let (ragas, mut beside) = (group("Scales of Carnatic ragas"), Vec::new());
    for (_, raga) in ragas.entries() {
        let told = raga.about.note.split_once("melakarta ").expect("its melakarta").1;
        let (number, name) = told.split_once(", ").expect("a number and a name");
        let melakarta = melakartas[number.parse::<usize>().expect("a number") - 1];
        assert!(name.starts_with(melakarta.name.as_str()), "{told}");
        let own = |degree: &Degree| melakarta.up.iter().any(|other| other.name == degree.name);
        let others = raga.up.iter().chain(&raga.down).filter(|degree| !own(degree));
        beside.extend(others.filter_map(|degree| Some((raga.name.as_str(), degree.name.as_deref()?))));
    }
    assert_eq!(beside, [("Bhairavi (Carnatic)", "D2"), ("Kapi", "N3")]);
}

#[test]
fn makams_have_the_signs_of_their_theory_on_their_usual_roots() {
    const COMMA: f64 = 12.0 / 53.0;
    let mut count = 0;
    for (_, makam) in group("Scales of Turkish makams").entries() {
        for degree in makam.up.iter().chain(&makam.down) {
            let commas = degree.height.get() / COMMA;
            assert!(
                (commas - commas.round()).abs() < 1e-13,
                "{}: {commas} commas",
                makam.name
            );
        }
        let (letter, commas) = match makam.up[0].name.as_deref() {
            Some("Dügâh") => (Letter::A, 0.0),
            Some("Rast") => (Letter::G, 0.0),
            Some("Segâh") => (Letter::B, -1.0),
            Some("Yegâh") => (Letter::D, 0.0),
            Some("Acem Aşîrân") => (Letter::F, 0.0),
            _ => continue,
        };
        let root = Spelling::new(letter, commas * COMMA).expect("a root");
        for (spelling, degree) in makam.written(&root).zip(&makam.up) {
            let alteration = spelling.expect("a letter").alteration();
            let commas = alteration / COMMA;
            let signs = [0.0, 1.0, 4.0, 5.0];
            let is_sign = signs.iter().any(|sign| (commas.abs() - sign).abs() < 1e-14);
            assert!(
                is_sign && (alteration.to_bits() == 0 || commas.abs() > 0.5),
                "{}: {degree:?} {commas}",
                makam.name
            );
            count += 1;
        }
    }
    assert!(count > 150, "{count}");
}
