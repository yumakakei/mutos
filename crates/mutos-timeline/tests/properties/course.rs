// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a tempo map keeps of the way of a tempo from one point to the next: which shapes it takes, and the seconds that they
//! need, by another integration, in binary64.

use mutos_math::dd::DoubleDouble;
use mutos_timeline::{Beats, Fault, Rational, Shape, TempoMap, TempoPoint};

/// The largest tempo, and one over the smallest.
fn largest() -> f64 {
    2.0_f64.powi(400)
}

/// The way of a tempo over a segment, by the parameter t: the four values of the part that has passed and of the tempo.
#[derive(Clone, Copy, Debug)]
struct Way {
    x: [f64; 4],
    y: [f64; 4],
}

impl Way {
    fn of(point: &TempoPoint) -> Self {
        let from = point.tempo;
        let thirds = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
        match point.shape {
            Shape::Hold => Self {
                x: thirds,
                y: [from; 4],
            },
            Shape::Line { to } => Self {
                x: thirds,
                y: [from, from * (2.0 / 3.0) + to / 3.0, from / 3.0 + to * (2.0 / 3.0), to],
            },
            Shape::Curve { handles, to } => Self {
                x: [0.0, handles[0].at, handles[1].at, 1.0],
                y: [from, handles[0].value, handles[1].value, to],
            },
        }
    }

    /// The same way from its end to its beginning.
    fn reversed(self) -> Self {
        let from_the_end = [3, 2, 1, 0];
        Self {
            x: from_the_end.map(|k| 1.0 - self.x[k]),
            y: from_the_end.map(|k| self.y[k]),
        }
    }

    /// The tempo at t, and the sum of its terms without their signs, by which its rounding errors are held.
    fn tempo(self, t: f64) -> (f64, f64) {
        let s = 1.0 - t;
        let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
        let terms = [0, 1, 2, 3].map(|k| weights[k] * self.y[k]);
        (terms.iter().sum(), terms.iter().map(|term| term.abs()).sum())
    }

    /// x′(t).
    fn speed(self, t: f64) -> f64 {
        let (rest, steps) = (1.0 - t, [0, 1, 2].map(|k| self.x[k + 1] - self.x[k]));
        3.0 * (rest * rest * steps[0] + 2.0 * rest * t * steps[1] + t * t * steps[2])
    }

    /// The places where the tempo turns, in order, between two others.
    fn turns(self, from: f64, to: f64) -> Vec<f64> {
        let [a, b, c] = [0, 1, 2].map(|k| self.y[k + 1] - self.y[k]);
        // a(1 − t)² + 2b(1 − t)t + ct² = (a − 2b + c)t² + 2(b − a)t + a.
        let (square, half, rest) = (a - 2.0 * b + c, b - a, a);
        let root = (half * half - square * rest).max(0.0).sqrt();
        let first = if half > 0.0 { -half - root } else { -half + root };
        let mut turns = vec![from, to];
        turns.extend(
            [first / square, rest / first]
                .into_iter()
                .filter(|t| from < *t && *t < to),
        );
        turns.sort_by(f64::total_cmp);
        turns
    }

    /// The least part of the sum of its terms without their signs that the tempo comes down to.
    fn least(self) -> f64 {
        let half = |way: Self| {
            let part = |t| {
                let (tempo, size) = way.tempo(t);
                tempo / size
            };
            way.turns(0.0, 0.5).into_iter().map(part).fold(f64::INFINITY, f64::min)
        };
        half(self).min(half(self.reversed()))
    }

