// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the lanes keep, whatever they hold, for the tests, which draw bytes, and for the fuzz target, which is given any:
//! controls whose points have any values, fades, scales as keys and as tunings, and whole timelines, whose problems are those
//! that going through all of it finds.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::sync::Arc;

use mutos_graph::{Constant, Digest, Fraction, Id, Layout, Name, Output, Real, Space, Table, Unit, Value};
use mutos_math::dd::DoubleDouble;
use mutos_math::elementary::{cos_sin_2pi_dd, log2_dd};
use mutos_timeline::{
    Audio, Beats, ChannelControl, ChannelController, Choice, Clip, ClipFault, Clock, Content, Control, ControlFault,
    ControlPoint, Degree, Fade, FadeShape, Form, Gesture, Guide, GuideContent, Handle, Holder, Interval, Lane, Layer,
    Letter, MapError, Maps, Mark, Member, MetreMap, MetrePoint, Motion, Note, NoteController, NoteFault, Notes, Pad,
    Pitch, Played, Points, Position, Problem, Rational, Reference, Refusal, Role, Rooted, Row, RowFault, Scale,
    ScaleFault, Seconds, Shape, Signs, Span, Spelling, Statement, Steps, Take, TakeFault, Tempo, TempoPoint, Timeline,
    Tuned, Tuning, Way,
};

use super::{Input, values};

/// Numbers at which something ends or turns.
const ENDS: [f64; 16] = [
    0.0,
    1.0,
    -1.0,
    180.0,
    -180.0,
    360.0,
    f64::MAX,
    -f64::MAX,
    f64::MIN_POSITIVE,
    5e-324,
    1e-310,
    1e300,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NAN,
    0.5,
];

fn name(text: &str) -> Name {
    Name::new(text).expect("a name")
}

fn put<K: Ord, V>(table: &mut Table<K, V>, key: K, value: V) {
    table.insert(key, value).expect("memory for an entry");
}

