// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Edits as lines (docs/DESIGN.md §11.11): what is done to a project, told in the lines that its files have, so that it can be
//! written down, read again and followed.
//!
//! An edit begins with a line that names the table that it changes, and that in which this lies. Below it stand what comes to
//! stand there, as in the files, with `+` before each line, and what goes, with `-`: no more than the number, the name or the
//! place of that. A lane comes as the whole of its file, behind a line with `=` that has its number.
//!
//! ```text
//! made "Two notes for one"
//! notes #1 #11
//! +  note #12 0 1/2 D4 velocity=0.61
//! +  note #64 1/2 1/2 F4 velocity=0.55
//! -note #13
//! ```

use std::collections::{HashSet, TryReserveError};
use std::fmt::{self, Write as _};

use mutos_edit::{Changes, Edit, Frame, History, Refused, Scope, Step};
use mutos_graph::{By, Constant, Definition, Id, Name, Network, Node, Role, Sink, Table};
use mutos_timeline::{Beats, ChannelControl, Clip, Content, Lane, Layer, Seconds};

use crate::canvas::{self, CanvasFile};
use crate::document::{Beside, Document};
use crate::graph::{self, Ends, GraphFile, sink};
use crate::guides::{self, GuidesFile};
use crate::kept::{Kept, Read, attributes, once};
use crate::lane::{self, Holder, LaneFile};
use crate::manifest;
use crate::meta::{self, MetaFile};
use crate::music::{Driven, beats, controller, seconds, told};
use crate::scales::{self, ScalesFile, named};
use crate::settings::{self, SettingsFile};
use crate::values::{Named, digest, name, slot};
use crate::words::{Fault, Numbering, Page, Quoted, Words, Wrong, id, text, whole};

/// Something that is done to a project.
#[derive(Debug, PartialEq)]
pub enum Deed {
    /// A step is made.
    Made(Step),
    /// The last one is undone, by these edits.
    Undone(Vec<Edit>),
    /// The one that was undone last is made again, by these edits.
    Redone(Vec<Edit>),
}

/// Something that is done to a project, as lines tell of it.
#[derive(Debug, PartialEq)]
pub struct Heard {
    /// What is done.
    pub deed: Deed,
    /// What the lines have that this version does not know, and the lanes of which they tell all.
    beside: Beside,
    whole: HashSet<Id>,
}

impl Heard {
    /// What such lines tell as [`Document::told`] gives.
    ///
    /// # Errors
    ///
    /// Where the lines are not just those that would tell of it: each deed has one form.
    pub fn read(all: &str) -> Result<Self, Wrong> {
        let at = |line: usize| move |what: Fault| Wrong { line, what };
        let is_whole = all.ends_with('\n');
        let whole = all.split_once('\n').filter(|_| is_whole);
        let (first, mut rest) = whole.ok_or(at(all.lines().count().max(1))(Fault::End))?;
        let mut words = Words::new(first);
        let deed = match words.next().map_err(at(1))? {
            "made" => made(words),
            "undone" => words.end().map(|()| Deed::Undone(Vec::new())),
            "redone" => words.end().map(|()| Deed::Redone(Vec::new())),
            _ => Err(Fault::Word),
        };
        let mut heard = Self {
            deed: deed.map_err(at(1))?,
            beside: Beside::default(),
            whole: HashSet::new(),
        };
        let nothing = Kept::default();
        let mut line = 2;
        while !rest.is_empty() {
            let (own, later) = rest.split_at(end_of_edit(rest));
            let at = at(line);
            let (edit, beside) = Lines::new(own).and_then(Lines::edit).map_err(at)?;
            let mut again = Teller::new(&beside, &nothing, Page::bare());
            again.edit(&edit).map_err(|error| at(error.into()))?;
            let again = again.page.finish();
            if again != own {
                let is_same = |(own, again): &(&str, &str)| own == again;
                let same = own.lines().zip(again.lines()).take_while(is_same).count();
                return Err(Wrong {
                    line: line + same,
                    what: Fault::Word,
                });
            }
            // Something may have such a number that this version does not know, and what is new gets one behind it.
            if beside.numbers().any(|id| id.next().is_none()) {
                return Err(at(Fault::Number));
            }
            heard.add(edit, beside).map_err(|error| at(error.into()))?;
            line += own.lines().count();
            rest = later;
        }
        Ok(heard)
    }

    /// Takes the next edit in, and what this version does not know of what that puts in, in the place of what it did not know of
    /// the same before. Of a lane that is put in as a whole, nothing else is left.
    fn add(&mut self, edit: Edit, beside: Beside) -> Result<(), TryReserveError> {
        let mut whole = HashSet::new();
        if matches!(edit, Edit::Lanes(_)) {
            whole.try_reserve(beside.lanes.len())?;
            whole.extend(beside.lanes.entries().iter().map(|(id, _)| *id));
        }
        self.beside.make_room(&beside)?;
        self.beside.join(beside, &whole);
        self.whole.try_reserve(whole.len())?;
        self.whole.extend(whole);
        let (Deed::Made(Step { edits, .. }) | Deed::Undone(edits) | Deed::Redone(edits)) = &mut self.deed;
        push(edits, edit)
    }

