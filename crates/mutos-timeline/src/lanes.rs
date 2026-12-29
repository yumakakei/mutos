// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The timeline (docs/DESIGN.md §3.3, §4): the lanes, what they go by, and the scales and rows from which these and their notes
//! are made; and whether all of it is right.

use std::collections::TryReserveError;
use std::fmt;

use mutos_graph::{Constant, Id, Name, Output, Role, Space, Table, Weight};
use mutos_math::dd::DoubleDouble;

use crate::clips::{Audio, Clip, ClipFault, Position, TakeFault};
use crate::control::{ControlFault, Points};
use crate::notes::{ChannelControl, NoteController, NoteFault, Notes};
use crate::{
    Beats, Clock, Guide, GuideContent, Letter, MapError, MetreMap, Note, Pitch, Rational, Rooted, Row, RowFault, Scale,
    ScaleFault, Seconds, Spelling, Statement, Steps, Tuning,
};

/// The timeline of a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timeline {
    /// The scales, chords and tunings that anything here tells by their numbers.
    pub scales: Table<Id, Scale>,
    /// The lists of other values that rows put into an order.
    pub steps: Table<Id, Steps>,
    /// The rows.
    pub rows: Table<Id, Row>,
    /// The forms of the rows that the music has.
    pub statements: Table<Id, Statement>,
    /// What lanes go by.
    pub guides: Table<Id, Guide>,
    /// Which of these the lanes go by that do not tell it.
    pub goes_by: Table<Role, Id>,
    /// The lanes. What a lane holds goes into the graph at the node that has its number.
    pub lanes: Table<Id, Lane>,
    /// The numbers of the lanes, from the uppermost on the screen down.
    pub order: Vec<Id>,
}

/// A lane.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    /// What the user calls it, as by the instrument that it plays.
    pub name: String,
    /// The picture that stands beside its name: one of MUTOS's own, by the name of that. A later version may have some that
    /// this one does not know.
    pub icon: Option<Name>,
    /// The guides that it goes by, each for a role, or by none, where the others go by one. For a role that is not told here, it
    /// goes by that of the whole timeline.
    pub goes_by: Table<Role, Option<Id>>,
    /// What it holds.
    pub content: Content,
}

/// What a lane holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// Notes.
    Notes(Notes),
    /// Values of a space.
    Control(Control),
    /// Clips of audio.
    Audio(Audio),
    /// Marks, which are read and not heard: words, chords as they are written, letters for rehearsals, sections.
    Marks(Table<Id, Mark>),
}

/// What a lane of values holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// The space of its values.
    pub space: Space,
    /// Its points.
    pub points: Points,
}

/// A mark.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Where it stands, or begins.
    pub at: Beats,
    /// How long that lasts to which it belongs; 0 of one that belongs to a place alone.
    pub length: Beats,
    /// What it is: `lyric`, `rehearsal`, `section`, or another name.
    pub sort: Name,
    /// What it says.
    pub says: Constant,
}

impl Lane {
    /// What its node in the graph gives; none of a lane of marks.
    #[must_use]
    pub fn output(&self) -> Option<Output> {
        match &self.content {
            Content::Notes(_) => Some(Output::Notes),
            Content::Control(control) => Some(Output::Control(control.space.clone())),
            Content::Audio(audio) => Some(Output::Audio(Some(audio.layout.clone()))),
            Content::Marks(_) => None,
        }
    }
}

/// The maps of a timeline that is right, by the numbers of the guides from which they are made.
#[derive(Clone, Debug, Default)]
pub struct Maps {
    /// How beats fall on seconds by each tempo.
    pub clocks: Table<Id, Clock>,
    /// The bars of each guide of metres.
    pub metres: Table<Id, MetreMap>,
}

/// Why a timeline cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It is wrong at these places, at least one.
    Problems(Vec<Problem>),
    /// There is no memory to look at it.
    Memory,
}

impl From<TryReserveError> for Refusal {
    fn from(_: TryReserveError) -> Self {
        Self::Memory
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Problems(problems) => write!(f, "the timeline has {} problems", problems.len()),
            Self::Memory => write!(f, "there is no memory to check the timeline"),
        }
    }
}

