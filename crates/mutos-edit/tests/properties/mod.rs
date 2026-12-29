// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What edits keep, whatever they are, for the tests, which draw bytes, and for the fuzz target, which is given any. A step is
//! made just where a plain way of making it, one edit after the other on a copy, leaves nothing wrong. Where it is refused,
//! nothing has changed. And whatever has been made is undone and made again exactly.

#![allow(dead_code, reason = "the fuzz target and each file of tests take what they need")]

use std::collections::{BTreeMap, BTreeSet, TryReserveError};
use std::fmt::Debug;
use std::sync::Arc;

use mutos_edit::{Changes, Edit, Entry, Extent, Frame, History, Moment, Parts, Problem, Project, Refused, Scope, Step};
use mutos_graph::{
    By, Constant, Constants, Definition, Digest, Entrance, Fraction, Graph, Id, Interface, Kind, Kinds, Name, Network,
    Node, Output, Parameter, Real, Role, Setting, Sink, Slot, Source, Table, Unit, Value, Weight, What,
};
use mutos_timeline::{
    Beats, ChannelControl, Choice, Clip, Content, ControlPoint, Guide, Lane, Layer, Mark, Medium, Note, Points, Row,
    Scale, Seconds, Sound, Statement, Steps, Take, Timeline,
};

#[path = "../../../mutos-graph/tests/properties/mod.rs"]
pub mod graphs;
#[path = "../../../mutos-timeline/tests/properties/mod.rs"]
pub mod timelines;

use graphs::kinds::TestKinds;

fn copy_of_network(network: &Network) -> Network {
    let nodes = network.nodes.entries().iter();
    let nodes = nodes.map(|(id, node)| (*id, copy_of_node(node)));
    Network {
        nodes: Table::of(nodes.collect()).expect("different numbers"),
        edges: network.edges.clone(),
    }
}

fn copy_of_definition(definition: &Definition) -> Definition {
    Definition {
        inputs: definition.inputs.clone(),
        outputs: definition.outputs.clone(),
        parameters: definition.parameters.clone(),
        network: copy_of_network(&definition.network),
    }
}

pub fn copy(project: &Project) -> Project {
    let definitions = project.graph.definitions.entries().iter();
    let definitions = definitions.map(|(id, definition)| (*id, copy_of_definition(definition)));
    Project {
        graph: Graph {
            network: copy_of_network(&project.graph.network),
            definitions: Table::of(definitions.collect()).expect("different numbers"),
        },
        timeline: project.timeline.clone(),
        names: project.names.clone(),
        places: project.places.clone(),
        settings: project.settings.clone(),
        media: project.media.clone(),
        states: project.states.clone(),
        work: project.work.clone(),
        next: project.next,
        beyond: project.beyond.clone(),
    }
}

/// Edits of one entry.
mod one {
    use super::{
        Beats, By, Changes, ChannelControl, Choice, Clip, Constant, ControlPoint, Definition, Digest, Edit, Entrance,
        Guide, Id, Lane, Layer, Mark, Medium, Name, Node, Note, Output, Parameter, Points, Real, Role, Row, Scale,
        Seconds, Setting, Sink, Slot, Source, Statement, Steps, Take,
    };

    macro_rules! one {
        ($($name:ident $kind:ident($($at:ident: $of:ty),*; $key:ty, $value:ty)),* $(,)?) => {
            $(pub fn $name($($at: $of,)* key: $key, value: Option<$value>) -> Edit {
                Edit::$kind($($at,)* Changes::one(key, value))
            })*
        };
    }

    one! {
        node Nodes(of: Option<Id>; Id, Node),
        setting Settings(of: Option<Id>, node: Id; Slot, Setting),
        node_goes_by NodeGoesBy(of: Option<Id>, node: Id; Role, By),
        edge Edges(of: Option<Id>; Sink, Source),
        definition Definitions(; Id, Definition),
        input Inputs(of: Id; Name, Entrance),
        output Outputs(of: Id; Name, Output),
        parameter Parameters(of: Id; Name, Parameter),
        scale Scales(; Id, Scale),
        steps Steps(; Id, Steps),
        row Rows(; Id, Row),
        statement Statements(; Id, Statement),
        guide Guides(; Id, Guide),
        goes_by GoesBy(; Role, Id),
        lane Lanes(; Id, Lane),
        lane_goes_by LaneGoesBy(lane: Id; Role, Option<Id>),
        layer Layers(lane: Id; Id, Layer),
        layer_choice LayerChoices(lane: Id; Beats, Id),
        note Notes(lane: Id, layer: Id; Id, Note),
        layer_control LayerControls(lane: Id, layer: Id; ChannelControl, Points),
        layer_point LayerPoints(lane: Id, layer: Id, control: ChannelControl; Beats, ControlPoint),
        point Points(lane: Id; Beats, ControlPoint),
        clip Clips(lane: Id; Id, Clip),
        take Takes(lane: Id, clip: Id; Id, Take),
        take_choice TakeChoices(lane: Id, clip: Id; Seconds, Choice),
        clip_control ClipControls(lane: Id, clip: Id; Id, Points<Seconds>),
        clip_point ClipPoints(lane: Id, clip: Id, of: Option<Id>; Seconds, ControlPoint),
        mark Marks(lane: Id; Id, Mark),
        called Names(; Id, String),
        place Places(; Id, [Real; 2]),
        set Project(; Name, Constant),
        medium Media(; Digest, Medium),
        state States(; Digest, ()),
    }

    pub const fn node_rows(of: Option<Id>, node: Id, rows: Vec<Id>) -> Edit {
        Edit::NodeRows(of, node, rows)
    }
}

/// Puts there what each entry comes to hold, in the plainest way. False where there is no such table.
fn set<K: Ord + Clone, V>(table: Option<&mut Table<K, V>>, changes: &Changes<K, V>, copy: impl Fn(&V) -> V) -> bool {
    let Some(table) = table else { return false };
    for (key, value) in changes.entries() {
        table.remove(key);
        if let Some(value) = value {
            table.insert(key.clone(), copy(value)).expect("memory");
        }
    }
    true
}

fn copy_of_node(node: &Node) -> Node {
    Node {
        kind: node.kind.clone(),
        rows: node.rows.clone(),
        settings: node.settings.clone(),
        goes_by: node.goes_by.clone(),
    }
}

/// An edit in the plainest way. False where there is nothing in which it could stand.
fn put(project: &mut Project, edit: &Edit) -> bool {
    fn network(project: &mut Project, of: Option<Id>) -> Option<&mut Network> {
        match of {
            None => Some(&mut project.graph.network),
            Some(id) => definition(project, id).map(|definition| &mut definition.network),
        }
    }
    fn definition(project: &mut Project, id: Id) -> Option<&mut Definition> {
        project.graph.definitions.get_mut(&id)
    }
    fn node(project: &mut Project, of: Option<Id>, id: Id) -> Option<&mut Node> {
        network(project, of)?.nodes.get_mut(&id)
    }
    let timeline = &mut project.timeline;
    match edit {
        Edit::Scales(scales) => set(Some(&mut timeline.scales), scales, Clone::clone),
        Edit::Steps(steps) => set(Some(&mut timeline.steps), steps, Clone::clone),
        Edit::Rows(rows) => set(Some(&mut timeline.rows), rows, Clone::clone),
        Edit::Statements(statements) => set(Some(&mut timeline.statements), statements, Clone::clone),
        Edit::Guides(guides) => set(Some(&mut timeline.guides), guides, Clone::clone),
        Edit::GoesBy(guides) => set(Some(&mut timeline.goes_by), guides, Clone::clone),
        Edit::Lanes(lanes) => set(Some(&mut timeline.lanes), lanes, Clone::clone),
        Edit::Order(order) => {
            timeline.order.clone_from(order);
            true
        }
        Edit::Names(names) => set(Some(&mut project.names), names, Clone::clone),
        Edit::Places(places) => set(Some(&mut project.places), places, Clone::clone),
        Edit::Project(settings) => set(Some(&mut project.settings), settings, Clone::clone),
        Edit::Media(media) => set(Some(&mut project.media), media, Clone::clone),
        Edit::States(states) => set(Some(&mut project.states), states, Clone::clone),
        Edit::Work(work) => {
            project.work = work.clone();
            true
        }
        Edit::Definitions(definitions) => {
            let table = &mut project.graph.definitions;
            set(Some(table), definitions, copy_of_definition)
        }
        Edit::Nodes(of, nodes) => set(network(project, *of).map(|own| &mut own.nodes), nodes, copy_of_node),
        Edit::NodeRows(of, id, rows) => {
            let node = node(project, *of, *id);
            node.map(|node| node.rows.clone_from(rows)).is_some()
        }
        Edit::Settings(of, id, settings) => {
            let node = node(project, *of, *id);
            set(node.map(|node| &mut node.settings), settings, Clone::clone)
        }
        Edit::NodeGoesBy(of, id, guides) => {
            let node = node(project, *of, *id);
            set(node.map(|node| &mut node.goes_by), guides, Clone::clone)
        }
        Edit::Edges(of, edges) => set(network(project, *of).map(|own| &mut own.edges), edges, Clone::clone),
        Edit::Inputs(id, inputs) => set(
            definition(project, *id).map(|own| &mut own.inputs),
            inputs,
            Clone::clone,
        ),
        Edit::Outputs(id, outputs) => {
            let table = definition(project, *id).map(|own| &mut own.outputs);
            set(table, outputs, Clone::clone)
        }
        Edit::Parameters(id, parameters) => {
            let table = definition(project, *id).map(|own| &mut own.parameters);
            set(table, parameters, Clone::clone)
        }
        Edit::LaneName(id, ..)
        | Edit::LaneGoesBy(id, _)
        | Edit::Points(id, _)
        | Edit::Marks(id, _)
        | Edit::Layers(id, _)
        | Edit::LayerChoices(id, _)
        | Edit::Notes(id, ..)
        | Edit::LayerControls(id, ..)
        | Edit::LayerPoints(id, ..)
        | Edit::Clips(id, _)
        | Edit::Frame(id, ..)
        | Edit::Takes(id, ..)
        | Edit::TakeChoices(id, ..)
        | Edit::ClipControls(id, ..)
        | Edit::ClipPoints(id, ..) => {
            let lane = timeline.lanes.get_mut(id);
            lane.is_some_and(|lane| put_into(lane, edit))
        }
    }
}