    /// Does it to a project, as it has been done to another copy of it, or before the project was lost. It is not looked at what
    /// is wrong then: it was so there. What the lines have that this version does not know, is kept from here on with that to
    /// which it belongs.
    ///
    /// # Errors
    ///
    /// Where the project is another one, so that an edit cannot be made, or there is no memory for it. Then nothing is done.
    pub fn follow(self, document: &mut Document, history: &mut History) -> Result<Scope, Refused> {
        let Self { deed, beside, whole } = self;
        document.kept.make_room(&beside)?;
        let beyond = document.beyond_with(beside.numbers())?;
        let project = &mut document.project;
        let scope = match deed {
            Deed::Made(step) => history.follow(project, step),
            Deed::Undone(edits) => history.undo_by(project, edits),
            Deed::Redone(edits) => history.redo_by(project, edits),
        }?;
        // Nothing else is to get a number that a thing may have which this version does not know. There is one behind each.
        _ = document.pass(beside.numbers().max());
        document.project.beyond = beyond;
        document.kept.join(beside, &whole);
        Ok(scope)
    }
}

impl Document {
    /// The lines of a step that has not been made yet.
    ///
    /// # Errors
    ///
    /// Where there is no memory for them.
    pub fn told(&self, step: &Step) -> Result<String, fmt::Error> {
        let mut page = Page::bare();
        write!(page, "made {}", Quoted(&step.name))?;
        let movement = step.movement;
        movement.map_or(Ok(()), |movement| write!(page, " movement={movement}"))?;
        self.tell(page, step.edits.iter())
    }

    /// The lines of what [`History::undo`] would do; none where there is nothing to undo.
    ///
    /// # Errors
    ///
    /// Where there is no memory for them.
    pub fn told_undone(&self, history: &History) -> Result<Option<String>, fmt::Error> {
        let mut page = Page::bare();
        page.write_str("undone")?;
        history.undoing().map(|edits| self.tell(page, edits)).transpose()
    }

    /// The lines of what [`History::redo`] would do; none where nothing has been undone.
    ///
    /// # Errors
    ///
    /// Where there is no memory for them.
    pub fn told_redone(&self, history: &History) -> Result<Option<String>, fmt::Error> {
        let mut page = Page::bare();
        page.write_str("redone")?;
        history.redoing().map(|edits| self.tell(page, edits)).transpose()
    }

    fn tell<'a>(&self, page: Page, mut edits: impl Iterator<Item = &'a Edit>) -> Result<String, fmt::Error> {
        let nothing = Kept::default();
        let mut teller = Teller::new(&self.kept, &nothing, page);
        teller.page.write_str("\n")?;
        edits.try_for_each(|edit| teller.edit(edit))?;
        Ok(teller.page.finish())
    }
}

fn made(mut words: Words<'_>) -> Result<Deed, Fault> {
    let (name, mut movement, edits) = (words.read(text)?, None, Vec::new());
    let unknown = attributes(words, |attribute, value| match attribute {
        "movement" => once(&mut movement, whole(value)?),
        _ => Ok(false),
    })?;
    if unknown.is_empty() {
        Ok(Deed::Made(Step { name, edits, movement }))
    } else {
        Err(Fault::Surplus)
    }
}

/// Where the lines of an edit end that begin here.
fn end_of_edit(rest: &str) -> usize {
    let mut from = 0;
    loop {
        from += rest[from..].find('\n').map_or(rest.len() - from, |end| end + 1);
        if !rest[from..].starts_with(['+', '-', '=']) {
            return from;
        }
    }
}

/// In which definition something lies, if in one.
struct Of(Option<Id>);

impl fmt::Display for Of {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.map_or(Ok(()), |id| write!(f, " of=#{id}"))
    }
}

/// Someone who tells of edits.
struct Teller<'a> {
    kept: &'a Beside,
    /// What there is of a lane of whose file nothing is unknown.
    nothing: &'a Kept,
    page: Page,
}

impl<'a> Teller<'a> {
    const fn new(kept: &'a Beside, nothing: &'a Kept, page: Page) -> Self {
        Self { kept, nothing, page }
    }

