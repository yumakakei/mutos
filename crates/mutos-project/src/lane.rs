// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The files of the lanes, one for each (docs/DESIGN.md §4.4, §11.4).

use std::fmt::{self, Write as _};

use mutos_edit::Frame;
use mutos_graph::{Constant, Digest, Id, Layout, Name, Real, Space, Table};
use mutos_timeline::{
    Audio, Beats, ChannelControl, Choice, Clip, Content, Control, ControlPoint, Fade, Gesture, Lane, Layer, Mark,
    Member, Note, NoteController, Notes, Played, Points, Position, Rational, Role, Seconds, Span, Take,
};

use crate::kept::{Keeper, Kept, Notice, Read, Unknown, attributes, once};
use crate::music::{
    Driven, DrivenNote, Faded, Lasting, Listed, Point, Pressed, Sounding, beats, controller, fade, list,
    note_controller, pad, pitch, point, seconds, settle, span, told,
};
use crate::reader::{self, Filling, Reader, Whole};
use crate::scales::named;
use crate::values::{Below, Channels, Decimal, Fixed, Kind, Named, digest, fraction, layout, name, real, space};
use crate::words::{Fault, Gathered, Numbering, Page, Stop, Words, Wrong, id, text, whole};

/// What the file of a lane holds.
#[derive(Debug, PartialEq)]
pub struct LaneFile {
    /// The lane's number.
    pub id: Id,
    /// The lane; none of a sort that this version does not know. All of the file is kept then.
    pub lane: Option<Lane>,
    /// What this version does not know.
    pub kept: Kept,
    /// The file as it stands, where the lane is of a sort that is not known.
    whole: Option<String>,
}

/// To what the points belong that come now.
#[derive(Clone)]
pub(crate) enum Holder {
    Lane,
    Note(NoteController, bool),
    Channel(ChannelControl),
    Level,
    Clip(Id),
}

impl Holder {
    /// In how many other lines its points stand.
    const fn level(&self) -> usize {
        match self {
            Self::Lane => 0,
            Self::Channel(_) | Self::Level | Self::Clip(_) => 2,
            Self::Note(..) => 3,
        }
    }

    /// Whether its points lie over seconds.
    const fn is_in_seconds(&self) -> bool {
        matches!(self, Self::Level | Self::Clip(_) | Self::Note(_, true))
    }
}

/// The line above the points, with a blank behind it, but for those of the lane itself.
impl fmt::Display for Holder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lane => Ok(()),
            Self::Note(controller, _) => write!(f, "own {}", DrivenNote(controller)),
            Self::Channel(ChannelControl { channel, controller }) => {
                write!(f, "control {channel} {}", Driven(controller))
            }
            Self::Level => f.write_str("levels"),
            Self::Clip(lane) => write!(f, "values #{lane}"),
        }
    }
}

/// What a lane is, as its first line tells it.
struct Head {
    id: Id,
    name: String,
    icon: Option<Name>,
    sort: Sort,
}

impl Head {
    /// What stands behind the number.
    fn read(id: Id, mut words: Words<'_>) -> Result<(Self, Unknown), Fault> {
        let sort = sort(&mut words)?;
        let (mut called, mut icon) = (None, None);
        let unknown = attributes(words, |attribute, value| match attribute {
            "name" => once(&mut called, text(value)?),
            "icon" => once(&mut icon, name(value)?),
            _ => Ok(false),
        })?;
        let name = called.unwrap_or_default();
        Ok((Self { id, name, icon, sort }, unknown))
    }
}

enum Sort {
    Notes,
    Control(Space),
    Audio(Layout),
    Marks,
}

/// A thing whose lines are being read: its number, its line, itself, and what has come of it.
struct Open<T, Parts> {
    id: Id,
    line: usize,
    thing: T,
    parts: Parts,
}

#[derive(Default)]
struct NoteParts {
    controls: Gathered<NoteController, Gesture>,
    marks: Gathered<Name, Constant>,
}

#[derive(Default)]
struct LayerParts {
    notes: Gathered<Id, Note>,
    controls: Gathered<ChannelControl, Points>,
}

#[derive(Default)]
struct ClipParts {
    takes: Gathered<Id, Take>,
    chosen: Gathered<Seconds, Choice>,
    controls: Gathered<Id, Points<Seconds>>,
    levels: Option<Points<Seconds>>,
}

/// To what a constant belongs that has lines of its own.
enum Target {
    /// To a note, by the name of the mark.
    Note(Name),
    /// To a mark of the lane, which has all but that.
    Mark(Id, Mark),
}

