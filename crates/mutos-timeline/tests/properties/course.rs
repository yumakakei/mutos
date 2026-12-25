// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a tempo map keeps of the way of a tempo from one point to the next: which shapes it takes, and the seconds that they
//! need, by another integration, whose own error is bounded for every curve. So the map is held to the very bounds that it
//! promises (docs/ALGORITHMS.md §2.20), at any beats of any curves.

use mutos_math::dd::{DoubleDouble, power_of_two};
use mutos_timeline::{Beats, Fault, Rational, Shape, TempoMap, TempoPoint};

/// u² = 2⁻¹⁰⁶.
const U2: f64 = f64::from_bits((1023 - 106) << 52);

/// By how much a bound is raised for binary64's own roundings.
const RAISED: f64 = 1.0 + 1.0 / 1_099_511_627_776.0;

fn number(x: f64) -> DoubleDouble {
    DoubleDouble::from_f64(x)
}

/// A number in double-double and what it errs by at most, carried through each operation by the operation's own bound.
#[derive(Clone, Copy, Debug)]
struct Near {
    value: DoubleDouble,
    error: f64,
}

impl Near {
    fn exact(value: DoubleDouble) -> Self {
        Self { value, error: 0.0 }
    }

    fn size(self) -> f64 {
        self.value.hi.abs() * (1.0 + f64::EPSILON)
    }

    /// The largest magnitude that the exact number may have.
    fn most(self) -> f64 {
        (self.size() + self.error) * RAISED
    }

    fn add(self, other: Self) -> Self {
        let value = self.value + other.value;
        let error = (self.error + other.error + 3.1 * U2 * value.hi.abs()) * RAISED;
        Self { value, error }
    }

    fn sub(self, other: Self) -> Self {
        self.add(other.times(-1.0))
    }

    /// The product with a power of 2, or with its negative.
    fn times(self, power: f64) -> Self {
        Self {
            value: self.value.mul_f64(power),
            error: self.error * power.abs(),
        }
    }

    fn mul(self, other: Self) -> Self {
        let value = self.value * other.value;
        let error = self.size() * other.error + other.most() * self.error + 5.0 * U2 * value.hi.abs();
        Self {
            value,
            error: error * RAISED,
        }
    }

    /// The quotient by a number whose exact value is not 0.
    fn div(self, other: Self) -> Self {
        let value = self.value / other.value;
        let least = other.value.hi.abs() * (1.0 - f64::EPSILON) - other.error;
        assert!(least > 0.0, "a quotient by what may be 0");
        let error = (self.error + value.hi.abs() * other.error) / least + 11.0 * U2 * value.hi.abs();
        Self {
            value,
            error: error * RAISED,
        }
    }
}

/// The largest tempo, and one over the smallest.
fn largest() -> f64 {
    power_of_two(400)
}

/// The way of a tempo over a segment, by the parameter t, both as Bézier curves: the part that has passed, by the three
/// steps between its four values, and the tempo by its four.
#[derive(Clone, Copy, Debug)]
struct Way {
    steps: [Near; 3],
    tempi: [Near; 4],
}

/// What is known of a way.
#[derive(Clone, Copy, Debug)]
pub struct Known {
    /// The time that it takes, in minutes for each beat: ∫ x′/y dt from 0 to 1.
    whole: Near,
    /// A bound of the least part of the sum of its terms without their signs that the tempo comes down to: 1 where no term is
    /// below 0.
    least: f64,
    /// The least and the largest of the tempo's four values, between which it lies.
    ends: [f64; 2],
}

/// Below this part of the terms that it is the sum of, a tempo is taken as none.
const NONE: f64 = f64::from_bits((1023 - 80) << 52);

/// How many terms of a series are taken on each piece.
const TERMS: usize = 100;

impl Way {
    fn of(point: &TempoPoint) -> Self {
        let exact = |x: f64| Near::exact(number(x));
        let from = exact(point.tempo);
        let third = exact(1.0).div(exact(3.0));
        let straight = |to: Near| {
            let step = to.sub(from).mul(third);
            Self {
                steps: [third; 3],
                tempi: [from, from.add(step), to.sub(step), to],
            }
        };
        match point.shape {
            Shape::Hold => straight(from),
            Shape::Line { to } => straight(exact(to)),
            Shape::Curve { handles: [a, b], to } => {
                let of = |from: f64, to: f64| Near::exact(number(to) - number(from));
                // The difference of two binary64 is a double-double exactly.
                Self {
                    steps: [of(0.0, a.at), of(a.at, b.at), of(b.at, 1.0)],
                    tempi: [from, exact(a.value), exact(b.value), exact(to)],
                }
            }
        }
    }

