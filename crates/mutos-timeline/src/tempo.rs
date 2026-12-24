// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The tempo map, which leads from beats to seconds and back (docs/DESIGN.md §4.2, docs/ALGORITHMS.md §2.20).

use mutos_math::dd::DoubleDouble;

use crate::curve::Course;
use crate::{Beats, Fault, MapError, Rational, Seconds, Shape};

/// A point of a tempo map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TempoPoint {
    /// Where it stands.
    pub at: Beats,
    /// The tempo from there on, in beats a minute.
    pub tempo: f64,
    /// How the tempo goes on to the next point. After the last one it stays as it is.
    pub shape: Shape,
}

/// What a tempo map knows of a point and of the beats up to the next.
#[derive(Clone, Debug)]
struct Segment {
    at: Rational,
    /// The seconds of that beat.
    seconds: DoubleDouble,
    tempo: f64,
    /// The beats up to the next point; none after the last.
    length: DoubleDouble,
    /// The way of the tempo there, where it does not stay as it is.
    course: Option<Course>,
}

const ZERO: DoubleDouble = DoubleDouble::from_f64(0.0);

impl Segment {
    /// The seconds from the point to a beat, up to the next point; before the point, its tempo holds.
    fn seconds_to(&self, beat: Rational) -> DoubleDouble {
        let beats = beat.minus(self.at);
        let minutes = match &self.course {
            Some(course) if beats.hi > 0.0 => course.time_at(beats / self.length) * self.length,
            _ => beats.div_f64(self.tempo),
        };
        minutes.mul_f64(60.0)
    }

    /// The seconds up to the next point: where the tempo falls to its end, much of them may lie in the last beats that a
    /// quotient tells from it.
    fn whole(&self) -> DoubleDouble {
        let minutes = match &self.course {
            Some(course) => course.time() * self.length,
            None => self.length.div_f64(self.tempo),
        };
        minutes.mul_f64(60.0)
    }

    /// The beats from the point in so many seconds, up to the next point or before the point.
    fn beats_in(&self, seconds: DoubleDouble) -> DoubleDouble {
        let minutes = seconds.div_f64(60.0);
        match &self.course {
            Some(course) if minutes.hi > 0.0 => course.across_at(minutes / self.length) * self.length,
            _ => minutes.mul_f64(self.tempo),
        }
    }
}

/// The tempo at every beat, and the second on which it falls. Beat 0 falls on second 0; before the first point its tempo
/// holds, and after the last one the tempo of that.
///
/// The seconds of a beat err by at most 2⁻⁸⁷ + n·2⁻¹⁰⁴ of those that the segments from beat 0 to there take, n of them, and
/// by those that 2⁻⁹⁸ of a segment's length takes at the beat and at beat 0. Where a curve has handles below 0, terms cancel
/// in its values: its seconds are those of a curve whose four values lie within 2⁻¹⁰⁰ of the given ones, relatively. The beat
/// of a second is one whose seconds lie so close to it, but for 2⁻¹⁰⁰ of itself.
#[derive(Clone, Debug)]
pub struct TempoMap {
    segments: Vec<Segment>,
}

impl TempoMap {
    /// The map of a list of points, each of which stands after the one before it.
    ///
    /// # Errors
    ///
    /// Where the list is empty or out of order, a tempo or a shape is none ([`Fault`]), or there is no memory for it.
    pub fn new(points: &[TempoPoint]) -> Result<Self, MapError> {
        let mut segments: Vec<Segment> = Vec::new();
        segments.try_reserve_exact(points.len()).map_err(|_| MapError::Memory)?;
        for (index, point) in points.iter().enumerate() {
            let course = Course::new(point.tempo, point.shape).map_err(|fault| match fault {
                Fault::Memory => MapError::Memory,
                fault => MapError::Tempo(index, fault),
            })?;
            let next = points.get(index + 1);
            if next.is_some_and(|next| next.at <= point.at) {
                return Err(MapError::Order(index + 1));
            }
            segments.push(Segment {
                at: point.at.0,
                seconds: ZERO,
                tempo: point.tempo,
                length: next.map_or(ZERO, |next| next.at.0.minus(point.at.0)),
                course: course.filter(|_| next.is_some()),
            });
        }
        // From beat 0 on both ways, so that nothing cancels.
        let from = segments
            .partition_point(|segment| segment.at <= Rational::ZERO)
            .saturating_sub(1);
        let segment = segments.get_mut(from).ok_or(MapError::Empty)?;
        segment.seconds = -segment.seconds_to(Rational::ZERO);
        for next in from + 1..segments.len() {
            let before = &segments[next - 1];
            segments[next].seconds = before.seconds + before.whole();
        }
        for index in (0..from).rev() {
            segments[index].seconds = segments[index + 1].seconds - segments[index].whole();
        }
        Ok(Self { segments })
    }

    /// The segment that holds a place, `before` telling whether a segment begins at that place or before it.
    fn segment(&self, before: impl Fn(&Segment) -> bool) -> &Segment {
        &self.segments[self.segments.partition_point(before).saturating_sub(1)]
    }

    /// The second on which a beat falls.
    #[must_use]
    pub fn seconds_at(&self, beat: Beats) -> Seconds<DoubleDouble> {
        let segment = self.segment(|segment| segment.at <= beat.0);
        Seconds(segment.seconds + segment.seconds_to(beat.0))
    }

    /// The beat that falls on a second; no number where the second is none, or beyond 2⁵⁰⁰.
    #[must_use]
    pub fn beats_at(&self, second: Seconds<DoubleDouble>) -> Beats<DoubleDouble> {
        let segment = self.segment(|segment| (segment.seconds - second.0).hi <= 0.0);
        Beats(segment.at.to_double_double() + segment.beats_in(second.0 - segment.seconds))
    }

    /// The tempo at a beat, in beats a minute: at a point, the one from there on.
    #[must_use]
    pub fn tempo_at(&self, beat: Beats) -> f64 {
        let segment = self.segment(|segment| segment.at <= beat.0);
        match &segment.course {
            Some(course) if segment.at < beat.0 => course.value_at(beat.0.minus(segment.at) / segment.length),
            _ => segment.tempo,
        }
    }
}
