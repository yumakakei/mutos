// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Lanes: which notes are heard, when, how high, and how they are written; what lanes go by, each by its own; where a clip
//! stands as the tempo changes; and what a check says of a timeline that is right and of one with a fault.

use std::num::NonZeroU32;
use std::sync::Arc;

use mutos_graph::{Constant, Digest, Id, Layout, Name, Output, Real, Space, Table, Unit, Value};
use mutos_math::dd::DoubleDouble;
use mutos_timeline::{
    Audio, Beats, ChannelControl, ChannelController, Choice, Clip, ClipFault, Clock, Content, Control, ControlFault,
    ControlPoint, Degree, Fade, FadeShape, Form, Gesture, Guide, GuideContent, Handle, Holder, Interval, Lane, Layer,
    Letter, MapError, Mark, Member, Metre, MetrePoint, Note, NoteController, NoteFault, Notes, Pad, Pitch, Played,
    Points, Position, Problem, Rational, Reference, Refusal, Role, Rooted, Row, RowFault, Scale, ScaleFault, Scaling,
    Seconds, Shape, Signs, Span, Spelling, Statement, Steps, Take, TakeFault, Tempo, TempoPoint, Timeline, Tuned, Way,
};

const HERTZ: Space = Space::Logarithmic(Unit::Hertz);

fn r(numerator: i64, denominator: i64) -> Rational {
    Rational::new(numerator, denominator).expect("a rational number")
}

fn beat(at: i64) -> Beats {
    Beats(r(at, 1))
}

fn id(number: u64) -> Id {
    Id::new(number).expect("a number above 0")
}

fn table<K: Ord, V>(entries: impl IntoIterator<Item = (K, V)>) -> Table<K, V> {
    let mut table = Table::default();
    for (key, value) in entries {
        table.insert(key, value).expect("memory for an entry");
    }
    table
}

fn real(x: f64) -> Real {
    Real::new(x).expect("a number")
}

/// Whether a second is another one, to within what a clock promises: 10⁻²⁵ of the time from its beat 0 to there, here less
/// than 10 seconds.
fn is_on(second: Seconds<DoubleDouble>, other: f64) -> bool {
    (second.0 - DoubleDouble::from_f64(other)).hi.abs() <= 1e-24
}

/// A pitch that tells no name.
fn height(semitones: f64) -> Pitch {
    let (semitones, spelling) = (real(semitones), None);
    Pitch::Height { semitones, spelling }
}

fn note(at: i64, length: i64, key: u8) -> Note {
    Note {
        at: beat(at),
        length: beat(length),
        played: None,
        pitch: Some(height(key.into())),
        key: None,
        channel: 0,
        velocity: real(0.5),
        release: Real::ZERO,
        controls: Table::default(),
        marks: Table::default(),
        rows: Vec::new(),
    }
}

/// A control that holds a value from a place on.
fn held<T: Ord>(at: T, value: f64) -> Points<T> {
    let value = Value::Number(real(value));
    Points(table([(at, ControlPoint { value, way: Way::Hold })]))
}

fn take(at: i64) -> Take {
    Take {
        medium: Digest([7; 64]),
        channels: vec![0, 1],
        from: Seconds::ZERO,
        at: Seconds(r(at, 1)),
        length: Seconds(r(8, 1)),
    }
}

fn clip(at: Position) -> Clip {
    let fade = Fade {
        length: Seconds(r(1, 100)),
        shape: FadeShape::EqualPower,
    };
    Clip {
        at,
        anchor: Seconds(r(1, 2)),
        from: Seconds::ZERO,
        to: Seconds(r(9, 1)),
        takes: table([(id(31), take(0)), (id(32), take(1))]),
        chosen: table([(Seconds(r(4, 1)), Choice { take: id(32), fade })]),
        level: real(-6.0),
        levels: held(Seconds(r(2, 1)), 3.0),
        fade_in: Fade::NONE,
        fade_out: fade,
        controls: table([(id(2), held(Seconds::ZERO, 880.0))]),
    }
}

fn tempo(tempo: f64) -> TempoPoint {
    TempoPoint {
        at: Beats::ZERO,
        tempo,
        shape: Shape::Hold,
    }
}

fn name(text: &str) -> Name {
    Name::new(text).expect("a name")
}

/// A scale that repeats at the octave, whose notes are written by letters: how many above the root, and by how much each is
/// altered.
fn scale(notes: &[(i32, f64)]) -> Scale {
    let degree =
        |&(letters, alteration): &(i32, f64)| Degree::of(Interval::new(letters, alteration).expect("an interval"));
    Scale {
        name: "eine Tonart".to_owned(),
        up: notes.iter().map(degree).collect(),
        period: Real::new(12.0),
        ..Scale::default()
    }
}

/// A root in the fourth octave, and the scale of a number above it.
fn on(root: &Spelling, scale: u64) -> Rooted {
    Rooted {
        root: Pitch::Named {
            spelling: root.clone(),
            octave: 4,
        },
        scale: id(scale),
        bass: None,
    }
}

fn guide(content: GuideContent) -> Guide {
    let name = "Alles".to_owned();
    Guide { name, content }
}

const MAJOR: [(i32, f64); 7] = [(0, 0.0), (1, 0.0), (2, 0.0), (3, 0.0), (4, 0.0), (5, 0.0), (6, 0.0)];
const MINOR: [(i32, f64); 7] = [(0, 0.0), (1, 0.0), (2, -1.0), (3, 0.0), (4, 0.0), (5, -1.0), (6, -1.0)];