/// The place at which the file is being read.
#[derive(Default)]
struct Place {
    numbers: Numbering,
    keeper: Keeper,
    filling: Option<Filling<Target>>,
    /// The number that the lane has by the name of its file, where that is known.
    named: Option<Id>,
    head: Option<Head>,
    /// The number of a lane whose line cannot be read otherwise, that line, and why. Nothing behind it is read.
    strange: Option<(Id, usize, Fault)>,
    goes_by: Gathered<Role, Option<Id>>,
    /// To what the points belong that come now, and its line; and those that have come.
    holder: Option<(Holder, usize)>,
    in_beats: Gathered<Beats, ControlPoint>,
    in_seconds: Gathered<Seconds, ControlPoint>,
    note: Option<Open<Note, NoteParts>>,
    layer: Option<Open<(), LayerParts>>,
    clip: Option<Open<Clip, ClipParts>>,
    /// What has come of the lane.
    layers: Gathered<Id, Layer>,
    chosen: Gathered<Beats, Id>,
    clips: Gathered<Id, Clip>,
    marks: Gathered<Id, Mark>,
    own: Points,
}

type At<'a> = (usize, Words<'a>);

/// Attributes of which none is known.
fn none(words: Words<'_>) -> Result<Unknown, Fault> {
    attributes(words, |_, _| Ok(false))
}

/// Which number of which statement of a row a note stands for: `#70:5`.
fn member(word: &str) -> Result<Member, Fault> {
    let (statement, at) = word.split_once(':').ok_or(Fault::Word)?;
    Ok(Member {
        statement: id(statement)?,
        at: whole(at)?,
    })
}

struct Placed(Member);

impl fmt::Display for Placed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}:{}", self.0.statement, self.0.at)
    }
}

impl Place {
    /// Gives the points that have come to that to which they belong.
    fn end_points(&mut self) -> Result<(), Stop> {
        let Some((holder, line)) = self.holder.take() else {
            return Ok(());
        };
        let (over_beats, over_seconds) = (Points(self.in_beats.take()?), Points(self.in_seconds.take()?));
        match holder {
            Holder::Lane => self.own = over_beats,
            Holder::Note(controller, in_seconds) => {
                let gesture = if in_seconds {
                    Gesture::Seconds(over_seconds)
                } else {
                    Gesture::Beats(over_beats)
                };
                let note = self.note.as_mut().ok_or(Fault::Place)?;
                note.parts.controls.push(controller, line, gesture)?;
            }
            Holder::Channel(control) => {
                let layer = self.layer.as_mut().ok_or(Fault::Place)?;
                layer.parts.controls.push(control, line, over_beats)?;
            }
            Holder::Level => {
                let clip = self.clip.as_mut().ok_or(Fault::Place)?;
                if clip.parts.levels.replace(over_seconds).is_some() {
                    let what = Fault::Twice;
                    return Err(Stop::At(Wrong { line, what }));
                }
            }
            Holder::Clip(other) => {
                let clip = self.clip.as_mut().ok_or(Fault::Place)?;
                clip.parts.controls.push(other, line, over_seconds)?;
            }
        }
        Ok(())
    }

    fn end_note(&mut self) -> Result<(), Stop> {
        self.end_points()?;
        let Some(mut open) = self.note.take() else {
            return Ok(());
        };
        open.thing.controls = open.parts.controls.take()?;
        open.thing.marks = open.parts.marks.take()?;
        let layer = self.layer.as_mut().ok_or(Fault::Place)?;
        Ok(layer.parts.notes.push(open.id, open.line, open.thing)?)
    }

    fn end_layer(&mut self) -> Result<(), Stop> {
        self.end_note()?;
        let Some(mut open) = self.layer.take() else {
            return Ok(());
        };
        let layer = Layer {
            notes: open.parts.notes.take()?,
            controls: open.parts.controls.take()?,
        };
        Ok(self.layers.push(open.id, open.line, layer)?)
    }

    fn end_clip(&mut self) -> Result<(), Stop> {
        self.end_points()?;
        let Some(mut open) = self.clip.take() else {
            return Ok(());
        };
        open.thing.takes = open.parts.takes.take()?;
        open.thing.chosen = open.parts.chosen.take()?;
        open.thing.controls = open.parts.controls.take()?;
        open.thing.levels = open.parts.levels.unwrap_or_default();
        Ok(self.clips.push(open.id, open.line, open.thing)?)
    }

    fn end(mut self) -> Result<Read<LaneFile>, Stop> {
        self.end_layer()?;
        self.end_clip()?;
        let Head { id, name, icon, sort } = self.head.ok_or(Fault::Missing)?;
        let content = match sort {
            Sort::Notes => Content::Notes(Notes {
                layers: self.layers.take()?,
                chosen: self.chosen.take()?,
            }),
            Sort::Control(space) => Content::Control(Control {
                space,
                points: self.own,
            }),
            Sort::Audio(layout) => Content::Audio(Audio {
                layout,
                clips: self.clips.take()?,
            }),
            Sort::Marks => Content::Marks(self.marks.take()?),
        };
        let goes_by = self.goes_by.take()?;
        let lane = Some(Lane {
            name,
            icon,
            goes_by,
            content,
        });
        let whole = None;
        let read = self.keeper.finish(|kept| LaneFile { id, lane, kept, whole });
        Ok(read?)
    }

