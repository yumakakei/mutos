// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Bars and their notes in metres of several kinds, by hand.

use std::num::NonZeroU32;

use mutos_timeline::{BarPosition, Beats, Group, MapError, Metre, MetreMap, MetrePoint, Rational};

fn beats(numerator: i64, denominator: i64) -> Beats {
    Beats(Rational::new(numerator, denominator).expect("a rational number"))
}

fn group(notes: u32, unit: u32) -> Group {
    let [notes, unit] = [notes, unit].map(|n| NonZeroU32::new(n).expect("a number above 0"));
    Group::new(notes, unit)
}

fn metre(notes: u32, unit: u32) -> Metre {
    let group = group(notes, unit);
    Metre::of(group.notes, group.unit)
}

fn point(at: Beats, metre: Metre) -> MetrePoint {
    let metre = Some(metre);
    MetrePoint { at, metre }
}

/// From here on without bars.
fn free(at: Beats) -> MetrePoint {
    MetrePoint { at, metre: None }
}

/// Holds the bar and the note of beats, both ways.
fn holds(map: &MetreMap, places: &[(Beats, i64, i64, Beats)]) {
    for &(beat, bar, note, rest) in places {
        let position = BarPosition { bar, note, rest };
        assert_eq!(map.position_at(beat), Some(position), "{beat:?}");
        assert_eq!(map.beat_of(position), Some(beat), "{position:?}");
    }
}

#[test]
fn notes_have_the_length_of_their_kind() {
    for (notes, unit, bar, note) in [
        (4, 4, beats(4, 1), beats(1, 1)),
        (6, 8, beats(3, 1), beats(1, 2)),
        (3, 2, beats(6, 1), beats(2, 1)),
        // Five eighths of triplets.
        (5, 12, beats(5, 3), beats(1, 3)),
        (u32::MAX, 1, beats(4 * i64::from(u32::MAX), 1), beats(4, 1)),
    ] {
        let metre = metre(notes, unit);
        assert_eq!((metre.bar(), metre.groups()[0].note()), (bar, note), "{notes}/{unit}");
        assert_eq!(Metre::new(vec![group(notes, unit)]), Some(metre));
    }
    assert_eq!(Metre::new(Vec::new()), None);
    // No fraction holds the sum of these.
    let primes = [u32::MAX - 4, u32::MAX - 16, u32::MAX - 64];
    assert_eq!(Metre::new(primes.map(|unit| group(1, unit)).to_vec()), None);
}

#[test]
fn groups_of_a_bar_have_their_weight() {
    // An aksak of 2 + 2 + 3 eighths, in its second bar.
    let aksak = Metre::new([2, 2, 3].map(|notes| group(notes, 8)).to_vec()).expect("a metre");
    let levels: Vec<Option<u32>> = (0..7).map(|note| aksak.level_of(note)).collect();
    assert_eq!(levels, [Some(0), None, Some(1), None, Some(1), None, None]);
    assert_eq!(
        [0, 1, 3, 6, 9].map(|note| aksak.group_of(note)),
        [(0, 0), (0, 1), (1, 1), (2, 2), (2, 5)]
    );
    let map = MetreMap::new(&[point(Beats::ZERO, aksak)]).expect("a map");
    holds(
        &map,
        &[
            (beats(7, 2), 1, 0, Beats::ZERO),
            (beats(5, 1), 1, 3, Beats::ZERO),
            (beats(11, 2), 1, 4, Beats::ZERO),
            (beats(27, 4), 1, 6, beats(1, 4)),
            (beats(-1, 4), -1, 6, beats(1, 4)),
        ],
    );
    // Two quarters and three eighths; and a cycle of strokes that have names, the third of them within a group of four.
    let mixed = Metre::new(vec![group(2, 4), group(3, 8)]).expect("a metre");
    assert_eq!(mixed.bar(), beats(7, 2));
    let map = MetreMap::new(&[point(Beats::ZERO, mixed)]).expect("a map");
    holds(
        &map,
        &[(beats(5, 2), 0, 3, Beats::ZERO), (beats(9, 4), 0, 2, beats(1, 4))],
    );
    let strokes = [(4, 1, "düm"), (2, 1, "tek"), (2, 2, "ke")];
    let strokes = strokes.map(|(notes, level, name)| Group {
        level,
        name: Some(name.to_owned()),
        ..group(notes, 8)
    });
    let cycle = Metre::new(strokes.to_vec()).expect("a metre");
    let of = |note| {
        (
            cycle.level_of(note),
            cycle.groups()[cycle.group_of(note).0].name.as_deref(),
        )
    };
    assert_eq!(
        [0, 3, 4, 6].map(of),
        [
            (Some(0), Some("düm")),
            (None, Some("düm")),
            (Some(1), Some("tek")),
            (Some(2), Some("ke"))
        ]
    );
}