impl Input<'_> {
    fn one<T: Clone>(&mut self, of: &[T]) -> T {
        of[usize::from(self.byte()) % of.len()].clone()
    }

    /// What is wrong, or strange, comes up now and then.
    fn seldom(&mut self) -> bool {
        self.byte() > 240
    }

    /// A number of any bits, of few digits, or one at which something ends.
    fn number(&mut self) -> f64 {
        match self.byte() % 8 {
            0 => f64::from_le_bytes(self.take()),
            1 => self.one(&ENDS),
            2 | 3 => f64::from(i16::from_le_bytes(self.take())) / 64.0,
            _ => 100.0 * self.part(),
        }
    }

    fn real(&mut self) -> Real {
        Real::new(self.number()).unwrap_or(Real::new(1.0).expect("a number"))
    }

    fn space(&mut self) -> Space {
        // Some of these have a meaning of their own where the space is not known.
        let choices = || Space::Choice(Arc::new(["low", "high", "on", "inf"].map(name).to_vec()));
        self.one(&[
            Space::Linear(Unit::One),
            Space::Logarithmic(Unit::Hertz),
            Space::Decibels,
            Space::Angle,
            Space::Position,
            Space::Orientation,
            Space::Whole(Unit::Samples),
            Space::Switch,
            choices(),
        ])
    }

    /// A value, of the space but for a few. Some are told as something else that is meant for it, or could be.
    fn of(&mut self, space: &Space) -> Value {
        let how = self.byte();
        let other = how == 255;
        match space {
            Space::Linear(_) | Space::Logarithmic(_) | Space::Decibels | Space::Angle if (236..255).contains(&how) => {
                match how % 4 {
                    0 => Value::Whole(i64::from_le_bytes(self.take())),
                    1 => {
                        let (numerator, denominator) = (i32::from_le_bytes(self.take()), 1 + i64::from(self.byte()));
                        let fraction = Fraction::new(numerator.into(), denominator);
                        fraction.map_or(Value::Whole(numerator.into()), Value::Fraction)
                    }
                    _ => Value::Whole(i64::from(i8::from_le_bytes(self.take()))),
                }
            }
            Space::Switch if (236..255).contains(&how) => Value::Choice(self.one(&["on", "off", "low"].map(name))),
            Space::Choice(_) if (236..255).contains(&how) => self.one(&[
                Value::Switch(true),
                Value::Switch(false),
                Value::Number(Real::new(f64::INFINITY).expect("a number")),
            ]),
            Space::Logarithmic(_) if !other => {
                let size = Real::finite(self.real().get().abs()).filter(|size| *size > Real::ZERO);
                Value::Number(size.unwrap_or(Real::new(1.0).expect("a number")))
            }
            Space::Position if !other => Value::Position([self.real(), self.real(), self.real()]),
            Space::Orientation => Value::Orientation([self.real(), self.real(), self.real(), self.real()]),
            Space::Whole(_) => Value::Whole(i64::from_le_bytes(self.take())),
            Space::Switch => Value::Switch(self.byte() < 128),
            Space::Choice(_) => {
                let low = if other { "none" } else { "low" };
                Value::Choice(self.one(&[low, "high", "on", "inf"].map(name)))
            }
            _ => Value::Number(self.real()),
        }
    }

    /// The handles of a curve between values of a space.
    fn handles(&mut self, space: &Space) -> [Handle; 2] {
        let mut handle = || {
            let at = if self.seldom() { self.number() } else { self.part() };
            let value = match self.of(space) {
                Value::Number(value) if !self.seldom() => value.get(),
                _ => self.number(),
            };
            Handle { at, value }
        };
        [handle(), handle()]
    }

    /// A point that goes on in one of the ways that its space has, but for a few.
    fn point(&mut self, space: &Space) -> ControlPoint {
        let ways: &[u8] = match space {
            _ if self.seldom() => &[0, 1, 2, 3, 4],
            Space::Linear(_) | Space::Logarithmic(_) | Space::Angle => &[0, 1, 2],
            Space::Decibels => &[0, 1, 2, 3],
            Space::Position => &[0, 1, 4],
            Space::Orientation => &[0, 1],
            _ => &[0],
        };
        let value = self.of(space);
        let way = match self.one(ways) {
            0 => Way::Hold,
            1 => Way::Straight { to: self.of(space) },
            2 => Way::Curve {
                handles: self.handles(space),
                to: self.of(space),
            },
            3 => Way::Swell {
                handles: (self.byte() < 160).then(|| self.handles(space)),
                to: self.of(space),
            },
            _ => Way::Around {
                to: self.away(space, &value),
            },
        };
        ControlPoint { value, way }
    }

    /// A value to which a turn leads: now and then the opposite of that from which it comes, or all but that.
    fn away(&mut self, space: &Space, from: &Value) -> Value {
        let Value::Position(from) = from else {
            return self.of(space);
        };
        let times = match self.byte() % 8 {
            0 => -1.0,
            1 => -self.part(),
            _ => return self.of(space),
        };
        let mut to = from.map(|axis| Real::new(axis.get() * times).unwrap_or(axis));
        if self.byte() < 128 {
            to[0] = Real::new(to[0].get() * (1.0 + self.part() * 1e-9)).unwrap_or(to[0]);
        }
        Value::Position(to)
    }

    /// Up to three points of a control.
    fn points<T: Ord>(&mut self, space: &Space, base: fn(Rational) -> T) -> Points<T> {
        let mut points = Points::default();
        for _ in 0..self.byte() % 4 {
            let at = base(self.fraction());
            put(&mut points.0, at, self.point(space));
        }
        points
    }

    fn fade(&mut self) -> Fade {
        Fade {
            length: Seconds(self.length()),
            shape: match self.byte() % 4 {
                0 | 1 => FadeShape::Straight,
                2 => FadeShape::EqualPower,
                _ => FadeShape::Curve(self.handles(&Space::Linear(Unit::One))),
            },
        }
    }

    /// A fraction that is not below 0, but for a few.
    fn length(&mut self) -> Rational {
        let length = self.fraction();
        if length < Rational::ZERO && self.byte() < 248 {
            -length
        } else {
            length
        }
    }

    /// Semitones, whole ones, quarter tones or others in steps of 2⁻²⁰, but for a few.
    fn semitones(&mut self) -> f64 {
        match self.byte() % 16 {
            0..=6 => f64::from(self.byte()),
            7..=10 => f64::from(i16::from_le_bytes(self.take())) / 2.0,
            11..=14 => f64::from(i32::from_le_bytes(self.take())) / 1_048_576.0,
            _ => self.number(),
        }
    }

    fn letters(&mut self) -> f64 {
        match self.byte() % 8 {
            0..=4 => f64::from(self.byte() % 5) - 2.0,
            5 => f64::from(self.byte() % 9) / 2.0 - 2.0,
            _ => self.semitones(),
        }
    }

    /// A name, seldom one that is not known.
    fn sign(&mut self) -> Option<Name> {
        (self.byte() < 32).then(|| self.one(&["koron", "reversed-flat", "sharp", "other"].map(name)))
    }

    fn spelling(&mut self) -> Spelling {
        let (letter, alteration) = (self.one(&Letter::ALL), self.letters());
        let spelling = Spelling::new(letter, alteration).unwrap_or(Spelling::C);
        match self.sign() {
            Some(sign) => spelling.by(sign),
            None => spelling,
        }
    }

    fn octave(&mut self) -> i32 {
        if self.byte() < 248 {
            i32::from(self.byte() % 12) - 1
        } else {
            i32::from_le_bytes(self.take())
        }
    }

    fn pitch(&mut self) -> Pitch {
        match self.byte() % 4 {
            0 => Pitch::Named {
                spelling: self.spelling(),
                octave: self.octave(),
            },
            kind => Pitch::Height {
                semitones: Real::new(self.semitones()).unwrap_or(Real::ZERO),
                spelling: (kind == 1).then(|| self.spelling()),
            },
        }
    }

    /// A scale of equal steps, of fifths, or of up to seven notes, most of which letters write.
    fn scale(&mut self) -> Scale {
        let (kind, text) = (self.byte() % 8, "Skala".to_owned());
        let count = NonZeroU32::MIN.saturating_add(u32::from(self.byte() % 32));
        let made = match kind {
            0 => Scale::equal(text.clone(), count, self.period()),
            1 => {
                let (fifth, first) = (6.9 + 0.2 * self.part(), i32::from(self.byte() % 24) - 16);
                Scale::of_fifths(text.clone(), fifth, first, count)
            }
            _ => None,
        };
        made.unwrap_or_else(|| {
            let up = (0..self.byte() % 8).map(|_| self.degree()).collect();
            let down = (0..(self.byte() % 8).saturating_sub(4))
                .map(|_| self.degree())
                .collect();
            let period = (self.byte() < 224).then(|| Real::new(self.period()).unwrap_or(Real::ZERO));
            Scale {
                name: text,
                up,
                down,
                period,
                ..Scale::default()
            }
        })
    }

    /// An octave, but for a few.
    fn period(&mut self) -> f64 {
        match self.byte() {
            0..160 => 12.0,
            160..224 => 12.0 + self.part(),
            _ => self.number(),
        }
    }

    fn degree(&mut self) -> Degree {
        let letters = i32::from(self.byte() % 15);
        let written = Interval::new(letters, self.letters()).map(|interval| Interval {
            sign: self.sign(),
            ..interval
        });
        let nominal = written.clone().map(Degree::of);
        let height = nominal.filter(|_| self.byte() < 160).map(|degree| degree.height);
        Degree {
            height: height.unwrap_or_else(|| Real::new(self.semitones()).unwrap_or(Real::ZERO)),
            written: written.filter(|_| self.byte() < 224),
            name: (self.byte() < 32).then(|| "Sa".to_owned()),
        }
    }

    fn reference(&mut self) -> Reference {
        let hertz = match self.byte() {
            0..224 => 100.0 + 400.0 * self.part(),
            _ => self.number(),
        };
        Reference {
            spelling: self.spelling(),
            octave: self.octave(),
            hertz: Real::new(hertz).unwrap_or(Real::ZERO),
        }
    }

    /// A length of time that is not below 0, but for a few.
    fn span(&mut self) -> Span {
        if self.byte() < 128 {
            Span::Beats(Beats(self.length()))
        } else {
            Span::Seconds(Seconds(self.length()))
        }
    }

    /// A number from 0 to 1, but for a few.
    fn share(&mut self) -> Real {
        match self.byte() {
            0..8 => self.real(),
            8..16 => Real::new(f64::from(self.byte() % 2)).unwrap_or(Real::ZERO),
            _ => Real::new(self.part()).unwrap_or(Real::ZERO),
        }
    }

    /// Points of a controller of MIDI, whose numbers lie from 0 to 1, but for a few.
    fn shares(&mut self, space: &Space) -> Points {
        let mut points = self.points(space, Beats);
        if self.byte() < 32 {
            return points;
        }
        let within = |number: f64| if number.is_finite() { number.abs() % 1.0 } else { 1.0 };
        let settle = |value: &mut Value| {
            if let Value::Number(number) = value {
                *number = Real::new(within(number.get())).unwrap_or(Real::ZERO);
            }
        };
        let places: Vec<Beats> = points.0.entries().iter().map(|(at, _)| *at).collect();
        for at in places {
            let point = points.0.get_mut(&at).expect("a point");
            settle(&mut point.value);
            match &mut point.way {
                Way::Straight { to } | Way::Around { to } => settle(to),
                Way::Curve { handles, to } => {
                    settle(to);
                    for handle in handles {
                        handle.value = within(handle.value);
                    }
                }
                _ => {}
            }
        }
        points
    }

    /// The next number, or, seldom, the one before.
    fn id(&mut self, next: &mut u64) -> Id {
        let again = self.byte() == 255 && *next > 1;
        let number = if again { *next - 1 } else { *next };
        *next = number + 1;
        Id::new(number).expect("a number above 0")
    }

    /// One of the numbers given so far, or, seldom, another.
    fn known(&mut self, next: u64) -> Id {
        let number = 1 + u64::from(self.byte()) % (next + 1);
        Id::new(number).expect("a number above 0")
    }

    /// Something that a mark says, or a node is set to.
    fn constant(&mut self) -> Constant {
        match self.byte() % 4 {
            0 => Constant::Text(Arc::new("la".to_owned())),
            1 => Constant::Thing(Id::FIRST),
            2 => Constant::Medium(Digest([self.byte(); 64])),
            _ => Constant::Value(Value::Number(self.real())),
        }
    }

    fn note(&mut self, statements: &[Id], next: u64) -> Note {
        let pitch = (self.byte() < 240).then(|| self.pitch());
        let key = match self.byte() {
            0..208 => None,
            208..232 => Some(Pad::Number(self.byte().into())),
            _ => Some(Pad::Named(name("snare"))),
        };
        let played = (self.byte() < 64).then(|| Played {
            late: self.span(),
            length: (self.byte() < 128).then(|| self.span()),
        });
        let mut controls = Table::default();
        for _ in 0..(self.byte() % 8).saturating_sub(5) {
            let number = self.byte();
            let controller = self.one(&[
                NoteController::Pitch,
                NoteController::Pressure,
                NoteController::Registered(number),
                NoteController::Assignable(number),
                NoteController::Named(name("cutoff"), Space::Logarithmic(Unit::Hertz)),
            ]);
            let gesture = match controller {
                NoteController::Pressure | NoteController::Registered(_) | NoteController::Assignable(_) => {
                    Gesture::Beats(self.shares(controller.space()))
                }
                _ if number < 128 => Gesture::Beats(self.points(controller.space(), Beats)),
                _ => Gesture::Seconds(self.points(controller.space(), Seconds)),
            };
            put(&mut controls, controller, gesture);
        }
        let mut marks = Table::default();
        if self.byte() < 32 {
            put(&mut marks, name("lyric"), self.constant());
        }
        let rows = (0..self.byte() % 3).filter_map(|_| {
            // Seldom beyond a row, which has six numbers at least where it is right.
            let at = if self.seldom() { self.byte() } else { self.byte() % 6 };
            let statement = self.one_of(statements, next)?;
            Some(Member {
                statement,
                at: at.into(),
            })
        });
        let rows = rows.collect();
        Note {
            at: Beats(self.fraction()),
            length: Beats(self.length()),
            played,
            pitch,
            key,
            channel: self.byte().into(),
            velocity: self.share(),
            release: self.share(),
            controls,
            marks,
            rows,
        }
    }

    fn notes(&mut self, statements: &[Id], next: &mut u64) -> Notes {
        let mut notes = Notes::default();
        for _ in 0..self.byte() % 4 {
            let mut layer = Layer::default();
            for _ in 0..self.byte() % 4 {
                let id = self.id(next);
                put(&mut layer.notes, id, self.note(statements, *next));
            }
            for _ in 0..(self.byte() % 8).saturating_sub(5) {
                let number = self.byte();
                let controller = self.one(&[
                    ChannelController::Pitch,
                    ChannelController::Bend,
                    ChannelController::Pressure,
                    ChannelController::Change(number % 144),
                    ChannelController::Registered(number % 144, 1),
                    ChannelController::Assignable(1, number % 144),
                    ChannelController::Named(name("breath"), Space::Decibels),
                ]);
                let channel = self.byte().into();
                let points = match controller {
                    ChannelController::Pitch | ChannelController::Named(..) => self.points(controller.space(), Beats),
                    _ => self.shares(controller.space()),
                };
                put(&mut layer.controls, ChannelControl { channel, controller }, points);
            }
            put(&mut notes.layers, self.id(next), layer);
        }
        for _ in 0..self.byte() % 3 {
            let ids: Vec<Id> = notes.layers.entries().iter().map(|(id, _)| *id).collect();
            let layer = if ids.is_empty() || self.byte() > 240 {
                self.known(*next)
            } else {
                self.one(&ids)
            };
            put(&mut notes.chosen, Beats(self.fraction()), layer);
        }
        notes
    }

    fn clip(&mut self, channels: usize, controls: &[Id], next: &mut u64) -> Clip {
        let from = Seconds(self.fraction());
        let mut takes = Table::default();
        for _ in 0..self.byte() % 4 {
            let channels = if self.byte() < 248 { channels } else { channels + 1 };
            let take = Take {
                medium: Digest([self.byte(); 64]),
                channels: vec![self.byte().into(); channels],
                from: Seconds(self.fraction()),
                at: Seconds(self.fraction()),
                length: Seconds(self.length()),
            };
            put(&mut takes, self.id(next), take);
        }
        let mut chosen = Table::default();
        for _ in 0..self.byte() % 3 {
            let ids: Vec<Id> = takes.entries().iter().map(|(id, _)| *id).collect();
            let take = if ids.is_empty() || self.byte() > 240 {
                self.known(*next)
            } else {
                self.one(&ids)
            };
            let fade = self.fade();
            put(&mut chosen, Seconds(self.fraction()), Choice { take, fade });
        }
        let mut own = Table::default();
        for _ in 0..(self.byte() % 8).saturating_sub(5) {
            let lane = if controls.is_empty() || self.byte() > 240 {
                self.known(*next)
            } else {
                self.one(controls)
            };
            let space = self.space();
            put(&mut own, lane, self.points(&space, Seconds));
        }
        Clip {
            at: if self.byte() < 128 {
                Position::Beat(Beats(self.fraction()))
            } else {
                Position::Second(Seconds(self.fraction()))
            },
            anchor: Seconds(self.fraction()),
            from,
            to: from.checked_add(Seconds(self.length())).unwrap_or(from),
            takes,
            chosen,
            level: self.real(),
            levels: self.points(&Space::Decibels, Seconds),
            fade_in: self.fade(),
            fade_out: self.fade(),
            controls: own,
        }
    }

    /// One of the things that have been made, if there are any, or, seldom, any number.
    fn one_of(&mut self, made: &[Id], next: u64) -> Option<Id> {
        if self.seldom() {
            Some(self.known(next))
        } else {
            (!made.is_empty()).then(|| self.one(made))
        }
    }

    /// Up to two scales, a list of values, rows of either and forms of these.
    fn material(&mut self, timeline: &mut Timeline, next: &mut u64) {
        for _ in 0..self.byte() % 3 {
            let id = self.id(next);
            put(&mut timeline.scales, id, self.scale());
        }
        for _ in 0..(self.byte() % 8).saturating_sub(6) {
            let space = self.space();
            let count = if self.seldom() { 0 } else { 1 + self.byte() % 5 };
            let steps = Steps {
                name: String::new(),
                values: (0..count).map(|_| self.of(&space)).collect(),
                space,
            };
            put(&mut timeline.steps, self.id(next), steps);
        }
        let made = ids(&timeline.scales).chain(ids(&timeline.steps)).collect::<Vec<Id>>();
        for _ in 0..self.byte() % 3 {
            let Some(of) = self.one_of(&made, *next) else { continue };
            let mut row = Row {
                name: String::new(),
                of,
                order: Vec::new(),
            };
            let most = count(timeline, &row)
                .filter(|count| (1..256).contains(count))
                .unwrap_or(12);
            let most = u8::try_from(most).expect("less than 256");
            let numbers = if self.seldom() {
                self.byte() % 3
            } else {
                6 + self.byte() % 7
            };
            row.order.extend((0..numbers).map(|_| {
                let number = if self.seldom() { self.byte() } else { self.byte() % most };
                u32::from(number)
            }));
            put(&mut timeline.rows, self.id(next), row);
        }
        let made: Vec<Id> = ids(&timeline.rows).collect();
        for _ in 0..self.byte() % 3 {
            let form = Form {
                times: self.one(&[1, -1, 5, 7, i32::MIN]),
                plus: i32::from(self.byte()) - 128,
                first: self.byte().into(),
                backwards: self.byte() < 128,
            };
            let Some(row) = self.one_of(&made, *next) else { continue };
            put(&mut timeline.statements, self.id(next), Statement { row, form });
        }
    }

    fn guide(&mut self, scales: &[Id], next: u64) -> GuideContent {
        let any = self.byte() > 224;
        let beats = |input: &mut Self| if any { input.beats() } else { vec![Beats::ZERO] };
        match self.byte() % 8 {
            0 | 1 => {
                let mut points = Vec::new();
                for at in beats(self) {
                    let (tempo, shape) = if any {
                        (self.value(self.0.len().is_multiple_of(2)), self.shape(false))
                    } else {
                        (120.0, Shape::Hold)
                    };
                    points.push(TempoPoint { at, tempo, shape });
                }
                let origin = Seconds(if any { self.fraction() } else { Rational::ZERO });
                GuideContent::Tempo(Tempo { origin, points })
            }
            2 => {
                let mut points = Vec::new();
                for at in beats(self) {
                    let metre = self.metre();
                    points.push(MetrePoint { at, metre });
                }
                GuideContent::Metres(points)
            }
            3 | 4 => {
                let mut points = Table::default();
                for _ in 0..self.byte() % 3 {
                    let scale = self.one_of(scales, next).filter(|_| self.byte() < 224);
                    let rooted = scale.map(|scale| Rooted {
                        root: self.pitch(),
                        scale,
                        bass: (self.byte() < 32).then(|| self.pitch()),
                    });
                    put(&mut points, Beats(self.fraction()), rooted);
                }
                GuideContent::Harmony(points)
            }
            5 | 6 => {
                let mut points = Table::default();
                for _ in 0..self.byte() % 3 {
                    let scale = self.one_of(scales, next).filter(|_| self.byte() < 224);
                    let tuned = scale.map(|scale| Tuned {
                        scale,
                        root: self.spelling(),
                        reference: self.reference(),
                    });
                    put(&mut points, Beats(self.fraction()), tuned);
                }
                GuideContent::Tuning(points)
            }
            _ => {
                let mut signs = Signs::of_tradition(self.one(&["arabic", "makam"])).expect("a tradition");
                if self.byte() > 224 {
                    signs.0[1].raises = self.real();
                }
                GuideContent::Signs(signs)
            }
        }
    }

    fn role(&mut self) -> Role {
        let other = Role::Other(name(if self.seldom() { "key" } else { "jins" }));
        self.one(&[
            Role::Tempo,
            Role::Metre,
            Role::Tuning,
            Role::Signs,
            Role::Key,
            Role::Scale,
            Role::Chord,
            other,
        ])
    }

    /// A guide that serves for a role, if one has been made, or, seldom, any number.
    fn serving(&mut self, timeline: &Timeline, role: &Role, next: u64) -> Option<Id> {
        let guides = timeline.guides.entries().iter();
        let made: Vec<Id> = guides
            .filter(|(_, guide)| role.takes(&guide.content))
            .map(|(id, _)| *id)
            .collect();
        self.one_of(&made, next)
    }

    /// A timeline of up to five lanes.
    fn timeline(&mut self) -> Timeline {
        let mut timeline = Timeline::default();
        let mut next = 1;
        self.material(&mut timeline, &mut next);
        let scales: Vec<Id> = ids(&timeline.scales).collect();
        for _ in 0..self.byte() % 5 {
            let (id, text) = (self.id(&mut next), "Weg".to_owned());
            let content = self.guide(&scales, next);
            put(&mut timeline.guides, id, Guide { name: text, content });
        }
        for _ in 0..self.byte() % 4 {
            let role = self.role();
            if let Some(guide) = self.serving(&timeline, &role, next) {
                put(&mut timeline.goes_by, role, guide);
            }
        }
        let statements: Vec<Id> = ids(&timeline.statements).collect();
        let mut controls = Vec::new();
        for _ in 0..self.byte() % 6 {
            let id = self.id(&mut next);
            let content = match self.byte() % 8 {
                0..=3 => Content::Notes(self.notes(&statements, &mut next)),
                4 | 5 => {
                    controls.push(id);
                    let space = self.space();
                    let points = self.points(&space, Beats);
                    Content::Control(Control { space, points })
                }
                6 => {
                    let layout = Layout::named(self.one(&["mono", "stereo", "5.1"])).expect("memory");
                    let layout = layout.expect("a layout");
                    let mut clips = Table::default();
                    for _ in 0..self.byte() % 4 {
                        let clip = self.clip(layout.channels().len(), &controls, &mut next);
                        put(&mut clips, self.id(&mut next), clip);
                    }
                    Content::Audio(Audio { layout, clips })
                }
                _ => {
                    let mut marks = Table::default();
                    for _ in 0..self.byte() % 3 {
                        let mark = Mark {
                            at: Beats(self.fraction()),
                            length: Beats(self.length()),
                            sort: name("section"),
                            says: self.constant(),
                        };
                        put(&mut marks, self.id(&mut next), mark);
                    }
                    Content::Marks(marks)
                }
            };
            let mut goes_by = Table::default();
            for _ in 0..(self.byte() % 8).saturating_sub(5) {
                let role = self.role();
                let own = self.byte() < 192;
                let guide = self.serving(&timeline, &role, next).filter(|_| own);
                put(&mut goes_by, role, guide);
            }
            let lane = Lane {
                name: String::from_utf8_lossy(&self.take::<4>()).into_owned(),
                icon: (self.byte() < 128).then(|| name("piano")),
                goes_by,
                content,
            };
            put(&mut timeline.lanes, id, lane);
            if self.byte() < 250 {
                timeline.order.push(id);
            }
        }
        if self.byte() > 240 {
            timeline.order.push(self.known(next));
        }
        if self.byte() < 128 {
            timeline.order.reverse();
        }
        timeline
    }
}