    fn sort(&self) -> Result<&Sort, Fault> {
        self.head.as_ref().map(|head| &head.sort).ok_or(Fault::Place)
    }

    fn lane(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        if self.head.is_some() {
            return Err(Fault::Twice.into());
        }
        // Without its number, it is the lane of no node.
        let wrong = |what| Stop::At(Wrong { line: at.0, what });
        let id = words.read(id).map_err(wrong)?;
        if self.named.is_some_and(|named| named != id) {
            return Err(Fault::Lane.into());
        }
        let (head, unknown) = match Head::read(id, words) {
            Err(why) if why.is_of_words() => {
                self.strange = Some((id, at.0, why));
                return Err(wrong(why));
            }
            read => read?,
        };
        self.keeper.thing(0, at, id, unknown)?;
        if matches!(head.sort, Sort::Control(_)) {
            self.holder = Some((Holder::Lane, at.0));
        }
        self.head = Some(head);
        Ok(())
    }

    fn by(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.sort()?;
        // The points of the lane itself may go on behind it.
        if self.layer.is_some() {
            self.end_layer()?;
        }
        if self.clip.is_some() {
            self.end_clip()?;
        }
        let role = Role::of(words.read(name)?);
        let guide = match words.next()? {
            "none" => None,
            word => Some(id(word)?),
        };
        self.keeper
            .told(0, at, (None, format_args!("by {}", role.name())), none(words)?)?;
        Ok(self.goes_by.push(role, at.0, guide)?)
    }

    fn a_layer(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.end_layer()?;
        if !matches!(self.sort()?, Sort::Notes) {
            return Err(Fault::Place.into());
        }
        let id = self.numbers.read(&mut words)?;
        self.keeper.thing(0, at, id, none(words)?)?;
        self.layer = Some(Open {
            id,
            line: at.0,
            thing: (),
            parts: LayerParts::default(),
        });
        Ok(())
    }

    fn a_note(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.end_note()?;
        if self.layer.is_none() {
            return Err(Fault::Place.into());
        }
        let id = self.numbers.read(&mut words)?;
        let (from, length) = (words.read(beats)?, words.read(beats)?);
        let pitch = match words.next()? {
            "-" => None,
            word => Some(pitch(word)?),
        };
        let (mut key, mut late, mut held, mut channel) = (None, None, None, None);
        let (mut velocity, mut release, mut rows) = (None, None, None);
        let unknown = attributes(words, |attribute, value| match attribute {
            "key" => once(&mut key, pad(value)?),
            "late" => once(&mut late, span(value)?),
            "held" => once(&mut held, span(value)?),
            "channel" => once(&mut channel, whole(value)?),
            "velocity" => once(&mut velocity, real(value)?),
            "release" => once(&mut release, real(value)?),
            "rows" => once(&mut rows, list(value, member)?),
            _ => Ok(false),
        })?;
        self.keeper.thing(1, at, id, unknown)?;
        let played = (late.is_some() || held.is_some()).then(|| Played {
            late: late.unwrap_or(Span::Beats(Beats::ZERO)),
            length: held,
        });
        // The middle, as MIDI has it for a keyboard that does not tell how fast a key goes down.
        let velocity = velocity.or(Real::new(0.5));
        let note = Note {
            at: from,
            length,
            played,
            pitch,
            key,
            channel: channel.unwrap_or(0),
            velocity: velocity.unwrap_or(Real::ZERO),
            release: release.unwrap_or(Real::ZERO),
            controls: Table::EMPTY,
            marks: Table::EMPTY,
            rows: rows.unwrap_or_default(),
        };
        self.note = Some(Open {
            id,
            line: at.0,
            thing: note,
            parts: NoteParts::default(),
        });
        Ok(())
    }

    /// The line above the points of a control that is not the lane's own.
    fn points(&mut self, kind: &str, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        if kind == "control" {
            self.end_note()?;
        } else {
            self.end_points()?;
        }
        let around = match kind {
            "own" => self.note.as_ref().map(|open| open.id),
            "control" => self.layer.as_ref().map(|open| open.id),
            _ => self.clip.as_ref().map(|open| open.id),
        };
        let around = around.ok_or(Fault::Place)?;
        let holder = match kind {
            "own" => Holder::Note(note_controller(&mut words)?, false),
            "control" => {
                let channel = words.read(whole)?;
                let controller = controller(&mut words)?;
                Holder::Channel(ChannelControl { channel, controller })
            }
            "levels" => Holder::Level,
            _ => Holder::Clip(words.read(id)?),
        };
        let mut base = None;
        let unknown = attributes(words, |attribute, value| match (attribute, value) {
            ("base", "beats" | "seconds") if kind == "own" => once(&mut base, value == "seconds"),
            _ => Ok(false),
        })?;
        let holder = match holder {
            Holder::Note(controller, _) => Holder::Note(controller, base.unwrap_or(false)),
            holder => holder,
        };
        let level = if kind == "own" { 2 } else { 1 };
        self.keeper.told(level, at, (Some(around), &holder), unknown)?;
        self.holder = Some((holder, at.0));
        Ok(())
    }

