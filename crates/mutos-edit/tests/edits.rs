// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What users do with a project, step by step.

use std::collections::TryReserveError;

use mutos_edit::{Changes, Edit, Entry, Extent, History, Limits, Problem, Project, Refused, Scope, Step, Work};
use mutos_graph::{
    Constant, Constants, Definition, Digest, Domain, Id, Interface, Kind, Kinds, Layout, Name, Network, Node,
    Parameter, Real, Setting, Sink, Slot, Source, Space, Table, Value, What,
};
use mutos_timeline::{
    Audio, Beats, Clip, Content, Control, ControlPoint, Degree, Fade, Guide, GuideContent, Interval, Lane, Layer, Mark,
    Medium, Note, NoteFault, Notes, Pitch, Points, Position, Reference, Role, Scale, Seconds, Sound, Spelling, Take,
    Tuned, Way,
};

/// No kinds of nodes but lanes.
struct NoKinds;

impl Kinds for NoKinds {
    fn interface(&self, _: Id, _: &Node, _: Constants<'_>) -> Result<Option<Interface>, TryReserveError> {
        Ok(None)
    }
}

fn id(number: u64) -> Id {
    Id::new(number).expect("a number")
}

fn real(x: f64) -> Real {
    Real::new(x).expect("a number")
}

fn beats(whole: i32) -> Beats {
    Beats(whole.into())
}

fn note(at: i32, semitones: f64) -> Note {
    let (semitones, spelling) = (real(semitones), None);
    Note {
        at: beats(at),
        length: beats(1),
        played: None,
        pitch: Some(Pitch::Height { semitones, spelling }),
        key: None,
        channel: 0,
        velocity: real(0.5),
        release: real(0.0),
        controls: Table::default(),
        marks: Table::default(),
        rows: vec![],
    }
}

fn level(x: f64) -> ControlPoint {
    let (value, way) = (Value::Number(real(x)), Way::Hold);
    ControlPoint { value, way }
}

fn step(name: &str, edits: Vec<Edit>, movement: Option<u64>) -> Step {
    let name = name.to_owned();
    Step { name, edits, movement }
}

/// The step that brings a lane, with its node and as the last one of the order.
fn new_lane(number: u64, content: Content, order: &[u64]) -> Step {
    let lane = Lane {
        name: String::new(),
        icon: None,
        goes_by: Table::default(),
        content,
    };
    let node = Node {
        kind: Kind::Lane,
        rows: vec![],
        settings: Table::default(),
    };
    let edits = vec![
        Edit::Nodes(None, Changes::one(id(number), Some(node))),
        Edit::Lanes(Changes::one(id(number), Some(lane))),
        Edit::Order(order.iter().map(|number| id(*number)).collect()),
    ];
    step("new lane", edits, None)
}

/// A lane of notes, 1, with a layer, 2, and a lane of levels, 3.
fn begun() -> (Project, History) {
    let (mut project, mut history) = (Project::default(), History::default());
    let layers = Table::of(vec![(id(2), Layer::default())]).expect("a layer");
    let notes = Content::Notes(Notes {
        layers,
        chosen: Table::default(),
    });
    let levels = Content::Control(Control {
        space: Space::Decibels,
        points: Points::default(),
    });
    for step in [new_lane(1, notes, &[1]), new_lane(3, levels, &[1, 3])] {
        history.make(&mut project, step, &NoKinds).expect("a lane");
    }
    assert_eq!(project.next, id(4));
    (project, history)
}

fn put(at: i32, x: Option<f64>, movement: Option<u64>) -> Step {
    let change = Changes::one(beats(at), x.map(level));
    step("level", vec![Edit::Points(id(3), change)], movement)
}

fn levels(project: &Project) -> Vec<(i64, f64)> {
    let Some(Content::Control(control)) = project.timeline.lanes.get(&id(3)).map(|lane| &lane.content) else {
        panic!("a lane of levels");
    };
    let points = control.points.0.entries().iter();
    let points = points.map(|(at, point)| match point.value {
        Value::Number(level) => (at.0.numerator(), level.get()),
        _ => panic!("a level"),
    });
    points.collect()
}