/// The numbers of these things.
fn ids<T>(things: &Table<Id, T>) -> impl Iterator<Item = Id> + '_ {
    things.entries().iter().map(|(id, _)| *id)
}

/// The property that the fuzz target `lanes` holds: the first byte chooses among the four below, and the rest is their
/// input.
pub fn lanes(bytes: &[u8]) {
    let mut input = Input(bytes);
    match input.byte() % 8 {
        0 | 1 => controls(&mut input),
        2 => fades(&mut input),
        3 => scales(&mut input),
        _ => holds(&input.timeline()),
    }
}

/// The timeline that an input makes up; none where it chooses another part.
pub fn made_of(bytes: &[u8]) -> Option<Timeline> {
    let mut input = Input(bytes);
    (input.byte() % 8 > 3).then(|| input.timeline())
}

/// Which of the parts an input chooses, and what comes of a timeline.
pub fn outcome(bytes: &[u8]) -> String {
    let Some(timeline) = made_of(bytes) else {
        let part = bytes.first().map_or(0, |byte| byte % 8);
        return ["control", "control", "fade", "scale"][usize::from(part)].to_owned();
    };
    match timeline.check() {
        Ok(_) => format!("right, {} lanes", timeline.lanes.len()),
        Err(Refusal::Problems(problems)) => {
            let first = format!("{:?}", problems[0]);
            format!("wrong: {}", first.split(['(', ' ']).next().unwrap_or_default())
        }
        Err(Refusal::Memory) => "no memory".to_owned(),
    }
}