    /// How the things of a lane are written.
    fn lane(&self, id: Id) -> lane::Writer<'a> {
        let kept = self.kept.lanes.get(&id).unwrap_or(self.nothing);
        lane::Writer { kept }
    }

    /// Writes lines, each with the same sign before it.
    fn lines(&mut self, sign: char, write: impl FnOnce(&mut Page) -> fmt::Result) -> fmt::Result {
        let mut own = Page::bare();
        write(&mut own)?;
        let mut lines = own.as_str().lines();
        lines.try_for_each(|line| writeln!(self.page, "{sign}{line}"))
    }

    /// The entries of a table that come and go.
    fn changes<K: Ord, V>(
        &mut self,
        changes: &Changes<K, V>,
        put: impl Fn(&mut Page, &K, &V) -> fmt::Result,
        gone: impl Fn(&mut Page, &K) -> fmt::Result,
    ) -> fmt::Result {
        changes.entries().iter().try_for_each(|(key, value)| match value {
            Some(value) => self.lines('+', |page| put(page, key, value)),
            None => self.lines('-', |page| gone(page, key)),
        })
    }

    fn edit(&mut self, edit: &Edit) -> fmt::Result {
        match edit {
            Edit::Nodes(..)
            | Edit::NodeRows(..)
            | Edit::Settings(..)
            | Edit::NodeGoesBy(..)
            | Edit::Edges(..)
            | Edit::Definitions(_)
            | Edit::Inputs(..)
            | Edit::Outputs(..)
            | Edit::Parameters(..) => self.of_graph(edit),
            Edit::LaneName(..)
            | Edit::LaneGoesBy(..)
            | Edit::Layers(..)
            | Edit::LayerChoices(..)
            | Edit::Notes(..)
            | Edit::LayerControls(..)
            | Edit::LayerPoints(..)
            | Edit::Points(..)
            | Edit::Marks(..) => self.of_lane(edit),
            Edit::Clips(..)
            | Edit::Frame(..)
            | Edit::Takes(..)
            | Edit::TakeChoices(..)
            | Edit::ClipControls(..)
            | Edit::ClipPoints(..) => self.of_clips(edit),
            _ => self.of_others(edit),
        }
    }

    fn of_graph(&mut self, edit: &Edit) -> fmt::Result {
        let names = Table::EMPTY;
        let writer = graph::Writer {
            names: &names,
            kept: &self.kept.graph,
        };
        match edit {
            Edit::Nodes(of, nodes) => {
                writeln!(self.page, "nodes{}", Of(*of))?;
                let put =
                    |page: &mut Page, id: &Id, node: &Node| writer.node(page, usize::from(of.is_some()), *id, node);
                self.changes(nodes, put, |page, id| write!(page, "node #{id}"))
            }
            Edit::NodeRows(of, id, rows) => {
                writeln!(self.page, "node-rows #{id}{}", Of(*of))?;
                let depth = 1 + usize::from(of.is_some());
                rows.iter()
                    .try_for_each(|row| self.lines('+', |page| writer.row(page, depth, *row)))
            }
            Edit::Settings(of, id, settings) => {
                writeln!(self.page, "settings #{id}{}", Of(*of))?;
                let depth = 1 + usize::from(of.is_some());
                let put = |page: &mut Page, slot: &_, setting: &_| writer.setting(page, depth, *id, slot, setting);
                self.changes(settings, put, |page, slot| write!(page, "set {slot:?}"))
            }
            Edit::NodeGoesBy(of, id, guides) => {
                writeln!(self.page, "node-by #{id}{}", Of(*of))?;
                let depth = 1 + usize::from(of.is_some());
                let put = |page: &mut Page, role: &Role, by: &By| writer.by(page, depth, *id, role, by);
                self.changes(guides, put, |page, role| write!(page, "by {}", role.name()))
            }
            Edit::Edges(of, edges) => {
                writeln!(self.page, "edges{}", Of(*of))?;
                let put = |page: &mut Page, sink: &Sink, source: &_| writer.edge(page, *of, sink, source);
                self.changes(edges, put, |page, sink| write!(page, "edge {}", Ends(*of, sink)))
            }
            Edit::Definitions(definitions) => {
                self.page.write_str("definitions\n")?;
                let put = |page: &mut Page, id: &Id, definition: &_| writer.definition(page, *id, definition);
                self.changes(definitions, put, |page, id| write!(page, "definition #{id}"))
            }
            Edit::Inputs(of, inputs) => {
                writeln!(self.page, "inputs #{of}")?;
                let put = |page: &mut Page, name: &Name, input: &_| writer.input(page, *of, name, input);
                self.changes(inputs, put, |page, name| write!(page, "input {name}"))
            }
            Edit::Outputs(of, outputs) => {
                writeln!(self.page, "outputs #{of}")?;
                let put = |page: &mut Page, name: &Name, output: &_| writer.output(page, *of, name, output);
                self.changes(outputs, put, |page, name| write!(page, "output {name}"))
            }
            Edit::Parameters(of, parameters) => {
                writeln!(self.page, "parameters #{of}")?;
                let put = |page: &mut Page, name: &Name, parameter: &_| writer.parameter(page, *of, name, parameter);
                self.changes(parameters, put, |page, name| write!(page, "parameter {name}"))
            }
            _ => Ok(()),
        }
    }

    fn of_lane(&mut self, edit: &Edit) -> fmt::Result {
        match edit {
            Edit::LaneName(id, name, icon) => {
                writeln!(self.page, "lane-name #{id}")?;
                self.lines('+', |page| {
                    page.write_str("lane")?;
                    named(page, name)?;
                    icon.as_ref().map_or(Ok(()), |icon| write!(page, " icon={icon}"))
                })
            }
            Edit::LaneGoesBy(id, guides) => {
                let writer = self.lane(*id);
                writeln!(self.page, "lane-by #{id}")?;
                let put = |page: &mut Page, role: &Role, guide: &_| writer.by(page, role, *guide);
                self.changes(guides, put, |page, role| write!(page, "by {}", role.name()))
            }
            Edit::Layers(id, layers) => {
                let writer = self.lane(*id);
                writeln!(self.page, "layers #{id}")?;
                let put = |page: &mut Page, id: &Id, layer: &_| writer.layer(page, *id, layer);
                self.changes(layers, put, |page, id| write!(page, "layer #{id}"))
            }
            Edit::LayerChoices(id, choices) => {
                let writer = self.lane(*id);
                writeln!(self.page, "layer-choices #{id}")?;
                let put = |page: &mut Page, at: &Beats, layer: &Id| writer.layer_choice(page, *at, *layer);
                self.changes(choices, put, |page, at| write!(page, "use {}", told(*at)))
            }
            Edit::Notes(id, layer, notes) => {
                let writer = self.lane(*id);
                writeln!(self.page, "notes #{id} #{layer}")?;
                let put = |page: &mut Page, id: &Id, note: &_| writer.note(page, *id, note);
                self.changes(notes, put, |page, id| write!(page, "note #{id}"))
            }
            Edit::LayerControls(id, layer, controls) => {
                let writer = self.lane(*id);
                writeln!(self.page, "controls #{id} #{layer}")?;
                let holder = |control: &ChannelControl| Holder::Channel(control.clone());
                let put =
                    |page: &mut Page, control: &_, points: &_| writer.control(page, *layer, &holder(control), points);
                self.changes(controls, put, |page, control| write!(page, "{}", holder(control)))
            }
            Edit::LayerPoints(id, layer, control, points) => {
                let (writer, holder) = (self.lane(*id), Holder::Channel(control.clone()));
                let ChannelControl { channel, controller } = control;
                writeln!(
                    self.page,
                    "control-points #{id} #{layer} {channel} {}",
                    Driven(controller)
                )?;
                let place = (Some(*layer), &holder);
                let put = |page: &mut Page, at: &Beats, point: &_| writer.point(page, 2, place, (*at, point));
                self.changes(points, put, |page, at| write!(page, "point {}", told(*at)))
            }
            Edit::Points(id, points) => {
                let writer = self.lane(*id);
                writeln!(self.page, "points #{id}")?;
                let place = (None, &Holder::Lane);
                let put = |page: &mut Page, at: &Beats, point: &_| writer.point(page, 0, place, (*at, point));
                self.changes(points, put, |page, at| write!(page, "point {}", told(*at)))
            }
            Edit::Marks(id, marks) => {
                let writer = self.lane(*id);
                writeln!(self.page, "marks #{id}")?;
                let put = |page: &mut Page, id: &Id, mark: &_| writer.mark(page, *id, mark);
                self.changes(marks, put, |page, id| write!(page, "mark #{id}"))
            }
            _ => Ok(()),
        }
    }

    fn of_clips(&mut self, edit: &Edit) -> fmt::Result {
        match edit {
            Edit::Clips(lane, clips) => {
                let writer = self.lane(*lane);
                writeln!(self.page, "clips #{lane}")?;
                let put = |page: &mut Page, id: &Id, clip: &_| writer.clip(page, *id, clip);
                self.changes(clips, put, |page, id| write!(page, "clip #{id}"))
            }
            Edit::Frame(lane, id, frame) => {
                let writer = self.lane(*lane);
                writeln!(self.page, "frame #{lane} #{id}")?;
                self.lines('+', |page| writer.frame(page, *id, frame))
            }
            Edit::Takes(lane, clip, takes) => {
                let writer = self.lane(*lane);
                writeln!(self.page, "takes #{lane} #{clip}")?;
                let put = |page: &mut Page, id: &Id, take: &_| writer.take(page, *id, take);
                self.changes(takes, put, |page, id| write!(page, "take #{id}"))
            }
            Edit::TakeChoices(lane, clip, choices) => {
                let writer = self.lane(*lane);
                writeln!(self.page, "take-choices #{lane} #{clip}")?;
                let put = |page: &mut Page, at: &Seconds, choice: &_| writer.take_choice(page, *clip, *at, *choice);
                self.changes(choices, put, |page, at| write!(page, "use {}", told(*at)))
            }
            Edit::ClipControls(lane, clip, controls) => {
                let writer = self.lane(*lane);
                writeln!(self.page, "clip-controls #{lane} #{clip}")?;
                let put =
                    |page: &mut Page, of: &Id, points: &_| writer.control(page, *clip, &Holder::Clip(*of), points);
                self.changes(controls, put, |page, of| write!(page, "values #{of}"))
            }
            Edit::ClipPoints(lane, clip, of, points) => {
                let writer = self.lane(*lane);
                let holder = of.map_or(Holder::Level, Holder::Clip);
                writeln!(self.page, "clip-points #{lane} #{clip} {holder}")?;
                let place = (Some(*clip), &holder);
                let put = |page: &mut Page, at: &Seconds, point: &_| writer.point(page, 2, place, (*at, point));
                self.changes(points, put, |page, at| write!(page, "point {}", told(*at)))
            }
            _ => Ok(()),
        }
    }

    fn of_others(&mut self, edit: &Edit) -> fmt::Result {
        let all = self.kept;
        let of_guides = guides::Writer { kept: &all.guides };
        let of_scales = scales::Writer { kept: &all.scales };
        let of_canvas = canvas::Writer { kept: &all.canvas };
        let of_settings = settings::Writer { kept: &all.settings };
        let of_manifest = manifest::Writer { kept: &all.manifest };
        let of_work = meta::Writer { kept: &all.meta };
        match edit {
            Edit::Scales(scales) => {
                self.page.write_str("scales\n")?;
                let put = |page: &mut Page, id: &Id, scale: &_| of_scales.scale(page, *id, scale);
                self.changes(scales, put, |page, id| write!(page, "scale #{id}"))
            }
            Edit::Steps(steps) => {
                self.page.write_str("steps\n")?;
                let put = |page: &mut Page, id: &Id, steps: &_| of_scales.steps(page, *id, steps);
                self.changes(steps, put, |page, id| write!(page, "steps #{id}"))
            }
            Edit::Rows(rows) => {
                self.page.write_str("rows\n")?;
                let put = |page: &mut Page, id: &Id, row: &_| of_scales.row(page, *id, row);
                self.changes(rows, put, |page, id| write!(page, "row #{id}"))
            }
            Edit::Statements(statements) => {
                self.page.write_str("statements\n")?;
                let put = |page: &mut Page, id: &Id, statement: &_| of_guides.statement(page, *id, *statement);
                self.changes(statements, put, |page, id| write!(page, "statement #{id}"))
            }
            Edit::Guides(guides) => {
                self.page.write_str("guides\n")?;
                let put = |page: &mut Page, id: &Id, guide: &_| of_guides.guide(page, *id, guide);
                self.changes(guides, put, |page, id| write!(page, "guide #{id}"))
            }
            Edit::GoesBy(guides) => {
                self.page.write_str("by\n")?;
                let put = |page: &mut Page, role: &Role, guide: &Id| of_guides.by(page, role, *guide);
                self.changes(guides, put, |page, role| write!(page, "by {}", role.name()))
            }
            Edit::Order(lanes) => {
                self.page.write_str("order\n")?;
                self.lines('+', |page| of_canvas.order(page, lanes))
            }
            Edit::Lanes(lanes) => {
                self.page.write_str("lanes\n")?;
                for (id, lane) in lanes.entries() {
                    let Some(lane) = lane else {
                        writeln!(self.page, "-lane #{id}")?;
                        continue;
                    };
                    writeln!(self.page, "=lane #{id}")?;
                    let file = self.lane(*id).file(*id, lane)?;
                    self.lines('+', |page| page.write_str(&file))?;
                }
                Ok(())
            }
            Edit::Names(names) => {
                self.page.write_str("names\n")?;
                let put = |page: &mut Page, id: &Id, name: &String| write!(page, "name #{id} {}", Quoted(name));
                self.changes(names, put, |page, id| write!(page, "name #{id}"))
            }
            Edit::Places(places) => {
                self.page.write_str("places\n")?;
                let put = |page: &mut Page, id: &Id, place: &_| of_canvas.place(page, *id, *place);
                self.changes(places, put, |page, id| write!(page, "place #{id}"))
            }
            Edit::Project(settings) => {
                self.page.write_str("project\n")?;
                let put = |page: &mut Page, name: &Name, constant: &Constant| of_settings.setting(page, name, constant);
                self.changes(settings, put, |page, name| write!(page, "set {name}"))
            }
            Edit::Media(media) => {
                self.page.write_str("media\n")?;
                let put = |page: &mut Page, own: &_, medium: &_| of_manifest.medium(page, *own, medium);
                self.changes(media, put, |page, own| write!(page, "medium {}", Named(*own)))
            }
            Edit::States(states) => {
                self.page.write_str("states\n")?;
                let put = |page: &mut Page, own: &_, (): &()| of_manifest.state(page, *own);
                self.changes(states, put, |page, own| write!(page, "state {}", Named(*own)))
            }
            Edit::Work(work) => {
                self.page.write_str("work\n")?;
                self.lines('+', |page| of_work.work(page, work))
            }
            _ => Ok(()),
        }
    }
}

