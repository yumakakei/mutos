// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the fractions and the maps of the timeline keep, whatever they are given, for the tests, which draw bytes, and for
//! the fuzz targets, which are given any: fractions of any two integers, metres of any numbers at any beats, and tempo maps
//! of any points, among them tempi and handles of any bits. What the lanes keep is told in [`lanes`].

#![allow(dead_code, reason = "the fuzz targets and each file of tests take what they need")]

pub mod course;
pub mod lanes;
pub mod values;

use std::num::NonZeroU32;

use mutos_math::dd::DoubleDouble;
use mutos_timeline::{
    Beats, Group, Handle, MapError, Metre, MetreMap, MetrePoint, Rational, SamplePosition, Seconds, Shape, TempoMap,
    TempoPoint,
};

/// The bytes that make up what a property is tried on, read from the front. After the last one there are zeros.
struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.0.split_at(self.0.len().min(N));
        self.0 = rest;
        let mut bytes = [0; N];
        bytes[..head.len()].copy_from_slice(head);
        bytes
    }

    fn byte(&mut self) -> u8 {
        self.take::<1>()[0]
    }

    /// A number from 0 to 1.
    fn part(&mut self) -> f64 {
        f64::from(u16::from_le_bytes(self.take())) / 65536.0
    }

    /// A fraction, of any two integers or of small ones.
    fn fraction(&mut self) -> Rational {
        let (numerator, denominator) = match self.byte() % 4 {
            0 => (i64::from_le_bytes(self.take()), i64::from_le_bytes(self.take())),
            1 => (i64::from_le_bytes(self.take()), 1),
            2 => (
                i32::from_le_bytes(self.take()).into(),
                u16::from_le_bytes(self.take()).into(),
            ),
            _ => (i16::from_le_bytes(self.take()).into(), self.byte().into()),
        };
        Rational::new(numerator, denominator).unwrap_or(Rational::ZERO)
    }

    /// A tempo or the value of a handle: of any bits, or one of those that music has.
    fn value(&mut self, any: bool) -> f64 {
        if any {
            f64::from_le_bytes(self.take())
        } else {
            20.0 + 300.0 * self.part()
        }
    }

    fn shape(&mut self, any: bool) -> Shape {
        match self.byte() % 4 {
            0 => Shape::Hold,
            1 => Shape::Line { to: self.value(any) },
            _ => {
                let mut handle = || Handle {
                    at: if any {
                        f64::from_le_bytes(self.take())
                    } else {
                        self.part()
                    },
                    value: self.value(any),
                };
                let handles = [handle(), handle()];
                let to = self.value(any);
                Shape::Curve { handles, to }
            }
        }
    }

    fn count(&mut self) -> NonZeroU32 {
        let number = if self.byte().is_multiple_of(4) {
            u32::from_le_bytes(self.take())
        } else {
            self.byte().into()
        };
        NonZeroU32::new(number).unwrap_or(NonZeroU32::MIN)
    }

    /// A metre of one group or of a few, or none.
    fn metre(&mut self) -> Option<Metre> {
        let (notes, unit) = (self.count(), self.count());
        let more = self.byte() % 8;
        if more == 7 {
            return None;
        }
        let mut groups = vec![Group::new(notes, unit)];
        for level in 0..more.saturating_sub(3) {
            let unit = if self.byte() < 192 { unit } else { self.count() };
            let name = (level == 1).then(|| "tek".to_owned());
            groups.push(Group {
                level: level.into(),
                name,
                ..Group::new(self.count(), unit)
            });
        }
        // Where no fraction holds the sum, the first group alone.
        Some(Metre::new(groups).unwrap_or_else(|| Metre::of(notes, unit)))
    }

    /// The beats of up to eight points: in order, one some way after the other, or of any fractions.
    fn beats(&mut self) -> Vec<Beats> {
        let (count, ordered) = (self.byte() % 9, !self.byte().is_multiple_of(8));
        let mut at = Rational::ZERO;
        let mut beats = Vec::new();
        for _ in 0..count {
            let next = self.fraction();
            at = if ordered {
                let step = if next < Rational::ZERO { -next } else { next };
                at.checked_add(step).unwrap_or(at)
            } else {
                next
            };
            beats.push(Beats(at));
        }
        beats
    }
}