impl std::error::Error for Refusal {}

/// Something wrong with a timeline.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Problem {
    /// The scale has a fault.
    Scale(Id, ScaleFault),
    /// The list of values has none, or one that is none of its space.
    Steps(Id, RowFault),
    /// The row has a fault.
    Row(Id, RowFault),
    /// There is no row of the number that the statement tells.
    NoRow(Id),
    /// The points of a guide make no map.
    Map(Id, MapError),
    /// There is no scale of the number that a guide tells at this beat.
    NoScale(Id, Beats),
    /// The root that a guide has at this beat is infinitely high, or the frequency of its tuning is not finite and above 0.
    Root(Id, Beats),
    /// The sign at this place of a guide raises a note by no finite amount.
    Sign(Id, usize),
    /// A lane, or the whole timeline where none is told, goes by a guide for something that there is not, or that holds
    /// something else. Or the role is none, as it has the name of one of MUTOS's own and is another.
    Role(Option<Id>, Role),
    /// More than one thing has this number.
    Number(Id),
    /// The order of the lanes has this number more than once, or not at all, or there is no lane of it.
    Order(Id),
    /// The point of a control at this place, in beats or in seconds, has a fault.
    Point(Holder, Rational, ControlFault),
    /// MIDI has no such controller as the layer of this number has.
    Controller(Id, ChannelControl),
    /// The note has a fault.
    Note(Id, NoteFault),
    /// The note stands for a number that no statement of a row has: that at this place of its list.
    Member(Id, usize),
    /// The lane is to be heard by a layer from this beat on that it does not have.
    NoLayer(Id, Beats),
    /// The clip has a fault.
    Clip(Id, ClipFault),
    /// The take has a fault.
    Take(Id, TakeFault),
    /// The clip is to be heard by a take from this second on that it does not have, or the fade into that has a fault.
    Choice(Id, Seconds),
    /// The clip has values for a lane of controls that there is not.
    NoControl {
        /// The clip.
        clip: Id,
        /// The number that no such lane has.
        lane: Id,
    },
    /// The mark ends before it begins, or where there is no fraction any more.
    Mark(Id),
}

impl Problem {
    /// How much of the project it keeps from being computed. That a number comes twice concerns all that speaks of it. All else
    /// concerns some lanes, or none that is heard: [`Timeline::rest`] tells which.
    #[must_use]
    pub const fn weight(&self) -> Weight {
        match self {
            Self::Number(_) => Weight::Whole,
            _ => Weight::Part,
        }
    }

    /// Whether what has it is heard otherwise than it should be. For which number of a row a note stands is not heard, nor are
    /// marks, and a clip is heard without the values that it has for a lane that is not there.
    const fn is_heard(&self) -> bool {
        !matches!(self, Self::Member(..) | Self::NoControl { .. } | Self::Mark(_))
    }
}

/// What can be heard of a timeline.
#[derive(Clone, Debug)]
pub struct Heard {
    /// Its maps, without those of guides in which something is wrong.
    pub maps: Maps,
    /// The lanes that cannot be heard as they should be, in the order of their numbers: something in them is wrong, or nothing
    /// tells when or how high they sound, as the guide is not there or something is wrong with it.
    pub silent: Vec<Id>,
    /// What is wrong, each thing once.
    pub aside: Vec<Problem>,
}

/// What a point of a control belongs to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    /// A lane.
    Lane(Id),
    /// A layer of notes, whose channel it drives.
    Layer(Id, ChannelControl),
    /// A note.
    Note(Id, NoteController),
    /// A clip, which has the values for a lane.
    Clip {
        /// The clip.
        clip: Id,
        /// The lane.
        lane: Id,
    },
    /// The level of a clip.
    Level(Id),
}

/// Something in a lane that can be looked at by itself, as nothing else there tells of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// A note of a layer.
    Note(Id, Id),
    /// A control of a layer.
    Control(Id, ChannelControl),
    /// A point of a lane of values.
    Point(Beats),
    /// A clip.
    Clip(Id),
    /// A mark.
    Mark(Id),
}