/// The lines of one edit.
struct Lines<'a> {
    /// The table that it changes, and what stands behind the name of that.
    table: &'a str,
    words: Words<'a>,
    /// What comes to stand there: the lines of a file, or those of the files of several lanes.
    put: Vec<(Option<Id>, Page)>,
    /// What goes.
    gone: Vec<Words<'a>>,
}

impl<'a> Lines<'a> {
    fn new(own: &'a str) -> Result<Self, Fault> {
        let (first, rest) = own.split_once('\n').ok_or(Fault::End)?;
        let mut words = Words::new(first);
        let table = words.next()?;
        let (mut put, mut gone) = (Vec::new(), Vec::new());
        push(&mut put, (None, Page::bare()))?;
        for line in rest.lines() {
            let (sign, line) = line.split_at_checked(1).ok_or(Fault::Word)?;
            match (sign, put.last_mut()) {
                ("+", Some((_, page))) => writeln!(page, "{line}")?,
                ("-", _) => push(&mut gone, Words::new(line))?,
                _ => {
                    let id = key(Words::new(line), "lane", |words| words.read(id))?;
                    push(&mut put, (Some(id), Page::bare()))?;
                }
            }
        }
        Ok(Self {
            table,
            words,
            put,
            gone,
        })
    }

    /// The entries that come to stand in a table, and those that go, which their lines tell by a word and their keys.
    fn changes<K: Ord, V>(
        &self,
        put: Table<K, V>,
        word: &str,
        read: impl Fn(&mut Words<'a>) -> Result<K, Fault>,
    ) -> Result<Changes<K, V>, Fault> {
        let mut all = Vec::new();
        all.try_reserve_exact(put.len() + self.gone.len())?;
        all.extend(put.into_entries().into_iter().map(|(key, value)| (key, Some(value))));
        for words in &self.gone {
            all.push((key(*words, word, &read)?, None));
        }
        Changes::new(all).ok_or(Fault::Twice)
    }

    /// What comes to stand, as a file of this form has it, behind some lines that such a file has before it.
    fn file<T>(
        &self,
        form: &str,
        before: impl fmt::Display,
        read: impl FnOnce(&str) -> Result<Read<T>, Wrong>,
    ) -> Result<T, Fault> {
        let mut page = Page::new(form)?;
        write!(page, "{before}")?;
        for (_, put) in &self.put {
            page.write_str(put.as_str())?;
        }
        read(&page.finish()).map(|read| read.file).map_err(|wrong| wrong.what)
    }

    /// The edit, and what this version does not know of what it puts in.
    fn edit(self) -> Result<(Edit, Beside), Fault> {
        match self.table {
            "nodes" | "node-rows" | "settings" | "node-by" | "edges" => self.of_network(),
            "definitions" | "inputs" | "outputs" | "parameters" => self.of_definitions(),
            "lane-name" | "lane-by" | "layers" | "layer-choices" | "marks" | "points" => self.of_lane(),
            "notes" | "controls" | "control-points" => self.of_layer(),
            "clips" | "frame" | "takes" | "take-choices" | "clip-controls" | "clip-points" => self.of_clips(),
            "lanes" => self.lanes(),
            _ => self.of_others(),
        }
    }

    fn of_network(self) -> Result<(Edit, Beside), Fault> {
        let mut words = self.words;
        let node = match self.table {
            "nodes" | "edges" => None,
            _ => Some(words.read(id)?),
        };
        let mut of = None;
        let unknown = attributes(words, |attribute, value| match attribute {
            "of" => once(&mut of, id(value)?),
            _ => Ok(false),
        })?;
        if !unknown.is_empty() {
            return Err(Fault::Surplus);
        }
        let mut file = self.file("graph", Before { of, node }, numbered(GraphFile::read_with))?;
        let network = match of {
            None => &mut file.graph.network,
            Some(id) => &mut file.graph.definitions.get_mut(&id).ok_or(Fault::Place)?.network,
        };
        let Network { nodes, edges } = std::mem::take(network);
        let edit = match (self.table, node) {
            ("nodes", _) => Edit::Nodes(of, self.changes(nodes, "node", |words| words.read(id))?),
            ("edges", _) => Edit::Edges(
                of,
                self.changes(edges, "edge", |words| words.read(|word| sink(word, of)))?,
            ),
            (table, Some(own)) => {
                let mut nodes = nodes;
                let node = nodes.remove(&own).ok_or(Fault::Place)?;
                match table {
                    "node-rows" => Edit::NodeRows(of, own, node.rows),
                    "node-by" => Edit::NodeGoesBy(of, own, self.changes(node.goes_by, "by", role)?),
                    _ => Edit::Settings(of, own, self.changes(node.settings, "set", |words| words.read(slot))?),
                }
            }
            _ => return Err(Fault::Word),
        };
        let graph = file.kept;
        Ok((
            edit,
            Beside {
                graph,
                ..Beside::default()
            },
        ))
    }

    fn of_definitions(self) -> Result<(Edit, Beside), Fault> {
        let mut words = self.words;
        let of = if self.table == "definitions" {
            None
        } else {
            Some(words.read(id)?)
        };
        words.end()?;
        let file = self.file("graph", Before { of, node: None }, numbered(GraphFile::read_with))?;
        let mut definitions = file.graph.definitions;
        let edit = match of {
            None => Edit::Definitions(self.changes(definitions, "definition", |words| words.read(id))?),
            Some(own) => {
                let Definition {
                    inputs,
                    outputs,
                    parameters,
                    ..
                } = definitions.remove(&own).ok_or(Fault::Place)?;
                let read = |words: &mut Words<'a>| words.read(name);
                match self.table {
                    "inputs" => Edit::Inputs(own, self.changes(inputs, "input", read)?),
                    "outputs" => Edit::Outputs(own, self.changes(outputs, "output", read)?),
                    _ => Edit::Parameters(own, self.changes(parameters, "parameter", read)?),
                }
            }
        };
        let graph = file.kept;
        Ok((
            edit,
            Beside {
                graph,
                ..Beside::default()
            },
        ))
    }

    /// A lane with what comes to stand in it, and what is not known of that.
    fn in_lane(&self, before: impl fmt::Display) -> Result<(Lane, Kept), Fault> {
        let LaneFile { lane, kept, .. } = self.file("lane", before, numbered(LaneFile::read_with))?;
        Ok((lane.ok_or(Fault::Word)?, kept))
    }

    fn of_lane(self) -> Result<(Edit, Beside), Fault> {
        let mut words = self.words;
        let own = words.read(id)?;
        words.end()?;
        if self.table == "lane-name" {
            return Ok((self.lane_name(own)?, Beside::default()));
        }
        let (lane, kept) = match self.table {
            "layers" | "layer-choices" => self.in_lane(format_args!("lane #{own} notes\n")),
            // Of which space its values are, tells nothing here.
            "points" => self.in_lane(format_args!("lane #{own} control level\n")),
            _ => self.in_lane(format_args!("lane #{own} marks\n")),
        }?;
        let edit = match (self.table, lane.content) {
            ("lane-by", _) => Edit::LaneGoesBy(own, self.changes(lane.goes_by, "by", role)?),
            ("layers", Content::Notes(notes)) => {
                Edit::Layers(own, self.changes(notes.layers, "layer", |words| words.read(id))?)
            }
            ("layer-choices", Content::Notes(notes)) => {
                Edit::LayerChoices(own, self.changes(notes.chosen, "use", |words| words.read(beats))?)
            }
            ("points", Content::Control(control)) => {
                Edit::Points(own, self.changes(control.points.0, "point", |words| words.read(beats))?)
            }
            ("marks", Content::Marks(marks)) => Edit::Marks(own, self.changes(marks, "mark", |words| words.read(id))?),
            _ => return Err(Fault::Word),
        };
        Ok((edit, Beside::of_lane(own, kept)?))
    }

    fn lane_name(&self, own: Id) -> Result<Edit, Fault> {
        let mut words = Words::new(self.put.first().map_or("", |(_, page)| page.as_str().trim_end()));
        let (mut called, mut icon) = (None, None);
        if words.next()? != "lane" {
            return Err(Fault::Word);
        }
        attributes(words, |attribute, value| match attribute {
            "name" => once(&mut called, text(value)?),
            "icon" => once(&mut icon, name(value)?),
            _ => Ok(false),
        })?;
        Ok(Edit::LaneName(own, called.unwrap_or_default(), icon))
    }

    fn of_layer(self) -> Result<(Edit, Beside), Fault> {
        let mut words = self.words;
        let (own, layer) = (words.read(id)?, words.read(id)?);
        let before = format_args!("lane #{own} notes\nlayer #{layer}\n");
        let control = if self.table == "control-points" {
            let (channel, controller) = (words.read(whole)?, controller(&mut words)?);
            Some(ChannelControl { channel, controller })
        } else {
            None
        };
        words.end()?;
        let (lane, kept) = match &control {
            Some(control) => self.in_lane(format_args!("{before}{}\n", Holder::Channel(control.clone()))),
            None => self.in_lane(before),
        }?;
        let Content::Notes(mut notes) = lane.content else {
            return Err(Fault::Word);
        };
        let Layer { notes, mut controls } = notes.layers.remove(&layer).ok_or(Fault::Place)?;
        let edit = match control {
            Some(control) => {
                let points = controls.remove(&control).ok_or(Fault::Place)?;
                let points = self.changes(points.0, "point", |words| words.read(beats))?;
                Edit::LayerPoints(own, layer, control, points)
            }
            None if self.table == "notes" => {
                Edit::Notes(own, layer, self.changes(notes, "note", |words| words.read(id))?)
            }
            None => {
                let read = |words: &mut Words<'a>| {
                    let (channel, controller) = (words.read(whole)?, controller(words)?);
                    Ok(ChannelControl { channel, controller })
                };
                Edit::LayerControls(own, layer, self.changes(controls, "control", read)?)
            }
        };
        Ok((edit, Beside::of_lane(own, kept)?))
    }