/// The same of what is in a lane.
fn put_into(lane: &mut Lane, edit: &Edit) -> bool {
    match (&mut lane.content, edit) {
        (_, Edit::LaneName(_, name, icon)) => {
            lane.name.clone_from(name);
            lane.icon.clone_from(icon);
            true
        }
        (_, Edit::LaneGoesBy(_, guides)) => set(Some(&mut lane.goes_by), guides, Clone::clone),
        (Content::Control(control), Edit::Points(_, points)) => set(Some(&mut control.points.0), points, Clone::clone),
        (Content::Marks(marks), Edit::Marks(_, changes)) => set(Some(marks), changes, Clone::clone),
        (Content::Notes(notes), Edit::Layers(_, layers)) => set(Some(&mut notes.layers), layers, Clone::clone),
        (Content::Notes(notes), Edit::LayerChoices(_, layers)) => set(Some(&mut notes.chosen), layers, Clone::clone),
        (Content::Notes(notes), Edit::Notes(_, layer, changes)) => {
            let layer = notes.layers.get_mut(layer);
            set(layer.map(|layer| &mut layer.notes), changes, Clone::clone)
        }
        (Content::Notes(notes), Edit::LayerControls(_, layer, controls)) => {
            let layer = notes.layers.get_mut(layer);
            set(layer.map(|layer| &mut layer.controls), controls, Clone::clone)
        }
        (Content::Notes(notes), Edit::LayerPoints(_, layer, control, points)) => {
            let layer = notes.layers.get_mut(layer);
            let own = layer.and_then(|layer| layer.controls.get_mut(control));
            set(own.map(|own| &mut own.0), points, Clone::clone)
        }
        (Content::Audio(audio), Edit::Clips(_, clips)) => set(Some(&mut audio.clips), clips, Clone::clone),
        (Content::Audio(audio), Edit::Frame(_, id, frame)) => {
            let Some(clip) = audio.clips.get_mut(id) else {
                return false;
            };
            clip.at = frame.at;
            clip.anchor = frame.anchor;
            clip.from = frame.from;
            clip.to = frame.to;
            clip.level = frame.level;
            [clip.fade_in, clip.fade_out] = frame.fades;
            true
        }
        (Content::Audio(audio), Edit::Takes(_, id, takes)) => {
            let clip = audio.clips.get_mut(id);
            set(clip.map(|clip| &mut clip.takes), takes, Clone::clone)
        }
        (Content::Audio(audio), Edit::TakeChoices(_, id, takes)) => {
            let clip = audio.clips.get_mut(id);
            set(clip.map(|clip| &mut clip.chosen), takes, Clone::clone)
        }
        (Content::Audio(audio), Edit::ClipControls(_, id, points)) => {
            let clip = audio.clips.get_mut(id);
            set(clip.map(|clip| &mut clip.controls), points, Clone::clone)
        }
        (Content::Audio(audio), Edit::ClipPoints(_, id, of, points)) => {
            let own = audio.clips.get_mut(id).and_then(|clip| match of {
                None => Some(&mut clip.levels),
                Some(of) => clip.controls.get_mut(of),
            });
            set(own.map(|own| &mut own.0), points, Clone::clone)
        }
        _ => false,
    }
}

/// All numbers of the graph, and all of the timeline, each as often as something has it.
pub fn numbers(project: &Project) -> [Vec<Id>; 2] {
    let of_network = |network: &Network| -> Vec<Id> {
        let nodes = network.nodes.entries().iter();
        nodes
            .flat_map(|(id, node)| std::iter::once(*id).chain(node.rows.iter().copied()))
            .collect()
    };
    let mut graph = of_network(&project.graph.network);
    for (id, definition) in project.graph.definitions.entries() {
        graph.push(*id);
        graph.extend(of_network(&definition.network));
    }
    let mut timeline = Vec::new();
    let all = &project.timeline;
    timeline.extend(all.scales.entries().iter().map(|(id, _)| *id));
    timeline.extend(all.steps.entries().iter().map(|(id, _)| *id));
    timeline.extend(all.rows.entries().iter().map(|(id, _)| *id));
    timeline.extend(all.statements.entries().iter().map(|(id, _)| *id));
    timeline.extend(all.guides.entries().iter().map(|(id, _)| *id));
    for (id, lane) in all.lanes.entries() {
        timeline.push(*id);
        match &lane.content {
            Content::Notes(notes) => {
                for (id, layer) in notes.layers.entries() {
                    timeline.push(*id);
                    timeline.extend(layer.notes.entries().iter().map(|(id, _)| *id));
                }
            }
            Content::Control(_) => {}
            Content::Audio(audio) => {
                for (id, clip) in audio.clips.entries() {
                    timeline.push(*id);
                    timeline.extend(clip.takes.entries().iter().map(|(id, _)| *id));
                }
            }
            Content::Marks(marks) => timeline.extend(marks.entries().iter().map(|(id, _)| *id)),
        }
    }
    [graph, timeline]
}

/// How often each number is given.
fn counted(numbers: &[Id]) -> BTreeMap<Id, usize> {
    numbers.iter().fold(BTreeMap::new(), |mut counts, id| {
        *counts.entry(*id).or_default() += 1;
        counts
    })
}

/// Whether the files can tell it: names only of what there is, and nothing that means something else there.
fn can_be_told(project: &Project) -> bool {
    let [graph, _] = numbers(project);
    let has_names = |(id, name): &(Id, String)| !name.is_empty() && graph.contains(id);
    let goes_on = |medium: &Medium| medium.sound.is_none_or(|sound| sound.rate > 0.into());
    let mut work = project.work.entries.iter();
    let definitions = project.graph.definitions.entries().iter();
    let networks = definitions.map(|(_, definition)| &definition.network);
    let mut nodes = networks
        .chain([&project.graph.network])
        .flat_map(|network| network.nodes.entries());
    let is_other = |kind: &Kind| matches!(kind, Kind::BuiltIn(name) if ["lane", "subgraph"].contains(&name.as_str()));
    let mut edges = project.graph.network.edges.entries().iter();
    let is_own = |(sink, source): &(Sink, Source)| matches!((sink, source), (Sink::Node(..), Source::Node(..)));
    project.names.entries().iter().all(has_names)
        && nodes.all(|(_, node)| !is_other(&node.kind))
        && edges.all(is_own)
        && project.media.entries().iter().all(|(_, medium)| goes_on(medium))
        && work.all(|entry| entry.name.as_str() != "created")
}

/// What a step should come to: the project with its edits, or none where one cannot be made, or something is wrong then that
/// was right before.
fn plainly(before: &Project, edits: &[Edit]) -> Option<Project> {
    let mut project = copy(before);
    let mut most = before.next;
    let begun = numbers(before).map(|numbers| counted(&numbers));
    for edit in edits {
        if !put(&mut project, edit) {
            return None;
        }
        let new = numbers(&project).map(|numbers| counted(&numbers));
        for (begun, new) in begun.iter().zip(&new) {
            for (id, count) in new {
                // A new number is given once, and one that has been given before no more often than it was.
                let may = if *id >= before.next {
                    1
                } else {
                    begun.get(id).copied().unwrap_or(0)
                };
                if *count > may {
                    return None;
                }
                most = most.max(id.next()?);
            }
        }
    }
    project.next = most;
    // Of what is new, only a lane and its node have the same number.
    let [graph, timeline] = numbers(&project).map(|numbers| counted(&numbers));
    let is_pair = |id: &Id| {
        let node = project.graph.network.nodes.get(id);
        node.is_some_and(|node| node.kind == Kind::Lane) && project.timeline.lanes.get(id).is_some()
    };
    let is_twice = |id: &Id| *id >= before.next && timeline.contains_key(id) && !is_pair(id);
    if graph.keys().any(is_twice) || !can_be_told(&project) {
        return None;
    }
    (heaviest(&project) <= heaviest(before)).then_some(project)
}

/// How much the heaviest of all that is wrong or unknown weighs.
fn heaviest(project: &Project) -> Option<Weight> {
    match project.rest(&TestKinds) {
        Ok(rest) => rest.aside.iter().map(|(weight, _)| *weight).max(),
        Err(Refused::Problems(_)) => Some(Weight::Whole),
        Err(refused) => panic!("{refused}"),
    }
}

/// The kinds of nodes of the tests, those of lanes by what the lanes give.
struct OwnKinds<'a>(&'a Project);

impl Kinds for OwnKinds<'_> {
    fn serves(&self, guide: Id, role: &Role) -> bool {
        let mut guides = self.0.timeline.guides.entries().iter();
        guides.any(|(id, own)| *id == guide && own.content.serves(role))
    }

    fn interface(&self, id: Id, node: &Node, set: Constants<'_>) -> Result<Option<Interface>, TryReserveError> {
        if node.kind != Kind::Lane {
            return TestKinds.interface(id, node, set);
        }
        let mut lanes = self.0.timeline.lanes.entries().iter();
        let output = lanes
            .find(|(other, _)| *other == id)
            .and_then(|(_, lane)| lane.output());
        Ok(output.map(|output| Interface {
            outputs: Table::of(vec![(Name::new("out").expect("a name").into(), output)]).expect("one port"),
            ..Interface::default()
        }))
    }
}