    /// The integral of x′/y from 0 to a place up to 1/2, by Simpson's rule on ever smaller intervals, from parts of those on
    /// which the tempo only rises or only falls: where whole ones agreed with their halves, it could be by chance.
    fn time(self, to: f64) -> f64 {
        const PARTS: u32 = 32;
        let slowness = |t: f64| self.speed(t).max(0.0) / self.tempo(t).0;
        let mut total = 0.0;
        for ends in self.turns(0.0, to).windows(2) {
            let place = |k: u32| {
                let t = ends[0] + (ends[1] - ends[0]) * f64::from(k) / f64::from(PARTS);
                (t, slowness(t))
            };
            let mut open: Vec<[(f64, f64); 2]> = (0..PARTS).map(|k| [place(k), place(k + 1)]).collect();
            while let Some([(a, at_a), (b, at_b)]) = open.pop() {
                let middle = f64::midpoint(a, b);
                let at_middle = slowness(middle);
                let quarters = [f64::midpoint(a, middle), f64::midpoint(middle, b)].map(slowness);
                let coarse = (b - a) / 6.0 * (at_a + 4.0 * at_middle + at_b);
                let fine = (b - a) / 12.0 * (at_a + 4.0 * (quarters[0] + quarters[1]) + 2.0 * at_middle + at_b);
                if (fine - coarse).abs() <= 1e-9 * fine.max(1e-6 * total) || middle <= a || middle >= b {
                    total += fine + (fine - coarse) / 15.0;
                } else {
                    open.extend([[(middle, at_middle), (b, at_b)], [(a, at_a), (middle, at_middle)]]);
                }
            }
        }
        total
    }

    /// That from 0 to 1, near whose end 1 − t is told exactly.
    fn whole(self) -> f64 {
        self.time(0.5) + self.reversed().time(0.5)
    }
}

/// Whether the point's tempo or shape has the fault that the map found in it.
pub fn is_faulty(point: &TempoPoint, fault: Fault) {
    let numbers = |tempi: &[f64], others: &[f64]| {
        tempi.iter().all(|y| (1.0 / largest()..=largest()).contains(y)) && others.iter().all(|x| x.abs() <= largest())
    };
    let sound = match point.shape {
        Shape::Hold => numbers(&[point.tempo], &[]),
        Shape::Line { to } => numbers(&[point.tempo, to], &[]),
        Shape::Curve { handles: [a, b], to } => numbers(&[point.tempo, to], &[a.at, a.value, b.at, b.value]),
    };
    let way = Way::of(point);
    match fault {
        Fault::Value => assert!(!sound, "{point:?} has its numbers within the range"),
        Fault::Backwards => assert!(sound && runs_back(way) > -1e-15, "{point:?} does not run back"),
        Fault::Stops => assert!(sound && way.least() < 1e-15, "{point:?} does not stop"),
        Fault::Memory => panic!("{point:?} found no memory"),
    }
}

/// How far below 0 the speed of a way comes, or how far above 0 it stays with a sign below 0: the most of −x′(t)/3, relative
/// to the distances of the handles.
fn runs_back(way: Way) -> f64 {
    let [a, b, c] = [0, 1, 2].map(|k| DoubleDouble::from_f64(way.x[k + 1]) - DoubleDouble::from_f64(way.x[k]));
    let size = a.hi.abs() + b.hi.abs() + c.hi.abs();
    // Below 0 between the ends only where b is, and then least at (a − b)/(a − 2b + c), where it is (ac − b²)/(a − 2b + c).
    let ends = f64::max(-a.hi, -c.hi);
    if b.hi >= 0.0 || ends > 0.0 {
        return ends / size;
    }
    let between = (b * b - a * c) / (a - b.scaled(1) + c);
    (between.hi / size).max(ends / size)
}

/// Whether a shape that the map took goes on in time and never stops.
pub fn is_sound(point: &TempoPoint) {
    let way = Way::of(point);
    assert!(runs_back(way) < 1e-15, "{point:?} runs back");
    assert!(way.least() > 0.0 || way.least() > -1e-15, "{point:?} stops");
}

/// The beats between two points.
fn length(from: Beats, to: Beats) -> f64 {
    to.0.minus(from.0).to_f64()
}