    fn of_clips(self) -> Result<(Edit, Beside), Fault> {
        let mut words = self.words;
        let own = words.read(id)?;
        let clip = if self.table == "clips" {
            None
        } else {
            Some(words.read(id)?)
        };
        let mut holder = None;
        if self.table == "clip-points" {
            holder = Some(match words.next()? {
                "levels" => Holder::Level,
                "values" => Holder::Clip(words.read(id)?),
                _ => return Err(Fault::Word),
            });
        }
        words.end()?;
        let before = format_args!("lane #{own} audio mono\n");
        let (lane, kept) = match (&holder, clip) {
            (Some(holder), Some(clip)) => self.in_lane(format_args!("{before}clip #{clip} beat 0 to=1\n{holder}\n")),
            (_, Some(clip)) if self.table != "frame" => {
                self.in_lane(format_args!("{before}clip #{clip} beat 0 to=1\n"))
            }
            _ => self.in_lane(before),
        }?;
        let Content::Audio(mut audio) = lane.content else {
            return Err(Fault::Word);
        };
        let edit = match clip {
            None => Edit::Clips(own, self.changes(audio.clips, "clip", |words| words.read(id))?),
            Some(id) => {
                let clip = audio.clips.remove(&id).ok_or(Fault::Place)?;
                self.of_clip(own, id, holder, clip)?
            }
        };
        Ok((edit, Beside::of_lane(own, kept)?))
    }