/// A control says at any place what its points and the ways between them say.
fn controls(input: &mut Input<'_>) {
    let space = input.space();
    let points = input.points(&space, Beats);
    let told: BTreeMap<Beats, ControlFault> = points.faults(&space).collect();
    for (at, point) in points.0.entries() {
        match values::faults(&space, point) {
            Some(faults) if faults.is_empty() => assert_eq!(told.get(at), None, "{point:?} in {space:?}"),
            Some(faults) => {
                let fault = told.get(at);
                assert!(
                    fault.is_some_and(|fault| faults.contains(fault)),
                    "{fault:?}, {faults:?}: {point:?} in {space:?}"
                );
            }
            None => {}
        }
    }
    let look = |at: Beats| {
        let got = points.value_at(&space, at);
        let Some(((from, point), next)) = values::around(&points, at) else {
            return assert_eq!(got, None);
        };
        let got = got.expect("a value where there are points");
        match next {
            Some((next, _)) if *from < at && !told.contains_key(from) => {
                assert!(space.holds(&got), "{got:?} at {at:?} of {points:?}");
                values::is_between(&space, point, values::parts([from.0, at.0, next.0]), &got);
            }
            _ => assert_eq!(got, values::meant(&space, &point.value)),
        }
    };
    for _ in 0..4 {
        let within = points.0.entries().first().filter(|_| input.byte() < 192);
        let at = match (within, points.0.entries().last()) {
            (Some((first, _)), Some((last, _))) => {
                let way = last.checked_sub(*first).unwrap_or(Beats::ZERO);
                let part = Rational::new(u16::from_le_bytes(input.take()).into(), 65_535).expect("a fraction");
                way.checked_mul(part)
                    .and_then(|way| first.checked_add(way))
                    .unwrap_or(*first)
            }
            _ => Beats(input.fraction()),
        };
        look(at);
    }
    // Right beside both ends of each way, where next to nothing of it has passed or is left.
    let little = Rational::new(1, 1 << 60).expect("a fraction");
    for ends in points.0.entries().windows(2) {
        let [from, next] = [ends[0].0, ends[1].0];
        let little = next.checked_sub(from).and_then(|way| way.checked_mul(little));
        let beside = little.map(|little| [from.checked_add(little), next.checked_sub(little)]);
        beside.into_iter().flatten().flatten().for_each(look);
    }
}

/// A fade goes from 0 to 1, as its shape has it.
fn fades(input: &mut Input<'_>) {
    let fade = input.fade();
    let after = Seconds(input.fraction());
    let factor = fade.factor(after);
    if after >= fade.length || after <= Seconds::ZERO {
        let whole = after >= fade.length;
        let nothing_or_all = f64::from(u8::from(whole));
        assert_eq!(Real::new(factor), Real::new(nothing_or_all), "{fade:?} at {after:?}");
        return;
    }
    if !fade_is_one(&fade) {
        return;
    }
    let parts = values::parts([Rational::ZERO, after.0, fade.length.0]);
    let one = |x: f64| Value::Number(Real::new(x).expect("a number"));
    let way = match fade.shape {
        FadeShape::Straight => Way::Straight { to: one(1.0) },
        FadeShape::Curve(handles) => Way::Curve { handles, to: one(1.0) },
        FadeShape::EqualPower => {
            // The square of the sine of an angle by the cosine of twice as much. A half of 2⁻⁵³ of the factor, and 2⁻⁹⁰, are
            // what is promised, and the steps here err by less.
            let (cosine, _) = cos_sin_2pi_dd(parts[0].scaled(-1));
            let square = (DoubleDouble::from_f64(1.0) - cosine).scaled(-1);
            let factor = DoubleDouble::from_f64(factor);
            let off = (factor * factor - square).hi.abs();
            let allowed = 2.0 * factor.hi * (2.0_f64.powi(-53) * factor.hi + 2.0_f64.powi(-90)) + 2.0_f64.powi(-95);
            return assert!(off <= allowed, "{factor:?} at {after:?} of {fade:?}");
        }
    };
    let point = ControlPoint { value: one(0.0), way };
    values::is_between(&Space::Linear(Unit::One), &point, parts, &one(factor));
}

/// Whether a fade has no fault.
fn fade_is_one(fade: &Fade) -> bool {
    let is_shape = match fade.shape {
        FadeShape::Curve(handles) => {
            let way = Way::Curve {
                handles,
                to: Value::Number(Real::new(1.0).expect("a number")),
            };
            let value = Value::Number(Real::new(0.0).expect("a number"));
            let point = ControlPoint { value, way };
            values::faults(&Space::Linear(Unit::One), &point).is_some_and(|faults| faults.is_empty())
        }
        _ => true,
    };
    fade.length >= Seconds::ZERO && is_shape
}

/// Whether a number lies on a grid on which all sums of a few of its numbers are exact.
fn is_near(x: f64) -> bool {
    x.abs() < 1e6 && (x * 1_048_576.0).fract().abs().to_bits() == 0
}

/// The letters from one on, and how many semitones each lies above it.
fn from(first: Letter) -> impl Iterator<Item = (Letter, f64)> {
    let mut letters = Letter::ALL
        .into_iter()
        .cycle()
        .skip_while(move |letter| *letter != first);
    let mut octave = -12.0;
    std::iter::from_fn(move || {
        let letter = letters.next()?;
        if letter == Letter::C || octave < 0.0 {
            octave += 12.0;
        }
        Some((letter, octave + letter.semitones() - first.semitones()))
    })
}

/// A scale as a key, as a list of notes and as a tuning.
fn scales(input: &mut Input<'_>) {
    let (scale, root, above) = (input.scale(), input.spelling(), input.semitones());
    let fault = scale_fault(&scale);
    assert_eq!(scale.fault(), fault, "{scale:?}");
    is_written(&scale, &root, above, fault.is_some());
    is_nearest(&scale, above, fault.is_some());
    is_tuned(
        &scale,
        &root,
        &input.reference(),
        &input.spelling(),
        input.octave() % 64,
    );
}

fn scale_fault(scale: &Scale) -> Option<ScaleFault> {
    let heights = scale.up.iter().chain(&scale.down).map(|degree| degree.height.get());
    match scale.period.map(Real::get) {
        _ if scale.up.is_empty() => Some(ScaleFault::Empty),
        _ if !heights.clone().all(f64::is_finite) => Some(ScaleFault::Height),
        Some(period) if !(period > 0.0 && period < f64::INFINITY) => Some(ScaleFault::Period),
        _ => None,
    }
}

/// Every height is written as it sounds, by the letter of the nearest of the scale's own notes and of the twelve of harmony.
fn is_written(scale: &Scale, root: &Spelling, above: f64, faulty: bool) {
    let written = scale.spelling(root, DoubleDouble::from_f64(above));
    assert!(written.alteration().is_finite());
    // One with a fault has no notes of its own.
    let empty = Scale::default();
    let scale = if faulty { &empty } else { scale };
    // What follows is exact on a grid.
    let own: Vec<(&Degree, &Interval)> = scale
        .up
        .iter()
        .chain(&scale.down)
        .filter_map(|degree| Some((degree, degree.written.as_ref()?)))
        .collect();
    let exact = own
        .iter()
        .all(|(degree, interval)| is_near(degree.height.get()) && is_near(interval.alteration.get()));
    let octaves = scale
        .period
        .is_none_or(|period| (period.get() - 12.0).abs().to_bits() == 0);
    if !(is_near(root.alteration()) && is_near(above) && exact && octaves) {
        return;
    }
    let nominal = |letters: i32| {
        let letters = usize::try_from(letters).expect("letters above the root");
        from(Letter::C).nth(letters).expect("a letter").1
    };
    // By letters above that of the root and semitones above it: where a note lies, and how it is altered.
    let note = |letters: usize, semitones: f64| {
        let (letter, natural) = from(root.letter()).nth(letters).expect("a letter");
        (letter, root.alteration() + semitones - natural)
    };
    let repeats = scale.period.is_some();
    let mut notes: Vec<(f64, bool, (Letter, f64))> = Vec::new();
    for (degree, interval) in &own {
        let letters = usize::try_from(interval.letters).expect("letters above the root");
        let semitones = nominal(interval.letters) + interval.alteration.get();
        notes.push((degree.height.get(), repeats, note(letters, semitones)));
    }
    for (letters, semitones) in [0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6].into_iter().zip(0_u8..) {
        let semitones = f64::from(semitones);
        let taken = |(height, ..): &(f64, bool, _)| ((height - semitones) % 12.0).abs().to_bits() == 0;
        if !notes[..own.len()].iter().any(taken) {
            notes.push((semitones, true, note(letters, semitones)));
        }
    }
    let mut nearest: Option<([f64; 3], Letter, f64)> = None;
    for (height, repeats, (letter, alteration)) in notes {
        let far = above - height;
        let octaves = if repeats { &[-1.0, 0.0, 1.0][..] } else { &[] };
        let each = octaves
            .iter()
            .map(|octave| far - 12.0 * ((far / 12.0).trunc() + octave));
        for off in each.chain((!repeats).then_some(far)) {
            // The nearest one, then that which alters its letter less, then the lower one.
            let order = [off.abs(), (alteration + off).abs(), -off];
            if nearest.is_none_or(|(least, ..)| order < least) {
                nearest = Some((order, letter, alteration + off));
            }
        }
    }
    let (_, letter, alteration) = nearest.expect("the nearest of twelve notes at least");
    assert_eq!(written.letter(), letter, "{scale:?}, {root:?}, {above}");
    // Within half a unit in the last place of a number that binary64 holds.
    assert!(
        (written.alteration() - alteration).abs() <= alteration.abs() * f64::EPSILON / 2.0,
        "{written:?} for {above} on {root:?} in {scale:?}, not {alteration}"
    );
}