/// What can be computed of a project is what can be of its graph and of its timeline, and what is wrong or unknown keeps nothing
/// else from that.
pub fn leaves_the_rest(project: &Project) {
    let mut problems = Vec::new();
    let graph = match project.graph.rest(&OwnKinds(project)) {
        Ok(mut rest) => {
            problems.extend(std::mem::take(&mut rest.aside).into_iter().map(Problem::Graph));
            Some(rest)
        }
        Err(mutos_graph::Refusal::Problems(all)) => {
            problems.extend(all.into_iter().map(Problem::Graph));
            None
        }
        Err(refusal) => panic!("{refusal}"),
    };
    let heard = match project.timeline.rest() {
        Ok(heard) => {
            problems.extend(heard.aside.iter().cloned().map(Problem::Timeline));
            Some(heard)
        }
        Err(mutos_timeline::Refusal::Problems(all)) => {
            problems.extend(all.into_iter().map(Problem::Timeline));
            None
        }
        Err(refusal) => panic!("{refusal}"),
    };
    let [of_graph, of_timeline] = numbers(project).map(|numbers| counted(&numbers));
    let is_heard = |id: &Id| {
        let mut lanes = project.timeline.lanes.entries().iter();
        lanes.any(|(other, lane)| other == id && lane.output().is_some())
    };
    let is_node = |id: &Id| {
        let node = project.graph.network.nodes.get(id);
        node.is_some_and(|node| node.kind == Kind::Lane)
    };
    let all: BTreeSet<Id> = of_graph.keys().chain(of_timeline.keys()).copied().collect();
    let alone: Vec<Id> = all.iter().filter(|id| is_heard(id) != is_node(id)).copied().collect();
    problems.extend(alone.iter().map(|id| Problem::Lane(*id)));
    let has_both = |id: &&Id| of_graph.contains_key(id) && of_timeline.contains_key(id);
    let is_lane = |id: &Id| project.timeline.lanes.get(id).is_some();
    let twice = all.iter().filter(has_both).filter(|id| !(is_node(id) && is_lane(id)));
    problems.extend(twice.map(|id| Problem::Number(*id)));
    problems.extend(of_settings(project));
    // What refers to nothing here is unknown where its number is one of those that a later version knows.
    let weight = |problem: &Problem| {
        let (weight, missing) = match problem {
            Problem::Graph(own) => (own.what.weight(), project.graph.missing(own)),
            Problem::Timeline(own) => (own.weight(), project.timeline.missing(own)),
            Problem::Lane(id) => (Weight::Part, Some(*id)),
            Problem::Number(_) => (Weight::Whole, None),
            Problem::Setting(_) => (Weight::Part, None),
            Problem::UnknownSetting(_) | Problem::UnknownValue(_) => (Weight::Unknown, None),
        };
        let mut beyond = project.beyond.entries().iter();
        let is_known = missing.is_some_and(|id| beyond.any(|(other, ())| *other == id));
        if is_known { Weight::Unknown } else { weight }
    };
    let weights: Vec<Weight> = problems.iter().map(weight).collect();
    let (told, strict) = (project.rest(&TestKinds), project.check(&TestKinds));
    assert_eq!(strict.is_ok(), problems.is_empty(), "{problems:?}");
    let is_whole = weights.contains(&Weight::Whole) || graph.is_none() || heard.is_none();
    match told {
        Ok(rest) => {
            assert!(!is_whole, "{problems:?}");
            assert_eq!(rest.aside, weights.into_iter().zip(problems).collect::<Vec<_>>());
            let (graph, heard) = (graph.expect("a graph"), heard.expect("a timeline"));
            assert!(is_same(rest.graph.graph(), graph.graph()));
            let lost = rest.aside.iter().filter_map(|(_, problem)| match problem {
                Problem::Graph(problem) => match &problem.what {
                    What::GuideWithin(id, _) | What::NoGuide(id, _) | What::GoesBy(id, _) => Some(*id),
                    _ => None,
                },
                _ => None,
            });
            let silent: BTreeSet<Id> = heard.silent.into_iter().chain(alone).chain(lost).collect();
            assert!(silent.iter().eq(&rest.silent), "{silent:?}, {:?}", rest.silent);
        }
        Err(Refused::Problems(all)) => assert!(is_whole && all == problems, "{all:?}, {problems:?}"),
        Err(refused) => panic!("{refused}"),
    }
}

/// What is wrong or unknown among the settings of a project, one after the other.
fn of_settings(project: &Project) -> Vec<Problem> {
    // The number that a constant is, as near as a binary64 comes.
    let number = |constant: &Constant| match constant {
        Constant::Value(Value::Number(number)) => Some(number.get()),
        Constant::Value(Value::Whole(whole)) => whole.to_string().parse().ok(),
        Constant::Value(Value::Fraction(fraction)) => Some(fraction.to_f64()),
        _ => None,
    };
    let word = |constant: &Constant| match constant {
        Constant::Value(Value::Choice(name)) => Some(name.to_string()),
        Constant::Value(Value::Switch(on)) => Some(if *on { "on" } else { "off" }.to_owned()),
        Constant::Value(Value::Number(number)) if number.get() == f64::INFINITY => Some("inf".to_owned()),
        _ => None,
    };
    let told = |(name, constant): &(Name, Constant)| {
        let is_unread = matches!(constant, Constant::Unknown(_));
        // Whether it is one of the setting's values, and whether it may be in a later version.
        let (is_one, may_be) = match name.as_str() {
            own if own.starts_with("x-") => (true, false),
            // Between the least fraction and the largest one.
            "rate" => {
                let is_number = number(constant).is_some_and(|rate| (1e-18..9e18).contains(&rate));
                (is_number || word(constant).as_deref() == Some("none"), is_unread)
            }
            "flush-below" => (number(constant).is_some_and(f64::is_finite), is_unread),
            own @ ("clip-basis" | "nonfinite-state") => {
                let words = if own == "clip-basis" {
                    ["beat", "second"]
                } else {
                    ["carry", "reset"]
                };
                let word = word(constant);
                let is_one = word.as_deref().is_some_and(|word| words.contains(&word));
                (is_one, is_unread || word.is_some())
            }
            _ => return Some(Problem::UnknownSetting(name.clone())),
        };
        match (is_one, may_be) {
            (true, _) => None,
            (_, true) => Some(Problem::UnknownValue(name.clone())),
            _ => Some(Problem::Setting(name.clone())),
        }
    };
    project.settings.entries().iter().filter_map(told).collect()
}

/// Whether two things are the same. A handle of a curve may stand nowhere where someone has written so, and nowhere is not the
/// same as itself, but is told alike.
pub fn is_same<T: PartialEq + Debug>(one: &T, other: &T) -> bool {
    one == other || by_looks(&format!("{one:?}")) == by_looks(&format!("{other:?}"))
}

/// Something as it is told, in which a value counts by its looks alone, as a file has it: a choice may be called what a switch or
/// a number is written as.
pub fn by_looks(told: &str) -> String {
    let told = told.replace("Choice(on)", "Switch(true)");
    let told = told.replace("Choice(off)", "Switch(false)");
    told.replace("Choice(inf)", "Number(inf)")
}

/// The keys at which two tables hold different things.
fn differing<K: Ord + Clone, V: PartialEq + Debug>(old: &Table<K, V>, new: &Table<K, V>) -> Vec<K> {
    let keys: BTreeSet<K> = old
        .entries()
        .iter()
        .chain(new.entries())
        .map(|(key, _)| key.clone())
        .collect();
    keys.into_iter()
        .filter(|key| !is_same(&old.get(key), &new.get(key)))
        .collect()
}

/// Whether a scope tells of a lane, and there of a beat, if one is given.
fn tells(scope: &Parts, lane: Id, at: Option<Beats>) -> bool {
    match (scope.lanes.get(&lane), at) {
        (Some(None), _) | (Some(Some(_)), None) => true,
        (
            Some(Some(Extent {
                beats: Some((from, to)),
                ..
            })),
            Some(at),
        ) => *from <= at && to.is_none_or(|to| at <= to),
        _ => false,
    }
}

/// How high the notes of a lane sound and when: the guides that tell it, with the scales of its tuning.
fn time_and_height(project: &Project, lane: &Lane) -> String {
    let timeline = &project.timeline;
    let guide = |role| {
        timeline
            .guide(Some(lane), &role)
            .and_then(|id| timeline.guides.get(&id))
    };
    let (tempo, tuning) = (guide(Role::Tempo), guide(Role::Tuning));
    let scales = timeline.scales.entries().iter();
    let scales = scales.filter(|(id, _)| tuning.is_some_and(|tuning| tuning.tells_of(*id)));
    let [tempo, tuning] = [tempo, tuning].map(|guide| guide.map(|guide| &guide.content));
    format!("{tempo:?} {tuning:?} {:?}", scales.collect::<Vec<_>>())
}

/// Whatever is heard otherwise after a step than before it, the scope of the step tells.
pub fn is_told(old: &Project, new: &Project, scope: &Scope) {
    let Scope::These(scope) = scope else { return };
    lanes_are_told(old, new, scope);
    for (id, before) in old.timeline.lanes.entries() {
        let after = new.timeline.lanes.get(id);
        let is_same = after.is_none_or(|after| time_and_height(old, before) == time_and_height(new, after));
        assert!(
            is_same || scope.lanes.get(id) == Some(&None),
            "the time or the height of {id} in {scope:?}"
        );
    }
    nodes_are_told(old, new, scope);
    guides_are_told(old, new, scope);
    media_are_told(old, new, scope);
}

/// Whatever goes by a guide that is another one, or by another guide than before.
fn guides_are_told(old: &Project, new: &Project, scope: &Parts) {
    let (before, after) = (&old.timeline, &new.timeline);
    let scales = differing(&before.scales, &after.scales);
    let mut guides = differing(&before.guides, &after.guides);
    for timeline in [before, after] {
        let tells = timeline.guides.entries().iter();
        let tells = tells.filter(|(_, guide)| scales.iter().any(|scale| guide.tells_of(*scale)));
        guides.extend(tells.map(|(id, _)| *id));
    }
    for guide in guides {
        assert!(scope.guides.get(&guide).is_some(), "the guide {guide} in {scope:?}");
    }
    for role in differing(&before.goes_by, &after.goes_by) {
        assert!(scope.roles.get(&role).is_some(), "{role:?} in {scope:?}");
    }
}