/// The property that the fuzz target `tempo` holds: the first byte chooses among the three below, and the rest is their input.
pub fn timeline(bytes: &[u8]) {
    let mut input = Input(bytes);
    match input.byte() % 4 {
        0 => fractions(&mut input),
        1 => metres(&mut input),
        _ => tempi(&mut input),
    }
}

fn of(n: u128) -> DoubleDouble {
    DoubleDouble::from_u128(n)
}

fn greatest_common_divisor(a: u128, b: u128) -> u128 {
    if b == 0 { a } else { greatest_common_divisor(b, a % b) }
}

/// Whether an operation gave the quotient of two integers, the second above 0: exactly where the quotient in lowest terms
/// has room, else a fraction next to it, and none only beyond the range.
fn holds(what: &str, result: Option<Rational>, numerator: i128, denominator: i128) {
    let limit = i64::MAX.unsigned_abs().into();
    let (size, over) = (numerator.unsigned_abs(), denominator.unsigned_abs());
    let Some(result) = result else {
        assert!(size / over >= limit, "{what}: nothing for {numerator}/{denominator}");
        return;
    };
    let divisor = greatest_common_divisor(size, over);
    let (p, q) = (size / divisor, over / divisor);
    let (numerator, denominator) = (i128::from(result.numerator()), i128::from(result.denominator()));
    assert!(denominator > 0 && greatest_common_divisor(numerator.unsigned_abs(), denominator.unsigned_abs()) == 1);
    let told = numerator.unsigned_abs();
    if p <= limit && q <= limit {
        assert!(
            told == p && denominator.unsigned_abs() == q,
            "{what}: {result:?}, not {p}/{q}"
        );
    } else {
        // Two parts of 2⁶³ hold every number within 2⁻⁶³ of itself, or of 1 where it is below 1.
        let [size, over] = [size, over].map(|n| if n < 1 << 100 { of(n) } else { of(n >> 28).scaled(28) });
        let exact = size / over;
        let off = (result.to_double_double().abs() - exact).hi.abs();
        assert!(
            off <= exact.hi.max(1.0) * 2.0_f64.powi(-62),
            "{what}: {result:?} for {p}/{q}"
        );
    }
}

/// The arithmetic of any two fractions, and what comes of the first one.
fn fractions(input: &mut Input<'_>) {
    let (x, y) = (input.fraction(), input.fraction());
    let [over_x, over_y] = [x.denominator(), y.denominator()].map(i128::from);
    // The two over one denominator, and their product's numerator.
    let (first, second) = (i128::from(x.numerator()) * over_y, i128::from(y.numerator()) * over_x);
    let (both, product) = (over_x * over_y, i128::from(x.numerator()) * i128::from(y.numerator()));
    holds("x + y", x.checked_add(y), first + second, both);
    holds("x - y", x.checked_sub(y), first - second, both);
    holds("x * y", x.checked_mul(y), product, both);
    assert_eq!(x.cmp(&y), first.cmp(&second));
    if second == 0 {
        assert_eq!((x.checked_div(y), x.divided(y)), (None, None));
    } else {
        holds("x / y", x.checked_div(y), first * second.signum(), second.abs());
    }
    if let Some((times, rest)) = x.divided(y) {
        assert!(second > 0 && Rational::ZERO <= rest && rest <= y);
        assert_eq!(i128::from(times), first.div_euclid(second));
        holds("the rest of x by y", Some(rest), first.rem_euclid(second), both);
    }
    // As a double-double the difference keeps its digits, however close the two are. The reckoning here errs by as much.
    let apart = values::whole(first - second) / values::whole(both);
    let off = (x.minus(y) - apart).hi.abs();
    assert!(
        off <= apart.hi.abs() * 2.0_f64.powi(-101),
        "{x:?} - {y:?} is off by {off:e}"
    );
    let wide = x.to_double_double();
    if x.denominator() < 1 << 30 && x.numerator().abs() < 1 << 50 {
        assert_eq!(Rational::nearest(wide), Some(x), "a simple fraction comes back");
    } else if let Some(near) = Rational::nearest(wide) {
        assert!((near.minus(x)).hi.abs() <= wide.hi.abs().max(1.0) * 2.0_f64.powi(-62));
    }
    let samples = wide * y.to_double_double();
    if let Some(place) = Seconds(x).sample(y) {
        assert!(second > 0);
        let rest = product - i128::from(place.index) * both;
        assert!(
            -both <= 2 * rest && 2 * rest < both,
            "{place:?} is not the nearest sample"
        );
        near_sample(samples, place);
    }
    if let Some(place) = Seconds(wide).sample(y) {
        near_sample(samples, place);
    } else {
        assert!(
            second <= 0 || samples.hi.abs() > 2.0_f64.powi(62),
            "no sample for {samples:?}"
        );
    }
}