/// What a check has found so far.
#[derive(Default)]
struct Findings {
    problems: Vec<Problem>,
    /// The guides of tunings of which one is none.
    out_of_tune: Vec<Id>,
    /// Every number that something has.
    numbers: Vec<Id>,
}

impl Findings {
    fn add(&mut self, problems: impl IntoIterator<Item = Problem>) -> Result<(), TryReserveError> {
        problems.into_iter().try_for_each(|problem| {
            self.problems.try_reserve(1)?;
            self.problems.push(problem);
            Ok(())
        })
    }

    fn number<T>(&mut self, things: &Table<Id, T>) -> Result<(), TryReserveError> {
        self.numbers.try_reserve(things.len())?;
        self.numbers.extend(things.entries().iter().map(|(id, _)| *id));
        Ok(())
    }

    fn points<T: Into<Rational>>(
        &mut self,
        holder: &Holder,
        faults: impl Iterator<Item = (T, ControlFault)>,
    ) -> Result<(), TryReserveError> {
        self.add(faults.map(|(at, fault)| Problem::Point(holder.clone(), at.into(), fault)))
    }

    /// A control of a layer.
    fn control(&mut self, layer: Id, control: &ChannelControl, points: &Points) -> Result<(), TryReserveError> {
        let wrong = !control.controller.is_one();
        self.add(wrong.then(|| Problem::Controller(layer, control.clone())))?;
        self.points(
            &Holder::Layer(layer, control.clone()),
            control.controller.faults(points),
        )
    }

    /// All problems, each once, those of numbers that come twice among them.
    fn all(self) -> Result<Vec<Problem>, TryReserveError> {
        let Self {
            mut problems,
            mut numbers,
            ..
        } = self;
        numbers.sort_unstable();
        let twice = numbers.windows(2).filter(|pair| pair[0] == pair[1]);
        problems.try_reserve(twice.clone().count())?;
        problems.extend(twice.map(|pair| Problem::Number(pair[0])));
        problems.sort_unstable();
        problems.dedup();
        Ok(problems)
    }

    /// Refuses, if there is any problem, all of them.
    fn end(self) -> Result<(), Refusal> {
        let problems = self.all()?;
        if problems.is_empty() {
            Ok(())
        } else {
            Err(Refusal::Problems(problems))
        }
    }
}

impl Mark {
    /// Whether it ends before it begins, or where there is no fraction any more.
    fn is_wrong(&self) -> bool {
        self.length < Beats::ZERO || self.at.checked_add(self.length).is_none()
    }
}

impl Timeline {
    /// Looks whether the timeline is right, and gives its maps. This takes a time in proportion to its size, but for the
    /// sorting of its numbers.
    ///
    /// # Errors
    ///
    /// Where something is wrong, all of it, each once, but for the points of a tempo or of metres, of which the first fault is
    /// told. Or where there is no memory to look at it.
    pub fn check(&self) -> Result<Maps, Refusal> {
        let (maps, _, found) = self.look()?;
        found.end().map(|()| maps)
    }

    /// What can be heard of the timeline, where something may be wrong with it, or where a later version has written what this
    /// one does not know. It takes no more time than [`Self::check`], but for the notes of lanes whose tuning is not told.
    ///
    /// # Errors
    ///
    /// Where a number comes twice: all that is wrong. Or where there is no memory to look at it.
    pub fn rest(&self) -> Result<Heard, Refusal> {
        let (maps, silent, found) = self.look()?;
        let aside = found.all()?;
        if aside.iter().any(|problem| problem.weight() == Weight::Whole) {
            return Err(Refusal::Problems(aside));
        }
        Ok(Heard { maps, silent, aside })
    }

