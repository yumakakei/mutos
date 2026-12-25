// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The tempo map against mpmath (`scripts/tempo_references.py`): the seconds of beats, the tempo there and the beats of
//! those seconds lie as close to the exact ones as its documentation promises, for the tempi that music has and for those at
//! the edges of what is allowed; and simple cases by hand.

use mutos_math::dd::{DoubleDouble, LN_2};
use mutos_timeline::{Beats, Fault, Handle, MapError, Rational, Seconds, Shape, TempoMap, TempoPoint};

fn r(numerator: i64, denominator: i64) -> Rational {
    Rational::new(numerator, denominator).expect("a rational number")
}

fn bits(word: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(word, 16).expect("a binary64 in hexadecimal"))
}

fn beat(word: &str) -> Beats {
    let (numerator, denominator) = word.split_once('/').expect("a fraction");
    let whole = |word: &str| word.parse().expect("an integer");
    Beats(r(whole(numerator), whole(denominator)))
}

/// A beat, the seconds and the tempo there, and by how much these and the beat of those seconds may err.
struct Reference {
    beat: Beats,
    seconds: DoubleDouble,
    tempo: DoubleDouble,
    errors: [f64; 3],
}

/// The maps of the references, each with its beats.
fn references() -> Vec<(Vec<TempoPoint>, Vec<Reference>)> {
    let mut maps = Vec::new();
    for line in include_str!("data/tempo.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words[0] == "map" {
            maps.push((Vec::new(), Vec::new()));
            continue;
        }
        let (points, beats): &mut (Vec<TempoPoint>, Vec<Reference>) = maps.last_mut().expect("a map");
        let at = beat(words[1]);
        let numbers: Vec<f64> = words[2..].iter().map(|word| bits(word)).collect();
        if words[0] == "point" {
            let shape = match numbers[1..] {
                [] => Shape::Hold,
                [to] => Shape::Line { to },
                [x1, y1, x2, y2, to] => Shape::Curve {
                    handles: [(x1, y1), (x2, y2)].map(|(at, value)| Handle { at, value }),
                    to,
                },
                _ => panic!("no shape: {line}"),
            };
            let tempo = numbers[0];
            points.push(TempoPoint { at, tempo, shape });
        } else {
            let [hi, lo, tempo_hi, tempo_lo, ref errors @ ..] = numbers[..] else {
                panic!("no reference: {line}");
            };
            beats.push(Reference {
                beat: at,
                seconds: DoubleDouble { hi, lo },
                tempo: DoubleDouble {
                    hi: tempo_hi,
                    lo: tempo_lo,
                },
                errors: errors.try_into().expect("three errors"),
            });
        }
    }
    maps
}

#[test]
fn seconds_tempi_and_beats_are_as_exact_as_promised() {
    let mut worst = [0.0_f64; 3];
    let maps = references();
    for (points, beats) in &maps {
        let map = TempoMap::new(points).unwrap_or_else(|error| panic!("{error}: {points:?}"));
        for reference in beats {
            let off = [
                map.seconds_at(reference.beat).0 - reference.seconds,
                DoubleDouble::from_f64(map.tempo_at(reference.beat)) - reference.tempo,
                map.beats_at(Seconds(reference.seconds)).0 - Beats::<DoubleDouble>::from(reference.beat).0,
            ];
            for ((off, error), worst) in off.into_iter().zip(reference.errors).zip(&mut worst) {
                assert!(
                    off.hi.abs() <= error,
                    "{:?}: off by {off:?}, where {error:e} is allowed, in {points:?}",
                    reference.beat
                );
                if error > 0.0 {
                    *worst = worst.max(off.hi.abs() / error);
                }
            }
        }
    }
    println!("{} maps; the largest parts of what is allowed: {worst:?}", maps.len());
}

#[test]
fn simple_beats_come_back_from_their_seconds_exactly() {
    for (points, beats) in &references() {
        let map = TempoMap::new(points).expect("a map");
        for reference in beats {
            let Reference { beat, errors, .. } = reference;
            let back = map.beats_at(map.seconds_at(*beat)).nearest();
            // No other fraction lies within 2⁻⁶³ over the denominator of a beat, and so none is nearer to what lies within half
            // of that.
            let apart = r(1, beat.0.denominator()).to_double_double().scaled(-64).to_f64();
            if 2.0 * errors[2] < apart {
                assert_eq!(back, Some(*beat));
            }
        }
    }
}

fn point(at: Rational, tempo: f64, shape: Shape) -> TempoPoint {
    TempoPoint {
        at: Beats(at),
        tempo,
        shape,
    }
}