    fn of_clip(&self, lane: Id, own: Id, holder: Option<Holder>, clip: Clip) -> Result<Edit, Fault> {
        let mut clip = clip;
        Ok(match (self.table, holder) {
            ("frame", _) => Edit::Frame(lane, own, Frame::of(&clip)),
            ("takes", _) => Edit::Takes(lane, own, self.changes(clip.takes, "take", |words| words.read(id))?),
            ("take-choices", _) => Edit::TakeChoices(
                lane,
                own,
                self.changes(clip.chosen, "use", |words| words.read(seconds))?,
            ),
            ("clip-controls", _) => Edit::ClipControls(
                lane,
                own,
                self.changes(clip.controls, "values", |words| words.read(id))?,
            ),
            (_, Some(holder)) => {
                let (of, points) = match holder {
                    Holder::Clip(of) => (Some(of), clip.controls.remove(&of).ok_or(Fault::Place)?),
                    _ => (None, clip.levels),
                };
                Edit::ClipPoints(
                    lane,
                    own,
                    of,
                    self.changes(points.0, "point", |words| words.read(seconds))?,
                )
            }
            _ => return Err(Fault::Word),
        })
    }

    /// Whole lanes, each by its file.
    fn lanes(self) -> Result<(Edit, Beside), Fault> {
        self.words.end()?;
        let (mut lanes, mut beside) = (Table::EMPTY, Beside::default());
        for (id, file) in &self.put {
            let Some(id) = *id else { continue };
            let read = LaneFile::read_as(file.as_str(), &mut numbers(), Some(id));
            let LaneFile { lane, kept, .. } = read.map_err(|wrong| wrong.what)?.file;
            if lanes.insert(id, lane.ok_or(Fault::Word)?)?.is_some() {
                return Err(Fault::Twice);
            }
            beside.lanes.insert(id, kept)?;
        }
        Ok((
            Edit::Lanes(self.changes(lanes, "lane", |words| words.read(id))?),
            beside,
        ))
    }