    fn point(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        let Some((holder, _)) = &self.holder else {
            return Err(Fault::Place.into());
        };
        let place = words.read(fraction)?;
        let mut point = point(&mut words)?;
        let unknown = none(words)?;
        let within = match holder {
            Holder::Lane => None,
            Holder::Note(..) => self.note.as_ref().map(|open| open.id),
            Holder::Channel(_) => self.layer.as_ref().map(|open| open.id),
            Holder::Level | Holder::Clip(_) => self.clip.as_ref().map(|open| open.id),
        };
        match (holder, self.head.as_ref().map(|head| &head.sort)) {
            (Holder::Lane, Some(Sort::Control(space))) => settle(&mut point, space),
            (Holder::Note(controller, _), _) => settle(&mut point, controller.space()),
            (Holder::Channel(control), _) => settle(&mut point, control.controller.space()),
            (Holder::Level, _) => settle(&mut point, &Space::Decibels),
            // The space is that of the lane, in a file of its own: `LaneFile::settle` looks there.
            _ => {}
        }
        let line = format_args!("{holder} point {}", told(place));
        self.keeper.told(holder.level(), at, (within, line), unknown)?;
        if holder.is_in_seconds() {
            self.in_seconds.push(Seconds(place), at.0, point)?;
        } else {
            self.in_beats.push(Beats(place), at.0, point)?;
        }
        Ok(())
    }

    fn choice(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        let has_notes = matches!(self.sort()?, Sort::Notes);
        if has_notes {
            self.end_layer()?;
        } else {
            self.end_points()?;
        }
        let (place, chosen) = (words.read(fraction)?, words.read(id)?);
        let mut faded = None;
        let unknown = attributes(words, |attribute, value| match attribute {
            "fade" if !has_notes => once(&mut faded, fade(value)?),
            _ => Ok(false),
        })?;
        let line = format_args!("use {}", told(place));
        if has_notes {
            self.keeper.told(0, at, (None, line), unknown)?;
            return Ok(self.chosen.push(Beats(place), at.0, chosen)?);
        }
        let clip = self.clip.as_mut().ok_or(Fault::Place)?;
        self.keeper.told(1, at, (Some(clip.id), line), unknown)?;
        let fade = faded.unwrap_or(Fade::NONE);
        let choice = Choice { take: chosen, fade };
        Ok(clip.parts.chosen.push(Seconds(place), at.0, choice)?)
    }

    fn a_clip(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.end_clip()?;
        if !matches!(self.sort()?, Sort::Audio(_)) {
            return Err(Fault::Place.into());
        }
        let id = self.numbers.read(&mut words)?;
        let position = match words.next()? {
            "beat" => Position::Beat(words.read(beats)?),
            "second" => Position::Second(words.read(seconds)?),
            _ => return Err(Fault::Word.into()),
        };
        let (mut anchor, mut from, mut to, mut level) = (None, None, None, None);
        let (mut fade_in, mut fade_out) = (None, None);
        let unknown = attributes(words, |attribute, value| match attribute {
            "anchor" => once(&mut anchor, seconds(value)?),
            "from" => once(&mut from, seconds(value)?),
            "to" => once(&mut to, seconds(value)?),
            "level" => once(&mut level, real(value)?),
            "in" => once(&mut fade_in, fade(value)?),
            "out" => once(&mut fade_out, fade(value)?),
            _ => Ok(false),
        })?;
        let clip = Clip {
            at: position,
            anchor: anchor.unwrap_or(Seconds::ZERO),
            from: from.unwrap_or(Seconds::ZERO),
            to: to.ok_or(Fault::Missing)?,
            takes: Table::EMPTY,
            chosen: Table::EMPTY,
            level: level.unwrap_or(Real::ZERO),
            levels: Points::default(),
            fade_in: fade_in.unwrap_or(Fade::NONE),
            fade_out: fade_out.unwrap_or(Fade::NONE),
            controls: Table::EMPTY,
        };
        self.keeper.thing(0, at, id, unknown)?;
        self.clip = Some(Open {
            id,
            line: at.0,
            thing: clip,
            parts: ClipParts::default(),
        });
        Ok(())
    }