#[test]
fn a_movement_is_undone_as_one_step() {
    let (mut project, mut history) = begun();
    let mut make = |history: &mut History, step| history.make(&mut project, step, &NoKinds).map(|_| ());
    make(&mut history, put(0, Some(-6.0), None)).expect("a point");
    // A knob goes from −6 to −3, and then another point comes into the same movement.
    for x in [-5.0, -4.0, -3.0] {
        make(&mut history, put(0, Some(x), Some(1))).expect("a level");
    }
    make(&mut history, put(4, Some(0.0), Some(1))).expect("a point");
    // Another movement is a step of its own, though it changes the same.
    make(&mut history, put(0, Some(-1.0), Some(2))).expect("a level");
    assert_eq!(levels(&project), [(0, -1.0), (4, 0.0)]);
    let mut seen = Vec::new();
    while history.next_to_undo() == Some("level") {
        history.undo(&mut project).expect("a step");
        seen.push(levels(&project));
    }
    assert_eq!(seen, [vec![(0, -3.0), (4, 0.0)], vec![(0, -6.0)], vec![]]);
    while history.next_to_redo().is_some() {
        history.redo(&mut project).expect("a step");
        seen.push(levels(&project));
    }
    assert_eq!(
        seen[3..],
        [vec![(0, -6.0)], vec![(0, -3.0), (4, 0.0)], vec![(0, -1.0), (4, 0.0)]]
    );
}

#[test]
fn a_step_that_would_leave_something_wrong_changes_nothing() {
    let (mut project, mut history) = begun();
    history
        .make(&mut project, put(0, Some(-6.0), None), &NoKinds)
        .expect("a point");
    history.undo(&mut project).expect("a step");
    let next = project.next;
    // The second edit of the step is wrong: no number is a level that is not one.
    let edits = vec![
        Edit::Notes(id(1), id(2), Changes::one(id(4), Some(note(0, 60.0)))),
        Edit::Points(id(3), Changes::one(beats(0), Some(level(f64::INFINITY)))),
    ];
    let refused = history.make(&mut project, step("both", edits, None), &NoKinds);
    assert!(matches!(&refused, Err(Refused::Problems(problems)) if matches!(problems[..], [Problem::Timeline(_)])));
    assert_eq!((project.next, levels(&project)), (next, vec![]));
    // What had been undone can still be made again.
    assert_eq!(history.next_to_redo(), Some("level"));
    // A lane without its node, an edge that leads to nothing, a number that has been given, and what is not there.
    let without = Edit::Nodes(None, Changes::one(id(1), None));
    let slot = |name| Slot::from(Name::new(name).expect("a name"));
    let (sink, source) = (Sink::Node(id(9), slot("in")), Source::Node(id(1), slot("out")));
    let nowhere = mutos_graph::Problem {
        within: None,
        what: What::NoSink(sink.clone()),
    };
    for (edit, expected) in [
        (
            Edit::Edges(None, Changes::one(sink, Some(source))),
            Refused::Problems(vec![Problem::Graph(nowhere)]),
        ),
        (without, Refused::Problems(vec![Problem::Lane(id(1))])),
        (
            Edit::Notes(id(1), id(2), Changes::one(id(3), Some(note(0, 60.0)))),
            Refused::Number(id(3)),
        ),
        (
            Edit::Notes(id(1), id(7), Changes::one(id(4), None)),
            Refused::Nothing(id(7)),
        ),
        (
            Edit::Notes(id(3), id(2), Changes::one(id(4), None)),
            Refused::Sort(id(3)),
        ),
    ] {
        assert_eq!(project.apply(&mut [edit], &NoKinds), Err(expected));
    }
}

#[test]
fn a_number_is_not_given_again() {
    let (mut project, mut history) = begun();
    let new = |number| {
        step(
            "note",
            vec![Edit::Notes(id(1), id(2), Changes::one(id(number), Some(note(0, 60.0))))],
            None,
        )
    };
    history.make(&mut project, new(4), &NoKinds).expect("a note");
    history.undo(&mut project).expect("a step");
    assert_eq!(project.next, id(5));
    assert_eq!(
        history.make(&mut project, new(4), &NoKinds),
        Err(Refused::Number(id(4)))
    );
    history.make(&mut project, new(5), &NoKinds).expect("a note");
    // A note that goes to another place keeps its number.
    let layer = Edit::Layers(id(1), Changes::one(id(6), Some(Layer::default())));
    let goes = Edit::Notes(id(1), id(2), Changes::one(id(5), None));
    let comes = Edit::Notes(id(1), id(6), Changes::one(id(5), Some(note(0, 60.0))));
    history
        .make(&mut project, step("move", vec![layer, goes, comes], None), &NoKinds)
        .expect("a move");
}