    fn of_others(self) -> Result<(Edit, Beside), Fault> {
        self.words.end()?;
        let mut beside = Beside::default();
        let number = |words: &mut Words<'a>| words.read(id);
        let edit = match self.table {
            "scales" | "steps" | "rows" => {
                let ScalesFile {
                    scales,
                    steps,
                    rows,
                    kept,
                } = self.file("scales", "", numbered(ScalesFile::read_with))?;
                beside.scales = kept;
                match self.table {
                    "scales" => Edit::Scales(self.changes(scales, "scale", number)?),
                    "steps" => Edit::Steps(self.changes(steps, "steps", number)?),
                    _ => Edit::Rows(self.changes(rows, "row", number)?),
                }
            }
            "guides" | "statements" | "by" => {
                let file = self.file("guides", "", numbered(GuidesFile::read_with))?;
                beside.guides = file.kept;
                match self.table {
                    "guides" => Edit::Guides(self.changes(file.guides, "guide", number)?),
                    "statements" => Edit::Statements(self.changes(file.statements, "statement", number)?),
                    _ => Edit::GoesBy(self.changes(file.goes_by, "by", role)?),
                }
            }
            "order" | "places" => {
                let CanvasFile { lanes, places, kept } = self.file("canvas", "", CanvasFile::read)?;
                beside.canvas = kept;
                match self.table {
                    "order" => Edit::Order(lanes),
                    _ => Edit::Places(self.changes(places, "place", number)?),
                }
            }
            "names" => Edit::Names(self.changes(self.names()?, "name", number)?),
            "project" => {
                let SettingsFile { settings, kept } = self.file("settings", "", SettingsFile::read)?;
                beside.settings = kept;
                Edit::Project(self.changes(settings, "set", |words| words.read(name))?)
            }
            "media" | "states" => {
                let (media, states, kept) = self.file("project", "", manifest::stored)?;
                beside.manifest = kept;
                match self.table {
                    "media" => Edit::Media(self.changes(media, "medium", |words| words.read(digest))?),
                    _ => Edit::States(self.changes(states, "state", |words| words.read(digest))?),
                }
            }
            "work" => {
                let MetaFile { work, kept } = self.file("meta", "", MetaFile::read)?;
                beside.meta = kept;
                Edit::Work(work)
            }
            _ => return Err(Fault::Word),
        };
        Ok((edit, beside))
    }