    /// The same way from its end to its beginning.
    fn reversed(mut self) -> Self {
        self.steps.reverse();
        self.tempi.reverse();
        self
    }

    /// The coefficients of x′ and of y by the powers of what the parameter is away from here, and the tempo here without the signs
    /// of its terms.
    fn around(&self, here: DoubleDouble) -> ([Near; 3], [Near; 4], f64) {
        let (here, three) = (Near::exact(here), Near::exact(number(3.0)));
        let rest = Near::exact(number(1.0)).sub(here);
        let [early, both, late] = [rest.mul(rest), rest.mul(here), here.mul(here)];
        // Bézier curves of the second order and of the first.
        let square = |of: [Near; 3]| early.mul(of[0]).add(both.mul(of[1]).times(2.0)).add(late.mul(of[2]));
        let line = |of: [Near; 2]| rest.mul(of[0]).add(here.mul(of[1]));
        let turns = |of: [Near; 3]| [of[1].sub(of[0]), of[2].sub(of[1])];
        let bends = turns(self.steps);
        let speed = [
            square(self.steps).mul(three),
            line(bends).mul(three).times(2.0),
            bends[1].sub(bends[0]).mul(three),
        ];
        let tempi = self.tempi;
        let rises = [0, 1, 2].map(|k| tempi[k + 1].sub(tempi[k]));
        let bends = turns(rises);
        let first = rest
            .mul(early)
            .mul(tempi[0])
            .add(early.mul(here).mul(tempi[1]).mul(three));
        let second = late
            .mul(rest)
            .mul(tempi[2])
            .mul(three)
            .add(here.mul(late).mul(tempi[3]));
        let own = [
            first.add(second),
            square(rises).mul(three),
            line(bends).mul(three),
            bends[1].sub(bends[0]),
        ];
        let (before, after) = (rest.value.hi, here.value.hi);
        let weights = [
            before * before * before,
            3.0 * before * before * after,
            3.0 * before * after * after,
            after * after * after,
        ];
        let size = weights
            .iter()
            .zip(tempi)
            .map(|(weight, y)| weight * y.size())
            .sum::<f64>();
        (speed, own, size)
    }