    fn a_take(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.end_points()?;
        let clip = self.clip.as_mut().ok_or(Fault::Place)?;
        let id = self.numbers.read(&mut words)?;
        let (own, length) = (words.read(seconds)?, words.read(seconds)?);
        let (mut channels, mut from, mut medium): (Option<Vec<u32>>, _, Option<Digest>) = (None, None, None);
        let unknown = attributes(words, |attribute, value| match attribute {
            "channels" => once(&mut channels, list(value, whole)?),
            "from" => once(&mut from, seconds(value)?),
            "medium" => once(&mut medium, digest(value)?),
            _ => Ok(false),
        })?;
        let take = Take {
            medium: medium.ok_or(Fault::Missing)?,
            channels: channels.ok_or(Fault::Missing)?,
            from: from.unwrap_or(Seconds::ZERO),
            at: own,
            length,
        };
        self.keeper.thing(1, at, id, unknown)?;
        Ok(clip.parts.takes.push(id, at.0, take)?)
    }

    /// A mark, of a note or of the lane.
    fn mark(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        let is_own = matches!(self.sort()?, Sort::Marks);
        self.end_points()?;
        if !is_own && self.note.is_none() {
            return Err(Fault::Place.into());
        }
        let target = if is_own {
            let id = self.numbers.read(&mut words)?;
            let (from, length, sort) = (words.read(beats)?, words.read(beats)?, words.read(name)?);
            // It says nothing yet.
            let says = Constant::Thing(id);
            Target::Mark(
                id,
                Mark {
                    at: from,
                    length,
                    sort,
                    says,
                },
            )
        } else {
            Target::Note(words.read(name)?)
        };
        let constant = words.read(reader::told)?;
        let unknown = none(words)?;
        match constant {
            reader::Told::Whole(constant) => self.marked(at, target, constant, unknown),
            reader::Told::Below(parts) => {
                self.filling = Some(Filling::new(target, at, parts, unknown)?);
                Ok(())
            }
        }
    }

    fn marked(&mut self, at: At<'_>, target: Target, constant: Constant, unknown: Unknown) -> Result<(), Stop> {
        match target {
            Target::Note(name) => {
                let note = self.note.as_mut().ok_or(Fault::Place)?;
                let told = format_args!("mark {name}");
                self.keeper.told(2, at, (Some(note.id), told), unknown)?;
                Ok(note.parts.marks.push(name, at.0, constant)?)
            }
            Target::Mark(id, mark) => {
                self.keeper.thing(0, at, id, unknown)?;
                let says = constant;
                Ok(self.marks.push(id, at.0, Mark { says, ..mark })?)
            }
        }
    }
}

/// The sort of a lane, and what more there is to tell of it.
fn sort(words: &mut Words<'_>) -> Result<Sort, Fault> {
    Ok(match words.next()? {
        "notes" => Sort::Notes,
        "control" => Sort::Control(words.read(space)?),
        "audio" => Sort::Audio(words.read(layout)?),
        "marks" => Sort::Marks,
        _ => return Err(Fault::Word),
    })
}

impl Reader for Place {
    type Target = Target;

    const KINDS: &[&str] = &[
        "lane", "by", "layer", "note", "own", "control", "levels", "values", "point", "use", "clip", "take", "mark",
        "numbers",
    ];

    fn keeper(&mut self) -> &mut Keeper {
        &mut self.keeper
    }

    fn filling(&mut self) -> &mut Option<Filling<Target>> {
        &mut self.filling
    }

    fn level(&self, kind: &str) -> Option<usize> {
        let sort = self.head.as_ref().map(|head| &head.sort)?;
        match (kind, sort) {
            ("by", _) | ("layer" | "use", Sort::Notes) | ("clip", Sort::Audio(_)) | ("mark", Sort::Marks) => Some(0),
            ("note" | "control", _) => self.layer.is_some().then_some(1),
            ("own" | "mark", _) => self.note.is_some().then_some(2),
            ("take" | "levels" | "values" | "use", _) => self.clip.is_some().then_some(1),
            ("point", _) => self.holder.as_ref().map(|(holder, _)| holder.level()),
            _ => None,
        }
    }

    fn known(&mut self, line: usize, kind: &str, words: Words<'_>) -> Result<(), Stop> {
        let at = (line, words);
        match kind {
            "lane" => self.lane(at, words),
            "by" => self.by(at, words),
            "layer" => self.a_layer(at, words),
            "note" => self.a_note(at, words),
            "point" => self.point(at, words),
            "use" => self.choice(at, words),
            "clip" => self.a_clip(at, words),
            "take" => self.a_take(at, words),
            "mark" => self.mark(at, words),
            "numbers" => Err(Fault::Place.into()),
            _ => self.points(kind, at, words),
        }
    }