    /// The number that nothing here has, though something tells of it, where that is what a problem finds. Whoever knows that
    /// something else has it, as what a later version has written, knows that nothing is wrong.
    #[must_use]
    pub fn missing(&self, problem: &Problem) -> Option<Id> {
        let scale_at = |guide: &Id, at: &Beats| match &self.guides.get(guide)?.content {
            GuideContent::Harmony(points) => points.get(at)?.as_ref().map(|rooted| rooted.scale),
            GuideContent::Tuning(points) => points.get(at)?.as_ref().map(|tuned| tuned.scale),
            _ => None,
        };
        let lanes = || self.lanes.entries().iter().map(|(_, lane)| &lane.content);
        match problem {
            Problem::Row(id, RowFault::Unknown) => self.rows.get(id).map(|row| row.of),
            Problem::NoRow(id) => self.statements.get(id).map(|statement| statement.row),
            Problem::NoScale(guide, at) => scale_at(guide, at),
            Problem::Role(lane, role) => {
                let guide = match lane {
                    None => self.goes_by.get(role).copied(),
                    Some(lane) => *self.lanes.get(lane)?.goes_by.get(role)?,
                };
                guide.filter(|guide| self.guides.get(guide).is_none())
            }
            Problem::Member(note, at) => {
                let mut layers = lanes().filter_map(|content| match content {
                    Content::Notes(notes) => Some(notes.layers.entries()),
                    _ => None,
                });
                let note = layers.find_map(|layers| layers.iter().find_map(|(_, layer)| layer.notes.get(note)))?;
                let told = note.rows.get(*at)?.statement;
                match self.statements.get(&told) {
                    None => Some(told),
                    Some(statement) => self.rows.get(&statement.row).is_none().then_some(statement.row),
                }
            }
            Problem::NoLayer(lane, at) => match &self.lanes.get(lane)?.content {
                Content::Notes(notes) => notes.chosen.get(at).copied(),
                _ => None,
            },
            Problem::Choice(clip, at) => {
                let clip = lanes().find_map(|content| match content {
                    Content::Audio(audio) => audio.clips.get(clip),
                    _ => None,
                })?;
                let take = clip.chosen.get(at)?.take;
                clip.takes.get(&take).is_none().then_some(take)
            }
            Problem::Order(lane) | Problem::NoControl { lane, .. } => self.lanes.get(lane).is_none().then_some(*lane),
            _ => None,
        }
    }

    /// The maps, the lanes that cannot be heard as they should be, and all that is wrong.
    fn look(&self) -> Result<(Maps, Vec<Id>, Findings), Refusal> {
        let mut found = Findings::default();
        self.check_scales(&mut found)?;
        self.check_rows(&mut found)?;
        let maps = self.check_guides(&mut found)?;
        self.check_order(&mut found)?;
        found.number(&self.lanes)?;
        let mut silent = Vec::new();
        for (id, lane) in self.lanes.entries() {
            for (role, guide) in lane.goes_by.entries() {
                let right = guide.map_or_else(|| role.is_one(), |guide| self.serves(role, guide));
                found.add((!right).then(|| Problem::Role(Some(*id), role.clone())))?;
            }
            let before = found.problems.len();
            match &lane.content {
                Content::Notes(notes) => self.check_notes(*id, notes, &mut found)?,
                Content::Control(control) => found.points(&Holder::Lane(*id), control.points.faults(&control.space))?,
                Content::Audio(audio) => self.check_clips(audio, &mut found)?,
                Content::Marks(marks) => {
                    found.number(marks)?;
                    let wrong = marks.entries().iter().filter(|(_, mark)| mark.is_wrong());
                    found.add(wrong.map(|(id, _)| Problem::Mark(*id)))?;
                }
            }
            let is_wrong = found.problems[before..].iter().any(Problem::is_heard);
            if is_wrong || self.is_untold(lane, &maps, &found.out_of_tune) {
                silent.try_reserve(1)?;
                silent.push(*id);
            }
        }
        Ok((maps, silent, found))
    }

    /// Whether nothing tells when or how high something in a lane sounds: it lies at a beat, and there is no map of the tempo by
    /// which the lane goes, or its pitch is told by a name, and the tuning is not there or is none.
    fn is_untold(&self, lane: &Lane, maps: &Maps, out_of_tune: &[Id]) -> bool {
        let is_timed = self.clock(maps, lane).is_some();
        match &lane.content {
            Content::Notes(notes) => {
                let is_tuned = self.guide(Some(lane), &Role::Tuning).is_none_or(|guide| {
                    self.serves(&Role::Tuning, guide) && out_of_tune.binary_search(&guide).is_err()
                });
                let is_named = |(_, note): &(Id, Note)| matches!(note.pitch, Some(Pitch::Named { .. }));
                let mut layers = notes.layers.entries().iter().map(|(_, layer)| layer);
                layers.any(|layer| {
                    let is_empty = layer.notes.is_empty() && layer.controls.is_empty();
                    (!is_timed && !is_empty) || (!is_tuned && layer.notes.entries().iter().any(is_named))
                })
            }
            Content::Control(control) => !is_timed && !control.points.0.is_empty(),
            Content::Audio(audio) => {
                let lies_at_a_beat = |(_, clip): &(Id, Clip)| matches!(clip.at, Position::Beat(_));
                !is_timed && audio.clips.entries().iter().any(lies_at_a_beat)
            }
            Content::Marks(_) => false,
        }
    }