    /// ∫ x′/y dt from 0 to 1/2, and the least part of its terms that the tempo comes down to in the middle of a piece; no
    /// time where that is below [`NONE`].
    ///
    /// The way is cut into pieces on which, with δ of half a piece's length, y differs by at most half of itself from its value
    /// in the middle as far as 2δ from there, in the complex plane too. There x′/y is no larger than twice the largest x′ over
    /// that value, M, so that by Cauchy's estimate its series in what t is away from the middle, over δ, has coefficients of at
    /// most M/2ᵏ: what the terms after the first K leave out of the integral is at most 2δM/2ᴷ. The coefficients come from
    /// y·Σcₖ = x′ one after another.
    fn first_half(&self) -> (Option<Near>, f64) {
        let nothing = Near::exact(number(0.0));
        let (mut total, mut lowest) = (nothing, 1.0_f64);
        // Each piece by its middle and δ, the first of those that are open last. The ends are halves of halves, which the
        // double-doubles hold.
        let mut open = vec![(number(0.25), 0.25_f64)];
        while let Some((middle, half)) = open.pop() {
            let (speed, tempo, size) = self.around(middle);
            let own = tempo[0].value.hi - tempo[0].error;
            let part = own / size;
            if self.tempi.iter().any(|y| y.value.hi < 0.0) {
                lowest = lowest.min(part);
            }
            // The middles of its halves are told from its own as long as the double-doubles hold them: near 0 as far as binary64
            // goes, and elsewhere to some 2⁻¹⁰⁶.
            let quarter = 0.5 * half;
            let halves = [middle + number(quarter), middle - number(quarter)];
            let told = halves
                .iter()
                .all(|other| (*other - middle).hi.abs().to_bits() == quarter.to_bits());
            if part < NONE || !told || half < power_of_two(-1000) {
                return (None, lowest.min(part));
            }
            let reach = 2.0 * half;
            let differs = ((tempo[3].most() * reach + tempo[2].most()) * reach + tempo[1].most()) * reach;
            if differs > 0.499 * own {
                open.extend(halves.map(|middle| (middle, quarter)));
                continue;
            }
            let bound = 2.0 * ((speed[2].most() * reach + speed[1].most()) * reach + speed[0].most()) / own;
            // The powers of δ, of which the coefficients take their parts, are powers of 2.
            let scaled = |c: Near, power: i32| c.times(half.powi(power));
            let speed = [speed[0], scaled(speed[1], 1), scaled(speed[2], 2)];
            let others = [scaled(tempo[1], 1), scaled(tempo[2], 2), scaled(tempo[3], 3)];
            let (mut before, mut sum) = ([nothing; 3], nothing);
            for k in 0..TERMS {
                let mut rest = speed.get(k).copied().unwrap_or(nothing);
                for (y, coefficient) in others.iter().zip(before) {
                    rest = rest.sub(y.mul(coefficient));
                }
                let coefficient = rest.div(tempo[0]);
                if k % 2 == 0 {
                    let over = f64::from(u32::try_from(k + 1).expect("a small number"));
                    sum = sum.add(coefficient.div(Near::exact(number(over))));
                }
                before = [coefficient, before[0], before[1]];
            }
            sum.error += bound * power_of_two(1 - 100);
            total = total.add(sum.times(2.0 * half));
        }
        (Some(total), lowest)
    }
}

/// What is known of the way of a point that a map took, or the least part of its terms that its tempo comes down to.
fn known(point: &TempoPoint) -> Result<Known, f64> {
    let way = Way::of(point);
    let halves = [way.first_half(), way.reversed().first_half()];
    let lowest = halves[0].1.min(halves[1].1);
    let [(Some(one), _), (Some(other), _)] = halves else {
        return Err(lowest);
    };
    let tempi = way.tempi.map(|y| y.value.to_f64());
    Ok(Known {
        whole: one.add(other),
        // On a piece the tempo is at least half of that in its middle, and the terms, cubic polynomials without a value below
        // 0, are at most 8 times as large as there: no piece is longer than its distance to an end of the way.
        least: if lowest < 1.0 { lowest / 16.0 } else { 1.0 },
        ends: [
            tempi.iter().copied().fold(f64::INFINITY, f64::min),
            tempi.iter().copied().fold(0.0, f64::max),
        ],
    })
}

/// The speed's √(ac) + b, twice, where b is below 0, by which it is below 0 somewhere or not, and 1 − b: −(b² − ac) over √(ac) − b,
/// which does not cancel; and what the first errs by at most.
fn upright(way: &Way) -> Option<(f64, f64, f64)> {
    let [a, b, c] = way.steps;
    if b.value.hi >= 0.0 || a.value.hi < 0.0 || c.value.hi < 0.0 {
        return None;
    }
    let product = a.mul(c);
    let difference = product.sub(b.mul(b));
    let sum = product.value.hi.max(0.0).sqrt() - b.value.hi;
    let error = (difference.error + 4.0 * f64::EPSILON * difference.value.hi.abs()) / sum;
    Some((2.0 * difference.value.hi / sum, 1.0 - b.value.hi, 2.1 * error))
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
    match fault {
        Fault::Value => assert!(!sound, "{point:?} has its numbers within the range"),
        Fault::Backwards => {
            // It begins or ends the way back, or comes back between: where √(ac) + b is below 0.
            let way = Way::of(point);
            let [a, _, c] = way.steps.map(|step| step.value.hi);
            let back = a < 0.0 || c < 0.0 || upright(&way).is_some_and(|(e, _, error)| e < error);
            assert!(sound && back, "{point:?} does not run back");
        }
        Fault::Stops => {
            // Where the map found so little left of a tempo, 2⁻⁶⁴ of its terms, as much as 16 times that is left in the middle
            // of a piece at most.
            let left = known(point).map_or_else(|lowest| lowest, |known| 16.0 * known.least);
            assert!(sound && left <= power_of_two(-60) * RAISED, "{point:?} does not stop");
        }
        Fault::Memory => panic!("{point:?} found no memory"),
    }
}