/// Whether the seconds between two points, and those up to a place between them, are what another integration gives.
pub fn takes_its_time(map: &TempoMap, from: &TempoPoint, to: &TempoPoint) {
    let way = Way::of(from);
    let [first, last] = [from, to].map(|point| map.seconds_at(point.at).0);
    let expected = 60.0 * length(from.at, to.at) * way.whole();
    // The rounding of binary64 where the terms of the tempo cancel, and that of long times that are taken from each other.
    let allowed = expected * (1e-7 + 1e-14 / way.least().max(1e-30)) + 1e-22 * (first.hi.abs() + last.hi.abs());
    let off = (last - first).hi - expected;
    assert!(
        off.abs() <= allowed,
        "{off:e} from {expected:e} seconds between {from:?} and {to:?}"
    );
}

/// The segment of a beat: its point, the one after it, and the tempo that ends at the beat, if a point stands there.
fn segment(points: &[TempoPoint], beat: Beats) -> (&TempoPoint, Option<&TempoPoint>, Option<f64>) {
    let after = points.partition_point(|point| point.at <= beat);
    let at = after.saturating_sub(1);
    let before = (points[at].at == beat && at > 0).then(|| Way::of(&points[at - 1]).y[3]);
    (&points[at], points.get(after.max(1)), before)
}

/// How far the seconds of a beat may lie from the exact ones, by what the map promises, with room to spare.
pub fn slack(map: &TempoMap, points: &[TempoPoint], beat: Beats) -> f64 {
    let mut reach = map.seconds_at(beat).0.hi.abs();
    let (point, next, _) = segment(points, beat);
    let (zero, after_zero, _) = segment(points, Beats::ZERO);
    for end in [Some(point), next, Some(zero), after_zero].into_iter().flatten() {
        reach = reach.max(map.seconds_at(end.at).0.hi.abs());
    }
    let way = Way::of(point);
    let size = way.y.iter().fold(0.0_f64, |size, y| size.max(y.abs()));
    let cancelled = size / map.tempo_at(beat);
    let all = next.map_or(0.0, |next| length(point.at, next.at));
    reach * (2.0_f64.powi(-80) + 2.0_f64.powi(-94) / way.least().max(1e-30))
        + 2.0_f64.powi(-92) * cancelled.max(1.0) * all * 60.0 / map.tempo_at(beat)
}

/// Whether a beat comes back from its seconds, where the tempo does not change too much for telling by how much it may miss.
pub fn comes_back(map: &TempoMap, points: &[TempoPoint], beat: Beats, slack: f64) {
    let (point, next, before) = segment(points, beat);
    let way = Way::of(point);
    let tempo = map.tempo_at(beat);
    let (least, most) = way.y.iter().fold((f64::INFINITY, 0.0_f64), |(least, most), &y| {
        (least.min(y), most.max(y))
    });
    assert!(
        next.is_none() || way.least() < 1e-9 || (least * (1.0 - 1e-15)..=most * (1.0 + 1e-15)).contains(&tempo),
        "a tempo of {tempo} at {beat:?} between {points:?}"
    );
    if least <= 0.0 || most / least > 1e6 || before.is_some_and(|before| before / tempo > 1e6) {
        return;
    }
    let seconds = map.seconds_at(beat);
    let back = map.beats_at(seconds);
    let exact = Beats::<DoubleDouble>::from(beat).0;
    let all = next.map_or(0.0, |next| length(point.at, next.at));
    let fastest = most.max(before.unwrap_or(0.0));
    let allowed = 4.0 * slack * fastest / 60.0 + 2.0_f64.powi(-92) * all + 2.0_f64.powi(-98) * exact.hi.abs();
    assert!(
        (back.0 - exact).hi.abs() <= allowed,
        "{beat:?} comes back as {back:?}, {allowed:e} allowed: {points:?}"
    );
    let apart = Rational::new(1, beat.0.denominator()).map_or(0.0, |unit| unit.to_double_double().scaled(-64).to_f64());
    // What makes a fraction of a double-double takes its digits down to 2⁻¹²⁶.
    if allowed + 2.0_f64.powi(-125) < apart {
        assert_eq!(back.nearest(), Some(beat));
    }
}