/// The nearest note of a scale is the nearest of all of its notes in any of its periods.
fn is_nearest(scale: &Scale, above: f64, faulty: bool) {
    for motion in [Motion::Up, Motion::Down] {
        let Some(found) = scale.nearest(motion, above) else {
            assert!(faulty || !above.is_finite(), "{scale:?}");
            continue;
        };
        assert!(!faulty && above.is_finite());
        let notes = scale.notes(motion);
        let period = scale.period.map_or(0.0, Real::get);
        let wide = DoubleDouble::from_f64;
        let lies = |degree: &Degree, periods: f64| wide(degree.height.get()) + wide(period).mul_f64(periods);
        let far = wide(above) - lies(&notes[found.degree], found.periods);
        // Beyond 2⁵³ periods their number has no end in binary64.
        if found.periods.abs() > 2.0_f64.powi(50) {
            continue;
        }
        let size = above.abs() + notes[found.degree].height.get().abs() + period * found.periods.abs();
        // The distance is rounded once; what its steps err by goes by the numbers that they are taken from.
        let slack = 2.0_f64.powi(-53) * found.off.abs() + 2.0_f64.powi(-95) * size;
        assert!(
            (far - wide(found.off)).hi.abs() <= slack,
            "{found:?} of {above} in {scale:?}"
        );
        for degree in notes {
            for more in [-1.0, 0.0, 1.0] {
                let periods = if period > 0.0 {
                    ((above - degree.height.get()) / period).round_ties_even() + more
                } else {
                    0.0
                };
                let size = size + degree.height.get().abs() + period * periods.abs();
                if size > 1e300 {
                    // Its place cannot be reckoned so, as the product with the period may have no room.
                    continue;
                }
                let other = (wide(above) - lies(degree, periods)).hi.abs();
                assert!(
                    found.off.abs() <= other + slack + 2.0_f64.powi(-52) * other + 2.0_f64.powi(-95) * size,
                    "{found:?} of {above} is not as near as {degree:?} in {scale:?}"
                );
            }
        }
    }
}

/// A tuning gives its reference the frequency that it tells, and lets all repeat as its scale does.
fn is_tuned(scale: &Scale, root: &Spelling, reference: &Reference, spelling: &Spelling, octave: i32) {
    let hertz = reference.hertz.get();
    let is_frequency = hertz > 0.0 && hertz.is_finite();
    let Some(tuning) = Tuning::new(scale, root, reference) else {
        return assert!(!is_frequency || scale.fault().is_some(), "{scale:?}, {reference:?}");
    };
    assert!(is_frequency && scale.fault().is_none());
    let wide = DoubleDouble::from_f64;
    let allowed = 2.0_f64.powi(-95) * size(scale, root, reference, (spelling, octave));
    if !allowed.is_finite() {
        return;
    }
    // The frequency by the logarithm of its quotient, where binary64 has room for that.
    if (1e-200..1e200).contains(&hertz) {
        let above = log2_dd(wide(hertz) / wide(440.0)).mul_f64(12.0);
        let off = tuning.height(&reference.spelling, reference.octave) - wide(69.0) - above;
        assert!(
            off.hi.abs() <= allowed,
            "{off:?} from {reference:?} in {scale:?} on {root:?}"
        );
    }
    let letters = |note: &Spelling| Letter::ALL.iter().position(|letter| *letter == note.letter());
    let away = (7 + letters(spelling).expect("a letter") - letters(root).expect("a letter")) % 7;
    let degrees = || scale.up.iter().chain(&scale.down);
    let same = |degree: &Degree| {
        let own = degree.written.as_ref();
        own.is_some_and(|own| usize::try_from(own.letters.rem_euclid(7)) == Ok(away))
    };
    let expected = match scale.period {
        Some(period) if degrees().any(same) => period.get(),
        None if degrees().any(same) => return,
        _ => 12.0,
    };
    let apart = tuning.height(spelling, octave + 1) - tuning.height(spelling, octave);
    assert!(
        (apart - wide(expected)).hi.abs() <= allowed,
        "{apart:?} of {spelling:?} in {scale:?} on {root:?}"
    );
}

/// What the numbers of a tuning and of a name make up without their signs, all of them twice, and more than the logarithm of
/// any frequency.
fn size(scale: &Scale, root: &Spelling, reference: &Reference, (spelling, octave): (&Spelling, i32)) -> f64 {
    let most = scale.up.iter().chain(&scale.down).map(|degree| {
        let written = degree.written.as_ref().map_or(0.0, |own| own.alteration.get().abs());
        degree.height.get().abs() + written
    });
    let altered = [root, spelling, &reference.spelling].map(|note| note.alteration().abs());
    let octaves = f64::from(octave.unsigned_abs()) + f64::from(reference.octave.unsigned_abs()) + 16.0;
    let wide = scale.period.map_or(0.0, Real::get).abs() + 12.0;
    2.0 * (most.fold(0.0, f64::max) + altered.iter().sum::<f64>() + wide * octaves) + 13_000.0
}

/// The faults that a point has, by what it belongs to and where it stands.
type Faults = BTreeMap<(Holder, Rational), Vec<Option<Vec<ControlFault>>>>;

/// What is wrong with a timeline, found by going through all of it.
#[derive(Default)]
struct Plain {
    problems: BTreeSet<Problem>,
    faults: Faults,
    numbers: Vec<Id>,
}

/// Whether two fractions have a sum: one whose parts have 63 bits lies next to it as long as it is no larger than these.
fn has_sum(one: Rational, other: Rational) -> bool {
    let [[a, below_a], [b, below_b]] = [one, other].map(|x| [x.numerator(), x.denominator()].map(i128::from));
    let (above, below) = (
        (a * below_b + b * below_a).unsigned_abs(),
        (below_a * below_b).unsigned_abs(),
    );
    above.div_ceil(below) <= i64::MAX.unsigned_abs().into()
}

/// Whether the values of a controller are those of MIDI, from 0 to 1.
fn is_of_midi(space: &Space, has_name: bool) -> bool {
    !has_name && *space != Space::Linear(Unit::Semitones)
}

/// Of a name that MUTOS has itself, there is no other role.
fn is_role(role: &Role) -> bool {
    let own = ["tempo", "metre", "tuning", "signs", "key", "scale", "chord"];
    !matches!(role, Role::Other(name) if own.contains(&name.as_str()))
}

/// Whether a guide holds what a role asks for.
fn serves(role: &Role, content: &GuideContent) -> bool {
    match content {
        GuideContent::Tempo(_) => *role == Role::Tempo,
        GuideContent::Metres(_) => *role == Role::Metre,
        GuideContent::Tuning(_) => *role == Role::Tuning,
        GuideContent::Signs(_) => *role == Role::Signs,
        GuideContent::Harmony(_) => {
            is_role(role) && ![Role::Tempo, Role::Metre, Role::Tuning, Role::Signs].contains(role)
        }
    }
}

fn is_high(pitch: &Pitch) -> bool {
    matches!(pitch, Pitch::Height { semitones, .. } if semitones.get().is_infinite())
}

impl Plain {
    fn when(&mut self, wrong: bool, problem: Problem) {
        if wrong {
            self.problems.insert(problem);
        }
    }

    fn number<T>(&mut self, things: &Table<Id, T>) {
        self.numbers.extend(ids(things));
    }

    fn points<T: Copy + Into<Rational>>(&mut self, holder: &Holder, points: &Points<T>, space: &Space, of_midi: bool) {
        for (at, point) in points.0.entries() {
            let mut faults = values::faults(space, point);
            if let Some(faults) = faults.as_mut().filter(|_| of_midi && !values::is_share(space, point)) {
                faults.push(ControlFault::Range);
            }
            let place = (holder.clone(), (*at).into());
            self.faults.entry(place).or_default().push(faults);
        }
    }

    fn material(&mut self, timeline: &Timeline) {
        self.number(&timeline.scales);
        self.number(&timeline.steps);
        self.number(&timeline.rows);
        self.number(&timeline.statements);
        for (id, scale) in timeline.scales.entries() {
            self.problems
                .extend(scale_fault(scale).map(|fault| Problem::Scale(*id, fault)));
        }
        for (id, steps) in timeline.steps.entries() {
            self.when(steps.values.is_empty(), Problem::Steps(*id, RowFault::Empty));
            for (at, value) in steps.values.iter().enumerate() {
                let is_one = steps.space.holds(&values::meant(&steps.space, value));
                self.when(!is_one, Problem::Steps(*id, RowFault::Number(at)));
            }
        }
        for (id, row) in timeline.rows.entries() {
            let Some(count) = count(timeline, row) else {
                self.when(true, Problem::Row(*id, RowFault::Unknown));
                continue;
            };
            self.when(row.order.is_empty(), Problem::Row(*id, RowFault::Empty));
            for (at, number) in row.order.iter().enumerate() {
                self.when(u64::from(*number) >= count, Problem::Row(*id, RowFault::Number(at)));
            }
        }
        for (id, statement) in timeline.statements.entries() {
            self.when(timeline.rows.get(&statement.row).is_none(), Problem::NoRow(*id));
        }
    }