/// What is known of the ways of all points of a map: that none runs back or stops, but for what the map leaves to the rounding,
/// 2⁻¹⁰⁰(1 − b) in the speed's e where a curve stands upright.
pub fn are_sound(points: &[TempoPoint]) -> Vec<Known> {
    let of = |point: &TempoPoint| {
        let way = Way::of(point);
        let [a, _, c] = way.steps.map(|step| step.value.hi);
        let upright = upright(&way).is_none_or(|(e, size, error)| e >= -(power_of_two(-100) * size * 1.5 + error));
        assert!(a >= 0.0 && c >= 0.0 && upright, "{point:?} runs back");
        known(point).unwrap_or_else(|lowest| panic!("{point:?} stops, at {lowest:e} of its terms"))
    };
    points.iter().map(of).collect()
}

/// The beats between two points.
fn length(from: Beats, to: Beats) -> f64 {
    to.0.minus(from.0).to_f64()
}

/// Whether the seconds between two points are what another integration gives, by as much as the map promises of both.
pub fn takes_its_time(map: &TempoMap, points: &[TempoPoint], ways: &[Known], index: usize) {
    let (from, to) = (points[index].at, points[index + 1].at);
    let [first, last] = [from, to].map(|at| map.seconds_at(at).0);
    let beats = Near::exact(to.0.minus(from.0));
    // The difference of two fractions is a double-double within u² of itself.
    let beats = Near {
        error: 2.0 * U2 * beats.size(),
        ..beats
    };
    let expected = ways[index].whole.mul(beats).mul(Near::exact(number(60.0)));
    let promised = slack(map, points, ways, from) + slack(map, points, ways, to);
    let off = (last - first - expected.value).hi.abs();
    assert!(
        off <= (promised + expected.error) * RAISED + 4.0 * U2 * (first.hi.abs() + last.hi.abs()),
        "{off:e} from {:e} seconds between {:?} and {:?}, beyond {promised:e} and {:e}",
        expected.value.hi,
        points[index],
        points[index + 1],
        expected.error
    );
}

/// The segment of a beat: that before the first point, 0, or that of the point with this number, counted from 1.
fn segment(points: &[TempoPoint], beat: Beats) -> usize {
    points.partition_point(|point| point.at <= beat)
}

/// The two ends of a segment in which the tempo changes.
fn changing(points: &[TempoPoint], segment: usize) -> Option<[Beats; 2]> {
    let point = points.get(segment.checked_sub(1)?)?;
    let next = points.get(segment)?;
    let holds = match point.shape {
        Shape::Hold => true,
        Shape::Line { to } => to.total_cmp(&point.tempo).is_eq(),
        Shape::Curve { .. } => false,
    };
    (!holds).then_some([point.at, next.at])
}

/// The same of the segment that a beat lies within, not at its beginning.
fn around(points: &[TempoPoint], beat: Beats) -> Option<[Beats; 2]> {
    changing(points, segment(points, beat)).filter(|[begins, _]| *begins < beat)
}

/// How far the seconds of a beat may lie from the exact ones, as the map promises: 2⁻⁸⁷ + m·2⁻¹⁰⁴ of those that the segments from
/// beat 0 to there take, m of them, where the tempo holds only those of the beats between the two; where the beat or beat 0
/// lies within a segment whose tempo changes, those that 2⁻⁹⁸ of its length takes there; and where a curve has handles below 0,
/// what 2⁻¹⁰⁰ of its values make of its time.
pub fn slack(map: &TempoMap, points: &[TempoPoint], ways: &[Known], beat: Beats) -> f64 {
    let seconds = |beat: Beats| map.seconds_at(beat).0.hi.abs();
    let (low, high) = (beat.min(Beats::ZERO), beat.max(Beats::ZERO));
    let from = around(points, low).map_or(low, |[begins, _]| begins);
    let to = around(points, high).map_or(high, |[_, ends]| ends);
    let all = seconds(from) + seconds(to);
    let (first, last) = (segment(points, low), segment(points, high));
    let count = f64::from(u32::try_from(last - first + 1).expect("a count of points"));
    let curves = ways[first.saturating_sub(1)..last].iter();
    let cancelled = curves.map(|way| if way.least < 1.0 { 1.0 / way.least } else { 0.0 });
    let cancelled = cancelled.fold(0.0, f64::max) * power_of_two(-100);
    let places = [beat, Beats::ZERO].map(|at| {
        let whole = around(points, at).map_or(0.0, |[begins, ends]| length(begins, ends));
        whole * 60.0 / map.tempo_at(at) * power_of_two(-98)
    });
    (all * (count.mul_add(power_of_two(-104), power_of_two(-87)) + cancelled) + places[0] + places[1]) * RAISED
}