#[test]
fn a_step_tells_what_it_concerns() {
    let (mut project, mut history) = begun();
    let of = |from, to: Option<i32>| {
        let beats = Some((from, to.map(beats)));
        Some(Extent { beats, seconds: None })
    };
    let parts = |scope: Scope| match scope {
        Scope::These(parts) => parts,
        Scope::All => panic!("no memory"),
    };
    let lanes = |scope| parts(scope).lanes.entries().to_vec();
    for (at, expected) in [
        (8, of(Beats::LEAST, None)),
        (2, of(Beats::LEAST, Some(8))),
        (4, of(beats(2), Some(8))),
    ] {
        let scope = history
            .make(&mut project, put(at, Some(0.0), None), &NoKinds)
            .expect("a point");
        assert!(parts(scope.clone()).nodes.is_empty());
        assert_eq!(lanes(scope), [(id(3), expected)], "a point at {at}");
    }
    // A note that moves is heard no more where it was, and is heard where it comes.
    let at = |at| {
        step(
            "note",
            vec![Edit::Notes(id(1), id(2), Changes::one(id(4), Some(note(at, 60.0))))],
            None,
        )
    };
    let scope = history.make(&mut project, at(2), &NoKinds).expect("a note");
    assert_eq!(lanes(scope), [(id(1), of(beats(2), Some(3)))]);
    let scope = history.make(&mut project, at(7), &NoKinds).expect("a note");
    assert_eq!(lanes(scope), [(id(1), of(beats(2), Some(8)))]);
    let scope = history.undo(&mut project).expect("a step");
    assert_eq!(lanes(scope), [(id(1), of(beats(2), Some(8)))]);
}

#[test]
fn the_history_holds_as_many_steps_as_it_may() {
    let (mut project, mut history) = begun();
    history.limits = Limits { steps: Some(2) };
    for at in 0..5 {
        history
            .make(&mut project, put(at, Some(0.0), None), &NoKinds)
            .expect("a point");
    }
    let mut count = 0;
    while history.undo(&mut project).is_some() {
        count += 1;
    }
    assert_eq!((count, levels(&project).len()), (2, 3));
}

/// A clip with one take, which has a number.
fn clip(take: u64) -> Clip {
    let length = Seconds(8.into());
    let (medium, channels) = (Digest([7; 64]), vec![0]);
    let (from, at) = (Seconds::ZERO, Seconds::ZERO);
    let take = (
        id(take),
        Take {
            medium,
            channels,
            from,
            at,
            length,
        },
    );
    Clip {
        at: Position::Second(at),
        anchor: at,
        from: at,
        to: length,
        takes: Table::of(vec![take]).expect("a take"),
        chosen: Table::default(),
        level: real(0.0),
        levels: Points::default(),
        fade_in: Fade::NONE,
        fade_out: Fade::NONE,
        controls: Table::default(),
    }
}