    fn guides(&mut self, timeline: &Timeline) {
        self.number(&timeline.guides);
        for (id, guide) in timeline.guides.entries() {
            let id = *id;
            match &guide.content {
                GuideContent::Tempo(tempo) => {
                    let error = Clock::new(tempo).err();
                    self.problems.extend(error.map(|error| Problem::Map(id, error)));
                }
                GuideContent::Metres(points) => {
                    let error = MetreMap::new(points).err();
                    self.problems.extend(error.map(|error| Problem::Map(id, error)));
                }
                GuideContent::Harmony(points) => {
                    for (at, rooted) in points.entries() {
                        let Some(rooted) = rooted else { continue };
                        self.when(timeline.scales.get(&rooted.scale).is_none(), Problem::NoScale(id, *at));
                        let high = is_high(&rooted.root) || rooted.bass.as_ref().is_some_and(is_high);
                        self.when(high, Problem::Root(id, *at));
                    }
                }
                GuideContent::Tuning(points) => {
                    for (at, tuned) in points.entries() {
                        let Some(tuned) = tuned else { continue };
                        let scale = timeline.scales.get(&tuned.scale);
                        self.when(scale.is_none(), Problem::NoScale(id, *at));
                        let hertz = tuned.reference.hertz.get();
                        let wrong = !(hertz > 0.0 && hertz.is_finite());
                        let has_scale = scale.is_some_and(|scale| scale_fault(scale).is_none());
                        self.when(wrong && has_scale, Problem::Root(id, *at));
                    }
                }
                GuideContent::Signs(signs) => {
                    for (at, sign) in signs.0.iter().enumerate() {
                        self.when(sign.raises.get().is_infinite(), Problem::Sign(id, at));
                    }
                }
            }
        }
        for (role, guide) in timeline.goes_by.entries() {
            self.role(timeline, None, role, *guide);
        }
        assert!(
            !self
                .problems
                .iter()
                .any(|problem| matches!(problem, Problem::Map(_, MapError::Memory)))
        );
    }

    fn role(&mut self, timeline: &Timeline, lane: Option<Id>, role: &Role, guide: Id) {
        let guide = timeline.guides.get(&guide);
        let right = guide.is_some_and(|guide| serves(role, &guide.content));
        self.when(!right, Problem::Role(lane, role.clone()));
    }

    fn note(&mut self, timeline: &Timeline, id: Id, note: &Note) {
        let is_share = |velocity: Real| velocity >= Real::ZERO && velocity <= Real::new(1.0).expect("a number");
        // Where it is played to begin, and how long, in beats, as far as it is told in these.
        let (mut from, mut length, mut wrong) = (Some(note.at.0), Some(note.length.0), false);
        if let Some(played) = note.played {
            if let Span::Beats(late) = played.late {
                from = has_sum(note.at.0, late.0).then(|| note.at.checked_add(late).expect("a sum").0);
            }
            match played.length {
                Some(Span::Beats(beats)) => length = Some(beats.0),
                Some(Span::Seconds(seconds)) => {
                    length = None;
                    wrong = seconds < Seconds::ZERO;
                }
                None => {}
            }
            wrong |= length.is_some_and(|length| length < Rational::ZERO);
        }
        let ends = |from| length.is_none_or(|length| has_sum(from, length));
        let faults = [
            (note.pitch.is_none() && note.key.is_none(), NoteFault::Nothing),
            (note.pitch.as_ref().is_some_and(is_high), NoteFault::Pitch),
            (!is_share(note.velocity) || !is_share(note.release), NoteFault::Velocity),
            (
                note.length < Beats::ZERO || !has_sum(note.at.0, note.length.0),
                NoteFault::Length,
            ),
            (wrong || !from.is_some_and(ends), NoteFault::Played),
        ];
        if let Some((_, fault)) = faults.into_iter().find(|(wrong, _)| *wrong) {
            self.problems.insert(Problem::Note(id, fault));
        }
        for (controller, gesture) in note.controls.entries() {
            let (holder, space) = (Holder::Note(id, controller.clone()), controller.space());
            let of_midi = is_of_midi(space, matches!(controller, NoteController::Named(..)));
            match gesture {
                Gesture::Beats(points) => self.points(&holder, points, space, of_midi),
                Gesture::Seconds(points) => self.points(&holder, points, space, of_midi),
            }
        }
        for (at, member) in note.rows.iter().enumerate() {
            let row = timeline
                .statements
                .get(&member.statement)
                .map(|statement| statement.row);
            let row = row.and_then(|row| timeline.rows.get(&row));
            let has = row.is_some_and(|row| row.order.iter().zip(0..).any(|(_, place)| place == member.at));
            self.when(!has, Problem::Member(id, at));
        }
    }

    fn notes(&mut self, timeline: &Timeline, lane: Id, notes: &Notes) {
        self.number(&notes.layers);
        for (at, layer) in notes.chosen.entries() {
            self.when(notes.layers.get(layer).is_none(), Problem::NoLayer(lane, *at));
        }
        for (id, layer) in notes.layers.entries() {
            self.number(&layer.notes);
            for (id, note) in layer.notes.entries() {
                self.note(timeline, *id, note);
            }
            for (control, points) in layer.controls.entries() {
                let (controller, space) = (&control.controller, control.controller.space());
                let numbers = match controller {
                    ChannelController::Change(number) => [*number, 0],
                    ChannelController::Registered(bank, index) | ChannelController::Assignable(bank, index) => {
                        [*bank, *index]
                    }
                    _ => [0, 0],
                };
                let wrong = numbers.iter().any(|number| *number > 127);
                self.when(wrong, Problem::Controller(*id, control.clone()));
                let of_midi = is_of_midi(space, matches!(controller, ChannelController::Named(..)));
                self.points(&Holder::Layer(*id, control.clone()), points, space, of_midi);
            }
        }
    }

    fn clip(&mut self, timeline: &Timeline, id: Id, clip: &Clip, layout: &Layout) {
        let level = clip.level.get();
        if clip.from > clip.to {
            self.problems.insert(Problem::Clip(id, ClipFault::Length));
        } else if level.is_infinite() && level > 0.0 {
            self.problems.insert(Problem::Clip(id, ClipFault::Level));
        } else {
            let wrong = !fade_is_one(&clip.fade_in) || !fade_is_one(&clip.fade_out);
            self.when(wrong, Problem::Clip(id, ClipFault::Fade));
        }
        self.points(&Holder::Level(id), &clip.levels, &Space::Decibels, false);
        self.number(&clip.takes);
        for (id, take) in clip.takes.entries() {
            let short = take.length < Seconds::ZERO;
            self.when(short, Problem::Take(*id, TakeFault::Length));
            let channels = take.channels.len() != layout.channels().len();
            self.when(channels && !short, Problem::Take(*id, TakeFault::Channels));
        }
        for (at, choice) in clip.chosen.entries() {
            let wrong = clip.takes.get(&choice.take).is_none() || !fade_is_one(&choice.fade);
            self.when(wrong, Problem::Choice(id, *at));
        }
        for (lane, points) in clip.controls.entries() {
            let holder = Holder::Clip { clip: id, lane: *lane };
            match timeline.lanes.get(lane).and_then(Lane::output) {
                Some(Output::Control(space)) => self.points(&holder, points, &space, false),
                _ => self.when(true, Problem::NoControl { clip: id, lane: *lane }),
            }
        }
    }

    fn of(timeline: &Timeline) -> Self {
        let mut plain = Self::default();
        plain.material(timeline);
        plain.guides(timeline);
        plain.number(&timeline.lanes);
        for (id, lane) in timeline.lanes.entries() {
            let times = timeline.order.iter().filter(|other| *other == id).count();
            plain.when(times != 1, Problem::Order(*id));
            for (role, guide) in lane.goes_by.entries() {
                match guide {
                    Some(guide) => plain.role(timeline, Some(*id), role, *guide),
                    None => plain.when(!is_role(role), Problem::Role(Some(*id), role.clone())),
                }
            }
            match &lane.content {
                Content::Notes(notes) => plain.notes(timeline, *id, notes),
                Content::Control(control) => {
                    plain.points(&Holder::Lane(*id), &control.points, &control.space, false);
                }
                Content::Audio(audio) => {
                    plain.number(&audio.clips);
                    for (id, clip) in audio.clips.entries() {
                        plain.clip(timeline, *id, clip, &audio.layout);
                    }
                }
                Content::Marks(marks) => {
                    plain.number(marks);
                    for (id, mark) in marks.entries() {
                        let wrong = mark.length < Beats::ZERO || !has_sum(mark.at.0, mark.length.0);
                        plain.when(wrong, Problem::Mark(*id));
                    }
                }
            }
        }
        for id in &timeline.order {
            plain.when(timeline.lanes.get(id).is_none(), Problem::Order(*id));
        }
        for id in plain.numbers.clone() {
            let times = plain.numbers.iter().filter(|other| **other == id).count();
            plain.when(times > 1, Problem::Number(id));
        }
        plain
    }
}