    /// Looks at a part of a lane alone, where the rest has been found to be right before. That no number comes twice, this does
    /// not tell. It takes a time in proportion to the size of the part. One that is not there is right.
    ///
    /// # Errors
    ///
    /// As those of [`Self::check`].
    pub fn check_part(&self, lane: Id, part: &Part) -> Result<(), Refusal> {
        let mut found = Findings::default();
        let content = self.lanes.get(&lane).map(|lane| &lane.content);
        match (content, part) {
            (Some(Content::Notes(notes)), Part::Note(layer, id)) => {
                if let Some(note) = notes.layers.get(layer).and_then(|layer| layer.notes.get(id)) {
                    self.check_note(*id, note, &mut found)?;
                }
            }
            (Some(Content::Notes(notes)), Part::Control(id, control)) => {
                if let Some(points) = notes.layers.get(id).and_then(|layer| layer.controls.get(control)) {
                    found.control(*id, control, points)?;
                }
            }
            (Some(Content::Control(control)), Part::Point(at)) => {
                let point = control.points.0.get(at);
                let fault = point.and_then(|point| point.fault(&control.space));
                found.add(fault.map(|fault| Problem::Point(Holder::Lane(lane), at.0, fault)))?;
            }
            (Some(Content::Audio(audio)), Part::Clip(id)) => {
                if let Some(clip) = audio.clips.get(id) {
                    self.check_clip(*id, clip, audio.layout.channels().len(), &mut found)?;
                }
            }
            (Some(Content::Marks(marks)), Part::Mark(id)) => {
                let wrong = marks.get(id).is_some_and(Mark::is_wrong);
                found.add(wrong.then_some(Problem::Mark(*id)))?;
            }
            _ => {}
        }
        found.numbers.clear();
        found.end()
    }

    fn check_scales(&self, found: &mut Findings) -> Result<(), TryReserveError> {
        found.number(&self.scales)?;
        let scales = self.scales.entries().iter();
        found.add(scales.filter_map(|(id, scale)| Some(Problem::Scale(*id, scale.fault()?))))
    }

    fn check_rows(&self, found: &mut Findings) -> Result<(), TryReserveError> {
        found.number(&self.steps)?;
        for (id, steps) in self.steps.entries() {
            let empty = steps.values.is_empty().then_some(RowFault::Empty);
            let values = steps.values.iter().enumerate();
            let wrong = values.filter(|(_, value)| !steps.space.admits(value));
            let faults = empty.into_iter().chain(wrong.map(|(at, _)| RowFault::Number(at)));
            found.add(faults.map(|fault| Problem::Steps(*id, fault)))?;
        }
        found.number(&self.rows)?;
        for (id, row) in self.rows.entries() {
            let Some(count) = self.count_of(row) else {
                found.add([Problem::Row(*id, RowFault::Unknown)])?;
                continue;
            };
            let empty = row.order.is_empty().then_some(RowFault::Empty);
            let is_beyond = |number: u32| usize::try_from(number).map_or(true, |number| number >= count);
            let beyond = row.order.iter().enumerate().filter(|(_, number)| is_beyond(**number));
            let faults = empty.into_iter().chain(beyond.map(|(at, _)| RowFault::Number(at)));
            found.add(faults.map(|fault| Problem::Row(*id, fault)))?;
        }
        found.number(&self.statements)?;
        let statements = self.statements.entries().iter();
        let lost = statements.filter(|(_, statement)| self.rows.get(&statement.row).is_none());
        found.add(lost.map(|(id, _)| Problem::NoRow(*id)))
    }