/// Whether a place in a stream of samples is that of a number of samples, as far as binary64 tells it, and told from the
/// nearest one.
fn near_sample(samples: DoubleDouble, SamplePosition { index, offset }: SamplePosition) {
    let sample = Rational::new(index, 1).unwrap_or(-Rational::ONE).to_double_double();
    let allowed = 2.0_f64.powi(-53) + samples.hi.abs() * 2.0_f64.powi(-96);
    let off = sample + DoubleDouble::from_f64(offset) - samples;
    assert!(
        off.hi.abs() <= allowed && (-0.5..=0.5).contains(&offset),
        "{index} and {offset} for {samples:?}"
    );
}

/// Metres of any groups from any beats on, or none, and the bars of any beats.
fn metres(input: &mut Input<'_>) {
    let points: Vec<MetrePoint> = input
        .beats()
        .into_iter()
        .map(|at| {
            let metre = input.metre();
            MetrePoint { at, metre }
        })
        .collect();
    let disorder = points.windows(2).position(|pair| pair[1].at <= pair[0].at);
    let map = match MetreMap::new(&points) {
        Ok(map) => map,
        Err(MapError::Order(point)) => return assert_eq!(disorder, Some(point - 1)),
        Err(MapError::Bars(point)) => {
            let way = points[point].at.0.minus(points[0].at.0).hi;
            return assert!(way > 2.0_f64.powi(31), "too many bars in {way} beats");
        }
        Err(error) => panic!("{error}"),
    };
    assert_eq!(disorder, None);
    let mut last = None;
    let mut beats: Vec<Beats> = points.iter().map(|point| point.at).collect();
    beats.extend((0..8).map(|_| Beats(input.fraction())));
    beats.sort();
    for beat in beats {
        let from = points.iter().rev().find(|point| point.at <= beat).or(points.first());
        let (start, metre) = from.map_or((Beats::ZERO, None), |from| (from.at, from.metre.as_ref()));
        assert_eq!(map.metre_at(beat), metre);
        let Some(position) = map.position_at(beat) else {
            // Of the shortest notes, whole notes over 2³² − 1, less than 2³¹ make up a beat. Bars count from the first point.
            let way = beat.0.minus(points[0].at.0).hi.abs();
            assert!(way > 2.0_f64.powi(31), "no bar for {beat:?} in {points:?}");
            continue;
        };
        // Distances with room for all their digits lead back exactly.
        let simple = |x: Beats| x.0.denominator() < 1 << 15 && x.0.numerator().abs() < 1 << 30;
        let mut is_simple = simple(beat) && simple(start);
        if let Some(metre) = metre {
            is_simple &= metre.groups().iter().all(|group| group.unit.get() < 1 << 15) && metre.groups().len() < 3;
            in_a_bar(metre, position.note, position.rest);
        } else {
            assert_eq!(
                (position.note, Some(position.rest)),
                (0, beat.checked_sub(start)),
                "all is one bar"
            );
        }
        assert!(
            last <= Some((position.bar, position.note)),
            "{beat:?} lies in an earlier bar"
        );
        last = Some((position.bar, position.note));
        if is_simple {
            assert_eq!(map.beat_of(position), Some(beat), "{position:?} in {metre:?}");
        }
        if start == beat {
            assert_eq!((position.note, position.rest), (0, Beats::ZERO), "a metre begins a bar");
        }
    }
}