/// How many notes or values there are of which a row takes some.
fn count(timeline: &Timeline, row: &Row) -> Option<u64> {
    let notes = timeline.scales.get(&row.of).map(|scale| scale.up.len());
    let values = timeline.steps.get(&row.of).map(|steps| steps.values.len());
    notes.or(values).map(|count| u64::try_from(count).expect("a count"))
}

/// The check of a timeline finds what going through all of it finds, and what the timeline says is as its parts are.
pub fn holds(timeline: &Timeline) {
    let mut plain = Plain::of(timeline);
    let found = match timeline.check() {
        Ok(maps) => {
            sounds(timeline, &maps);
            Vec::new()
        }
        Err(Refusal::Problems(problems)) => {
            assert_ne!(problems.len(), 0);
            problems
        }
        Err(Refusal::Memory) => panic!("no memory"),
    };
    let once: BTreeSet<Problem> = found.iter().cloned().collect();
    assert_eq!(once.len(), found.len(), "{found:?}");
    leaves_the_rest(timeline, &found);
    let mut told: BTreeMap<(Holder, Rational), Vec<ControlFault>> = BTreeMap::new();
    let mut others = BTreeSet::new();
    for problem in once {
        match problem {
            Problem::Point(holder, at, fault) => told.entry((holder, at)).or_default().push(fault),
            other => _ = others.insert(other),
        }
    }
    assert_eq!(others, plain.problems, "{timeline:?}");
    for (place, faults) in std::mem::take(&mut plain.faults) {
        let told = told.remove(&place).unwrap_or_default();
        // One whose faults cannot be told may have any.
        if faults.iter().any(Option::is_none) {
            continue;
        }
        let faults: Vec<Vec<ControlFault>> = faults
            .into_iter()
            .flatten()
            .filter(|faults| !faults.is_empty())
            .collect();
        assert!(
            faults.iter().all(|one| one.iter().any(|fault| told.contains(fault))),
            "{told:?}, {faults:?} at {place:?}"
        );
        assert!(
            told.iter().all(|fault| faults.iter().any(|one| one.contains(fault))),
            "{told:?}, {faults:?} at {place:?}"
        );
    }
    assert!(told.is_empty(), "{told:?} of {timeline:?}");
    for (_, lane) in timeline.lanes.entries() {
        match &lane.content {
            Content::Notes(notes) => {
                hears(notes);
                for (_, layer) in notes.layers.entries() {
                    for (_, note) in layer.notes.entries() {
                        is_as_told(timeline, lane, note);
                    }
                }
            }
            Content::Audio(audio) => audio.clips.entries().iter().for_each(|(_, clip)| takes(clip)),
            _ => {}
        }
    }
}

/// What is wrong keeps nothing else from being heard: those lanes alone are silent in which something wrong is heard, or of which
/// nothing tells when or how high something in them sounds.
fn leaves_the_rest(timeline: &Timeline, found: &[Problem]) {
    let is_double = found.iter().any(|problem| matches!(problem, Problem::Number(_)));
    let heard = match timeline.rest() {
        Ok(heard) => heard,
        Err(Refusal::Problems(all)) => return assert!(is_double && all == found, "{all:?}, {found:?}"),
        Err(Refusal::Memory) => panic!("no memory"),
    };
    assert!(!is_double && heard.aside == found, "{:?}, {found:?}", heard.aside);
    // Each guide has its map but for those that make none.
    let has_map = |role: Role| {
        let guides = timeline.guides.entries().iter();
        let guides = guides.filter(move |(_, guide)| serves(&role, &guide.content));
        let is_none = |id: Id| {
            found
                .iter()
                .any(|problem| matches!(problem, Problem::Map(own, _) if *own == id))
        };
        guides.map(|(id, _)| *id).filter(move |id| !is_none(*id))
    };
    assert!(ids(&heard.maps.clocks).eq(has_map(Role::Tempo)));
    assert!(ids(&heard.maps.metres).eq(has_map(Role::Metre)));
    let silent = timeline.lanes.entries().iter().filter(|(id, lane)| {
        let is_wrong = found.iter().any(|problem| is_heard_in(problem, *id, lane));
        let clock = timeline.clock(&heard.maps, lane);
        is_wrong || (lies_at_beats(lane) && clock.is_none()) || (has_names(lane) && !is_in_tune(timeline, lane))
    });
    let silent: Vec<Id> = silent.map(|(id, _)| *id).collect();
    assert_eq!(heard.silent, silent, "{found:?} of {timeline:?}");
    // Of all others, it is told when and how high everything sounds.
    for (id, lane) in timeline.lanes.entries() {
        let Content::Notes(notes) = &lane.content else { continue };
        for (_, note) in notes
            .layers
            .entries()
            .iter()
            .flat_map(|(_, layer)| layer.notes.entries())
        {
            let is_told = timeline
                .clock(&heard.maps, lane)
                .and_then(|clock| note.heard(clock))
                .is_some()
                && (note.pitch.is_none() || timeline.height(lane, note).is_some());
            assert!(is_told || silent.contains(id), "{note:?} of {id}");
        }
    }
}

/// Whether what is wrong is heard in a lane: in something that it has.
fn is_heard_in(problem: &Problem, id: Id, lane: &Lane) -> bool {
    let has = |part: Id| match &lane.content {
        Content::Notes(notes) => notes
            .layers
            .entries()
            .iter()
            .any(|(layer, own)| *layer == part || ids(&own.notes).any(|note| note == part)),
        Content::Audio(audio) => audio
            .clips
            .entries()
            .iter()
            .any(|(clip, own)| *clip == part || ids(&own.takes).any(|take| take == part)),
        Content::Control(_) | Content::Marks(_) => false,
    };
    match problem {
        Problem::Point(holder, ..) => match holder {
            Holder::Lane(own) => *own == id,
            Holder::Layer(part, _) | Holder::Note(part, _) | Holder::Level(part) | Holder::Clip { clip: part, .. } => {
                has(*part)
            }
        },
        Problem::NoLayer(own, _) => *own == id,
        Problem::Controller(part, _)
        | Problem::Note(part, _)
        | Problem::Clip(part, _)
        | Problem::Take(part, _)
        | Problem::Choice(part, _) => has(*part),
        _ => false,
    }
}

/// Whether something that is heard of a lane lies at a beat.
fn lies_at_beats(lane: &Lane) -> bool {
    match &lane.content {
        Content::Notes(notes) => {
            let mut layers = notes.layers.entries().iter();
            layers.any(|(_, layer)| layer.notes.len() + layer.controls.len() > 0)
        }
        Content::Control(control) => !control.points.0.is_empty(),
        Content::Audio(audio) => {
            let mut clips = audio.clips.entries().iter();
            clips.any(|(_, clip)| matches!(clip.at, Position::Beat(_)))
        }
        Content::Marks(_) => false,
    }
}

fn has_names(lane: &Lane) -> bool {
    let Content::Notes(notes) = &lane.content else {
        return false;
    };
    let mut notes = notes
        .layers
        .entries()
        .iter()
        .flat_map(|(_, layer)| layer.notes.entries());
    notes.any(|(_, note)| matches!(note.pitch, Some(Pitch::Named { .. })))
}

/// Whether the tuning of a lane is whole: it goes by none, or by one all of whose scales are there and are one.
fn is_in_tune(timeline: &Timeline, lane: &Lane) -> bool {
    let Some(guide) = guide_of(timeline, lane, &Role::Tuning) else {
        return true;
    };
    let mut guides = timeline.guides.entries().iter();
    let Some((_, guide)) = guides.find(|(id, _)| *id == guide) else {
        return false;
    };
    let GuideContent::Tuning(points) = &guide.content else {
        return false;
    };
    points
        .entries()
        .iter()
        .filter_map(|(_, tuned)| tuned.as_ref())
        .all(|tuned| {
            let hertz = tuned.reference.hertz.get();
            let mut scales = timeline.scales.entries().iter();
            let scale = scales.find(|(id, _)| *id == tuned.scale);
            hertz > 0.0 && hertz.is_finite() && scale.is_some_and(|(_, scale)| scale_fault(scale).is_none())
        })
}