fn map(points: &[TempoPoint]) -> TempoMap {
    TempoMap::new(points).unwrap_or_else(|error| panic!("{error}"))
}

/// The seconds of a beat, as a fraction.
fn seconds(map: &TempoMap, numerator: i64, denominator: i64) -> Option<Rational> {
    map.seconds_at(Beats(r(numerator, denominator)))
        .nearest()
        .map(|seconds| seconds.0)
}

#[test]
fn a_beat_takes_half_a_second_at_120() {
    let steady = map(&[point(r(5, 1), 120.0, Shape::Hold)]);
    assert_eq!(seconds(&steady, 7, 1), Some(r(7, 2)), "after the point");
    assert_eq!(seconds(&steady, 1, 3), Some(r(1, 6)), "before it");
    assert_eq!(seconds(&steady, -9, 7), Some(r(-9, 14)));
    // From beat 4 on a beat takes a second, and 3/4 of one from beat 10 on.
    let steps = map(&[
        point(r(0, 1), 120.0, Shape::Hold),
        point(r(4, 1), 60.0, Shape::Hold),
        point(r(10, 1), 80.0, Shape::Hold),
    ]);
    assert_eq!(seconds(&steps, 4, 1), Some(r(2, 1)));
    assert_eq!(seconds(&steps, 17, 2), Some(r(13, 2)));
    assert_eq!(seconds(&steps, 12, 1), Some(r(19, 2)));
    assert_eq!(
        steps.tempo_at(Beats(r(4, 1))).total_cmp(&60.0),
        std::cmp::Ordering::Equal
    );
    assert_eq!(
        steps.tempo_at(Beats(r(399, 100))).total_cmp(&120.0),
        std::cmp::Ordering::Equal
    );
    // The same beats, counted from another one, take the same time.
    let later = map(&[
        point(r(-6, 1), 120.0, Shape::Hold),
        point(r(-2, 1), 60.0, Shape::Hold),
        point(r(4, 1), 80.0, Shape::Hold),
    ]);
    assert_eq!(seconds(&later, -6, 1), Some(r(-4, 1)));
    assert_eq!(seconds(&later, 6, 1), Some(r(11, 2)));
}

/// The first power of a double-double, the second or the third.
fn powered(x: DoubleDouble, power: u32) -> DoubleDouble {
    (1..power).fold(x, |product, _| product * x)
}

/// Of a tempo whose square is a straight line over the beats, n of them from a to b take 2n/(a + b) minutes, and of one
/// whose cube is, 3n(a + b)/(2(a² + ab + b²)).
///
/// The handles of the shapes are rounded to binary64. The places of the two are within 4u or 10u of theirs, and their values within
/// 3u of the larger tempo, by their formulas. So x′ is off by at most six times the one, y by 9/4 times the other, and the time,
/// ∫ x′/y, by at most (6 × 10 + 9/4)u times the ratio of the two tempi of itself. A tempo y with y^q even over the beats
/// changes by |b^q − a^q|/(q·y^(q−1)) for each part of the segment, of which the places are off by 3/4 of what the handles are at most.
#[test]
fn ritardandi_take_the_time_of_their_laws() {
    const U: f64 = f64::EPSILON / 2.0;
    // What the second order adds is far below a thousandth of the first.
    const MORE: f64 = 1.001;
    let number = DoubleDouble::from_f64;
    for (a, b) in [(120.0_f64, 60.0_f64), (60.0, 180.0), (97.5, 13.25), (1.0, 1000.0)] {
        let [from, to] = [a, b].map(number);
        let (square, ratio) = (from * from + from * to + to * to, a.max(b) / a.min(b));
        let laws = [
            (Shape::even_in_time(a, b), 2, number(12.0) / (from + to), 4.0),
            (
                Shape::even_in_power(a, b),
                3,
                (from + to).mul_f64(18.0) / square.scaled(1),
                10.0,
            ),
        ];
        for (shape, power, minutes, places) in laws {
            let map = map(&[point(r(0, 1), a, shape), point(r(6, 1), 200.0, Shape::Hold)]);
            let took = map.seconds_at(Beats(r(6, 1))).0;
            let off = (took / minutes.mul_f64(60.0) - number(1.0)).hi.abs();
            let allowed = (6.0 * places + 2.25) * U * ratio * MORE;
            assert!(
                off <= allowed,
                "{shape:?} took {took:?}, {off:e} off, beyond {allowed:e}"
            );
            let q = f64::from(power);
            let [first, last] = [from, to].map(|tempo| powered(tempo, power));
            for k in 0..6 {
                let law = first + ((last - first) * DoubleDouble::ratio(k, 6));
                let tempo = map.tempo_at(Beats(r(i64::try_from(k).expect("a beat"), 1)));
                let off = (powered(number(tempo), power) / law - number(1.0)).hi.abs();
                let spread = (last - first).hi.abs() / (q * law.hi);
                let allowed = q * (0.75 * places * U * spread + (2.25 * a.max(b) / tempo + 1.0) * U) * MORE;
                assert!(
                    off <= allowed,
                    "{tempo} after {k} beats of {shape:?}, beyond {allowed:e}"
                );
            }
        }
    }
    // A tempo that stays the same is a curve of either kind too.
    assert_eq!(Shape::even_in_time(90.0, 90.0), Shape::even_in_power(90.0, 90.0));
}