    /// How many notes or values there are of which a row takes some; none where there is neither a scale nor a list of the
    /// number that it tells.
    #[must_use]
    pub fn count_of(&self, row: &Row) -> Option<usize> {
        let scale = self.scales.get(&row.of).map(|scale| scale.up.len());
        scale.or_else(|| self.steps.get(&row.of).map(|steps| steps.values.len()))
    }

    fn check_guides(&self, found: &mut Findings) -> Result<Maps, Refusal> {
        let mut maps = Maps::default();
        found.number(&self.guides)?;
        for (id, guide) in self.guides.entries() {
            let id = *id;
            match &guide.content {
                GuideContent::Tempo(tempo) => match Clock::new(tempo) {
                    Ok(clock) => _ = maps.clocks.insert(id, clock)?,
                    Err(MapError::Memory) => return Err(Refusal::Memory),
                    Err(error) => found.add([Problem::Map(id, error)])?,
                },
                GuideContent::Metres(points) => match MetreMap::new(points) {
                    Ok(map) => _ = maps.metres.insert(id, map)?,
                    Err(MapError::Memory) => return Err(Refusal::Memory),
                    Err(error) => found.add([Problem::Map(id, error)])?,
                },
                GuideContent::Harmony(points) => {
                    let each = points
                        .entries()
                        .iter()
                        .filter_map(|(at, rooted)| Some((*at, rooted.as_ref()?)));
                    let lost = each
                        .clone()
                        .filter(|(_, rooted)| self.scales.get(&rooted.scale).is_none());
                    found.add(lost.map(|(at, _)| Problem::NoScale(id, at)))?;
                    let is_high = |pitch: &Pitch| matches!(pitch, Pitch::Height { semitones, .. } if !semitones.get().is_finite());
                    let high =
                        each.filter(|(_, rooted)| is_high(&rooted.root) || rooted.bass.as_ref().is_some_and(is_high));
                    found.add(high.map(|(at, _)| Problem::Root(id, at)))?;
                }
                GuideContent::Tuning(points) => {
                    let mut is_wrong = false;
                    for (at, tuned) in points.entries() {
                        let Some(tuned) = tuned else { continue };
                        found.add(match self.scales.get(&tuned.scale) {
                            None => {
                                is_wrong = true;
                                Some(Problem::NoScale(id, *at))
                            }
                            // Whatever else is wrong with it is told of the scale.
                            Some(scale) => {
                                let none = Tuning::new(scale, &tuned.root, &tuned.reference).is_none();
                                is_wrong |= none || scale.fault().is_some();
                                (none && scale.fault().is_none()).then_some(Problem::Root(id, *at))
                            }
                        })?;
                    }
                    if is_wrong {
                        found.out_of_tune.try_reserve(1)?;
                        found.out_of_tune.push(id);
                    }
                }
                GuideContent::Signs(signs) => {
                    let wrong = signs
                        .0
                        .iter()
                        .enumerate()
                        .filter(|(_, sign)| !sign.raises.get().is_finite());
                    found.add(wrong.map(|(at, _)| Problem::Sign(id, at)))?;
                }
            }
        }
        let wrong = self
            .goes_by
            .entries()
            .iter()
            .filter(|(role, guide)| !self.serves(role, *guide));
        found.add(wrong.map(|(role, _)| Problem::Role(None, role.clone())))?;
        Ok(maps)
    }

    /// Whether there is a guide of this number that serves for a role.
    #[must_use]
    pub fn serves(&self, role: &Role, guide: Id) -> bool {
        self.guides.get(&guide).is_some_and(|guide| guide.content.serves(role))
    }

    fn check_order(&self, found: &mut Findings) -> Result<(), TryReserveError> {
        let mut order = Vec::new();
        order.try_reserve_exact(self.order.len())?;
        order.extend_from_slice(&self.order);
        order.sort_unstable();
        // Both lists rise: what stands in one of them alone, or twice in the order, is found by walking along them together.
        let mut lanes = self.lanes.entries().iter().map(|(id, _)| *id).peekable();
        for same in order.chunk_by(|a, b| a == b) {
            let id = same[0];
            while let Some(lane) = lanes.next_if(|lane| *lane < id) {
                found.add([Problem::Order(lane)])?;
            }
            if lanes.next_if_eq(&id).is_none() || same.len() > 1 {
                found.add([Problem::Order(id)])?;
            }
        }
        found.add(lanes.map(Problem::Order))
    }