/// Every tempo and every guide of metres of a timeline that is right has its map, and every lane goes by the one that it tells,
/// or by that of the whole, or by none: then its beats are seconds.
fn sounds(timeline: &Timeline, maps: &Maps) {
    let guides = || timeline.guides.entries().iter();
    let of = |role: Role| {
        guides()
            .filter(move |(_, guide)| serves(&role, &guide.content))
            .map(|(id, _)| *id)
    };
    assert!(ids(&maps.clocks).eq(of(Role::Tempo)));
    assert!(ids(&maps.metres).eq(of(Role::Metre)));
    for (_, lane) in timeline.lanes.entries() {
        let clock = timeline.clock(maps, lane).expect("one whose guides are right");
        let tempo = match goes_by(timeline, lane, &Role::Tempo) {
            Some(GuideContent::Tempo(tempo)) => Some(tempo),
            _ => None,
        };
        let own = tempo.map(|tempo| Clock::new(tempo).expect("a tempo that is right"));
        let origin = tempo.map_or(0.0, |tempo| tempo.origin.0.to_double_double().hi.abs());
        let second = |beat: Beats| match &own {
            Some(own) => own.second_of(beat).0,
            None => beat.0.to_double_double(),
        };
        let Content::Notes(notes) = &lane.content else { continue };
        for (_, note) in notes
            .layers
            .entries()
            .iter()
            .flat_map(|(_, layer)| layer.notes.entries())
        {
            // Each second is that of the clock and what is added to it, to within what the clock promises of the time from
            // its beat 0 to there, 10⁻²⁵ or less than 2⁻⁸³, and less than as much again for the sum.
            let near = |second: Seconds<DoubleDouble>, parts: [DoubleDouble; 2]| {
                let size = parts.iter().map(|part| part.hi.abs()).sum::<f64>() + 2.0 * origin;
                let off = (second.0 - (parts[0] + parts[1])).hi.abs();
                assert!(off <= 2.0_f64.powi(-81) * size, "{second:?} of {note:?}");
            };
            let zero = DoubleDouble::from_f64(0.0);
            let late = note.played.map_or(Span::Beats(Beats::ZERO), |played| played.late);
            let (first, late) = match late {
                Span::Beats(beats) => (note.at.checked_add(beats).expect("a beat"), zero),
                Span::Seconds(seconds) => (note.at, seconds.0.to_double_double()),
            };
            let [from, to] = note.heard(clock).expect("a note that is right");
            near(from, [second(first), late]);
            let length = note.played.and_then(|played| played.length);
            match length.unwrap_or(Span::Beats(note.length)) {
                Span::Beats(beats) => near(to, [second(first.checked_add(beats).expect("a beat")), late]),
                Span::Seconds(seconds) => near(to, [from.0, seconds.0.to_double_double()]),
            }
        }
    }
}

/// The number of the guide by which a lane goes for a role: what it tells itself, or else what the whole timeline does.
fn guide_of(timeline: &Timeline, lane: &Lane, role: &Role) -> Option<Id> {
    let own = lane.goes_by.entries().iter().find(|(other, _)| other == role);
    let all = timeline.goes_by.entries().iter().find(|(other, _)| other == role);
    let id = own.map_or_else(|| all.map(|(_, id)| *id), |(_, id)| *id);
    assert_eq!(timeline.guide(Some(lane), role), id);
    id
}

/// What such a guide holds, if it is there.
fn goes_by<'a>(timeline: &'a Timeline, lane: &Lane, role: &Role) -> Option<&'a GuideContent> {
    let id = guide_of(timeline, lane, role);
    let guide = timeline.guides.entries().iter().find(|(other, _)| Some(*other) == id);
    guide.map(|(_, guide)| &guide.content)
}

/// The last of these at a beat or before it, or else the first one.
fn holding<T>(points: &Table<Beats, T>, at: Beats) -> Option<&T> {
    let points = points.entries();
    let last = points.iter().rev().find(|(from, _)| *from <= at);
    last.or_else(|| points.first()).map(|(_, holds)| holds)
}

/// A note sounds as the tuning of its lane has it, is written as it tells or as its key has it, and stands for the numbers of
/// the rows to which it belongs.
fn is_as_told(timeline: &Timeline, lane: &Lane, note: &Note) {
    // Where the lane goes by a tuning that is not there or is none, nothing tells what a name sounds like.
    let (tuned, mut is_untold) = match goes_by(timeline, lane, &Role::Tuning) {
        Some(GuideContent::Tuning(points)) => (holding(points, note.at).and_then(Option::as_ref), false),
        _ => (None, guide_of(timeline, lane, &Role::Tuning).is_some()),
    };
    let scale = |id: &Id| ids(&timeline.scales).position(|other| other == *id);
    let scale = |id: &Id| scale(id).map(|at| &timeline.scales.entries()[at].1);
    let tuning = tuned.and_then(|tuned| Tuning::new(scale(&tuned.scale)?, &tuned.root, &tuned.reference));
    is_untold |= tuned.is_some() && tuning.is_none();
    assert_eq!(timeline.tuning(lane, note.at).is_none(), is_untold, "{timeline:?}");
    let tuning = tuning.unwrap_or(Tuning::EQUAL);
    let height = |pitch: &Pitch| match pitch {
        Pitch::Named { spelling, octave } => tuning.height(spelling, *octave),
        Pitch::Height { semitones, .. } => DoubleDouble::from_f64(semitones.get()),
    };
    let sounds = timeline.height(lane, note);
    let is_named = matches!(note.pitch, Some(Pitch::Named { .. }));
    assert_eq!(sounds.is_some(), note.pitch.is_some() && !(is_named && is_untold));
    if let Some((sounds, pitch)) = sounds.zip(note.pitch.as_ref()) {
        // Both are within 2⁻⁹⁷ of the numbers of which they come. A height that a note tells itself is just that.
        let (scale, root, reference) = match (pitch, tuned) {
            (Pitch::Named { .. }, Some(tuned)) => (scale(&tuned.scale), &tuned.root, tuned.reference.clone()),
            _ => (None, &Spelling::C, Reference::a(440.0).expect("a frequency")),
        };
        let name = match pitch {
            Pitch::Named { spelling, octave } => (spelling, *octave),
            Pitch::Height { .. } => (&Spelling::C, 4),
        };
        let size = size(scale.unwrap_or(&Scale::default()), root, &reference, name);
        let expected = height(pitch);
        let off = (sounds - expected).hi.abs();
        let is_near = off <= 2.0_f64.powi(-96) * size || size > 1e300;
        assert!(
            is_near || Real::new(sounds.hi) == Real::new(expected.hi),
            "{sounds:?} of {note:?}"
        );
    }
    let key = match goes_by(timeline, lane, &Role::Key) {
        Some(GuideContent::Harmony(points)) => holding(points, note.at).and_then(Option::as_ref),
        _ => None,
    };
    assert_eq!(timeline.harmony(lane, &Role::Key, note.at), key);
    let written = timeline.spelling(lane, note);
    let major = Scale::default();
    let middle = height(&Pitch::natural(Letter::C, 4));
    let expected = note
        .pitch
        .as_ref()
        .map(|pitch| match (pitch, key.map(|key| (&key.root, scale(&key.scale)))) {
            (
                Pitch::Named { spelling, .. }
                | Pitch::Height {
                    spelling: Some(spelling),
                    ..
                },
                _,
            ) => spelling.clone(),
            (_, Some((root, Some(own)))) => {
                let by_c = || major.spelling(&Spelling::C, height(root) - middle);
                let named = root.spelling().cloned().unwrap_or_else(by_c);
                own.spelling(&named, height(pitch) - height(root))
            }
            _ => major.spelling(&Spelling::C, height(pitch) - middle),
        });
    let is_same = |written: &Spelling, expected: &Spelling| {
        let off = (written.alteration() - expected.alteration()).abs();
        let as_written = (written.letter(), written.sign()) == (expected.letter(), expected.sign());
        as_written && off <= f64::EPSILON * expected.alteration().abs()
    };
    match (&written, &expected) {
        (Some(written), Some(expected)) => assert!(is_same(written, expected), "{written:?}, {expected:?}: {note:?}"),
        _ => assert_eq!(written, expected, "{note:?}"),
    }
    for member in &note.rows {
        let statement = timeline.statements.get(&member.statement);
        let row = statement.and_then(|statement| Some((timeline.rows.get(&statement.row)?, statement.form)));
        let number = row.and_then(|(row, form)| {
            // The whole row in this form, of which the note stands for one number.
            let among = i128::from(count(timeline, row).filter(|count| *count > 0)?);
            let number = |number: &u32| i128::from(form.times) * i128::from(*number) + i128::from(form.plus);
            let mut numbers: Vec<i128> = row.order.iter().map(|own| number(own).rem_euclid(among)).collect();
            let turns = u128::from(form.first) % u128::try_from(numbers.len().max(1)).expect("a count");
            numbers.rotate_left(usize::try_from(turns).expect("less than the row is long"));
            if form.backwards {
                numbers.reverse();
            }
            numbers.get(usize::try_from(member.at).expect("a place")).copied()
        });
        assert_eq!(timeline.number_of(*member).map(i128::from), number, "{member:?}");
    }
}

/// The notes that are heard are those that begin where their layer is chosen.
fn hears(notes: &Notes) {
    // A handle may be no number, and so a note no other than itself, but not equal to it.
    let heard: Vec<(Id, *const Note)> = notes.heard().map(|(id, note)| (id, std::ptr::from_ref(note))).collect();
    let mut expected = Vec::new();
    for (id, layer) in notes.layers.entries() {
        for (note, content) in layer.notes.entries() {
            let first = notes.layers.entries().first().map(|(layer, _)| *layer);
            if holding(&notes.chosen, content.at).copied().or(first) == Some(*id) {
                expected.push((*note, std::ptr::from_ref(content)));
            }
        }
    }
    assert_eq!(heard, expected);
}

/// A clip is heard by the take that is chosen at each of its seconds.
fn takes(clip: &Clip) {
    let first = clip.takes.entries().first().map(|(take, _)| *take);
    let chosen = clip.chosen.entries();
    for (at, choice) in chosen {
        assert_eq!(clip.take_at(*at), Some(choice.take));
        let before = at.checked_sub(Seconds(Rational::ONE)).unwrap_or(*at);
        let last = chosen
            .iter()
            .rev()
            .find(|(at, _)| *at <= before)
            .or_else(|| chosen.first());
        assert_eq!(clip.take_at(before), last.map(|(_, choice)| choice.take));
    }
    if chosen.is_empty() {
        assert_eq!(clip.take_at(Seconds::ZERO), first);
    }
}