/// Whatever has a medium or a state among what it uses that comes, goes or is another one.
fn media_are_told(old: &Project, new: &Project, scope: &Parts) {
    let mut changed = differing(&old.media, &new.media);
    changed.extend(differing(&old.states, &new.states));
    let is_one = |constant: &Constant| matches!(constant, Constant::Medium(own) if changed.contains(own));
    for project in [old, new] {
        for (id, lane) in project.timeline.lanes.entries() {
            let Content::Audio(audio) = &lane.content else { continue };
            let mut takes = audio.clips.entries().iter().flat_map(|(_, clip)| clip.takes.entries());
            let has_one = takes.any(|(_, take)| changed.contains(&take.medium));
            assert!(
                !has_one || scope.lanes.get(id) == Some(&None),
                "the lane {id} in {scope:?}"
            );
        }
        let definitions = project.graph.definitions.entries().iter();
        let networks = definitions
            .clone()
            .map(|(id, definition)| (Some(*id), &definition.network));
        for (of, network) in networks.chain([(None, &project.graph.network)]) {
            for (id, node) in network.nodes.entries() {
                let mut settings = node.settings.entries().iter();
                let has_one = settings.any(|(_, own)| matches!(own, Setting::Constant(own) if is_one(own)));
                let is_told = scope.nodes.get(id).is_some() || of.is_some_and(|of| scope.nodes.get(&of).is_some());
                assert!(!has_one || is_told, "the node {id} in {scope:?}");
            }
        }
        for (id, definition) in definitions {
            let mut parameters = definition.parameters.entries().iter();
            let has_one = parameters.any(|(_, parameter)| is_one(&parameter.default));
            assert!(
                !has_one || scope.nodes.get(id).is_some(),
                "the definition {id} in {scope:?}"
            );
        }
    }
}

