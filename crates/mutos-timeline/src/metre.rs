// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Metres, and the bars into which they divide the beats (docs/DESIGN.md §4.3). They tell where a place is found on the page,
//! and nothing is computed from them: a beat is a quarter note in every metre.
//!
//! A metre is data and no quotient of two numbers, as a bar may be grouped by twos and threes, as in an aksak, may be a cycle
//! whose strokes have names, as in an usul or a tala, and there may be none at all.
//!
//! Bars and notes are exact, as long as the distances between the points and the places asked for are numbers that
//! [`Rational`] holds; of others the nearest is taken.

use std::num::NonZeroU32;
use std::sync::Arc;

use crate::{Beats, MapError, Rational};

/// Notes of a bar that belong together, all of one length.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Group {
    /// How many there are.
    pub notes: NonZeroU32,
    /// How many of them a whole note has: 4 where they are quarter notes. Any number will do, as 12 for the eighths of
    /// triplets.
    pub unit: NonZeroU32,
    /// How deep the group lies within others: 1 for one of those into which the bar itself falls, 2 for a group within such a
    /// one. The first group of a bar begins the bar, whatever is told here.
    pub level: u32,
    /// What its first note is called, such as a stroke of a drum or a clap.
    pub name: Option<String>,
}

impl Group {
    /// So many notes, of which a whole note has so many.
    #[must_use]
    pub const fn new(notes: NonZeroU32, unit: NonZeroU32) -> Self {
        let (level, name) = (1, None);
        Self {
            notes,
            unit,
            level,
            name,
        }
    }

    /// The length of one of its notes.
    #[must_use]
    pub fn note(&self) -> Beats {
        self.beats(1)
    }

    /// Its own.
    #[must_use]
    pub fn length(&self) -> Beats {
        self.beats(self.notes.get())
    }

    fn beats(&self, notes: u32) -> Beats {
        let length = Rational::new(4 * i64::from(notes), i64::from(self.unit.get()));
        Beats(length.expect("a quotient of integers of 34 bits, whose divisor is not 0"))
    }
}

/// A metre: the groups of notes that each bar has, one after the other. A copy shares them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Metre {
    groups: Arc<Vec<Group>>,
    bar: Beats,
}

impl Metre {
    /// The metre of these groups; none where there is no group, or where their lengths make up no fraction.
    #[must_use]
    pub fn new(groups: Vec<Group>) -> Option<Self> {
        let bar = groups.iter().try_fold(Rational::ZERO, exact_sum)?;
        (!groups.is_empty()).then(|| Self {
            groups: Arc::new(groups),
            bar: Beats(bar),
        })
    }

    /// So many notes in a bar, of which a whole note has so many: 3 and 4 for 3/4.
    #[must_use]
    pub fn of(notes: NonZeroU32, unit: NonZeroU32) -> Self {
        let group = Group::new(notes, unit);
        let bar = group.length();
        Self {
            groups: Arc::new(vec![group]),
            bar,
        }
    }

    /// The groups, at least one.
    #[must_use]
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    /// The length of a bar.
    #[must_use]
    pub const fn bar(&self) -> Beats {
        self.bar
    }

    /// Which group a note of the bar lies in, both counted from 0, and which note of that it is. A note that the bar does not
    /// have goes on from the last group.
    #[must_use]
    pub fn group_of(&self, note: i64) -> (usize, i64) {
        let last = self.groups.len() - 1;
        let mut rest = note;
        for (at, group) in self.groups[..last].iter().enumerate() {
            let notes = i64::from(group.notes.get());
            if rest < notes {
                return (at, rest);
            }
            rest -= notes;
        }
        (last, rest)
    }

    /// How much weight a note of the bar has, the less the larger the number: 0 for the first, the level of its group for one
    /// that begins another, and none for all others.
    #[must_use]
    pub fn level_of(&self, note: i64) -> Option<u32> {
        match self.group_of(note) {
            (0, 0) => Some(0),
            (group, 0) => Some(self.groups[group].level),
            _ => None,
        }
    }

    /// Which note of the bar lies so long after its beginning, counted from 0, and what is left of the way behind that. The way
    /// is not longer than the bar.
    fn note_at(&self, way: Rational) -> Option<(i64, Rational)> {
        let (last, before) = self.groups.split_last()?;
        let (mut first, mut rest) = (0_i64, way);
        for group in before {
            let length = group.length().0;
            if rest < length {
                return within(group, first, rest);
            }
            rest = rest.checked_sub(length)?;
            first = first.checked_add(group.notes.get().into())?;
        }
        within(last, first, rest)
    }

    /// How long after the beginning of the bar a note of it lies.
    fn way_to(&self, note: i64) -> Option<Beats> {
        let (group, place) = self.group_of(note);
        let within = self.groups[group].note().checked_mul(Rational::new(place, 1)?)?;
        let mut before = self.groups[..group].iter().map(Group::length);
        before.try_fold(within, Beats::checked_add)
    }
}

/// The note of a group so long after its beginning, counted from that of the bar, and what is left of the way.
fn within(group: &Group, first: i64, way: Rational) -> Option<(i64, Rational)> {
    let (note, rest) = way.divided(group.note().0)?;
    let last = i64::from(group.notes.get()) - 1;
    // Where the way was rounded, it may be that of the whole group: the last note then has all of its length behind it.
    let (note, rest) = if note > last {
        (last, group.note().0)
    } else {
        (note, rest)
    };
    Some((first.checked_add(note)?, rest))
}