    fn filled(&mut self, at: At<'_>, target: Target, whole: Whole, unknown: Unknown) -> Result<(), Stop> {
        match whole {
            Whole::Constant(constant) => self.marked(at, target, constant, unknown),
            Whole::Metre(_) => Ok(()),
        }
    }
}

impl LaneFile {
    /// The file of a lane that has nothing which this version does not know.
    #[must_use]
    pub fn new(id: Id, lane: Lane) -> Self {
        let (lane, kept, whole) = (Some(lane), Kept::default(), None);
        Self { id, lane, kept, whole }
    }

    /// Reads the file.
    ///
    /// # Errors
    ///
    /// Where a line stands in nothing, a number comes twice, or the file is not whole. That the lane is right, this does not
    /// tell: `Timeline::check` does.
    pub fn read(text: &str) -> Result<Read<Self>, Wrong> {
        Self::read_with(text, &mut Numbering::default())
    }

    /// Reads the file as someone may have written it by hand: layers, notes, clips and takes without a number get one.
    ///
    /// # Errors
    ///
    /// Likewise.
    pub fn read_with(text: &str, numbers: &mut Numbering) -> Result<Read<Self>, Wrong> {
        Self::read_as(text, numbers, None)
    }

    /// Reads it as that of the lane which has this number, if one is told.
    pub(crate) fn read_as(text: &str, numbers: &mut Numbering, named: Option<Id>) -> Result<Read<Self>, Wrong> {
        let mut place = Place {
            numbers: *numbers,
            named,
            ..Place::default()
        };
        let read = place.read_all(text, "lane");
        if let Some((id, line, why)) = place.strange {
            return Self::of_another_sort(text, id, line, why);
        }
        read?;
        let given = place.numbers;
        let read = place.end().map_err(|stop| stop.at(text.lines().count()))?;
        *numbers = given;
        Ok(read)
    }

    /// The file of a lane whose own line this version cannot read: all of it stays as it is, if it is whole.
    fn of_another_sort(all: &str, id: Id, line: usize, why: Fault) -> Result<Read<Self>, Wrong> {
        if !all.ends_with('\n') {
            let (line, what) = (all.split('\n').count(), Fault::End);
            return Err(Wrong { line, what });
        }
        let copy = || {
            let mut whole = String::new();
            whole.try_reserve_exact(all.len())?;
            whole.push_str(all);
            let mut notices = Vec::new();
            notices.try_reserve_exact(1)?;
            let (why, is_vital) = (Some(why), true);
            notices.push(Notice { line, why, is_vital });
            Ok((Some(whole), notices))
        };
        let (whole, notices) = copy().map_err(|stop: Stop| stop.at(line))?;
        let file = Self {
            id,
            lane: None,
            kept: Kept::default(),
            whole,
        };
        Ok(Read { file, notices })
    }

    /// Takes the values of clips as those of the spaces that the lanes have for which they are.
    pub fn settle(&mut self, space: impl Fn(Id) -> Option<Space>) {
        if let Some(lane) = &mut self.lane {
            settle_clips(lane, space);
        }
    }

    /// Writes the file: of the same contents always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn write(&self) -> Result<String, fmt::Error> {
        let Some(lane) = &self.lane else {
            let whole = self.whole.as_deref().unwrap_or_default();
            let mut all = String::new();
            all.try_reserve_exact(whole.len()).map_err(|_| fmt::Error)?;
            all.push_str(whole);
            return Ok(all);
        };
        Writer { kept: &self.kept }.file(self.id, lane)
    }
}

/// Takes the values of the clips of a lane as those of the spaces that the lanes have for which they are.
pub(crate) fn settle_clips(lane: &mut Lane, space: impl Fn(Id) -> Option<Space>) {
    let Content::Audio(audio) = &mut lane.content else {
        return;
    };
    for (_, clip) in audio.clips.entries_mut() {
        for (lane, points) in clip.controls.entries_mut() {
            let Some(space) = space(*lane) else {
                continue;
            };
            points.0.entries_mut().for_each(|(_, point)| settle(point, &space));
        }
    }
}

/// How the things of a lane are written: with what this version does not know of them.
pub(crate) struct Writer<'a> {
    pub(crate) kept: &'a Kept,
}