fn lanes_are_told(old: &Project, new: &Project, scope: &Parts) {
    for id in differing(&old.timeline.lanes, &new.timeline.lanes) {
        let (Some(before), Some(after)) = (old.timeline.lanes.get(&id), new.timeline.lanes.get(&id)) else {
            assert_eq!(scope.lanes.get(&id), Some(&None), "the lane {id} comes or goes");
            continue;
        };
        match (&before.content, &after.content) {
            (Content::Notes(before), Content::Notes(after)) => {
                for at in differing(&before.chosen, &after.chosen) {
                    assert!(tells(scope, id, Some(at)), "another layer of {id} from {at:?}");
                }
                for layer in differing(&before.layers, &after.layers) {
                    let (Some(before), Some(after)) = (before.layers.get(&layer), after.layers.get(&layer)) else {
                        assert_eq!(scope.lanes.get(&id), Some(&None), "the layer {layer} comes or goes");
                        continue;
                    };
                    for note in differing(&before.notes, &after.notes) {
                        for note in [before, after].into_iter().filter_map(|layer| layer.notes.get(&note)) {
                            assert!(tells(scope, id, Some(note.at)), "{note:?} in {scope:?}");
                        }
                    }
                    for control in differing(&before.controls, &after.controls) {
                        match (before.controls.get(&control), after.controls.get(&control)) {
                            (Some(before), Some(after)) => {
                                for at in differing(&before.0, &after.0) {
                                    assert!(tells(scope, id, Some(at)), "{control:?} at {at:?}");
                                }
                            }
                            _ => assert_eq!(scope.lanes.get(&id), Some(&None), "{control:?} comes or goes"),
                        }
                    }
                }
            }
            (Content::Control(before), Content::Control(after)) => {
                for at in differing(&before.points.0, &after.points.0) {
                    assert!(tells(scope, id, Some(at)), "the point of {id} at {at:?}");
                }
            }
            (Content::Audio(before), Content::Audio(after)) => {
                for clip in differing(&before.clips, &after.clips) {
                    let both = [before, after].map(|audio| audio.clips.get(&clip));
                    // What it has for other lanes is not heard in its own.
                    let heard = both.map(|clip| {
                        clip.map(|clip| Clip {
                            controls: Table::default(),
                            ..clip.clone()
                        })
                    });
                    assert!(
                        is_same(&heard[0], &heard[1]) || tells(scope, id, None),
                        "the clip {clip}"
                    );
                    let frames = both.map(|clip| clip.map(Frame::of));
                    let values = |which: usize, lane: &Id| both[which].and_then(|clip| clip.controls.get(lane));
                    let lanes = both.iter().flatten().flat_map(|clip| clip.controls.entries());
                    for lane in lanes.map(|(lane, _)| *lane).collect::<BTreeSet<Id>>() {
                        let is_other =
                            !is_same(&values(0, &lane), &values(1, &lane)) || !is_same(&frames[0], &frames[1]);
                        assert!(
                            !is_other || tells(scope, lane, None),
                            "what the clip {clip} has for {lane}"
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

/// Of the graph, each node is told whose own entry or whose incoming edges are others, or its definition.
fn nodes_are_told(old: &Project, new: &Project, scope: &Parts) {
    let of = |project: &Project, of: Option<Id>| match of {
        None => Some(copy_of_network(&project.graph.network)),
        Some(id) => project
            .graph
            .definitions
            .get(&id)
            .map(|definition| copy_of_network(&definition.network)),
    };
    let definitions = [old, new]
        .into_iter()
        .flat_map(|project| ids(&project.graph.definitions));
    for id in definitions.map(Some).chain([None]).collect::<BTreeSet<_>>() {
        if id.is_some_and(|id| scope.nodes.get(&id).is_some()) {
            continue;
        }
        let (Some(before), Some(after)) = (of(old, id), of(new, id)) else {
            panic!("the definition {id:?} comes or goes in {scope:?}");
        };
        let sinks = differing(&before.edges, &after.edges)
            .into_iter()
            .filter_map(|sink| match sink {
                Sink::Node(id, _) => Some(id),
                Sink::Output(_) => id,
            });
        let is_told = |node: Id| scope.nodes.get(&node).is_some();
        for node in differing(&before.nodes, &after.nodes).into_iter().chain(sinks.clone()) {
            // Where only something is set otherwise, the scope tells what.
            let (Some(old), Some(new)) = (before.nodes.get(&node), after.nodes.get(&node)) else {
                assert!(is_told(node), "the node {node} of {id:?} comes or goes in {scope:?}");
                continue;
            };
            let bare = |node: &Node| format!("{:?} {:?} {:?}", node.kind, node.rows, node.goes_by);
            let is_same = bare(old) == bare(new) && !sinks.clone().any(|sink| sink == node);
            assert!(is_same || is_told(node), "the node {node} of {id:?} in {scope:?}");
            for slot in differing(&old.settings, &new.settings) {
                let is_set = scope.settings.get(&(node, slot.clone())).is_some();
                assert!(is_set || is_told(node), "{slot:?} of {node} of {id:?} in {scope:?}");
            }
        }
    }
}

/// Choices, by bytes, and always the first one where none are left.
pub struct Draw<'a>(pub &'a [u8]);

impl Draw<'_> {
    fn below(&mut self, limit: usize) -> usize {
        let (first, rest) = self
            .0
            .split_first()
            .map_or((0, self.0), |(first, rest)| (usize::from(*first), rest));
        self.0 = rest;
        if limit == 0 { 0 } else { first % limit }
    }

    fn one<T: Clone>(&mut self, of: impl IntoIterator<Item = T>) -> Option<T> {
        let all: Vec<T> = of.into_iter().collect();
        let at = self.below(all.len());
        all.get(at).cloned()
    }

    /// The next number, which nothing has, or seldom another one.
    fn fresh(&mut self, next: &mut u64) -> Id {
        let id = if self.below(64) == 63 {
            u64::try_from(1 + self.below(20)).unwrap_or(1)
        } else {
            *next
        };
        *next += 1;
        Id::new(id).unwrap_or(Id::FIRST)
    }

    fn beat(&mut self) -> Beats {
        let whole = i32::try_from(self.below(32)).unwrap_or(0) - 4;
        Beats(whole.into())
    }
}

/// The numbers of what is drawn, moved behind all that a project has given.
#[derive(Clone, Copy)]
struct Shift(u64);

impl Shift {
    fn id(self, id: Id) -> Id {
        Id::new(id.get().saturating_add(self.0)).unwrap_or(id)
    }

    fn table<V: Clone + Debug>(self, table: &Table<Id, V>, each: impl Fn(&V) -> V) -> Table<Id, V> {
        let entries = table.entries().iter().map(|(id, value)| (self.id(*id), each(value)));
        Table::of(entries.collect()).expect("different numbers")
    }

    fn slot(self, slot: &Slot) -> Slot {
        Slot {
            name: slot.name.clone(),
            row: slot.row.map(|row| self.id(row)),
        }
    }

    fn node(self, node: &Node) -> Node {
        let settings = node.settings.entries().iter();
        let settings = settings.map(|(slot, setting)| (self.slot(slot), setting.clone()));
        Node {
            kind: match &node.kind {
                Kind::Subgraph(id) => Kind::Subgraph(self.id(*id)),
                kind => kind.clone(),
            },
            rows: node.rows.iter().map(|row| self.id(*row)).collect(),
            settings: Table::of(settings.collect()).expect("different names"),
            goes_by: node.goes_by.clone(),
        }
    }

    fn edge(self, sink: &Sink, source: &Source) -> (Sink, Source) {
        let sink = match sink {
            Sink::Node(id, slot) => Sink::Node(self.id(*id), self.slot(slot)),
            Sink::Output(name) => Sink::Output(name.clone()),
        };
        let source = match source {
            Source::Node(id, slot) => Source::Node(self.id(*id), self.slot(slot)),
            Source::Input(name) => Source::Input(name.clone()),
        };
        (sink, source)
    }

    /// A network without the nodes of lanes, of which the timeline that is drawn with it knows nothing.
    fn network(self, network: &Network) -> Network {
        let nodes = network
            .nodes
            .entries()
            .iter()
            .filter(|(_, node)| node.kind != Kind::Lane);
        let nodes =
            Table::of(nodes.map(|(id, node)| (self.id(*id), self.node(node))).collect()).expect("different numbers");
        let edges = network
            .edges
            .entries()
            .iter()
            .map(|(sink, source)| self.edge(sink, source));
        let edges = edges.filter(|(_, source)| match source {
            Source::Node(id, _) => nodes.get(id).is_some(),
            Source::Input(_) => true,
        });
        let edges = Table::of(edges.collect()).expect("different ports");
        Network { nodes, edges }
    }

    fn note(self, note: &Note) -> Note {
        let mut note = note.clone();
        for member in &mut note.rows {
            member.statement = self.id(member.statement);
        }
        note
    }

    fn layer(self, layer: &Layer) -> Layer {
        Layer {
            notes: self.table(&layer.notes, |note| self.note(note)),
            controls: layer.controls.clone(),
        }
    }

    fn clip(self, clip: &Clip) -> Clip {
        let mut new = clip.clone();
        new.takes = self.table(&clip.takes, Clone::clone);
        for (_, choice) in new.chosen.entries_mut() {
            choice.take = self.id(choice.take);
        }
        new.controls = self.table(&clip.controls, Clone::clone);
        new
    }

    fn lane(self, lane: &Lane) -> Lane {
        let mut new = lane.clone();
        for (_, guide) in new.goes_by.entries_mut() {
            *guide = guide.map(|guide| self.id(guide));
        }
        match (&mut new.content, &lane.content) {
            (Content::Notes(new), Content::Notes(notes)) => {
                new.layers = self.table(&notes.layers, |layer| self.layer(layer));
                for (_, layer) in new.chosen.entries_mut() {
                    *layer = self.id(*layer);
                }
            }
            (Content::Audio(new), Content::Audio(audio)) => {
                new.clips = self.table(&audio.clips, |clip| self.clip(clip));
            }
            (Content::Marks(new), Content::Marks(marks)) => *new = self.table(marks, Clone::clone),
            _ => {}
        }
        new
    }

    /// Edits that put all of a timeline into a project, with the nodes of its lanes.
    fn timeline(self, from: &Timeline, project: &Project) -> Vec<Edit> {
        use mutos_timeline::GuideContent;
        let mut edits = Vec::new();
        for (id, scale) in from.scales.entries() {
            edits.push(one::scale(self.id(*id), Some(scale.clone())));
        }
        for (id, steps) in from.steps.entries() {
            edits.push(one::steps(self.id(*id), Some(steps.clone())));
        }
        for (id, row) in from.rows.entries() {
            let mut row = row.clone();
            row.of = self.id(row.of);
            edits.push(one::row(self.id(*id), Some(row)));
        }
        for (id, statement) in from.statements.entries() {
            let mut statement = *statement;
            statement.row = self.id(statement.row);
            edits.push(one::statement(self.id(*id), Some(statement)));
        }
        for (id, guide) in from.guides.entries() {
            let mut guide = guide.clone();
            match &mut guide.content {
                GuideContent::Harmony(points) => {
                    let all = points.entries_mut().filter_map(|(_, rooted)| rooted.as_mut());
                    all.for_each(|rooted| rooted.scale = self.id(rooted.scale));
                }
                GuideContent::Tuning(points) => {
                    let all = points.entries_mut().filter_map(|(_, tuned)| tuned.as_mut());
                    all.for_each(|tuned| tuned.scale = self.id(tuned.scale));
                }
                _ => {}
            }
            edits.push(one::guide(self.id(*id), Some(guide)));
        }
        for (role, guide) in from.goes_by.entries() {
            edits.push(one::goes_by(role.clone(), Some(self.id(*guide))));
        }
        for (id, lane) in from.lanes.entries() {
            let id = self.id(*id);
            if lane.output().is_some() {
                edits.push(one::node(None, id, Some(a_lane())));
            }
            edits.push(one::lane(id, Some(self.lane(lane))));
        }
        let mut order = project.timeline.order.clone();
        order.extend(from.order.iter().map(|id| self.id(*id)));
        edits.push(Edit::Order(order));
        edits
    }

    /// Edits that put all of a graph into a project.
    fn graph(self, from: &Graph) -> Vec<Edit> {
        let mut edits = Vec::new();
        for (id, definition) in from.definitions.entries() {
            let definition = Definition {
                network: self.network(&definition.network),
                ..copy_of_definition(definition)
            };
            edits.push(one::definition(self.id(*id), Some(definition)));
        }
        let Network { nodes, edges } = self.network(&from.network);
        for (id, node) in nodes.entries() {
            edits.push(one::node(None, *id, Some(Shift(0).node(node))));
        }
        for (sink, source) in edges.entries() {
            edits.push(one::edge(None, sink.clone(), Some(source.clone())));
        }
        edits
    }
}

/// The node of a lane.
fn a_lane() -> Node {
    Node::new(Kind::Lane)
}

/// Of what is drawn, from which edits take what they put into the project.
struct Material {
    timeline: Timeline,
    graph: Graph,
}

impl Material {
    fn notes(&self) -> Vec<Note> {
        let lanes = self.timeline.lanes.entries().iter();
        let layers = lanes.filter_map(|(_, lane)| match &lane.content {
            Content::Notes(notes) => Some(notes.layers.entries()),
            _ => None,
        });
        layers
            .flatten()
            .flat_map(|(_, layer)| layer.notes.entries().iter().map(|(_, note)| note.clone()))
            .collect()
    }

    fn clips(&self) -> Vec<Clip> {
        let lanes = self.timeline.lanes.entries().iter();
        let clips = lanes.filter_map(|(_, lane)| match &lane.content {
            Content::Audio(audio) => Some(audio.clips.entries()),
            _ => None,
        });
        clips.flatten().map(|(_, clip)| clip.clone()).collect()
    }

    fn points(&self) -> Vec<ControlPoint> {
        let lanes = self.timeline.lanes.entries().iter();
        let points = lanes.filter_map(|(_, lane)| match &lane.content {
            Content::Control(control) => Some(control.points.0.entries()),
            _ => None,
        });
        let own = points.flatten().map(|(_, point)| point.clone());
        let levels = self
            .clips()
            .into_iter()
            .flat_map(|clip| clip.levels.0.entries().to_vec());
        own.chain(levels.map(|(_, point)| point)).collect()
    }
}

/// The digests of all that takes and settings of a project have.
fn used(project: &Project) -> Vec<Digest> {
    let clips = project
        .timeline
        .lanes
        .entries()
        .iter()
        .filter_map(|(_, lane)| match &lane.content {
            Content::Audio(audio) => Some(audio.clips.entries().iter().flat_map(|(_, clip)| clip.takes.entries())),
            _ => None,
        });
    let definitions = project.graph.definitions.entries().iter();
    let networks = definitions.map(|(_, definition)| &definition.network);
    let nodes = networks
        .chain([&project.graph.network])
        .flat_map(|network| network.nodes.entries());
    let settings = nodes.flat_map(|(_, node)| node.settings.entries());
    let settings = settings.filter_map(|(_, setting)| match setting {
        Setting::Constant(Constant::Medium(own)) => Some(*own),
        _ => None,
    });
    clips.flatten().map(|(_, take)| take.medium).chain(settings).collect()
}

impl Material {
    fn of(bytes: &[u8]) -> Self {
        let (graph, timeline) = bytes.split_at(bytes.len() / 4);
        let mut timeline = timeline.to_vec();
        timeline.insert(0, 4);
        Self {
            timeline: timelines::lanes::made_of(&timeline).unwrap_or_default(),
            graph: graphs::made_of(graph),
        }
    }
}

/// Someone who does whatever some bytes tell.
pub struct Hand<'a> {
    draw: Draw<'a>,
    material: Material,
}

impl<'a> Hand<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        let (own, rest) = bytes.split_at(bytes.len() / 2);
        let material = Material::of(rest);
        Self {
            draw: Draw(own),
            material,
        }
    }

    /// Which of so many things comes next; none when all is done.
    pub fn next(&mut self, limit: usize) -> Option<usize> {
        (!self.draw.0.is_empty()).then(|| self.draw.below(limit))
    }

    /// What is done next to a project, which may be nothing.
    pub fn step(&mut self, project: &Project) -> Vec<Edit> {
        self.draw.step(project, &self.material)
    }
}

/// The lanes that hold something of one sort.
fn lanes_of(project: &Project, is_one: impl Fn(&Content) -> bool) -> Vec<Id> {
    let lanes = project.timeline.lanes.entries().iter();
    lanes
        .filter(|(_, lane)| is_one(&lane.content))
        .map(|(id, _)| *id)
        .collect()
}

fn ids<V>(table: &Table<Id, V>) -> Vec<Id> {
    table.entries().iter().map(|(id, _)| *id).collect()
}

impl Draw<'_> {
    /// Something that a user might do, or that no one would.
    fn step(&mut self, project: &Project, material: &Material) -> Vec<Edit> {
        let mut edits = self.some(project, material);
        if project.names.is_empty() {
            return edits;
        }
        // What goes takes its name with it, but where that is forgotten.
        let mut after = copy(project);
        if !edits.iter().all(|edit| put(&mut after, edit)) {
            return edits;
        }
        let [graph, _] = numbers(&after);
        let lost = after.names.entries().iter().filter(|(id, _)| !graph.contains(id));
        for (id, _) in lost {
            if self.below(4) < 3 {
                edits.push(one::called(*id, None));
            }
        }
        edits
    }

    fn some(&mut self, project: &Project, material: &Material) -> Vec<Edit> {
        let shift = Shift(project.next.get() - 1);
        let mut next = project.next.get();
        // What is in lanes is changed most often, as it is by users.
        match [2, 4, 6, self.below(16)][self.below(4)] {
            0 => shift.timeline(&material.timeline, project),
            1 => shift.graph(&material.graph),
            2 | 3 => self.of_notes(project, material, &mut next),
            4 | 5 => self.of_clips(project, material, &mut next),
            6 => self.of_points(project, material),
            7 => self.without_a_lane(project),
            8 => self.of_guides(project, material),
            9 => self.of_scales(project, material, &mut next),
            10 | 11 => self.of_the_graph(project, material, &mut next),
            12 => {
                let mut order = project.timeline.order.clone();
                let (one, other) = (self.below(order.len()), self.below(order.len()));
                if !order.is_empty() {
                    order.swap(one, other);
                }
                vec![Edit::Order(order)]
            }
            13 if self.below(2) == 0 => self.of_the_work(project),
            13 => {
                let id = self.one(ids(&project.graph.network.nodes)).unwrap_or(Id::FIRST);
                let [things, _] = numbers(project);
                let thing = self.one(things).unwrap_or(id);
                let number = |x| Real::new(x).expect("a number");
                let name = |text| Name::new(text).expect("a name");
                let setting = ["rate", "clip-basis", "flush-below", "nonfinite-state", "x-own", "block"][self.below(6)];
                let word = |text| Constant::Value(Value::Choice(name(text)));
                let fraction = |n, d| Constant::Value(Value::Fraction(Fraction::new(n, d).expect("a fraction")));
                let constant = [
                    Constant::Value(Value::Whole(48_000)),
                    word(["beat", "second", "reset", "carry", "none", "later"][self.below(6)]),
                    fraction([48_000_000, -1][self.below(2)], 1001),
                    Constant::Value(Value::Number(number(
                        [0.0, 1e300, 1e-300, f64::INFINITY][self.below(4)],
                    ))),
                    Constant::Unknown(Arc::new("5:5".to_owned())),
                    Constant::Thing(thing),
                ][self.below(6)]
                .clone();
                vec![
                    one::called(
                        thing,
                        [None, Some("a"), Some("「歌」 \"b\""), Some("")][self.below(4)].map(str::to_owned),
                    ),
                    one::place(id, Some([number(1.0), number(2.0)])),
                    one::set(name(setting), (self.below(8) > 0).then_some(constant)),
                ]
            }
            14 => {
                let id = self.one(ids(&project.timeline.lanes)).unwrap_or(Id::FIRST);
                let icon = [None, Some(Name::new("piano").expect("a name"))][self.below(2)].clone();
                vec![Edit::LaneName(id, "strings".to_owned(), icon)]
            }
            _ => {
                let Some(lane) = self.one(lanes_of(project, |content| matches!(content, Content::Marks(_)))) else {
                    return vec![];
                };
                let marks = material
                    .timeline
                    .lanes
                    .entries()
                    .iter()
                    .filter_map(|(_, lane)| match &lane.content {
                        Content::Marks(marks) => Some(marks.entries().iter().map(|(_, mark)| mark.clone())),
                        _ => None,
                    });
                let mark = self.one(marks.flatten().collect::<Vec<_>>());
                vec![one::mark(lane, self.fresh(&mut next), mark)]
            }
        }
    }

    /// A medium or a state comes, goes or is another one, or something else is told of the work.
    fn of_the_work(&mut self, project: &Project) -> Vec<Edit> {
        let name = |text| Name::new(text).expect("a name");
        let which = self.below(8);
        if which < 6 {
            let used = self.one(used(project)).unwrap_or(Digest([7; 64]));
            let own = [used, Digest([u8::try_from(self.below(4)).unwrap_or(0); 64])][self.below(2)];
            if which > 3 {
                return vec![one::state(own, [Some(()), None][self.below(2)])];
            }
            let sound = Sound {
                channels: 2,
                frames: u64::MAX,
                rate: [48_000, 44_100, 44_100, 0][self.below(4)].into(),
            };
            let medium = Medium {
                kind: name("audio"),
                format: name(["wav", "flac"][self.below(2)]),
                name: ["ピアノ.wav", "a \"b\"", ""][self.below(3)].to_owned(),
                sound: [Some(sound), None][self.below(2)],
            };
            return vec![one::medium(own, [Some(medium), None][self.below(2)].clone())];
        }
        let mut work = project.work.clone();
        if which == 6 || work.entries.is_empty() {
            let kind = ["title", "author", "text", "x-mood", "created"][self.below(5)];
            let mut entry = Entry::new(name(kind), ["夕立", "", "a\nb"][self.below(3)].to_owned());
            entry.role = [None, Some("composer")][self.below(2)].map(str::to_owned);
            entry.language = [None, Some("ja")][self.below(2)].map(name);
            let at = self.below(work.entries.len() + 1);
            work.entries.insert(at, entry);
        } else {
            let at = self.below(work.entries.len());
            work.entries.remove(at);
            let seconds = i64::try_from(self.below(256)).unwrap_or(0) * 100_000_000;
            work.created = Moment::new(seconds).filter(|_| seconds > 0);
        }
        vec![Edit::Work(work)]
    }

    /// A lane goes, with its node, all edges from there, and its place in the order; or something of that is forgotten.
    fn without_a_lane(&mut self, project: &Project) -> Vec<Edit> {
        let Some(id) = self.one(ids(&project.timeline.lanes)) else {
            return vec![];
        };
        let edges = project.graph.network.edges.entries().iter();
        let edges = edges.filter(|(_, source)| matches!(source, Source::Node(from, _) if *from == id));
        let mut edits: Vec<Edit> = edges.map(|(sink, _)| one::edge(None, sink.clone(), None)).collect();
        let order = project.timeline.order.iter().copied().filter(|other| *other != id);
        edits.extend([
            one::node(None, id, None),
            one::lane(id, None),
            Edit::Order(order.collect()),
        ]);
        if self.below(4) == 3 {
            let at = self.below(edits.len());
            edits.remove(at);
        }
        edits
    }

    fn of_guides(&mut self, project: &Project, material: &Material) -> Vec<Edit> {
        let id = self.one(ids(&project.timeline.guides)).unwrap_or(Id::FIRST);
        let role = self
            .one([Role::Tempo, Role::Metre, Role::Tuning, Role::Key])
            .unwrap_or(Role::Tempo);
        let lane = self.one(ids(&project.timeline.lanes)).unwrap_or(Id::FIRST);
        match self.below(5) {
            0 => vec![one::guide(id, None)],
            1 => vec![one::goes_by(role, Some(id))],
            2 => vec![one::goes_by(role, None)],
            3 => vec![one::lane_goes_by(
                lane,
                role,
                [None, Some(None), Some(Some(id))][self.below(3)],
            )],
            _ => {
                let content = material
                    .timeline
                    .guides
                    .entries()
                    .iter()
                    .map(|(_, guide)| guide.clone());
                vec![one::guide(id, self.one(content.collect::<Vec<_>>()))]
            }
        }
    }

    fn of_scales(&mut self, project: &Project, material: &Material, next: &mut u64) -> Vec<Edit> {
        let all = &project.timeline;
        match self.below(6) {
            0 => vec![one::scale(self.one(ids(&all.scales)).unwrap_or(Id::FIRST), None)],
            1 => vec![one::row(self.one(ids(&all.rows)).unwrap_or(Id::FIRST), None)],
            2 => vec![one::statement(
                self.one(ids(&all.statements)).unwrap_or(Id::FIRST),
                None,
            )],
            3 => vec![one::steps(self.one(ids(&all.steps)).unwrap_or(Id::FIRST), None)],
            _ => {
                let scales = material
                    .timeline
                    .scales
                    .entries()
                    .iter()
                    .map(|(_, scale)| scale.clone());
                let scale = self.one(scales.collect::<Vec<_>>());
                let old = self.one(ids(&all.scales));
                let id = if self.below(2) == 0 { None } else { old };
                vec![one::scale(id.unwrap_or_else(|| self.fresh(next)), scale)]
            }
        }
    }

    fn of_notes(&mut self, project: &Project, material: &Material, next: &mut u64) -> Vec<Edit> {
        let lanes = lanes_of(project, |content| matches!(content, Content::Notes(_)));
        let layers = |lane: Id| match project.timeline.lanes.get(&lane).map(|lane| &lane.content) {
            Some(Content::Notes(notes)) => ids(&notes.layers),
            _ => vec![],
        };
        let Some(lane) = self.one(lanes.clone()) else {
            return vec![];
        };
        let layer = self.one(layers(lane)).unwrap_or(Id::FIRST);
        let Some(Content::Notes(notes)) = project.timeline.lanes.get(&lane).map(|lane| &lane.content) else {
            return vec![];
        };
        let own = notes.layers.get(&layer);
        let note = own.and_then(|layer| self.one(layer.notes.entries().to_vec()));
        let mut drawn = self.one(material.notes());
        // Most notes stand for no row, as the rows of what is drawn are not here.
        if let Some(drawn) = drawn.as_mut().filter(|_| self.below(4) > 0) {
            drawn.rows.clear();
        }
        match self.below(10) {
            8 | 9 => {
                let there = own.map_or_default(|layer| layer.notes.entries().to_vec());
                let changes = self.many_notes(there, material, next);
                Changes::new(changes).map_or(vec![], |changes| vec![Edit::Notes(lane, layer, changes)])
            }
            0 | 1 => {
                let more = self.one(material.notes());
                vec![
                    one::note(lane, layer, self.fresh(next), drawn),
                    one::note(lane, layer, self.fresh(next), more),
                ]
            }
            2 => note.map_or(vec![], |(id, _)| vec![one::note(lane, layer, id, drawn)]),
            3 => {
                // A note goes to another layer, or comes there before it goes.
                let Some((id, note)) = note else { return vec![] };
                let other = self.one(lanes).unwrap_or(lane);
                let to = self.one(layers(other)).unwrap_or(layer);
                let mut edits = vec![one::note(lane, layer, id, None), one::note(other, to, id, Some(note))];
                if self.below(8) == 7 {
                    edits.reverse();
                }
                edits
            }
            4 => note.map_or(vec![], |(id, _)| vec![one::note(lane, layer, id, None)]),
            5 => {
                let id = self.fresh(next);
                match self.below(3) {
                    0 => vec![
                        one::layer(lane, id, Some(Layer::default())),
                        one::layer_choice(lane, self.beat(), Some(id)),
                    ],
                    1 => vec![one::layer(lane, layer, None)],
                    _ => vec![one::layer_choice(lane, self.beat(), [None, Some(layer)][self.below(2)])],
                }
            }
            _ => {
                let there = own.map_or_default(|layer| layer.controls.entries().to_vec());
                self.of_layer_controls((lane, layer), there, material)
            }
        }
    }

    /// Many notes come, change and go at once, as where a user moves all that is selected.
    fn many_notes(&mut self, there: Vec<(Id, Note)>, material: &Material, next: &mut u64) -> Vec<(Id, Option<Note>)> {
        let kept = there.into_iter().filter_map(|(id, mut note)| match self.below(4) {
            0 => Some((id, None)),
            1 => None,
            _ => {
                note.at = note.at.checked_add(Beats(1.into()))?;
                Some((id, Some(note)))
            }
        });
        let mut changes: Vec<_> = kept.collect();
        for _ in 0..self.below(24) {
            let note = self.one(material.notes()).map(|mut note| {
                note.rows.clear();
                note
            });
            changes.push((self.fresh(next), note));
        }
        changes
    }

    fn of_layer_controls(
        &mut self,
        (lane, layer): (Id, Id),
        there: Vec<(ChannelControl, Points)>,
        material: &Material,
    ) -> Vec<Edit> {
        let lanes = material.timeline.lanes.entries().iter();
        let controls = lanes.filter_map(|(_, lane)| match &lane.content {
            Content::Notes(notes) => Some(
                notes
                    .layers
                    .entries()
                    .iter()
                    .flat_map(|(_, layer)| layer.controls.entries()),
            ),
            _ => None,
        });
        let all: Vec<_> = controls.flatten().cloned().chain(there).collect();
        let Some((control, points)) = self.one(all) else {
            return vec![];
        };
        let point = self.one(points.0.entries().to_vec());
        let mut edits = vec![one::layer_control(lane, layer, control.clone(), Some(points))];
        match self.below(4) {
            0 => edits = vec![one::layer_control(lane, layer, control, None)],
            1 => {}
            2 => edits.push(one::layer_point(
                lane,
                layer,
                control,
                self.beat(),
                point.map(|(_, point)| point),
            )),
            _ => {
                edits = vec![one::layer_point(
                    lane,
                    layer,
                    control,
                    self.beat(),
                    point.map(|(_, point)| point),
                )];
            }
        }
        edits
    }

    fn of_points(&mut self, project: &Project, material: &Material) -> Vec<Edit> {
        let Some(lane) = self.one(lanes_of(project, |content| matches!(content, Content::Control(_)))) else {
            return vec![];
        };
        let Some(Content::Control(control)) = project.timeline.lanes.get(&lane).map(|lane| &lane.content) else {
            return vec![];
        };
        let own = control.points.0.entries().to_vec();
        let known = self.one(own.clone());
        let mut points = material.points();
        points.extend(own.into_iter().map(|(_, point)| point));
        let at = match (self.below(2), &known) {
            (0, Some((at, _))) => *at,
            _ => self.beat(),
        };
        if self.below(3) == 0 {
            let changes = (0..self.below(24)).map(|_| {
                let point = if self.below(2) == 0 {
                    None
                } else {
                    self.one(points.clone())
                };
                (self.beat(), point)
            });
            let changes = changes.collect::<BTreeMap<_, _>>().into_iter().collect();
            return Changes::new(changes).map_or(vec![], |changes| vec![Edit::Points(lane, changes)]);
        }
        let point = if self.below(3) == 0 { None } else { self.one(points) };
        vec![one::point(lane, at, point)]
    }

    fn of_clips(&mut self, project: &Project, material: &Material, next: &mut u64) -> Vec<Edit> {
        let Some(lane) = self.one(lanes_of(project, |content| matches!(content, Content::Audio(_)))) else {
            return vec![];
        };
        let Some(Content::Audio(audio)) = project.timeline.lanes.get(&lane).map(|lane| &lane.content) else {
            return vec![];
        };
        let (own, drawn) = (self.one(audio.clips.entries().to_vec()), self.one(material.clips()));
        let controls = lanes_of(project, |content| matches!(content, Content::Control(_)));
        let own = own.map_or((Id::FIRST, None), |(id, clip)| (id, Some(clip)));
        let (id, clip) = own;
        let drawn = if self.below(4) == 0 {
            drawn.or_else(|| clip.clone())
        } else {
            clip.clone().or(drawn)
        };
        let at = clip.as_ref().map_or(Seconds::ZERO, |clip| clip.from);
        match self.below(9) {
            0 | 1 => {
                // Its takes get numbers of their own behind its own one.
                let shift = Shift(next.saturating_sub(1));
                let clip = drawn.map(|clip| {
                    let mut clip = shift.clip(&clip);
                    if self.below(4) > 0 {
                        clip.controls = Table::default();
                    }
                    clip
                });
                let takes = clip
                    .iter()
                    .flat_map(|clip| clip.takes.entries())
                    .map(|(id, _)| id.get())
                    .max();
                let id = Id::new(takes.unwrap_or(*next).max(*next).saturating_add(1)).unwrap_or(Id::FIRST);
                vec![one::clip(lane, id, clip)]
            }
            2 => vec![one::clip(lane, id, None)],
            3 | 4 => drawn.map_or(vec![], |clip| vec![Edit::Frame(lane, id, Frame::of(&clip))]),
            5 => {
                let takes = clip
                    .iter()
                    .flat_map(|clip| clip.takes.entries())
                    .cloned()
                    .collect::<Vec<_>>();
                let Some((take, content)) = self.one(takes) else {
                    return vec![];
                };
                match self.below(3) {
                    0 => vec![one::take(lane, id, take, None)],
                    _ => vec![one::take(lane, id, self.fresh(next), Some(content))],
                }
            }
            6 => {
                let choices = drawn
                    .iter()
                    .chain(&clip)
                    .flat_map(|clip| clip.chosen.entries())
                    .copied();
                let (at, choice) = self
                    .one(choices.collect::<Vec<_>>())
                    .map_or((at, None), |(at, choice)| (at, Some(choice)));
                vec![one::take_choice(lane, id, at, choice.filter(|_| self.below(3) > 0))]
            }
            7 => {
                let point = self.one(material.points());
                let of = [None, self.one(controls)][self.below(2)];
                vec![one::clip_point(lane, id, of, at, point)]
            }
            _ => {
                let Some(of) = self.one(controls) else { return vec![] };
                let points = [None, Some(Points::default()), Some(Points::default())][self.below(3)].clone();
                let own = project.timeline.lanes.get(&of).map(|lane| &lane.content);
                let own = match own {
                    Some(Content::Control(control)) => control
                        .points
                        .0
                        .entries()
                        .iter()
                        .map(|(_, point)| point.clone())
                        .collect(),
                    _ => vec![],
                };
                let point = if self.below(2) == 0 {
                    self.one(own)
                } else {
                    self.one(material.points())
                };
                let mut edits = vec![one::clip_control(lane, id, of, points)];
                if self.below(3) > 0 {
                    edits.push(one::clip_point(lane, id, Some(of), at, point));
                }
                edits
            }
        }
    }

    fn of_the_graph(&mut self, project: &Project, material: &Material, next: &mut u64) -> Vec<Edit> {
        let definitions = project.graph.definitions.entries();
        let of = [None, self.one(definitions.iter().map(|(id, _)| *id))][self.below(2)];
        let network = match of.and_then(|id| project.graph.definitions.get(&id)) {
            Some(definition) => &definition.network,
            None => &project.graph.network,
        };
        let nodes = ids(&network.nodes);
        let id = self.one(nodes.clone()).unwrap_or(Id::FIRST);
        let edges = network.edges.entries().to_vec();
        let drawn = material.graph.network.nodes.entries();
        let at = self.below(drawn.len());
        let drawn = drawn.get(at).map(|(_, node)| Shift(next.saturating_add(1)).node(node));
        match self.below(10) {
            0 | 1 => {
                let id = self.fresh(next);
                let mut node = drawn;
                if let Some(node) = node.as_mut().filter(|_| self.below(32) == 31) {
                    let name = ["lane", "subgraph"][self.below(2)];
                    node.kind = Kind::BuiltIn(Name::new(name).expect("a name"));
                }
                vec![one::node(of, id, node)]
            }
            2 => {
                let into = edges.iter().filter(|(sink, source)| {
                    matches!(sink, Sink::Node(to, _) if *to == id)
                        || matches!(source, Source::Node(from, _) if *from == id)
                });
                let mut edits: Vec<Edit> = into.map(|(sink, _)| one::edge(of, sink.clone(), None)).collect();
                edits.push(one::node(of, id, None));
                edits
            }
            3 => {
                let settings = drawn.map_or_default(|node| node.settings.entries().to_vec());
                let Some((slot, setting)) = self.one(settings) else {
                    return vec![];
                };
                vec![one::setting(of, id, slot, Some(setting))]
            }
            4 => {
                let slot = Slot::from(Name::new("level").expect("a name"));
                let level = Real::new(-3.0).expect("a number");
                let level = Setting::Constant(Constant::Value(Value::Number(level)));
                vec![one::setting(of, id, slot, [None, Some(level)][self.below(2)].clone())]
            }
            5 => self
                .one(edges)
                .map_or(vec![], |(sink, _)| vec![one::edge(of, sink, None)]),
            6 => {
                // Another source for a sink, or the same one for another node. Or an edge of another network.
                let others = definitions
                    .iter()
                    .flat_map(|(_, definition)| definition.network.edges.entries().to_vec());
                let others = if self.below(4) == 3 {
                    others.collect()
                } else {
                    edges.clone()
                };
                let (Some((sink, _)), Some((_, source))) = (self.one(edges), self.one(others)) else {
                    return vec![];
                };
                vec![one::edge(of, sink, Some(source))]
            }
            7 => {
                let rows = network.nodes.get(&id).map_or_default(|node| node.rows.clone());
                let mut rows = rows;
                rows.reverse();
                if self.below(3) == 0 {
                    rows.push(self.fresh(next));
                }
                vec![one::node_rows(of, id, rows)]
            }
            8 => {
                let guides = project.timeline.guides.entries().iter().map(|(id, _)| *id);
                let guide = self.one(guides).map_or(By::None, By::Guide);
                let outward = By::Outward(Name::new("p0").expect("a name"));
                let by = [None, Some(guide), Some(By::None), Some(outward)][self.below(4)].clone();
                let role = [Role::Tempo, Role::Metre, Role::Tuning][self.below(3)].clone();
                vec![one::node_goes_by(of, id, role, by)]
            }
            _ => {
                let id = self.one(definitions.iter().map(|(id, _)| *id)).unwrap_or(Id::FIRST);
                let name = |text| Name::new(text).expect("a name");
                match self.below(4) {
                    0 => vec![one::definition(id, None)],
                    1 => vec![one::input(id, name("more"), Some(Entrance::Notes))],
                    2 => vec![one::output(id, name("out"), None)],
                    _ => vec![one::parameter(
                        id,
                        name("order"),
                        Some(Parameter {
                            domain: mutos_graph::Domain::Values(mutos_graph::Space::Whole(Unit::One)),
                            default: Constant::Value(Value::Whole(2)),
                        }),
                    )],
                }
            }
        }
    }
}

/// A lane of each sort, and something in each.
pub fn beginning() -> Vec<Edit> {
    use mutos_graph::{Digest, Layout, Space};
    use mutos_timeline::{Audio, ChannelController, Control, Fade, Notes, Pitch, Position, Way};
    let id = |number| Id::new(number).expect("a number");
    let number = |x| Real::new(x).expect("a number");
    let beats = |whole: i32| Beats(whole.into());
    let point = |x| ControlPoint {
        value: Value::Number(number(x)),
        way: Way::Hold,
    };
    let note = |at, pitch| Note {
        at: beats(at),
        length: beats(1),
        played: None,
        pitch: Some(Pitch::Height {
            semitones: number(pitch),
            spelling: None,
        }),
        key: None,
        channel: 0,
        velocity: number(0.5),
        release: number(0.0),
        controls: Table::default(),
        marks: Table::default(),
        rows: vec![],
    };
    let sustain = ChannelControl {
        channel: 0,
        controller: ChannelController::Change(64),
    };
    let layer = Layer {
        notes: Table::of(vec![(id(6), note(0, 60.0)), (id(7), note(1, 62.5))]).expect("two notes"),
        controls: Table::of(vec![(
            sustain,
            Points(Table::of(vec![(beats(0), point(1.0))]).expect("a point")),
        )])
        .expect("a control"),
    };
    let clip = Clip {
        at: Position::Second(Seconds::ZERO),
        anchor: Seconds::ZERO,
        from: Seconds::ZERO,
        to: Seconds(8.into()),
        takes: Table::of(vec![(
            id(10),
            Take {
                medium: Digest([7; 64]),
                channels: vec![0],
                from: Seconds::ZERO,
                at: Seconds::ZERO,
                length: Seconds(8.into()),
            },
        )])
        .expect("a take"),
        chosen: Table::default(),
        level: number(0.0),
        levels: Points::default(),
        fade_in: Fade::NONE,
        fade_out: Fade::NONE,
        controls: Table::default(),
    };
    let mark = Mark {
        at: beats(0),
        length: beats(4),
        sort: Name::new("section").expect("a name"),
        says: Constant::Value(Value::Whole(1)),
    };
    let control = |space, x| {
        let points = Points(Table::of(vec![(beats(0), point(x))]).expect("a point"));
        Content::Control(Control { space, points })
    };
    let contents = [
        Content::Notes(Notes {
            layers: Table::of(vec![(id(8), layer)]).expect("a layer"),
            chosen: Table::default(),
        }),
        control(Space::Decibels, -3.0),
        control(Space::Logarithmic(Unit::Hertz), 440.0),
        Content::Audio(Audio {
            layout: Layout::named("mono").expect("memory").expect("a layout"),
            clips: Table::of(vec![(id(9), clip)]).expect("a clip"),
        }),
        Content::Marks(Table::of(vec![(id(11), mark)]).expect("a mark")),
    ];
    let mut edits = Vec::new();
    for (number, content) in (1..).zip(contents) {
        let lane = Lane {
            name: String::new(),
            icon: None,
            goes_by: Table::default(),
            content,
        };
        if lane.output().is_some() {
            edits.push(one::node(None, id(number), Some(a_lane())));
        }
        edits.push(one::lane(id(number), Some(lane)));
    }
    edits.push(Edit::Order((1..6).map(id).collect()));
    edits
}

/// How often the project was changed by hand and was wrong then, how often steps were made, refused and undone, and how often each kind of edit stood in one that was made, and in one that
/// was refused.
#[derive(Clone, Debug, Default)]
pub struct Counts {
    pub by_hand: usize,
    pub wrong: usize,
    /// How often nothing was wrong after a change by hand, or what the heaviest of it weighed.
    pub weights: [usize; 4],
    pub made: usize,
    pub refused: usize,
    pub undone: usize,
    pub kinds: BTreeMap<String, [usize; 2]>,
}

impl Counts {
    fn weigh(&mut self, project: &Project) {
        let at = match heaviest(project) {
            None => 0,
            Some(Weight::Unknown) => 1,
            Some(Weight::Part) => 2,
            Some(Weight::Whole) => 3,
        };
        self.weights[at] += 1;
    }
}

/// The name of its kind, and whether something comes to stand in the last entry or it goes.
fn kind(edit: &Edit) -> String {
    let told = format!("{edit:?}");
    let name = told.split('(').next().unwrap_or_default();
    let goes = told.ends_with("None)]))");
    format!("{name}{}", if goes { " goes" } else { "" })
}

/// A project in whose files someone changes something, however wrong that is, and which is read anew; none where no file can
/// tell that.
fn by_hand(project: &Project, edits: &[Edit]) -> Option<Project> {
    let mut changed = copy(project);
    for edit in edits {
        put(&mut changed, edit);
    }
    // A name stands with the thing that has it, and is none where it says nothing.
    let [graph, _] = numbers(&changed);
    let names = changed.names.entries().iter();
    let names = names.filter(|(id, name)| !name.is_empty() && graph.contains(id));
    changed.names = Table::of(names.cloned().collect()).expect("different numbers");
    changed.pass_numbers().expect("numbers behind these");
    // Of what is gone, a later version has some or all of it, or its file is missing.
    let there: BTreeSet<Id> = numbers(&changed).into_iter().flatten().collect();
    let is_all = project.next.get().is_multiple_of(2);
    let is_beyond = |id: &Id| !there.contains(id) && (is_all || id.get().is_multiple_of(2));
    let gone: BTreeSet<Id> = numbers(project).into_iter().flatten().filter(is_beyond).collect();
    for id in gone {
        changed.beyond.insert(id, ()).expect("memory for a number");
    }
    can_be_told(&changed).then_some(changed)
}

/// Any steps on a project that grows from nothing, some of them undone and made again on the way.
pub fn edits(bytes: &[u8]) -> Counts {
    let Hand { mut draw, material } = Hand::new(bytes);
    let (mut project, mut history, mut counts) = (Project::default(), History::default(), Counts::default());
    // The states before each step that can be undone, and those behind each that can be made again.
    let (mut before, mut after): (Vec<Project>, Vec<Project>) = (vec![], vec![]);
    if draw.below(8) > 0 {
        let (name, edits, movement) = (String::new(), beginning(), None);
        before.push(copy(&project));
        let begun = history.make(&mut project, Step { name, edits, movement }, &TestKinds);
        assert!(begun.is_ok(), "{begun:?}");
    }
    while !draw.0.is_empty() {
        match draw.below(8) {
            6 => {
                let expected = before.pop();
                let last = copy(&project);
                let told = history.undo(&mut project);
                assert_eq!(told.is_some(), expected.is_some());
                if let Some(mut expected) = expected {
                    // Numbers are not given again.
                    expected.next = project.next;
                    assert!(is_same(&project, &expected), "{project:?}\nis not\n{expected:?}");
                    is_told(&last, &project, &told.expect("a scope"));
                    after.push(last);
                    counts.undone += 1;
                }
                continue;
            }
            7 => {
                let expected = after.pop();
                let last = copy(&project);
                let told = history.redo(&mut project);
                assert_eq!(told.is_some(), expected.is_some());
                if let Some(mut expected) = expected {
                    expected.next = project.next;
                    assert!(is_same(&project, &expected), "{project:?}\nis not\n{expected:?}");
                    is_told(&last, &project, &told.expect("a scope"));
                    before.push(last);
                }
                continue;
            }
            _ => {}
        }
        let is_by_hand = draw.below(16) == 15;
        let edits = draw.step(&project, &material);
        if edits.is_empty() {
            continue;
        }
        if is_by_hand {
            let Some(changed) = by_hand(&project, &edits) else {
                continue;
            };
            project = changed;
            history = History::default();
            before.clear();
            after.clear();
            counts.by_hand += 1;
            counts.wrong += usize::from(project.check(&TestKinds).is_err());
            leaves_the_rest(&project);
            counts.weigh(&project);
            continue;
        }
        let (old, told) = (copy(&project), format!("{edits:?}"));
        let kinds: BTreeSet<String> = edits.iter().map(kind).collect();
        let expected = plainly(&project, &edits);
        let step = Step {
            name: String::new(),
            edits,
            movement: None,
        };
        match history.make(&mut project, step, &TestKinds) {
            Ok(scope) => {
                let expected = expected.unwrap_or_else(|| panic!("not refused: {told}\nof {old:?}"));
                assert_eq!(project.next, expected.next, "the next number after {told}");
                assert!(
                    is_same(&project, &expected),
                    "{project:?}\nis not\n{expected:?}\nafter {told}"
                );
                is_told(&old, &project, &scope);
                leaves_the_rest(&project);
                before.push(old);
                after.clear();
                counts.made += 1;
                for kind in kinds {
                    counts.kinds.entry(kind).or_default()[0] += 1;
                }
            }
            Err(refused) => {
                assert!(expected.is_none(), "refused as {refused:?}: {told}\nof {old:?}");
                assert!(is_same(&project, &old), "{project:?}\nis not\n{old:?}\nafter {told}");
                counts.refused += 1;
                for kind in kinds {
                    counts.kinds.entry(kind).or_default()[1] += 1;
                }
            }
        }
    }
    counts
}

/// The way back to nothing, and forth again.
pub fn all_the_way(project: &mut Project, history: &mut History) {
    let last = copy(project);
    while history.undo(project).is_some() {}
    let nothing = Project {
        next: project.next,
        ..Project::default()
    };
    assert_eq!(*project, nothing);
    while history.redo(project).is_some() {}
    assert_eq!(*project, last);
}

pub fn is_refused(refused: &Refused) -> bool {
    !matches!(refused, Refused::Memory)
}

/// A project that has grown by some steps, and one more, which is drawn anew each time that it is asked for, as edits have no
/// copies.
pub struct Grown {
    project: Project,
    material: Material,
    rest: Vec<u8>,
}

impl Grown {
    pub fn new(bytes: &[u8]) -> Self {
        let Hand { mut draw, material } = Hand::new(bytes);
        let mut project = Project::default();
        let mut begun = beginning();
        project.apply(&mut begun, &TestKinds).expect("a beginning");
        for _ in 0..draw.below(8) {
            let mut edits = draw.step(&project, &material);
            _ = project.apply(&mut edits, &TestKinds);
        }
        let rest = draw.0.to_vec();
        Self {
            project,
            material,
            rest,
        }
    }

    pub fn project(&self) -> Project {
        copy(&self.project)
    }

    pub fn step(&self) -> Step {
        Step {
            name: String::new(),
            edits: Draw(&self.rest).step(&self.project, &self.material),
            movement: Some(1),
        }
    }
}