#[test]
fn every_number_is_given_once() {
    let (mut project, mut history) = begun();
    let layout = Layout::named("mono").expect("memory").expect("a layout");
    let clips = Table::default();
    let audio = new_lane(4, Content::Audio(Audio { layout, clips }), &[1, 3, 4]);
    history.make(&mut project, audio, &NoKinds).expect("a lane");
    let notes = |layer, number| Edit::Notes(id(1), id(layer), Changes::one(id(number), Some(note(0, 60.0))));
    let layer = |number, note_of: u64| {
        let notes = Table::of(vec![(id(note_of), note(0, 60.0))]).expect("a note");
        let layer = Layer {
            notes,
            controls: Table::default(),
        };
        Edit::Layers(id(1), Changes::one(id(number), Some(layer)))
    };
    let clips = |number, take| Edit::Clips(id(4), Changes::one(id(number), Some(clip(take))));
    let node = |number, kind| {
        let (rows, settings) = (vec![], Table::default());
        Edit::Nodes(None, Changes::one(id(number), Some(Node { kind, rows, settings })))
    };
    let known = |kind| Kind::BuiltIn(Name::new(kind).expect("a name"));
    for (edits, number) in [
        // Two notes of a step, in two layers.
        (vec![layer(5, 6), notes(2, 7), notes(5, 7)], 7),
        // What lies in something that comes has numbers too, and one of these may have been given before.
        (vec![layer(5, 3)], 3),
        (vec![clips(5, 2)], 2),
        (vec![layer(5, 5)], 5),
        // Of a node and something of the timeline, only a lane has the same one.
        (vec![node(5, known("mixer")), notes(2, 5)], 5),
        (vec![node(5, Kind::Lane), notes(2, 5)], 5),
    ] {
        let refused = history.make(&mut project, step("wrong", edits, None), &NoKinds);
        assert_eq!(refused, Err(Refused::Number(id(number))));
        assert_eq!(project.next, id(5));
    }
    // The next number comes behind all that a step brings.
    for (edit, next) in [(layer(5, 9), 10), (clips(10, 12), 13)] {
        history
            .make(&mut project, step("right", vec![edit], None), &NoKinds)
            .expect("new numbers");
        assert_eq!(project.next, id(next));
    }
    // The node of a lane that is not there.
    let refused = history.make(&mut project, step("node", vec![node(13, Kind::Lane)], None), &NoKinds);
    assert_eq!(refused, Err(Refused::Problems(vec![Problem::Lane(id(13))])));
}

#[test]
fn a_tuning_changes_with_its_scale() {
    let (mut project, mut history) = begun();
    let scale = |third| Scale {
        up: [(0, 0.0), (2, third)]
            .map(|(letters, height)| Degree {
                height: real(height),
                written: Interval::new(letters, 0.0),
                name: None,
            })
            .to_vec(),
        period: Real::new(12.0),
        ..Scale::default()
    };
    let scales = |number, third| Edit::Scales(Changes::one(id(number), Some(scale(third))));
    let tuned = Tuned {
        scale: id(4),
        root: Spelling::C,
        reference: Reference::a(440.0).expect("a height"),
    };
    let content = GuideContent::Tuning(Table::of(vec![(beats(0), Some(tuned))]).expect("a tuning"));
    let guide = Guide {
        name: String::new(),
        content,
    };
    let edits = vec![
        scales(4, 4.0),
        scales(5, 4.0),
        Edit::Guides(Changes::one(id(6), Some(guide))),
        Edit::GoesBy(Changes::one(Role::Tuning, Some(id(6)))),
    ];
    history
        .make(&mut project, step("tuning", edits, None), &NoKinds)
        .expect("a tuning");
    let mut concerns = |number, third| {
        let step = step("third", vec![scales(number, third)], None);
        match history.make(&mut project, step, &NoKinds).expect("a scale") {
            Scope::These(parts) => parts.lanes.entries().to_vec(),
            Scope::All => panic!("no memory"),
        }
    };
    // All lanes go by the tuning, and not by the other scale.
    assert_eq!(concerns(4, 3.86), [(id(1), None), (id(3), None)]);
    assert_eq!(concerns(5, 3.86), []);
}