/// Whether a beat comes back from its seconds, as far as the map promises, where the tempo does not change too much for telling by
/// how much it may miss.
pub fn comes_back(map: &TempoMap, points: &[TempoPoint], ways: &[Known], beat: Beats) {
    let own = segment(points, beat);
    let tempo = map.tempo_at(beat);
    let holds = points[own.saturating_sub(1)].tempo;
    // The least tempo and the largest of a segment.
    let ends = |segment: usize| segment.checked_sub(1).map_or([holds; 2], |point| ways[point].ends);
    if around(points, beat).is_some() {
        // The tempo lies between its four values, but for 2⁻¹⁰⁰ of these where they cancel, and is rounded once.
        let [least, most] = ends(own);
        let lost = power_of_two(-98) * most.max(-least);
        assert!(
            (least - lost..=most + lost).contains(&tempo),
            "a tempo of {tempo} at {beat:?} between {points:?}"
        );
    } else {
        assert_eq!(tempo.to_bits(), holds.to_bits(), "a tempo that holds");
    }
    let seconds = map.seconds_at(beat);
    let back = map.beats_at(seconds);
    let exact = Beats::<DoubleDouble>::from(beat).0;
    // The seconds of either beat lie by those given, by as much as is promised of a beat there, of the slowest tempo of its
    // segment.
    let own_slack = slack(map, points, ways, beat);
    let place = |segment: usize| {
        let [least, _] = ends(segment);
        let whole = changing(points, segment).map_or(0.0, |[begins, ends]| length(begins, ends));
        if least > 0.0 {
            whole * 60.0 / least * power_of_two(-98)
        } else {
            f64::INFINITY
        }
    };
    // What comes back may lie in a segment next to the beat's own, where the seconds of the point between lie so close.
    let before = own.checked_sub(1).map(|point| (point, point));
    let after = points.get(own).map(|_| (own + 1, own));
    let beside = [before, after].into_iter().flatten().filter(|&(segment, point)| {
        let apart = (map.seconds_at(points[point].at).0 - seconds.0).hi.abs();
        apart <= 2.0 * own_slack + place(segment)
    });
    let around: Vec<usize> = beside.map(|(segment, _)| segment).chain([own]).collect();
    let slowest = around.iter().map(|&at| ends(at)[0]).fold(f64::INFINITY, f64::min);
    let fastest = around.iter().map(|&at| ends(at)[1]).fold(0.0, f64::max);
    if slowest <= 0.0 || fastest / slowest > 1e6 {
        return;
    }
    let apart = 2.0 * own_slack + around.iter().map(|&at| place(at)).sum::<f64>();
    // It is told from the point that its segment begins at, where the tempo changes there.
    let begins = around.iter().filter_map(|&at| changing(points, at));
    let from = begins.fold(exact.hi.abs(), |most, [begins, _]| {
        most.max(begins.0.to_double_double().hi.abs())
    });
    let allowed = (apart * fastest / 60.0 + power_of_two(-100) * from) * RAISED;
    assert!(
        (back.0 - exact).hi.abs() <= allowed,
        "{beat:?} comes back as {back:?}, {allowed:e} allowed: {points:?}"
    );
    let unit = Rational::new(1, beat.0.denominator()).map_or(0.0, |unit| unit.to_double_double().scaled(-64).to_f64());
    // What makes a fraction of a double-double takes its digits down to 2⁻¹²⁶.
    if allowed + power_of_two(-125) < unit {
        assert_eq!(back.nearest(), Some(beat));
    }
}