    /// Names, which the files have with the things.
    fn names(&self) -> Result<Table<Id, String>, Fault> {
        let mut names = Vec::new();
        for line in self.put.iter().flat_map(|(_, page)| page.as_str().lines()) {
            let read = |words: &mut Words<'_>| Ok((words.read(id)?, words.read(text)?));
            push(&mut names, key(Words::new(line), "name", read)?)?;
        }
        Table::of(names).map_err(|_| Fault::Twice)
    }
}

/// Numbers for things that have none, as the files of a project give them. So these are told otherwise than they were, and are
/// not taken for lines that no version can read.
fn numbers() -> Numbering {
    Numbering::after(Id::FIRST, [])
}

fn numbered<T>(
    read: fn(&str, &mut Numbering) -> Result<Read<T>, Wrong>,
) -> impl FnOnce(&str) -> Result<Read<T>, Wrong> {
    move |text| read(text, &mut numbers())
}

/// What a line tells a guide for.
fn role(words: &mut Words<'_>) -> Result<Role, Fault> {
    Ok(Role::of(words.read(name)?))
}

/// What a line tells that begins with this word, and nothing more.
fn key<'a, K>(
    mut words: Words<'a>,
    word: &str,
    read: impl FnOnce(&mut Words<'a>) -> Result<K, Fault>,
) -> Result<K, Fault> {
    if words.next()? != word {
        return Err(Fault::Word);
    }
    let key = read(&mut words)?;
    words.end()?;
    Ok(key)
}

fn push<T>(list: &mut Vec<T>, item: T) -> Result<(), TryReserveError> {
    list.try_reserve(1)?;
    list.push(item);
    Ok(())
}

/// The lines that stand in the file of a graph before what comes to stand in a definition or in a node.
struct Before {
    of: Option<Id>,
    node: Option<Id>,
}

impl fmt::Display for Before {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.of.map_or(Ok(()), |id| writeln!(f, "definition #{id}"))?;
        // Of which kind the node is, tells nothing here.
        self.node.map_or(Ok(()), |id| writeln!(f, "node #{id} x"))
    }
}