#[test]
fn what_is_wrong_already_is_put_right_one_by_one() {
    let (mut project, mut history) = begun();
    // Someone has written two notes by hand that end before they begin, with numbers of their own, and a node with the number of
    // one of them.
    let short = |at| {
        let mut note = note(at, 60.0);
        note.length = beats(-1);
        note
    };
    let Some(Content::Notes(notes)) = project.timeline.lanes.get_mut(&id(1)).map(|lane| &mut lane.content) else {
        panic!("a lane of notes");
    };
    let layer = notes.layers.get_mut(&id(2)).expect("a layer");
    for (number, note) in [(20, short(0)), (30, short(1))] {
        layer.notes.insert(id(number), note).expect("memory");
    }
    let mixer = Node {
        kind: Kind::BuiltIn(Name::new("mixer").expect("a name")),
        rows: vec![],
        settings: Table::default(),
    };
    project.graph.network.nodes.insert(id(30), mixer).expect("memory");
    project.pass_numbers().expect("numbers");
    assert_eq!(project.next, id(31));
    let wrong = |project: &Project| match project.check(&NoKinds) {
        Ok(()) => vec![],
        Err(Refused::Problems(problems)) => problems,
        Err(refused) => panic!("{refused}"),
    };
    let of_note = |number| Problem::Timeline(mutos_timeline::Problem::Note(id(number), NoteFault::Length));
    assert_eq!(wrong(&project), [of_note(20), of_note(30), Problem::Number(id(30))]);
    let mut put = |history: &mut History, number, new: Option<Note>| {
        let edits = vec![Edit::Notes(id(1), id(2), Changes::one(id(number), new))];
        let done = history.make(&mut project, step("note", edits, None), &NoKinds);
        (done.map(|_| ()), wrong(&project))
    };
    // One of them is put right, and the others still are wrong. So may be what comes, as long as anything is.
    let left = vec![of_note(30), Problem::Number(id(30))];
    assert_eq!(put(&mut history, 20, Some(note(0, 60.0))), (Ok(()), left));
    let left = vec![of_note(20), of_note(30), Problem::Number(id(30))];
    assert_eq!(put(&mut history, 20, Some(short(0))), (Ok(()), left));
    assert_eq!(put(&mut history, 30, None), (Ok(()), vec![of_note(20)]));
    assert_eq!(put(&mut history, 20, Some(note(0, 61.0))), (Ok(()), vec![]));
    // From here on all is right, and stays so.
    let refused = Err(Refused::Problems(vec![of_note(20)]));
    assert_eq!(put(&mut history, 20, Some(short(0))), (refused, vec![]));
}

#[test]
fn the_last_of_all_numbers_has_none_behind_it() {
    let (mut project, _) = begun();
    let layers = [(u64::MAX - 1, Ok(())), (u64::MAX, Err(Refused::Number(id(u64::MAX))))];
    for (number, expected) in layers {
        let Some(Content::Notes(notes)) = project.timeline.lanes.get_mut(&id(1)).map(|lane| &mut lane.content) else {
            panic!("a lane of notes");
        };
        notes.layers.insert(id(number), Layer::default()).expect("memory");
        assert_eq!(project.pass_numbers(), expected);
        assert_eq!(project.next, id(u64::MAX));
    }
}

#[test]
fn a_number_comes_back_as_often_as_it_went() {
    let (mut project, _) = begun();
    let layer = |number| Edit::Layers(id(1), Changes::one(id(number), Some(Layer::default())));
    let put = |layer, new: Option<Note>| Edit::Notes(id(1), id(layer), Changes::one(id(5), new));
    let one = || Some(note(0, 60.0));
    let mut begin = [layer(4), put(2, one())];
    project.apply(&mut begin, &NoKinds).expect("a layer and a note");
    // A note that goes once does not come back twice.
    let mut twice = [put(2, None), put(2, one()), put(4, one())];
    assert_eq!(project.apply(&mut twice, &NoKinds), Err(Refused::Number(id(5))));
    // Someone has written it into both layers by hand. Both go and come back in one step, and no third one comes.
    let Some(Content::Notes(notes)) = project.timeline.lanes.get_mut(&id(1)).map(|lane| &mut lane.content) else {
        panic!("a lane of notes");
    };
    let layer = notes.layers.get_mut(&id(4)).expect("a layer");
    layer.notes.insert(id(5), note(1, 62.0)).expect("memory");
    let mut both = [put(2, None), put(4, None), put(4, one()), put(2, one())];
    project.apply(&mut both, &NoKinds).expect("both notes");
    let mut more = [put(2, None), put(4, one()), put(2, one())];
    project
        .apply(&mut more, &NoKinds)
        .expect("the same number in the same places");
    let third = Layer {
        notes: Table::of(vec![(id(5), note(2, 64.0))]).expect("a note"),
        controls: Table::default(),
    };
    let mut third = [Edit::Layers(id(1), Changes::one(id(6), Some(third)))];
    assert_eq!(project.apply(&mut third, &NoKinds), Err(Refused::Number(id(5))));
}