/// A timeline of a lane of notes in two layers, one of a frequency, one of audio and one of marks, which go by one tempo, one
/// metre and one key.
fn timeline() -> Timeline {
    let pedal = ChannelControl {
        channel: 0,
        controller: ChannelController::Change(64),
    };
    let first = Layer {
        notes: table([
            (id(11), note(0, 1, 60)),
            (id(12), note(3, 4, 61)),
            (id(13), note(4, 1, 62)),
        ]),
        controls: table([(pedal, held(beat(0), 1.0))]),
    };
    let mut bent = note(4, 2, 66);
    put(
        &mut bent.controls,
        NoteController::Pitch,
        Gesture::Beats(held(beat(1), -0.5)),
    );
    let second = Layer {
        notes: table([(id(21), note(3, 1, 65)), (id(22), bent)]),
        controls: Table::default(),
    };
    let notes = Notes {
        layers: table([(id(10), first), (id(20), second)]),
        chosen: table([(beat(0), id(10)), (beat(4), id(20))]),
    };
    let control = Control {
        space: HERTZ,
        points: held(beat(0), 440.0),
    };
    let audio = Audio {
        layout: Layout::named("stereo").expect("memory").expect("a layout"),
        clips: table([(id(30), clip(Position::Beat(beat(4))))]),
    };
    let word = Mark {
        at: beat(4),
        length: beat(2),
        sort: name("lyric"),
        says: Constant::Text(Arc::new("يا".to_owned())),
    };
    let contents = [
        Content::Notes(notes),
        Content::Control(control),
        Content::Audio(audio),
        Content::Marks(table([(id(40), word)])),
    ];
    let lanes = contents.into_iter().zip(1..).map(|(content, number)| {
        let lane = Lane {
            name: "Klavier 𝄞".to_owned(),
            icon: Name::new("piano").ok(),
            goes_by: Table::default(),
            content,
        };
        (id(number), lane)
    });
    let quarter = NonZeroU32::MIN.saturating_add(3);
    let origin = Seconds::ZERO;
    let points = vec![tempo(120.0)];
    let metres = vec![MetrePoint {
        at: Beats::ZERO,
        metre: Some(Metre::of(quarter, quarter)),
    }];
    let keys = table([
        (beat(0), Some(on(&spelling(Letter::A, 0.0), 60))),
        (beat(4), Some(on(&spelling(Letter::E, -1.0), 61))),
    ]);
    Timeline {
        scales: table([(id(60), scale(&MAJOR)), (id(61), scale(&MINOR))]),
        guides: table([
            (id(50), guide(GuideContent::Tempo(Tempo { origin, points }))),
            (id(51), guide(GuideContent::Metres(metres))),
            (id(52), guide(GuideContent::Harmony(keys))),
        ]),
        goes_by: table([(Role::Tempo, id(50)), (Role::Metre, id(51)), (Role::Key, id(52))]),
        lanes: table(lanes),
        order: vec![id(3), id(1), id(4), id(2)],
        ..Timeline::default()
    }
}

fn spelling(letter: Letter, alteration: f64) -> Spelling {
    Spelling::new(letter, alteration).expect("a finite number")
}

fn put<K: Ord, V>(table: &mut Table<K, V>, key: K, value: V) {
    table.insert(key, value).expect("memory for an entry");
}

fn notes(timeline: &mut Timeline) -> &mut Notes {
    match timeline.lanes.get_mut(&id(1)).map(|lane| &mut lane.content) {
        Some(Content::Notes(notes)) => notes,
        other => panic!("{other:?}"),
    }
}

/// The lane of notes.
fn lane(timeline: &Timeline) -> &Lane {
    timeline.lanes.get(&id(1)).expect("the lane")
}

/// Gives the lane of notes a guide of its own for a role.
fn own(timeline: &mut Timeline, role: Role, number: u64, content: GuideContent) {
    put(&mut timeline.guides, id(number), guide(content));
    let lane = timeline.lanes.get_mut(&id(1)).expect("the lane");
    put(&mut lane.goes_by, role, Some(id(number)));
}

fn first_note(timeline: &mut Timeline) -> &mut Note {
    let layer = notes(timeline).layers.get_mut(&id(10)).expect("a layer");
    layer.notes.get_mut(&id(11)).expect("a note")
}