    fn check_notes(&self, lane: Id, notes: &Notes, found: &mut Findings) -> Result<(), TryReserveError> {
        found.number(&notes.layers)?;
        let choices = notes.chosen.entries().iter();
        let missing = choices.filter(|(_, layer)| notes.layers.get(layer).is_none());
        found.add(missing.map(|(at, _)| Problem::NoLayer(lane, *at)))?;
        for (id, layer) in notes.layers.entries() {
            for (control, points) in layer.controls.entries() {
                found.control(*id, control, points)?;
            }
            found.number(&layer.notes)?;
            for (id, note) in layer.notes.entries() {
                self.check_note(*id, note, found)?;
            }
        }
        Ok(())
    }

    fn check_note(&self, id: Id, note: &Note, found: &mut Findings) -> Result<(), TryReserveError> {
        found.add(note.fault().map(|fault| Problem::Note(id, fault)))?;
        for (controller, gesture) in note.controls.entries() {
            found.points(&Holder::Note(id, controller.clone()), controller.faults(gesture))?;
        }
        let lost = note.rows.iter().enumerate().filter(|(_, member)| {
            let statement = self.statements.get(&member.statement);
            let row = statement.and_then(|statement| self.rows.get(&statement.row));
            row.is_none_or(|row| usize::try_from(member.at).map_or(true, |at| at >= row.order.len()))
        });
        found.add(lost.map(|(at, _)| Problem::Member(id, at)))
    }

    fn check_clips(&self, audio: &Audio, found: &mut Findings) -> Result<(), TryReserveError> {
        found.number(&audio.clips)?;
        let channels = audio.layout.channels().len();
        for (id, clip) in audio.clips.entries() {
            self.check_clip(*id, clip, channels, found)?;
        }
        Ok(())
    }

    fn check_clip(&self, id: Id, clip: &Clip, channels: usize, found: &mut Findings) -> Result<(), TryReserveError> {
        found.add(clip.fault().map(|fault| Problem::Clip(id, fault)))?;
        found.points(&Holder::Level(id), clip.levels.faults(&Space::Decibels))?;
        found.number(&clip.takes)?;
        let takes = clip.takes.entries().iter();
        found.add(takes.filter_map(|(take, content)| Some(Problem::Take(*take, content.fault(channels)?))))?;
        let choices = clip.chosen.entries().iter();
        let wrong = choices.filter(|(_, choice)| clip.takes.get(&choice.take).is_none() || !choice.fade.is_one());
        found.add(wrong.map(|(at, _)| Problem::Choice(id, *at)))?;
        for (lane, points) in clip.controls.entries() {
            let holder = Holder::Clip { clip: id, lane: *lane };
            match self.lanes.get(lane).map(|lane| &lane.content) {
                Some(Content::Control(control)) => found.points(&holder, points.faults(&control.space))?,
                _ => found.add([Problem::NoControl { clip: id, lane: *lane }])?,
            }
        }
        Ok(())
    }

    /// The number of the guide by which a lane goes for a role, or by which one goes that does not tell it.
    #[must_use]
    pub fn guide(&self, lane: Option<&Lane>, role: &Role) -> Option<Id> {
        let own = lane.and_then(|lane| lane.goes_by.get(role));
        own.map_or_else(|| self.goes_by.get(role).copied(), |own| *own)
    }

    fn content(&self, lane: &Lane, role: &Role) -> Option<&GuideContent> {
        let guide = self.guides.get(&self.guide(Some(lane), role)?)?;
        Some(&guide.content)
    }