#[test]
fn each_fault_is_told_once_and_marks_have_theirs() {
    let (mut project, mut history) = begun();
    let lane = Lane {
        name: String::new(),
        icon: None,
        goes_by: Table::default(),
        content: Content::Marks(Table::default()),
    };
    let edits = vec![
        Edit::Lanes(Changes::one(id(4), Some(lane))),
        Edit::Order(vec![id(1), id(3), id(4)]),
    ];
    history
        .make(&mut project, step("marks", edits, None), &NoKinds)
        .expect("a lane of marks");
    let mark = |length| Mark {
        at: beats(0),
        length: beats(length),
        sort: Name::new("section").expect("a name"),
        says: Constant::Value(Value::Whole(1)),
    };
    let put = |length| Edit::Marks(id(4), Changes::one(id(5), Some(mark(length))));
    let wrong = Problem::Timeline(mutos_timeline::Problem::Mark(id(5)));
    assert_eq!(
        project.apply(&mut [put(-1)], &NoKinds),
        Err(Refused::Problems(vec![wrong]))
    );
    project.apply(&mut [put(1)], &NoKinds).expect("a mark");
    // A node of the lane, which is not heard: both the lane and the node are looked at.
    let node = Node {
        kind: Kind::Lane,
        rows: vec![],
        settings: Table::default(),
    };
    project.graph.network.nodes.insert(id(4), node).expect("memory");
    let Err(Refused::Problems(problems)) = project.check(&NoKinds) else {
        panic!("a node whose lane is not heard");
    };
    assert_eq!(
        problems
            .iter()
            .filter(|problem| **problem == Problem::Lane(id(4)))
            .count(),
        1
    );
}

fn name(text: &str) -> Name {
    Name::new(text).expect("a name")
}

fn a_node(kind: &str, rows: &[u64]) -> Node {
    Node {
        kind: Kind::BuiltIn(name(kind)),
        rows: rows.iter().map(|row| id(*row)).collect(),
        settings: Table::default(),
    }
}

/// A definition with one node in it.
fn a_definition(number: u64, node: Node) -> Definition {
    Definition {
        network: Network {
            nodes: Table::of(vec![(id(number), node)]).expect("a node"),
            edges: Table::default(),
        },
        ..Definition::default()
    }
}