fn only_clip(timeline: &mut Timeline) -> &mut Clip {
    match timeline.lanes.get_mut(&id(3)).map(|lane| &mut lane.content) {
        Some(Content::Audio(audio)) => audio.clips.get_mut(&id(30)).expect("a clip"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_note_goes_on_where_another_layer_takes_over() {
    let mut timeline = timeline();
    let notes = notes(&mut timeline);
    let heard = |notes: &Notes| notes.heard().map(|(id, _)| id.get()).collect::<Vec<u64>>();
    assert_eq!(heard(notes), [11, 12, 22]);
    assert_eq!(
        [-9, 0, 3, 4, 99].map(|at| notes.layer_at(beat(at))),
        [10, 10, 10, 20, 20].map(|n| Some(id(n)))
    );
    notes.chosen = Table::default();
    assert_eq!(heard(notes), [11, 12, 13]);
    notes.layers = Table::default();
    assert_eq!((heard(notes), notes.layer_at(beat(0))), (vec![], None));
}

#[test]
fn notes_are_spelled_by_the_key_in_which_they_begin() {
    let mut timeline = timeline();
    let spelled = |timeline: &Timeline, at, key| timeline.spelling(lane(timeline), &note(at, 1, key));
    // In A major, and in E♭ minor from beat 4 on.
    assert_eq!(spelled(&timeline, 3, 61), Some(spelling(Letter::C, 1.0)));
    assert_eq!(spelled(&timeline, 4, 61), Some(spelling(Letter::D, -1.0)));
    assert_eq!(spelled(&timeline, 4, 71), Some(spelling(Letter::C, -1.0)));
    // From beat 8 on in none.
    let Some(GuideContent::Harmony(keys)) = timeline.guides.get_mut(&id(52)).map(|guide| &mut guide.content) else {
        panic!("the keys");
    };
    put(keys, beat(8), None);
    assert_eq!(spelled(&timeline, 8, 71), Some(spelling(Letter::B, 0.0)));
    // In B major where the lane has its own key, and in none where it goes by none.
    let own_key = GuideContent::Harmony(table([(beat(0), Some(on(&spelling(Letter::B, 0.0), 60)))]));
    own(&mut timeline, Role::Key, 53, own_key);
    assert!(timeline.check().is_ok());
    assert_eq!(spelled(&timeline, 4, 63), Some(spelling(Letter::D, 1.0)));
    let free = timeline.lanes.get_mut(&id(1)).expect("the lane");
    put(&mut free.goes_by, Role::Key, None);
    assert_eq!(spelled(&timeline, 4, 63), Some(spelling(Letter::E, -1.0)));
    // As it tells itself, though it may sound otherwise: C♯ of 31 steps to the octave is two of them above C.
    let own = spelling(Letter::C, 1.0);
    let told = Note {
        pitch: Some(Pitch::Height {
            semitones: real(60.0 + 24.0 / 31.0),
            spelling: Some(own.clone()),
        }),
        ..note(0, 1, 60)
    };
    assert_eq!(timeline.spelling(lane(&timeline), &told), Some(own));
    // A clap has neither a height nor a name.
    let clap = Note {
        pitch: None,
        key: Some(Pad::Named(name("clap"))),
        ..note(0, 1, 60)
    };
    assert_eq!(
        (
            timeline.spelling(lane(&timeline), &clap),
            timeline.height(lane(&timeline), &clap).is_none()
        ),
        (None, true)
    );
}

#[test]
fn notes_with_names_go_with_the_tuning() {
    let mut timeline = timeline();
    let named = |letter, alteration| Note {
        pitch: Some(Pitch::Named {
            spelling: spelling(letter, alteration),
            octave: 4,
        }),
        ..note(4, 1, 0)
    };
    let sounds = |timeline: &Timeline, note: &Note| timeline.height(lane(timeline), note).expect("a height");
    let is = |height: DoubleDouble, expected: f64| {
        // The heights of a scale are rounded to binary64, and what is expected is.
        let off = (height - DoubleDouble::from_f64(expected)).hi.abs();
        assert!(off <= 2.0 * f64::EPSILON * expected.abs(), "{height:?}, not {expected}");
    };
    is(sounds(&timeline, &named(Letter::A, 0.0)), 69.0);
    // In fifths narrowed by a quarter of a comma, and A at 415 Hz, from beat 4 on.
    let fifth = 3.0 * mutos_math::elementary::log2(5.0);
    let meantone = Scale::of_fifths("1/4".to_owned(), fifth, -10, NonZeroU32::MIN.saturating_add(20));
    put(&mut timeline.scales, id(62), meantone.expect("a scale"));
    let low = 69.0 + 12.0 * mutos_math::elementary::log2(415.0 / 440.0);
    let tuned = Tuned {
        scale: id(62),
        root: Spelling::C,
        reference: Reference::a(415.0).expect("a frequency"),
    };
    own(
        &mut timeline,
        Role::Tuning,
        53,
        GuideContent::Tuning(table([(beat(0), None), (beat(4), Some(tuned))])),
    );
    assert!(timeline.check().is_ok());
    is(sounds(&timeline, &named(Letter::A, 0.0)), low);
    // C♯ lies a pure third above the A below, and D♭ two of them below this one.
    let third = 12.0 * mutos_math::elementary::log2(1.25);
    is(sounds(&timeline, &named(Letter::C, 1.0)), low - (12.0 - third));
    is(sounds(&timeline, &named(Letter::D, -1.0)), low - 2.0 * third);
    // Before that beat, and of a height of its own, nothing changes.
    let early = Note {
        at: beat(3),
        ..named(Letter::A, 0.0)
    };
    is(sounds(&timeline, &early), 69.0);
    is(sounds(&timeline, &note(4, 1, 69)), 69.0);
    // The root of the key sounds as the tuning has it, and a height is written by where it lies above that: E♭ minor of 415 Hz.
    let root = sounds(&timeline, &named(Letter::E, -1.0));
    let written = Note {
        pitch: Some(height((root + DoubleDouble::from_f64(3.0)).to_f64())),
        ..note(4, 1, 0)
    };
    let written = timeline.spelling(lane(&timeline), &written).expect("a name");
    assert_eq!(written.letter(), Letter::G);
    assert!((written.alteration() + 1.0).abs() < 1e-13, "{written:?}");
}

#[test]
fn each_lane_goes_by_its_own_tempo() {
    let mut timeline = timeline();
    let twice = Tempo {
        origin: Seconds(r(5, 2)),
        points: vec![tempo(240.0)],
    };
    own(&mut timeline, Role::Tempo, 53, GuideContent::Tempo(twice));
    let maps = timeline.check().expect("no problem");
    let of = |lane: u64| {
        let lane = timeline.lanes.get(&id(lane)).expect("a lane");
        timeline.clock(&maps, lane).expect("a tempo")
    };
    let falls = |clock: &Clock, at, second| is_on(clock.second_of(beat(at)), second);
    // The lane of notes twice as fast from 2½ seconds on, and the others by the tempo of the whole.
    assert!(falls(of(1), 0, 2.5) && falls(of(1), 4, 3.5));
    assert!(falls(of(3), 0, 0.0) && falls(of(3), 4, 2.0));
    let back = of(1).beat_at(Seconds(r(7, 2)).into());
    assert_eq!(back.nearest(), Some(beat(4)));
    assert_eq!(
        [1, 3].map(|lane| real(of(lane).tempo_at(beat(9)))),
        [240.0, 120.0].map(real)
    );
    // By none, its beats are seconds.
    put(
        &mut timeline.lanes.get_mut(&id(1)).expect("a lane").goes_by,
        Role::Tempo,
        None,
    );
    let clock = timeline.clock(&maps, lane(&timeline)).expect("seconds");
    assert!(falls(clock, 7, 7.0));
    assert_eq!(real(clock.tempo_at(beat(7))), real(60.0));
    assert_eq!(clock.beat_at(Seconds(r(7, 3)).into()).nearest(), Some(Beats(r(7, 3))));
}

#[test]
fn a_note_is_heard_when_it_is_played() {
    let clock = Clock::new(&Tempo {
        origin: Seconds(r(1, 1)),
        points: vec![
            tempo(60.0),
            TempoPoint {
                at: beat(2),
                ..tempo(120.0)
            },
        ],
    });
    let clock = clock.expect("a clock");
    let heard = |played: Option<Played>| {
        let note = Note {
            played,
            ..note(1, 2, 60)
        };
        note.heard(&clock).map(|ends| ends.map(|end| end.0.to_f64()))
    };
    let (beats, seconds) = (
        |n, d| Span::Beats(Beats(r(n, d))),
        |n, d| Span::Seconds(Seconds(r(n, d))),
    );
    // As written: from beat 1 to beat 3, one beat of it twice as fast.
    assert_eq!(heard(None), Some([2.0, 3.5]));
    for (late, length, expected) in [
        (beats(1, 1), None, [3.0, 4.0]),
        (seconds(1, 4), None, [2.25, 3.75]),
        (seconds(-1, 4), Some(seconds(1, 8)), [1.75, 1.875]),
        (beats(-1, 2), Some(beats(1, 2)), [1.5, 2.0]),
        (beats(0, 1), Some(seconds(3, 1)), [2.0, 5.0]),
    ] {
        assert_eq!(
            heard(Some(Played { late, length })),
            Some(expected),
            "{late:?}, {length:?}"
        );
    }
}

#[test]
fn notes_stand_for_the_numbers_of_rows() {
    let mut timeline = timeline();
    let order = vec![9, 6, 7, 8, 4, 5, 11, 10, 2, 1, 0, 3];
    let chromatic = Scale::equal("zwölf".to_owned(), NonZeroU32::MIN.saturating_add(11), 12.0).expect("a scale");
    put(&mut timeline.scales, id(63), chromatic);
    let lengths = Steps {
        name: "Dauern".to_owned(),
        space: Space::Linear(Unit::Beats),
        values: [0.25, 0.5, 0.75].map(|beats| Value::Number(real(beats))).to_vec(),
    };
    put(&mut timeline.steps, id(64), lengths);
    let row = |of, order| Row {
        name: "Reihe".to_owned(),
        of: id(of),
        order,
    };
    put(&mut timeline.rows, id(65), row(63, order));
    put(&mut timeline.rows, id(66), row(64, vec![2, 0, 1]));
    for (number, row, form) in [
        (67, 65, Form::inversion().plus(18)),
        (68, 66, Form::PRIME.plus(1).retrograde()),
    ] {
        put(&mut timeline.statements, id(number), Statement { row: id(row), form });
    }
    let member = |statement, at| Member {
        statement: id(statement),
        at,
    };
    first_note(&mut timeline).rows = vec![member(67, 2), member(68, 0)];
    assert!(timeline.check().is_ok());
    // The third number of the inversion on the same note, and the last of the lengths, one longer.
    assert_eq!(
        [member(67, 2), member(68, 0)].map(|member| timeline.number_of(member)),
        [Some(11), Some(2)]
    );
    assert_eq!(
        [member(67, 12), member(69, 0)].map(|member| timeline.number_of(member)),
        [None, None]
    );
    let faults = |change: &dyn Fn(&mut Timeline)| {
        let mut wrong = timeline.clone();
        change(&mut wrong);
        match wrong.check() {
            Err(Refusal::Problems(problems)) => problems,
            other => panic!("{other:?}"),
        }
    };
    let set = |rows: Vec<Member>| move |t: &mut Timeline| first_note(t).rows.clone_from(&rows);
    assert_eq!(
        faults(&set(vec![member(67, 11), member(67, 12)])),
        [Problem::Member(id(11), 1)]
    );
    assert_eq!(faults(&set(vec![member(65, 0)])), [Problem::Member(id(11), 0)]);
    let order = |t: &mut Timeline, order: Vec<u32>| t.rows.get_mut(&id(66)).expect("a row").order = order;
    assert_eq!(
        faults(&|t| order(t, vec![0, 3])),
        [Problem::Row(id(66), RowFault::Number(1))]
    );
    assert_eq!(
        faults(&|t| order(t, vec![])),
        [Problem::Row(id(66), RowFault::Empty), Problem::Member(id(11), 1)]
    );
    assert_eq!(
        faults(&|t| t.rows.get_mut(&id(65)).expect("a row").of = id(1)),
        [Problem::Row(id(65), RowFault::Unknown)]
    );
    let lost = faults(&|t| _ = t.rows.remove(&id(66)));
    assert_eq!(lost, [Problem::NoRow(id(68)), Problem::Member(id(11), 1)]);
    let below = |t: &mut Timeline| t.steps.get_mut(&id(64)).expect("lengths").values[1] = Value::Switch(true);
    assert_eq!(faults(&below), [Problem::Steps(id(64), RowFault::Number(1))]);
    let none = |t: &mut Timeline| t.steps.get_mut(&id(64)).expect("lengths").values.clear();
    assert_eq!(faults(&none)[0], Problem::Steps(id(64), RowFault::Empty));
}

#[test]
fn controllers_of_midi_have_numbers_from_0_to_1() {
    let pedal = ChannelControl {
        channel: 0,
        controller: ChannelController::Change(64),
    };
    let holder = Holder::Layer(id(10), pedal.clone());
    let point = |value: f64, handles: Option<[f64; 2]>| {
        let to = Value::Number(Real::ZERO);
        let way = handles.map_or(Way::Hold, |[first, second]| Way::Curve {
            handles: [
                Handle { at: 0.25, value: first },
                Handle {
                    at: 0.75,
                    value: second,
                },
            ],
            to,
        });
        let (value, pedal) = (Value::Number(real(value)), pedal.clone());
        move |timeline: &mut Timeline| {
            let layer = notes(timeline).layers.get_mut(&id(10)).expect("a layer");
            put(
                &mut layer.controls,
                pedal.clone(),
                Points(table([(beat(1), ControlPoint { value, way })])),
            );
        }
    };
    for (value, handles) in [(0.0, None), (1.0, Some([0.0, 1.0]))] {
        let mut timeline = timeline();
        point(value, handles)(&mut timeline);
        assert!(timeline.check().is_ok(), "{value}, {handles:?}");
    }
    let range = [Problem::Point(holder, r(1, 1), ControlFault::Range)];
    // A pedal as MIDI 1.0 counts it, and curves that may leave the range on their way.
    for (value, handles) in [
        (127.0, None),
        (-0.5, None),
        (1.0, Some([1.5, 0.0])),
        (0.0, Some([0.0, -0.1])),
    ] {
        assert_eq!(problems(point(value, handles)), range, "{value}, {handles:?}");
    }
    // A note may move by any number of semitones.
    let slides = |t: &mut Timeline| {
        let slide = Gesture::Seconds(held(Seconds::ZERO, -24.0));
        put(&mut first_note(t).controls, NoteController::Pitch, slide);
    };
    let mut timeline = timeline();
    slides(&mut timeline);
    assert!(timeline.check().is_ok());
}

#[test]
fn numbers_of_a_fixed_point_are_scaled_as_such() {
    use ChannelController::{Assignable, Bend, Change, Registered};
    for (controller, scaling) in [
        (Bend, Scaling::MinCenterMax),
        (Change(6), Scaling::MinCenterMax),
        (Registered(0, 0), Scaling::ZeroExtension),
        (Registered(61, 31), Scaling::ZeroExtension),
        (Registered(0, 32), Scaling::MinCenterMax),
        (Assignable(0, 0), Scaling::MinCenterMax),
    ] {
        assert_eq!(controller.scaling(), scaling, "{controller:?}");
    }
    for (controller, scaling) in [
        (NoteController::Pressure, Scaling::MinCenterMax),
        (NoteController::Registered(3), Scaling::ZeroExtension),
        (NoteController::Registered(7), Scaling::MinCenterMax),
        (NoteController::Assignable(3), Scaling::MinCenterMax),
    ] {
        assert_eq!(controller.scaling(), scaling, "{controller:?}");
    }
    // A pitch of MIDI 2.0 has seven bits before the point: the quarter tone above middle C.
    let quarter = NoteController::Registered(3).scaling().number::<32>(0x7900_0000);
    assert_eq!(real(128.0 * quarter), real(60.5));
}

#[test]
fn a_clip_stands_at_its_beat_or_at_its_second() {
    for (at, slow, fast) in [
        (Position::Beat(beat(4)), 4.0, 2.0),
        (Position::Second(Seconds(r(3, 1))), 3.0, 3.0),
    ] {
        let clip = clip(at);
        for (beats, second) in [(60.0, slow), (120.0, fast)] {
            let tempo = Clock::new(&Tempo {
                origin: Seconds::ZERO,
                points: vec![tempo(beats)],
            });
            let tempo = tempo.expect("a clock");
            // The anchor falls there, and all else as many seconds from it as it lies in the clip.
            for (own, after) in [(r(1, 2), 0.0), (Rational::ZERO, -0.5), (r(9, 1), 8.5)] {
                let got = clip.second_of(Seconds(own), &tempo).0;
                // As near as a tempo map promises, of these few seconds.
                let off = (got - DoubleDouble::from_f64(second + after)).hi.abs();
                assert!(
                    off <= 2.0_f64.powi(-87 + 3),
                    "{got:?} for {own:?} of a clip at {at:?}, {beats} beats a minute"
                );
            }
        }
        let takes = [0, 3, 4, 8].map(|second| clip.take_at(Seconds(r(second, 1))));
        assert_eq!(takes, [Some(id(32)); 4]);
    }
}

#[test]
fn a_timeline_that_is_right_gives_its_maps() {
    let timeline = timeline();
    let maps = timeline.check().expect("no problem");
    let clock = maps.clocks.get(&id(50)).expect("a clock");
    assert!(is_on(clock.second_of(beat(4)), 2.0));
    let metres = maps.metres.get(&id(51)).expect("a map");
    let place = metres.position_at(beat(9)).expect("a bar");
    assert_eq!((place.bar, place.note), (2, 1));
    let outputs: Vec<Option<Output>> = timeline.lanes.entries().iter().map(|(_, lane)| lane.output()).collect();
    let stereo = Layout::named("stereo").expect("memory");
    assert_eq!(
        outputs,
        [
            Some(Output::Notes),
            Some(Output::Control(HERTZ)),
            Some(Output::Audio(stereo)),
            None
        ]
    );
    // One without anything is right too.
    let empty = Timeline::default().check().expect("no problem");
    assert!(empty.clocks.is_empty() && empty.metres.is_empty());
}

/// The problems of the timeline after something has been done to it.
/// What is wrong with a lane, or with what it goes by, keeps none of the others from being heard. Nothing is heard at a time or
/// as high as nobody has told.
#[test]
fn what_is_wrong_keeps_nothing_else_from_being_heard() {
    let silent = |change: &dyn Fn(&mut Timeline)| {
        let mut timeline = timeline();
        change(&mut timeline);
        let heard = timeline.rest().expect("no number twice");
        assert_eq!(timeline.check().is_ok(), heard.aside.is_empty());
        let silent: Vec<u64> = heard.silent.iter().map(|id| id.get()).collect();
        (silent, heard.aside.len(), heard.maps.clocks.len())
    };
    assert_eq!(silent(&|_| ()), (vec![], 0, 1));
    // A note that ends before it begins, a point that is none of the lane's values, a clip that ends before it begins.
    let long = |t: &mut Timeline| first_note(t).length = beat(-1);
    assert_eq!(silent(&long), (vec![1], 1, 1));
    let point = |t: &mut Timeline| {
        let Content::Control(control) = &mut t.lanes.get_mut(&id(2)).expect("a lane").content else {
            panic!("a lane of a control")
        };
        let (value, way) = (Value::Switch(true), Way::Hold);
        put(&mut control.points.0, beat(9), ControlPoint { value, way });
    };
    assert_eq!(silent(&point), (vec![2], 1, 1));
    let clip = |t: &mut Timeline| only_clip(t).to = Seconds(r(-1, 1));
    assert_eq!(silent(&clip), (vec![3], 1, 1));
    // The order on the screen, the marks and what a note stands for in a row are heard nowhere, and a clip has values for a lane
    // that has gone, or is of a later version, without being heard otherwise.
    assert_eq!(silent(&|t| t.order.clear()), (vec![], 4, 1));
    let row = |t: &mut Timeline| {
        let statement = id(999);
        first_note(t).rows = vec![Member { statement, at: 0 }];
    };
    assert_eq!(silent(&row), (vec![], 1, 1));
    let gone = |t: &mut Timeline| {
        put(&mut only_clip(t).controls, id(998), Points::default());
    };
    assert_eq!(silent(&gone), (vec![], 1, 1));
    // The lanes that go by a tempo which is not there, or makes no map: all that have something at a beat. Marks have none that is
    // heard.
    let lost = |t: &mut Timeline| put(&mut t.goes_by, Role::Tempo, id(997));
    let (lanes, problems, clocks) = silent(&lost);
    assert_eq!((lanes, problems, clocks), (vec![1, 2, 3], 1, 1));
    let still = |t: &mut Timeline| {
        let stopped = Tempo {
            origin: Seconds::ZERO,
            points: vec![tempo(0.0)],
        };
        own(t, Role::Tempo, 53, GuideContent::Tempo(stopped));
    };
    assert_eq!(silent(&still), (vec![1], 1, 1));
    // One that goes by none has no need of any.
    let by_none = |t: &mut Timeline| {
        lost(t);
        put(&mut t.lanes.get_mut(&id(2)).expect("a lane").goes_by, Role::Tempo, None);
    };
    assert_eq!(silent(&by_none), (vec![1, 3], 1, 1));
}

/// A number tells how high a note is, whatever becomes of the tuning, and a name does not.
#[test]
fn a_name_is_not_heard_without_its_tuning() {
    for (pitch, is_heard) in [(height(60.5), true), (Pitch::natural(Letter::C, 4), false)] {
        let mut timeline = timeline();
        put(&mut timeline.goes_by, Role::Tuning, id(997));
        for (_, layer) in notes(&mut timeline).layers.entries_mut() {
            for (_, note) in layer.notes.entries_mut() {
                note.pitch = Some(pitch.clone());
            }
        }
        let heard = timeline.rest().expect("no number twice");
        assert_eq!(heard.silent, if is_heard { vec![] } else { vec![id(1)] }, "{pitch:?}");
        let (lane, note) = (lane(&timeline), first_note(&mut timeline.clone()).clone());
        assert_eq!(timeline.height(lane, &note).is_some(), is_heard, "{pitch:?}");
        assert!(timeline.tuning(lane, beat(0)).is_none());
        // It is still written.
        assert!(timeline.spelling(lane, &note).is_some());
    }
    // A number that comes twice tells of nothing any more.
    let mut timeline = timeline();
    let marks = Content::Marks(table([(
        id(1),
        Mark {
            at: beat(0),
            length: beat(1),
            sort: name("a"),
            says: Constant::Thing(id(1)),
        },
    )]));
    timeline.lanes.get_mut(&id(4)).expect("a lane").content = marks;
    assert_eq!(timeline.rest().err(), timeline.check().err());
    assert!(timeline.rest().is_err());
}

fn problems(change: impl FnOnce(&mut Timeline)) -> Vec<Problem> {
    let mut timeline = timeline();
    change(&mut timeline);
    match timeline.check() {
        Err(Refusal::Problems(problems)) => problems,
        other => panic!("{other:?}"),
    }
}

/// What a guide holds.
fn content(timeline: &mut Timeline, number: u64) -> &mut GuideContent {
    &mut timeline.guides.get_mut(&id(number)).expect("a guide").content
}

#[test]
fn problems_of_the_whole_are_told() {
    assert_eq!(problems(|t| t.order.push(id(1))), [Problem::Order(id(1))]);
    assert_eq!(problems(|t| t.order.push(id(9))), [Problem::Order(id(9))]);
    assert_eq!(
        problems(|t| t.order.truncate(2)),
        [Problem::Order(id(2)), Problem::Order(id(4))]
    );
    // A note with the number of a clip, a take with that of a lane, and a mark with that of a guide.
    let twice = problems(|t| {
        put(
            &mut notes(t).layers.get_mut(&id(20)).expect("a layer").notes,
            id(30),
            note(0, 1, 60),
        );
        put(&mut only_clip(t).takes, id(1), take(0));
        put(&mut only_clip(t).takes, id(30), take(0));
        let Content::Marks(marks) = &mut t.lanes.get_mut(&id(4)).expect("a lane").content else {
            panic!("marks");
        };
        let mark = marks.remove(&id(40)).expect("a mark");
        put(marks, id(52), mark);
    });
    assert_eq!(twice, [1, 30, 52].map(|number| Problem::Number(id(number))));
    let late = |length: Beats| {
        problems(move |t| match &mut t.lanes.get_mut(&id(4)).expect("a lane").content {
            Content::Marks(marks) => marks.get_mut(&id(40)).expect("a mark").length = length,
            other => panic!("{other:?}"),
        })
    };
    assert_eq!(late(beat(-1)), [Problem::Mark(id(40))]);
    assert_eq!(late(beat(i64::MAX)), [Problem::Mark(id(40))]);
}

#[test]
fn problems_of_guides_are_told() {
    let none = |t: &mut Timeline| {
        let origin = Seconds::ZERO;
        let points = Vec::new();
        *content(t, 50) = GuideContent::Tempo(Tempo { origin, points });
    };
    assert_eq!(problems(none), [Problem::Map(id(50), MapError::Empty)]);
    let twice = |t: &mut Timeline| {
        let GuideContent::Metres(points) = content(t, 51) else {
            panic!("metres");
        };
        points.push(points[0].clone());
    };
    assert_eq!(problems(twice), [Problem::Map(id(51), MapError::Order(1))]);
    // The tempo as a key, a lane by a metre that there is not, and by the key for its chords, which is right.
    assert_eq!(
        problems(|t| put(&mut t.goes_by, Role::Key, id(50))),
        [Problem::Role(None, Role::Key)]
    );
    let lane = |role: Role, guide: u64| {
        move |t: &mut Timeline| {
            put(
                &mut t.lanes.get_mut(&id(2)).expect("a lane").goes_by,
                role,
                Some(id(guide)),
            );
        }
    };
    assert_eq!(
        problems(lane(Role::Metre, 59)),
        [Problem::Role(Some(id(2)), Role::Metre)]
    );
    let mut right = timeline();
    lane(Role::Chord, 52)(&mut right);
    lane(Role::of(name("jins")), 52)(&mut right);
    assert!(right.check().is_ok());
    // A role has one of MUTOS's own names only where it is that.
    let key = Role::Other(name("key"));
    assert_eq!((Role::of(name("key")), key.name()), (Role::Key, Role::Key.name()));
    let by_none = |t: &mut Timeline| {
        let role = Role::Other(name("key"));
        put(&mut t.lanes.get_mut(&id(2)).expect("a lane").goes_by, role, None);
    };
    for found in [problems(lane(key.clone(), 52)), problems(by_none)] {
        assert_eq!(found, [Problem::Role(Some(id(2)), key.clone())]);
    }
    // Keys by a scale that there is not, and with a root that is infinitely high.
    assert_eq!(
        problems(|t| _ = t.scales.remove(&id(61))),
        [Problem::NoScale(id(52), beat(4))]
    );
    let high = |change: fn(&mut Rooted)| {
        problems(move |t| {
            let GuideContent::Harmony(keys) = content(t, 52) else {
                panic!("keys");
            };
            change(keys.get_mut(&beat(4)).and_then(Option::as_mut).expect("a key"));
        })
    };
    assert_eq!(
        high(|key| key.root = height(f64::INFINITY)),
        [Problem::Root(id(52), beat(4))]
    );
    assert_eq!(
        high(|key| key.bass = Some(height(f64::NEG_INFINITY))),
        [Problem::Root(id(52), beat(4))]
    );
    // A scale without a note, and one that repeats after nothing.
    let fault = |change: fn(&mut Scale)| problems(move |t| change(t.scales.get_mut(&id(61)).expect("a scale")));
    assert_eq!(
        fault(|scale| scale.up.clear()),
        [Problem::Scale(id(61), ScaleFault::Empty)]
    );
    assert_eq!(
        fault(|scale| scale.period = Some(Real::ZERO)),
        [Problem::Scale(id(61), ScaleFault::Period)]
    );
    let tuned = |scale, hertz: f64| {
        let reference = Reference {
            hertz: real(hertz),
            ..Reference::a(440.0).expect("a frequency")
        };
        let root = Spelling::C;
        let tuned = Tuned {
            scale: id(scale),
            root,
            reference,
        };
        problems(move |t| {
            own(
                t,
                Role::Tuning,
                53,
                GuideContent::Tuning(table([(beat(1), Some(tuned))])),
            );
        })
    };
    assert_eq!(tuned(69, 440.0), [Problem::NoScale(id(53), beat(1))]);
    assert_eq!(tuned(60, 0.0), [Problem::Root(id(53), beat(1))]);
    let signs = |t: &mut Timeline| {
        let mut signs = Signs::of_tradition("persian").expect("a tradition");
        signs.0[1].raises = real(f64::INFINITY);
        own(t, Role::Signs, 53, GuideContent::Signs(signs));
    };
    assert_eq!(problems(signs), [Problem::Sign(id(53), 1)]);
}

#[test]
fn problems_of_notes_are_told() {
    let fault = |change: fn(&mut Note)| problems(|t| change(first_note(t)));
    let told = |fault| [Problem::Note(id(11), fault)];
    assert_eq!(fault(|note| note.pitch = None), told(NoteFault::Nothing));
    assert_eq!(
        fault(|note| note.pitch = Some(height(f64::INFINITY))),
        told(NoteFault::Pitch)
    );
    // A velocity as MIDI 1.0 counts it.
    assert_eq!(fault(|note| note.velocity = real(100.0)), told(NoteFault::Velocity));
    assert_eq!(fault(|note| note.release = real(-0.125)), told(NoteFault::Velocity));
    assert_eq!(fault(|note| note.length = beat(-1)), told(NoteFault::Length));
    let beyond = |note: &mut Note| {
        note.at = beat(i64::MAX);
        note.length = beat(i64::MAX);
    };
    assert_eq!(fault(beyond), told(NoteFault::Length));
    for (late, length) in [
        (Span::Beats(beat(0)), Some(Span::Beats(beat(-1)))),
        (Span::Beats(beat(0)), Some(Span::Seconds(Seconds(r(-1, 9))))),
        (Span::Beats(beat(i64::MAX)), None),
        (Span::Seconds(Seconds::ZERO), Some(Span::Beats(beat(i64::MAX)))),
    ] {
        let played = problems(|t| {
            let note = first_note(t);
            (note.at, note.played) = (beat(1), Some(Played { late, length }));
        });
        assert_eq!(played, told(NoteFault::Played), "{late:?}, {length:?}");
    }
    // Notes at the ends of the velocities, beyond the keyboard and on any channel are right, and so is a key by itself.
    let mut any = timeline();
    let note = first_note(&mut any);
    (note.velocity, note.release, note.pitch) = (Real::ZERO, real(1.0), Some(height(-1.0e6)));
    (note.channel, note.key) = (u32::MAX, Some(Pad::Number(3)));
    assert!(any.check().is_ok());
    first_note(&mut any).pitch = None;
    assert!(any.check().is_ok());
    let holder = |controller| Holder::Note(id(11), controller);
    let silent = |note: &mut Note| {
        let points = Gesture::Beats(held(beat(1), f64::INFINITY));
        put(&mut note.controls, NoteController::Pitch, points);
    };
    assert_eq!(
        fault(silent),
        [Problem::Point(
            holder(NoteController::Pitch),
            r(1, 1),
            ControlFault::Value
        )]
    );
    // A parameter of an instrument has the values of its own space, over seconds here.
    let cutoff = || NoteController::Named(name("cutoff"), HERTZ);
    let points = |value| {
        move |t: &mut Timeline| {
            put(
                &mut first_note(t).controls,
                cutoff(),
                Gesture::Seconds(held(Seconds(r(1, 3)), value)),
            );
        }
    };
    let mut right = timeline();
    points(880.0)(&mut right);
    assert!(right.check().is_ok());
    assert_eq!(
        problems(points(-880.0)),
        [Problem::Point(holder(cutoff()), r(1, 3), ControlFault::Value)]
    );
    assert_eq!(
        problems(|t| put(&mut notes(t).chosen, beat(8), id(2))),
        [Problem::NoLayer(id(1), beat(8))]
    );
    for (channel, controller, right) in [
        (0, ChannelController::Change(128), false),
        (0, ChannelController::Registered(128, 0), false),
        (0, ChannelController::Assignable(0, 128), false),
        (99, ChannelController::Bend, true),
        (0, ChannelController::Pitch, true),
        (
            0,
            ChannelController::Named(name("breath"), Space::Linear(Unit::One)),
            true,
        ),
    ] {
        let control = ChannelControl { channel, controller };
        let mut timeline = timeline();
        let layer = notes(&mut timeline).layers.get_mut(&id(20)).expect("a layer");
        put(&mut layer.controls, control.clone(), held(beat(0), 0.5));
        let expected = Refusal::Problems(vec![Problem::Controller(id(20), control)]);
        assert_eq!(timeline.check().err(), (!right).then_some(expected));
    }
}

#[test]
fn problems_of_clips_are_told() {
    let fault = |change: fn(&mut Clip)| problems(|t| change(only_clip(t)));
    let told = |fault| [Problem::Clip(id(30), fault)];
    assert_eq!(fault(|clip| clip.to = Seconds(r(-1, 9))), told(ClipFault::Length));
    let loud = |clip: &mut Clip| clip.level = Real::new(f64::INFINITY).expect("a number");
    assert_eq!(fault(loud), told(ClipFault::Level));
    let louder = |clip: &mut Clip| clip.levels = held(Seconds(r(1, 2)), f64::INFINITY);
    assert_eq!(
        fault(louder),
        [Problem::Point(Holder::Level(id(30)), r(1, 2), ControlFault::Value)]
    );
    assert_eq!(
        fault(|clip| clip.fade_in.length = Seconds(r(-1, 9))),
        told(ClipFault::Fade)
    );
    assert_eq!(
        fault(|clip| clip.fade_out.length = Seconds(r(-1, 9))),
        told(ClipFault::Fade)
    );
    let short = |clip: &mut Clip| clip.takes.get_mut(&id(31)).expect("a take").length = Seconds(r(-1, 1));
    assert_eq!(fault(short), [Problem::Take(id(31), TakeFault::Length)]);
    let mono = |clip: &mut Clip| clip.takes.get_mut(&id(32)).expect("a take").channels.truncate(1);
    assert_eq!(fault(mono), [Problem::Take(id(32), TakeFault::Channels)]);
    let gone = |clip: &mut Clip| _ = clip.takes.remove(&id(32));
    assert_eq!(fault(gone), [Problem::Choice(id(30), Seconds(r(4, 1)))]);
    // Values for a lane of notes, and one that is none of the lane's frequencies.
    let to_notes = |clip: &mut Clip| put(&mut clip.controls, id(1), held(Seconds::ZERO, 1.0));
    let clip = id(30);
    assert_eq!(fault(to_notes), [Problem::NoControl { clip, lane: id(1) }]);
    let below = |clip: &mut Clip| put(&mut clip.controls, id(2), held(Seconds::ZERO, -1.0));
    let holder = Holder::Clip { clip, lane: id(2) };
    assert_eq!(
        fault(below),
        [Problem::Point(holder, Rational::ZERO, ControlFault::Value)]
    );
}