impl Writer<'_> {
    pub(crate) fn file(&self, id: Id, lane: &Lane) -> Result<String, fmt::Error> {
        let mut page = Page::new("lane")?;
        self.kept.head(&mut page)?;
        self.kept.before(&mut page, 0, id)?;
        write!(page, "lane #{id} ")?;
        match &lane.content {
            Content::Notes(_) => page.write_str("notes"),
            Content::Control(control) => write!(page, "control {}", Kind(&control.space)),
            Content::Audio(audio) => write!(page, "audio {}", Channels(&audio.layout)),
            Content::Marks(_) => page.write_str("marks"),
        }?;
        named(&mut page, &lane.name)?;
        let icon = |icon: &Name| write!(page, " icon={icon}");
        lane.icon.as_ref().map_or(Ok(()), icon)?;
        self.kept.whole(&mut page, 0, Some(id), "")?;
        for (role, guide) in lane.goes_by.entries() {
            self.by(&mut page, role, *guide)?;
        }
        match &lane.content {
            Content::Notes(notes) => {
                for (id, layer) in notes.layers.entries() {
                    self.layer(&mut page, *id, layer)?;
                }
                for (at, layer) in notes.chosen.entries() {
                    self.layer_choice(&mut page, *at, *layer)?;
                }
            }
            Content::Control(control) => self.points(&mut page, 0, None, &Holder::Lane, &control.points)?,
            Content::Audio(audio) => {
                for (id, clip) in audio.clips.entries() {
                    self.clip(&mut page, *id, clip)?;
                }
            }
            Content::Marks(marks) => {
                for (id, mark) in marks.entries() {
                    self.mark(&mut page, *id, mark)?;
                }
            }
        }
        self.kept.within(&mut page, 0, None, "")?;
        Ok(page.finish())
    }

    /// The guide by which the lane goes for a role, or that it goes by none.
    pub(crate) fn by(&self, page: &mut Page, role: &Role, guide: Option<Id>) -> fmt::Result {
        write!(page, "by {} ", role.name())?;
        match guide {
            Some(guide) => write!(page, "#{guide}"),
            None => page.write_str("none"),
        }?;
        self.kept.whole(page, 0, None, format_args!("by {}", role.name()))
    }

    /// A point of a control, below the line that tells to what it belongs.
    pub(crate) fn point<T: Copy + Ord + Into<Rational>>(
        &self,
        page: &mut Page,
        depth: usize,
        (within, holder): (Option<Id>, &Holder),
        (at, point): (T, &ControlPoint),
    ) -> fmt::Result {
        write!(page, "{:1$}point {2} {3}", "", 2 * depth, told(at), Point(point))?;
        self.kept
            .whole(page, depth, within, format_args!("{holder} point {}", told(at)))
    }

    fn points<T: Copy + Ord + Into<Rational>>(
        &self,
        page: &mut Page,
        depth: usize,
        within: Option<Id>,
        holder: &Holder,
        points: &Points<T>,
    ) -> fmt::Result {
        let mut points = points.0.entries().iter();
        points.try_for_each(|(at, point)| self.point(page, depth, (within, holder), (*at, point)))
    }

    /// A control with its points, in the layer or the clip of a number.
    pub(crate) fn control<T: Copy + Ord + Into<Rational>>(
        &self,
        page: &mut Page,
        within: Id,
        holder: &Holder,
        points: &Points<T>,
    ) -> fmt::Result {
        write!(page, "  {holder}")?;
        self.kept.end(page, Some(within), holder)?;
        self.points(page, 2, Some(within), holder, points)?;
        self.kept.within(page, 2, Some(within), holder)
    }

    pub(crate) fn layer(&self, page: &mut Page, id: Id, layer: &Layer) -> fmt::Result {
        self.kept.before(page, 0, id)?;
        write!(page, "layer #{id}")?;
        self.kept.end(page, Some(id), "")?;
        for (id, note) in layer.notes.entries() {
            self.note(page, *id, note)?;
        }
        for (control, points) in layer.controls.entries() {
            self.control(page, id, &Holder::Channel(control.clone()), points)?;
        }
        self.kept.within(page, 1, Some(id), "")
    }

    /// The layer that is heard from a beat on.
    pub(crate) fn layer_choice(&self, page: &mut Page, at: Beats, layer: Id) -> fmt::Result {
        write!(page, "use {} #{layer}", told(at))?;
        self.kept.whole(page, 0, None, format_args!("use {}", told(at)))
    }

    pub(crate) fn note(&self, page: &mut Page, id: Id, note: &Note) -> fmt::Result {
        self.kept.before(page, 1, id)?;
        write!(page, "  note #{id} {} {} ", told(note.at), told(note.length))?;
        match &note.pitch {
            Some(pitch) => write!(page, "{}", Sounding(pitch)),
            None => page.write_str("-"),
        }?;
        let key = note.key.as_ref();
        key.map_or(Ok(()), |key| write!(page, " key={}", Pressed(key)))?;
        if let Some(Played { late, length }) = note.played {
            // Of one that is neither late nor held otherwise, this alone tells that it is played so.
            if late != Span::Beats(Beats::ZERO) || length.is_none() {
                write!(page, " late={}", Lasting(late))?;
            }
            length.map_or(Ok(()), |length| write!(page, " held={}", Lasting(length)))?;
        }
        if note.channel > 0 {
            write!(page, " channel={}", note.channel)?;
        }
        write!(page, " velocity={}", Decimal(note.velocity.get()))?;
        if note.release != Real::ZERO {
            write!(page, " release={}", Decimal(note.release.get()))?;
        }
        if !note.rows.is_empty() {
            page.write_str(" rows=")?;
            for (at, member) in note.rows.iter().enumerate() {
                write!(page, "{}{}", if at == 0 { "" } else { "," }, Placed(*member))?;
            }
        }
        self.kept.end(page, Some(id), "")?;
        for (controller, gesture) in note.controls.entries() {
            let in_seconds = matches!(gesture, Gesture::Seconds(_));
            let holder = Holder::Note(controller.clone(), in_seconds);
            write!(page, "    {holder}{}", if in_seconds { " base=seconds" } else { "" })?;
            self.kept.end(page, Some(id), &holder)?;
            match gesture {
                Gesture::Beats(points) => self.points(page, 3, Some(id), &holder, points),
                Gesture::Seconds(points) => self.points(page, 3, Some(id), &holder, points),
            }?;
            self.kept.within(page, 3, Some(id), &holder)?;
        }
        for (name, constant) in note.marks.entries() {
            write!(page, "    mark {name} {}", Fixed(constant))?;
            self.kept.end(page, Some(id), format_args!("mark {name}"))?;
            Below(constant, self.kept, Some(id), format_args!("mark {name}")).write(page, 3)?;
            self.kept.within(page, 3, Some(id), format_args!("mark {name}"))?;
        }
        self.kept.within(page, 2, Some(id), "")
    }

    pub(crate) fn mark(&self, page: &mut Page, id: Id, mark: &Mark) -> fmt::Result {
        self.kept.before(page, 0, id)?;
        let Mark { at, length, sort, says } = mark;
        write!(
            page,
            "mark #{id} {} {} {sort} {}",
            told(*at),
            told(*length),
            Fixed(says)
        )?;
        self.kept.end(page, Some(id), "")?;
        Below(says, self.kept, Some(id), format_args!("")).write(page, 1)?;
        self.kept.within(page, 1, Some(id), "")
    }

    /// The line of a clip.
    pub(crate) fn frame(&self, page: &mut Page, id: Id, frame: &Frame) -> fmt::Result {
        write!(page, "clip #{id} ")?;
        match frame.at {
            Position::Beat(beat) => write!(page, "beat {}", told(beat)),
            Position::Second(second) => write!(page, "second {}", told(second)),
        }?;
        let (anchor, from, to) = (told(frame.anchor), told(frame.from), told(frame.to));
        write!(page, " anchor={anchor} from={from} to={to}")?;
        write!(page, " level={}", Decimal(frame.level.get()))?;
        for (name, fade) in ["in", "out"].into_iter().zip(frame.fades) {
            if fade != Fade::NONE {
                write!(page, " {name}={}", Faded(fade))?;
            }
        }
        self.kept.end(page, Some(id), "")
    }

    pub(crate) fn clip(&self, page: &mut Page, id: Id, clip: &Clip) -> fmt::Result {
        self.kept.before(page, 0, id)?;
        self.frame(page, id, &Frame::of(clip))?;
        for (id, take) in clip.takes.entries() {
            self.take(page, *id, take)?;
        }
        for (at, choice) in clip.chosen.entries() {
            self.take_choice(page, id, *at, *choice)?;
        }
        if !clip.levels.0.is_empty() || self.kept.has(Some(id), Holder::Level)? {
            self.control(page, id, &Holder::Level, &clip.levels)?;
        }
        for (lane, points) in clip.controls.entries() {
            self.control(page, id, &Holder::Clip(*lane), points)?;
        }
        self.kept.within(page, 1, Some(id), "")
    }

    pub(crate) fn take(&self, page: &mut Page, id: Id, take: &Take) -> fmt::Result {
        self.kept.before(page, 1, id)?;
        write!(page, "  take #{id} {} {}", told(take.at), told(take.length))?;
        write!(page, " channels={}", Listed(&take.channels))?;
        if take.from != Seconds::ZERO {
            write!(page, " from={}", told(take.from))?;
        }
        write!(page, " medium={}", Named(take.medium))?;
        self.kept.whole(page, 1, Some(id), "")
    }

    /// The take of a clip that is heard from one of its seconds on.
    pub(crate) fn take_choice(&self, page: &mut Page, clip: Id, at: Seconds, choice: Choice) -> fmt::Result {
        write!(page, "  use {} #{}", told(at), choice.take)?;
        if choice.fade != Fade::NONE {
            write!(page, " fade={}", Faded(choice.fade))?;
        }
        self.kept.whole(page, 1, Some(clip), format_args!("use {}", told(at)))
    }
}
