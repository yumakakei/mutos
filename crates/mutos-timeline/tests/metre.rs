// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Bars and their notes in metres of several kinds, by hand.

use std::num::NonZeroU32;

use mutos_timeline::{BarPosition, Beats, MapError, Metre, MetreMap, MetrePoint, Rational};

fn beats(numerator: i64, denominator: i64) -> Beats {
    Beats(Rational::new(numerator, denominator).expect("a rational number"))
}

fn metre(notes: u32, unit: u32) -> Metre {
    let [notes, unit] = [notes, unit].map(|n| NonZeroU32::new(n).expect("a number above 0"));
    Metre { notes, unit }
}

fn point(at: Beats, metre: Metre) -> MetrePoint {
    MetrePoint { at, metre }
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
    assert_eq!((metre(4, 4).bar(), metre(4, 4).note()), (beats(4, 1), beats(1, 1)));
    assert_eq!((metre(6, 8).bar(), metre(6, 8).note()), (beats(3, 1), beats(1, 2)));
    assert_eq!((metre(3, 2).bar(), metre(3, 2).note()), (beats(6, 1), beats(2, 1)));
    // Five eighths of triplets.
    assert_eq!((metre(5, 12).bar(), metre(5, 12).note()), (beats(5, 3), beats(1, 3)));
    let most = metre(u32::MAX, 1);
    assert_eq!(most.bar(), beats(4 * i64::from(u32::MAX), 1));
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
    assert_eq!(map.metre_at(beats(31, 2)), metre(7, 8));
    assert_eq!(map.metre_at(beats(16, 1)), metre(3, 4));
    assert_eq!(map.metre_at(beats(-9, 1)), metre(1, 4));
}

#[test]
fn points_that_make_no_map_are_named() {
    let error = |points: &[MetrePoint]| MetreMap::new(points).err();
    let first = point(Beats::ZERO, metre(4, 4));
    assert_eq!(error(&[]), Some(MapError::Empty));
    assert_eq!(error(&[first, first]), Some(MapError::Order(1)));
    assert_eq!(
        error(&[first, point(beats(-1, 1), metre(3, 4))]),
        Some(MapError::Order(1))
    );
    let shortest = point(Beats::ZERO, metre(1, u32::MAX));
    let far = point(beats(i64::MAX, 1), metre(4, 4));
    assert_eq!(error(&[shortest, far]), Some(MapError::Bars(1)));
    let map = MetreMap::new(&[shortest]).expect("a map");
    assert_eq!(map.position_at(far.at), None);
    let position = BarPosition {
        bar: i64::MAX,
        note: 0,
        rest: far.at,
    };
    assert_eq!(map.beat_of(position), None);
}
