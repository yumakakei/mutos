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
//! Bars and notes are exact, as long as the distances between the points and the places asked for are numbers that
//! [`Rational`] holds; of others the nearest is taken.

use std::num::NonZeroU32;

use crate::{Beats, MapError, Rational};

/// A metre: how many notes of which kind a bar has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Metre {
    /// The notes of a bar.
    pub notes: NonZeroU32,
    /// How many of them a whole note has: 4 where they are quarter notes. Any number will do, as 12 for the eighths of
    /// triplets.
    pub unit: NonZeroU32,
}

impl Metre {
    /// The length of one of the notes that it counts.
    #[must_use]
    pub fn note(self) -> Beats {
        self.beats(1)
    }

    /// The length of a bar.
    #[must_use]
    pub fn bar(self) -> Beats {
        self.beats(self.notes.get())
    }

    fn beats(self, notes: u32) -> Beats {
        let length = Rational::new(4 * i64::from(notes), i64::from(self.unit.get()));
        Beats(length.expect("a quotient of integers of 34 bits, whose divisor is not 0"))
    }
}

/// A point from which another metre holds, and a bar begins, whatever is left of the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetrePoint {
    /// Where it stands.
    pub at: Beats,
    /// The metre from there on.
    pub metre: Metre,
}

impl MetrePoint {
    /// How many bars begin at the point or after it, and before a later beat: as often as the length of one goes into the way,
    /// rounded up.
    fn bars_before(self, beat: Beats) -> Option<i64> {
        let back = -beat.checked_sub(self.at)?.0;
        back.divided(self.metre.bar().0)?.0.checked_neg()
    }
}

/// A place as musicians name it, but counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarPosition {
    /// The bar: 0 for that which begins at the first point, below 0 for those before it.
    pub bar: i64,
    /// The note of the bar, in the unit of its metre.
    pub note: i64,
    /// What the place lies behind the beginning of that note, less than its length.
    pub rest: Beats,
}

/// The metre at every beat, and the bars. Before the first point its metre holds too.
#[derive(Clone, Debug)]
pub struct MetreMap {
    /// Each point with the number of the bar that begins there.
    points: Vec<(i64, MetrePoint)>,
}

impl MetreMap {
    /// The map of a list of points, each of which stands after the one before it.
    ///
    /// # Errors
    ///
    /// Where the list is empty or out of order, a bar has no number of 64 bits, or there is no memory for it.
    pub fn new(points: &[MetrePoint]) -> Result<Self, MapError> {
        let mut map = Self { points: Vec::new() };
        map.points
            .try_reserve_exact(points.len())
            .map_err(|_| MapError::Memory)?;
        for (index, &point) in points.iter().enumerate() {
            let bar = match map.points.last() {
                None => 0,
                Some((_, last)) if point.at <= last.at => return Err(MapError::Order(index)),
                Some((bar, last)) => {
                    let bars = last.bars_before(point.at).and_then(|bars| bar.checked_add(bars));
                    bars.ok_or(MapError::Bars(index))?
                }
            };
            map.points.push((bar, point));
        }
        if map.points.is_empty() {
            Err(MapError::Empty)
        } else {
            Ok(map)
        }
    }

    /// The last point for which `before` holds, or the first.
    fn point(&self, before: impl Fn(&(i64, MetrePoint)) -> bool) -> (i64, MetrePoint) {
        self.points[self.points.partition_point(before).saturating_sub(1)]
    }

    /// The metre at a beat: at a point, the one from there on.
    #[must_use]
    pub fn metre_at(&self, beat: Beats) -> Metre {
        self.point(|(_, point)| point.at <= beat).1.metre
    }

    /// The bar and the note at a beat; none where one of them has no number of 64 bits.
    #[must_use]
    pub fn position_at(&self, beat: Beats) -> Option<BarPosition> {
        let (first, point) = self.point(|(_, point)| point.at <= beat);
        let (notes, rest) = beat.checked_sub(point.at)?.0.divided(point.metre.note().0)?;
        let in_a_bar = i64::from(point.metre.notes.get());
        Some(BarPosition {
            bar: first.checked_add(notes.div_euclid(in_a_bar))?,
            note: notes.rem_euclid(in_a_bar),
            rest: Beats(rest),
        })
    }

    /// The beat of a place; none where it is beyond the range. A note that its bar does not have lies beyond the bar.
    #[must_use]
    pub fn beat_of(&self, position: BarPosition) -> Option<Beats> {
        let (first, point) = self.point(|(first, _)| *first <= position.bar);
        let times = |length: Beats, times: i64| length.checked_mul(Rational::new(times, 1)?);
        let bars = times(point.metre.bar(), position.bar.checked_sub(first)?)?;
        let notes = times(point.metre.note(), position.note)?;
        point
            .at
            .checked_add(bars)?
            .checked_add(notes)?
            .checked_add(position.rest)
    }
}