#[test]
fn music_without_a_metre_is_one_bar() {
    let map = MetreMap::new(&[
        point(beats(0, 1), metre(4, 4)),
        free(beats(8, 1)),
        point(beats(45, 2), metre(3, 4)),
        free(beats(24, 1)),
    ])
    .expect("a map");
    holds(
        &map,
        &[
            (beats(7, 1), 1, 3, Beats::ZERO),
            (beats(8, 1), 2, 0, Beats::ZERO),
            (beats(22, 1), 2, 0, beats(14, 1)),
            (beats(45, 2), 3, 0, Beats::ZERO),
            (beats(1000, 1), 4, 0, beats(976, 1)),
        ],
    );
    assert_eq!(
        (map.metre_at(beats(9, 1)), map.metre_at(beats(23, 1))),
        (None, Some(&metre(3, 4)))
    );
    // Before the first point too, and where there is no point at all.
    for map in [MetreMap::new(&[free(beats(0, 1))]), MetreMap::new(&[])] {
        holds(
            &map.expect("a map"),
            &[(beats(-5, 3), 0, 0, beats(-5, 3)), (beats(5, 3), 0, 0, beats(5, 3))],
        );
    }
}

#[test]
fn bars_are_counted_from_the_first_point_on() {
    let map = MetreMap::new(&[point(Beats::ZERO, metre(4, 4))]).expect("a map");
    holds(
        &map,
        &[
            (beats(0, 1), 0, 0, Beats::ZERO),
            (beats(17, 3), 1, 1, beats(2, 3)),
            (beats(400, 1), 100, 0, Beats::ZERO),
            // Before it the bars go on.
            (beats(-1, 4), -1, 3, beats(3, 4)),
            (beats(-4, 1), -1, 0, Beats::ZERO),
        ],
    );
}

#[test]
fn another_metre_begins_a_bar_whatever_is_left_of_the_last_one() {
    // An upbeat of one quarter, two bars of 4/4, then 7/8 for three bars, the last of them cut after two eighths.
    let map = MetreMap::new(&[
        point(beats(-1, 1), metre(1, 4)),
        point(beats(0, 1), metre(4, 4)),
        point(beats(8, 1), metre(7, 8)),
        point(beats(16, 1), metre(3, 4)),
    ])
    .expect("a map");
    holds(
        &map,
        &[
            (beats(-1, 1), 0, 0, Beats::ZERO),
            (beats(0, 1), 1, 0, Beats::ZERO),
            (beats(7, 1), 2, 3, Beats::ZERO),
            (beats(8, 1), 3, 0, Beats::ZERO),
            (beats(47, 4), 4, 0, beats(1, 4)),
            (beats(31, 2), 5, 1, Beats::ZERO),
            (beats(16, 1), 6, 0, Beats::ZERO),
            (beats(21, 1), 7, 2, Beats::ZERO),
        ],
    );
    assert_eq!(map.metre_at(beats(31, 2)), Some(&metre(7, 8)));
    assert_eq!(map.metre_at(beats(16, 1)), Some(&metre(3, 4)));
    assert_eq!(map.metre_at(beats(-9, 1)), Some(&metre(1, 4)));
}

#[test]
fn points_that_make_no_map_are_named() {
    let error = |points: &[MetrePoint]| MetreMap::new(points).err();
    let first = || point(Beats::ZERO, metre(4, 4));
    assert_eq!(error(&[first(), first()]), Some(MapError::Order(1)));
    assert_eq!(
        error(&[first(), point(beats(-1, 1), metre(3, 4))]),
        Some(MapError::Order(1))
    );
    let shortest = point(Beats::ZERO, metre(1, u32::MAX));
    let far = point(beats(i64::MAX, 1), metre(4, 4));
    assert_eq!(error(&[shortest.clone(), far.clone()]), Some(MapError::Bars(1)));
    let map = MetreMap::new(&[shortest]).expect("a map");
    assert_eq!(map.position_at(far.at), None);
    let position = BarPosition {
        bar: i64::MAX,
        note: 0,
        rest: far.at,
    };
    assert_eq!(map.beat_of(position), None);
}

#[test]
fn the_last_note_goes_on_to_the_end_of_its_bar() {
    // A bar of a seventh and a fifth of a beat, and a place in it that is told by the largest numbers there are. It lies closer
    // to the end of the bar than any fraction does to a fifth of a beat, other than that itself.
    let metre = Metre::new(vec![group(1, 28), group(1, 20)]).expect("a metre");
    let map = MetreMap::new(&[point(Beats::ZERO, metre)]).expect("a map");
    let below = i64::MAX - (i64::MAX - 3) % 35;
    let above = i64::try_from((12 * i128::from(below) - 1) / 35).expect("less than below");
    let place = map.position_at(beats(above, below)).expect("a place");
    let (bar, note, rest) = (0, 1, beats(1, 5));
    assert_eq!(place, BarPosition { bar, note, rest });
}