    /// How the beats of a lane fall on the seconds of the timeline. None where nothing tells it, as the tempo by which the lane
    /// goes is not there, or something is wrong with it.
    #[must_use]
    pub fn clock<'a>(&self, maps: &'a Maps, lane: &Lane) -> Option<&'a Clock> {
        match self.guide(Some(lane), &Role::Tempo) {
            None => Some(&Clock::SECONDS),
            Some(guide) => maps.clocks.get(&guide),
        }
    }

    /// What a lane has for a role at a beat: its key, its scale, its chord; none where it goes by none, or where that has none
    /// there.
    #[must_use]
    pub fn harmony(&self, lane: &Lane, role: &Role, beat: Beats) -> Option<&Rooted> {
        match self.content(lane, role)? {
            GuideContent::Harmony(points) => points.holding(&beat)?.1.as_ref(),
            _ => None,
        }
    }

    /// The tuning of a lane at a beat: twelve equal steps where it goes by none. None where nothing tells it, as the tuning is
    /// not there, or something is wrong with it.
    #[must_use]
    pub fn tuning(&self, lane: &Lane, beat: Beats) -> Option<Tuning<'_>> {
        let Some(guide) = self.guide(Some(lane), &Role::Tuning) else {
            return Some(Tuning::EQUAL);
        };
        let GuideContent::Tuning(points) = &self.guides.get(&guide)?.content else {
            return None;
        };
        match points.holding(&beat).and_then(|(_, tuned)| tuned.as_ref()) {
            None => Some(Tuning::EQUAL),
            Some(tuned) => Tuning::new(self.scales.get(&tuned.scale)?, &tuned.root, &tuned.reference),
        }
    }

    /// How high a note of a lane sounds as it begins, in semitones, 69 being 440 Hz: by the tuning that holds where a score
    /// has it. None of one without a pitch, or whose pitch is told by a name where nothing tells the tuning.
    #[must_use]
    pub fn height(&self, lane: &Lane, note: &Note) -> Option<DoubleDouble> {
        let pitch = note.pitch.as_ref()?;
        let tuning = match pitch {
            Pitch::Named { .. } => self.tuning(lane, note.at)?,
            // It sounds just as high whatever the tuning is.
            Pitch::Height { .. } => Tuning::EQUAL,
        };
        Some(height(pitch, &tuning))
    }

    /// How a note of a lane is written: as it tells itself, or else as the key has it in which it begins. Where there is no key,
    /// it is written as in C major, though it is in none, and where nothing tells the tuning, as in twelve equal steps. None of
    /// a note without a pitch.
    #[must_use]
    pub fn spelling(&self, lane: &Lane, note: &Note) -> Option<Spelling> {
        let pitch = note.pitch.as_ref()?;
        if let Some(spelling) = pitch.spelling() {
            return Some(spelling.clone());
        }
        let tuning = self.tuning(lane, note.at).unwrap_or(Tuning::EQUAL);
        let sounds = height(pitch, &tuning);
        let key = self.harmony(lane, &Role::Key, note.at);
        let key = key.and_then(|key| Some((&key.root, self.scales.get(&key.scale)?)));
        let (middle, no_scale) = (Pitch::natural(Letter::C, 4), Scale::default());
        let (root, scale) = key.unwrap_or((&middle, &no_scale));
        // A root that tells no name has that of the note of C major which it is.
        let named = root.spelling().cloned();
        let named =
            named.unwrap_or_else(|| no_scale.spelling(&Spelling::C, height(root, &tuning) - height(&middle, &tuning)));
        Some(scale.spelling(&named, sounds - height(root, &tuning)))
    }

    /// The number of a row for which a note stands, as a place in the scale or in the list of values from which the row is made;
    /// none where there is no such thing.
    #[must_use]
    pub fn number_of(&self, member: crate::Member) -> Option<u32> {
        let statement = self.statements.get(&member.statement)?;
        let row = self.rows.get(&statement.row)?;
        let among = u32::try_from(self.count_of(row)?)
            .ok()
            .and_then(std::num::NonZeroU32::new)?;
        statement
            .form
            .number(&row.order, among, usize::try_from(member.at).ok()?)
    }
}

fn height(pitch: &Pitch, tuning: &Tuning<'_>) -> DoubleDouble {
    match pitch {
        Pitch::Named { spelling, octave } => tuning.height(spelling, *octave),
        Pitch::Height { semitones, .. } => DoubleDouble::from_f64(semitones.get()),
    }
}