#[test]
fn a_tempo_may_jump_where_a_ritardando_ends() {
    let map = map(&[
        point(r(0, 1), 120.0, Shape::Line { to: 60.0 }),
        point(r(4, 1), 120.0, Shape::Hold),
    ]);
    // The minutes of a straight line: n·ln(a/b)/(a − b), 4 ln 2 seconds here, as exactly as the map promises.
    let took = map.seconds_at(Beats(r(4, 1))).0;
    let off = (took - LN_2.scaled(2)).hi.abs();
    assert!(off <= 2.0_f64.powi(-86) * took.hi, "{took:?}");
    // 120 − 60·3.999/4, rounded once, and the tempo after the jump.
    let before = map.tempo_at(Beats(r(3999, 1000)));
    assert_eq!(before.to_bits(), DoubleDouble::ratio(60_015, 1000).to_f64().to_bits());
    assert_eq!(map.tempo_at(Beats(r(4, 1))).to_bits(), 120.0_f64.to_bits());
}

#[test]
fn points_that_make_no_map_are_named() {
    let steady = point(r(0, 1), 120.0, Shape::Hold);
    let error = |points: &[TempoPoint]| TempoMap::new(points).err();
    assert_eq!(error(&[]), Some(MapError::Empty));
    assert_eq!(error(&[steady, steady]), Some(MapError::Order(1)));
    let before = point(r(-1, 5), 120.0, Shape::Hold);
    assert_eq!(error(&[steady, before]), Some(MapError::Order(1)));
    let curve = |x1, y1, x2, y2| Shape::Curve {
        handles: [(x1, y1), (x2, y2)].map(|(at, value)| Handle { at, value }),
        to: 100.0,
    };
    for tempo in [
        0.0,
        -0.0,
        -60.0,
        f64::NAN,
        f64::INFINITY,
        2.0_f64.powi(401),
        2.0_f64.powi(-401),
    ] {
        let wrong = Some(MapError::Tempo(0, Fault::Value));
        assert_eq!(error(&[point(r(0, 1), tempo, Shape::Hold)]), wrong);
        assert_eq!(error(&[point(r(0, 1), 100.0, Shape::Line { to: tempo })]), wrong);
    }
    for (shape, fault) in [
        (curve(f64::NAN, 100.0, 0.5, 100.0), Some(Fault::Value)),
        (curve(0.5, 100.0, 0.5, f64::NEG_INFINITY), Some(Fault::Value)),
        // Handles before the segment and behind it, and such as cross too far.
        (curve(-1e-9, 100.0, 0.5, 100.0), Some(Fault::Backwards)),
        (curve(0.5, 100.0, 1.0 + 1e-9, 100.0), Some(Fault::Backwards)),
        (curve(1.0, 100.0, -1e-9, 100.0), Some(Fault::Backwards)),
        (curve(1.0 + 1e-9, 100.0, 0.0, 100.0), Some(Fault::Backwards)),
        (curve(1.0, 100.0, 0.0, 100.0), None),
        (curve(0.0, 100.0, 1.0, 100.0), None),
        (curve(4.0 / 3.0 - 1e-9, 100.0, 2.0 / 3.0, 100.0), None),
        // From 100 to 100 by way of −100/3 a curve touches 0.
        (curve(0.5, -100.0, 0.5, -100.0), Some(Fault::Stops)),
        (curve(0.5, -100.0 / 3.0, 0.5, -100.0 / 3.0), Some(Fault::Stops)),
        (curve(0.5, -33.0, 0.5, -33.0), None),
    ] {
        let points = [steady, point(r(1, 1), 100.0, shape)];
        assert_eq!(
            error(&points),
            fault.map(|fault| MapError::Tempo(1, fault)),
            "{shape:?}"
        );
    }
    let told = MapError::Tempo(1, Fault::Backwards).to_string();
    assert_eq!(told, "the tempo from point 1 on runs back in time");
}