/// Even in a project like this one, in which something is wrong already: a lane stands in the order that there is not.
#[test]
fn what_no_file_can_tell_is_refused_whatever_else_is_wrong() {
    let mut project = Project::default();
    let nodes = &mut project.graph.network.nodes;
    nodes.insert(id(1), a_node("mixer", &[2, 5])).expect("memory");
    let definition = a_definition(4, a_node("gain", &[]));
    project.graph.definitions.insert(id(3), definition).expect("memory");
    project.timeline.order.push(id(9));
    project.pass_numbers().expect("numbers behind these");
    assert_eq!(
        project.check(&NoKinds),
        Err(Refused::Problems(vec![Problem::Timeline(
            mutos_timeline::Problem::Order(id(9))
        )]))
    );
    let mut history = History::default();
    let mut make = |edits: Vec<Edit>| history.make(&mut project, step("", edits, None), &NoKinds).err();
    let called = |number, text: Option<&str>| Edit::Names(Changes::one(id(number), text.map(str::to_owned)));
    for number in 1..=4 {
        assert_eq!(make(vec![called(number, Some("a"))]), None);
    }
    assert_eq!(make(vec![called(9, Some("a"))]), Some(Refused::Name(id(9))));
    assert_eq!(make(vec![called(1, Some(""))]), Some(Refused::Name(id(1))));
    // A name goes with what has it, and not after it.
    let goes: [(u64, fn() -> Edit); 4] = [
        (2, || Edit::NodeRows(None, id(1), vec![id(5)])),
        (4, || Edit::Nodes(Some(id(3)), Changes::one(id(4), None))),
        (3, || Edit::Definitions(Changes::one(id(3), None))),
        (1, || Edit::Nodes(None, Changes::one(id(1), None))),
    ];
    for (number, gone) in goes {
        assert_eq!(make(vec![gone()]), Some(Refused::Name(id(number))));
        assert_eq!(make(vec![gone(), called(number, None)]), None);
    }
    for kind in ["lane", "subgraph"] {
        let node = Edit::Nodes(None, Changes::one(id(10), Some(a_node(kind, &[]))));
        assert_eq!(make(vec![node]), Some(Refused::Kind(id(10))));
        let definition = a_definition(11, a_node(kind, &[]));
        let definition = Edit::Definitions(Changes::one(id(10), Some(definition)));
        assert_eq!(make(vec![definition]), Some(Refused::Kind(id(11))));
    }
    let (into, from) = (Sink::Output(name("left")), Source::Input(name("right")));
    let port = |text| Slot::from(name(text));
    let edge = |sink, source| vec![Edit::Edges(None, Changes::one(sink, Some(source)))];
    assert_eq!(
        make(edge(into, Source::Node(id(1), port("out")))),
        Some(Refused::Port(name("left")))
    );
    assert_eq!(
        make(edge(Sink::Node(id(1), port("in")), from)),
        Some(Refused::Port(name("right")))
    );
    let sound = |rate: i32| Medium {
        kind: name("audio"),
        format: name("wav"),
        name: String::new(),
        sound: Some(Sound {
            channels: 1,
            frames: 1,
            rate: rate.into(),
        }),
    };
    let medium = |rate| vec![Edit::Media(Changes::one(Digest([1; 64]), Some(sound(rate))))];
    assert_eq!(make(medium(0)), Some(Refused::Medium(Digest([1; 64]))));
    assert_eq!(make(medium(48_000)), None);
    let work = |kind| {
        let entries = ["title", kind]
            .map(|kind| Entry::new(name(kind), String::new()))
            .to_vec();
        vec![Edit::Work(Work { created: None, entries })]
    };
    assert_eq!(make(work("created")), Some(Refused::Entry(1)));
    assert_eq!(make(work("author")), None);
}

/// A medium that comes concerns whatever has been waiting for it, wherever that lies.
#[test]
fn a_medium_or_a_state_concerns_all_that_uses_it() {
    let own = || Constant::Medium(Digest([1; 64]));
    let with = |setting| {
        let settings = Table::of(vec![(Slot::from(name("state")), setting)]).expect("a setting");
        Node {
            settings,
            ..a_node("plugin", &[])
        }
    };
    let mut project = Project::default();
    let nodes = &mut project.graph.network.nodes;
    nodes.insert(id(1), with(Setting::Constant(own()))).expect("memory");
    nodes
        .insert(id(2), with(Setting::Constant(Constant::Medium(Digest([2; 64])))))
        .expect("memory");
    nodes
        .insert(id(3), with(Setting::Outward(name("state"))))
        .expect("memory");
    let definitions = &mut project.graph.definitions;
    let inner = a_definition(5, with(Setting::Constant(own())));
    definitions.insert(id(4), inner).expect("memory");
    let mut outer = a_definition(7, a_node("gain", &[]));
    let parameter = Parameter {
        domain: Domain::Media,
        default: own(),
    };
    outer.parameters.insert(name("state"), parameter).expect("memory");
    definitions.insert(id(6), outer).expect("memory");
    project.pass_numbers().expect("numbers behind these");
    let medium = Medium {
        kind: name("audio"),
        format: name("wav"),
        name: String::new(),
        sound: None,
    };
    let mut told = |edit| {
        let scope = project.apply(&mut [edit], &NoKinds).expect("an edit");
        let Scope::These(scope) = scope else {
            panic!("some nodes")
        };
        assert!(scope.lanes.is_empty());
        scope
            .nodes
            .entries()
            .iter()
            .map(|(id, ())| id.get())
            .collect::<Vec<u64>>()
    };
    let digest = |byte| Digest([byte; 64]);
    assert_eq!(told(Edit::Media(Changes::one(digest(1), Some(medium)))), [1, 5, 6]);
    assert_eq!(told(Edit::States(Changes::one(digest(1), Some(())))), [1, 5, 6]);
    assert_eq!(told(Edit::States(Changes::one(digest(2), Some(())))), [2]);
    assert_eq!(told(Edit::States(Changes::one(digest(3), Some(())))), []);
}