/// A note of a metre, and what lies behind it, are those of a bar, whose groups are gone through one after the other.
fn in_a_bar(metre: &Metre, note: i64, rest: Beats) {
    let mut first = 0;
    let mut length = Rational::ZERO;
    let mut found = None;
    for (at, group) in metre.groups().iter().enumerate() {
        let notes = i64::from(group.notes.get());
        if (first..first + notes).contains(&note) {
            assert_eq!(metre.group_of(note), (at, note - first));
            let level = match (note, note - first) {
                (0, _) => Some(0),
                (_, 0) => Some(group.level),
                _ => None,
            };
            assert_eq!(metre.level_of(note), level);
            found = Some(group);
        }
        first += notes;
        length = length.checked_add(group.length().0).expect("the sum of a metre");
    }
    let group = found.unwrap_or_else(|| panic!("no note {note} in {metre:?}"));
    assert!(Beats::ZERO <= rest && rest <= group.note());
    assert_eq!(metre.bar(), Beats(length));
    let beyond = metre.groups().len() - 1;
    assert_eq!(
        metre.group_of(first),
        (beyond, metre.groups()[beyond].notes.get().into())
    );
}

/// Tempo maps of any points, and any beats and seconds in them.
fn tempi(input: &mut Input<'_>) {
    let any = input.byte().is_multiple_of(4);
    let points: Vec<TempoPoint> = input
        .beats()
        .into_iter()
        .map(|at| TempoPoint {
            at,
            tempo: input.value(any),
            shape: input.shape(any),
        })
        .collect();
    let map = match TempoMap::new(&points) {
        Ok(map) => map,
        Err(MapError::Empty) => return assert_eq!(points.len(), 0),
        Err(MapError::Order(point)) => return assert!(points[point].at <= points[point - 1].at),
        Err(MapError::Tempo(point, fault)) => return course::is_faulty(&points[point], fault),
        Err(error) => panic!("{error}"),
    };
    let ways = course::are_sound(&points);
    for (index, pair) in points.windows(2).enumerate() {
        assert!(pair[0].at < pair[1].at);
        course::takes_its_time(&map, &points, &ways, index);
    }
    assert_eq!(
        map.seconds_at(Beats::ZERO).0,
        DoubleDouble::from_f64(0.0),
        "beat 0 falls on second 0"
    );

    let mut beats: Vec<Beats> = points.iter().map(|point| point.at).collect();
    beats.extend((0..8).map(|_| Beats(input.fraction())));
    for pair in points.windows(2) {
        let part = Rational::new(u16::from_le_bytes(input.take()).into(), 1 << 16);
        let way = pair[1]
            .at
            .checked_sub(pair[0].at)
            .and_then(|way| way.checked_mul(part?));
        beats.extend(way.and_then(|way| pair[0].at.checked_add(way)));
    }
    beats.sort();
    // The seconds rise with the beats, but for what each of the two may err by.
    let mut last: Option<(DoubleDouble, f64)> = None;
    for beat in beats {
        let seconds = map.seconds_at(beat).0;
        let slack = course::slack(&map, &points, &ways, beat);
        let rises = last.is_none_or(|(last, before)| (last - seconds).hi <= slack + before);
        assert!(
            seconds.hi.is_finite() && rises,
            "{beat:?} falls on {seconds:?}, after {last:?}, {slack:e} allowed: {points:?}"
        );
        last = Some((seconds, slack));
        course::comes_back(&map, &points, &ways, beat);
    }
    // Every second has a beat; of numbers that are none, and beyond 2⁵⁰⁰, nothing is promised but an end.
    let second = DoubleDouble::from_f64(f64::from_le_bytes(input.take()));
    let beat = map.beats_at(Seconds(second));
    assert!(
        beat.0.hi.is_finite() || second.hi.is_nan() || second.hi.abs() > 2.0_f64.powi(500),
        "{second:?} has no beat: {points:?}"
    );
}