/// The sum of a length and that of a group, if a fraction holds it exactly.
fn exact_sum(length: Rational, group: &Group) -> Option<Rational> {
    let wide = |n: i64| u128::from(n.unsigned_abs());
    let (other, unit) = (4 * u128::from(group.notes.get()), u128::from(group.unit.get()));
    let below = wide(length.denominator());
    let common = below / divisor(below, unit) * unit;
    // Neither number is above 2⁹⁸.
    let sum = wide(length.numerator()) * (common / below) + other * (common / unit);
    let divisor = divisor(sum, common);
    let part = |n: u128| i64::try_from(n / divisor).ok();
    Rational::new(part(sum)?, part(common)?)
}

/// The greatest common divisor of two numbers, the second above 0.
const fn divisor(mut a: u128, mut b: u128) -> u128 {
    while b > 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// A point from which another metre holds, or none. A bar begins there, whatever is left of the one before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetrePoint {
    /// Where it stands.
    pub at: Beats,
    /// The metre from there on; none where the music has no bars, up to the next point.
    pub metre: Option<Metre>,
}

impl MetrePoint {
    /// How many bars begin at the point or after it, and before a later beat: as often as the length of one goes into the way,
    /// rounded up. Without a metre, all of it is one bar.
    fn bars_before(&self, beat: Beats) -> Option<i64> {
        let back = -beat.checked_sub(self.at)?.0;
        match &self.metre {
            Some(metre) => back.divided(metre.bar().0)?.0.checked_neg(),
            None => Some(1),
        }
    }
}

/// A place as musicians name it, but counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarPosition {
    /// The bar: 0 for that which begins at the first point, below 0 for those before it.
    pub bar: i64,
    /// The note of the bar, over all of its groups.
    pub note: i64,
    /// What the place lies behind the beginning of that note, less than its length. Where there is no metre, that is all of the
    /// way from the point; before the first point, it is below 0 then.
    pub rest: Beats,
}

/// The metre at every beat, and the bars. Before the first point its metre holds too. Without a point there is no metre, and
/// all is one bar from beat 0.
#[derive(Clone, Debug)]
pub struct MetreMap {
    /// Each point with the number of the bar that begins there, at least one.
    points: Vec<(i64, MetrePoint)>,
}

impl MetreMap {
    /// The map of a list of points, each of which stands after the one before it.
    ///
    /// # Errors
    ///
    /// Where the list is out of order, a bar has no number of 64 bits, or there is no memory for it.
    pub fn new(points: &[MetrePoint]) -> Result<Self, MapError> {
        const NONE: MetrePoint = MetrePoint {
            at: Beats::ZERO,
            metre: None,
        };
        let points = if points.is_empty() { &[NONE] } else { points };
        let mut map = Self { points: Vec::new() };
        map.points
            .try_reserve_exact(points.len())
            .map_err(|_| MapError::Memory)?;
        for (index, point) in points.iter().enumerate() {
            let bar = match map.points.last() {
                None => 0,
                Some((_, last)) if point.at <= last.at => return Err(MapError::Order(index)),
                Some((bar, last)) => {
                    let bars = last.bars_before(point.at).and_then(|bars| bar.checked_add(bars));
                    bars.ok_or(MapError::Bars(index))?
                }
            };
            map.points.push((bar, point.clone()));
        }
        Ok(map)
    }

    /// The last point for which `before` holds, or the first.
    fn point(&self, before: impl Fn(&(i64, MetrePoint)) -> bool) -> &(i64, MetrePoint) {
        &self.points[self.points.partition_point(before).saturating_sub(1)]
    }

    /// The metre at a beat, if there is one: at a point, that from there on.
    #[must_use]
    pub fn metre_at(&self, beat: Beats) -> Option<&Metre> {
        self.point(|(_, point)| point.at <= beat).1.metre.as_ref()
    }

    /// The bar and the note at a beat; none where one of them has no number of 64 bits.
    #[must_use]
    pub fn position_at(&self, beat: Beats) -> Option<BarPosition> {
        let (first, point) = self.point(|(_, point)| point.at <= beat);
        let way = beat.checked_sub(point.at)?;
        let Some(metre) = &point.metre else {
            let (bar, note, rest) = (*first, 0, way);
            return Some(BarPosition { bar, note, rest });
        };
        let (bars, way) = way.0.divided(metre.bar().0)?;
        let (note, rest) = metre.note_at(way)?;
        Some(BarPosition {
            bar: first.checked_add(bars)?,
            note,
            rest: Beats(rest),
        })
    }

    /// The beat of a place; none where it is beyond the range. A note that its bar does not have lies beyond the bar.
    #[must_use]
    pub fn beat_of(&self, position: BarPosition) -> Option<Beats> {
        let (first, point) = self.point(|(first, _)| *first <= position.bar);
        let start = match &point.metre {
            Some(metre) => {
                let bars = Rational::new(position.bar.checked_sub(*first)?, 1)?;
                let bar = point.at.checked_add(metre.bar().checked_mul(bars)?)?;
                bar.checked_add(metre.way_to(position.note)?)?
            }
            None => point.at,
        };
        start.checked_add(position.rest)
    }
}
