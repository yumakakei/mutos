// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The file of what the lanes of a timeline go by (docs/DESIGN.md §4.4): tempi, metres, harmonies, tunings and signs, which
//! of them hold for all lanes, and the forms of rows that the music has.

use std::fmt::{self, Write as _};

use mutos_graph::{Id, Role, Table};
use mutos_timeline::{
    Beats, Form, Guide, GuideContent, Metre, MetrePoint, Reference, Rooted, Seconds, Sign, Signs, Statement, Tempo,
    TempoPoint, Tuned,
};

use crate::kept::{Keeper, Kept, Read, Unknown, attributes, once};
use crate::music::{
    Onwards, Signs as Spelled, Sounding, beats, metre, note, pitch, plain, seconds, shape, spelling, told,
};
use crate::reader::{Filling, Parts, Reader, Whole};
use crate::scales::named;
use crate::values::{Decimal, name, number, real};
use crate::words::{Fault, Gathered, Numbering, Page, Quoted, Stop, Words, Wrong, id, text, whole, written};

/// What the file of the guides holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuidesFile {
    /// Which guides the lanes go by that do not tell it.
    pub goes_by: Table<Role, Id>,
    /// The guides.
    pub guides: Table<Id, Guide>,
    /// The forms of rows that the music has.
    pub statements: Table<Id, Statement>,
    /// What this version does not know.
    pub kept: Kept,
}

/// What a guide holds, as far as its lines have come.
enum Content {
    Tempo(Tempo),
    Metres(Vec<MetrePoint>),
    Harmony(Gathered<Beats, Option<Rooted>>),
    Tuning(Gathered<Beats, Option<Tuned>>),
    Signs(Vec<Sign>),
}

/// The place at which the file is being read.
#[derive(Default)]
struct Place {
    numbers: Numbering,
    open: Option<(Id, usize, String, Content)>,
    goes_by: Gathered<Role, Id>,
    guides: Gathered<Id, Guide>,
    statements: Gathered<Id, Statement>,
    /// A metre whose groups have lines of their own.
    filling: Option<Filling<Beats>>,
    keeper: Keeper,
}

/// Yes or no.
pub(crate) fn switch(word: &str) -> Result<bool, Fault> {
    match word {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(Fault::Word),
    }
}

/// `none`, or else something that begins with this word.
fn is_none(words: &mut Words<'_>) -> Result<bool, Fault> {
    let mut later = *words;
    let is_none = later.try_next()? == Some("none");
    if is_none {
        *words = later;
    }
    Ok(is_none)
}

impl Place {
    fn end_guide(&mut self) -> Result<(), Stop> {
        let Some((id, line, name, content)) = self.open.take() else {
            return Ok(());
        };
        let content = match content {
            Content::Tempo(tempo) => GuideContent::Tempo(tempo),
            Content::Metres(points) => GuideContent::Metres(points),
            Content::Harmony(mut points) => GuideContent::Harmony(points.take()?),
            Content::Tuning(mut points) => GuideContent::Tuning(points.take()?),
            Content::Signs(signs) => GuideContent::Signs(Signs(signs)),
        };
        Ok(self.guides.push(id, line, Guide { name, content })?)
    }

    fn guide(&mut self, kind: &'static str, at: (usize, Words<'_>), mut words: Words<'_>) -> Result<(), Stop> {
        let own = self.numbers.read(&mut words)?;
        let (mut called, mut origin) = (None, None);
        let unknown = attributes(words, |attribute, value| match attribute {
            "name" => once(&mut called, text(value)?),
            "origin" if kind == "tempo" => once(&mut origin, seconds(value)?),
            _ => Ok(false),
        })?;
        self.keeper.thing(0, at, (kind, own), unknown)?;
        let content = match kind {
            "tempo" => Content::Tempo(Tempo {
                origin: origin.unwrap_or(Seconds::ZERO),
                points: Vec::new(),
            }),
            "metres" => Content::Metres(Vec::new()),
            "harmony" => Content::Harmony(Gathered::default()),
            "tuning" => Content::Tuning(Gathered::default()),
            _ => Content::Signs(Vec::new()),
        };
        self.open = Some((own, at.0, called.unwrap_or_default(), content));
        Ok(())
    }

    fn by(&mut self, at: (usize, Words<'_>), mut words: Words<'_>) -> Result<(), Stop> {
        let (role, guide) = (Role::of(words.read(name)?), words.read(id)?);
        let unknown = attributes(words, |_, _| Ok(false))?;
        self.keeper
            .told(0, at, (None, format_args!("by {}", role.name())), unknown)?;
        Ok(self.goes_by.push(role, at.0, guide)?)
    }

    fn statement(&mut self, at: (usize, Words<'_>), mut words: Words<'_>) -> Result<(), Stop> {
        let (own, row) = (self.numbers.read(&mut words)?, words.read(id)?);
        let (mut times, mut plus, mut first, mut backwards) = (None, None, None, None);
        let unknown = attributes(words, |attribute, value| match attribute {
            "times" => once(&mut times, whole(value)?),
            "plus" => once(&mut plus, whole(value)?),
            "first" => once(&mut first, whole(value)?),
            "backwards" => once(&mut backwards, switch(value)?),
            _ => Ok(false),
        })?;
        self.keeper.thing(0, at, ("statement", own), unknown)?;
        let prime = Form::PRIME;
        let form = Form {
            times: times.unwrap_or(prime.times),
            plus: plus.unwrap_or(prime.plus),
            first: first.unwrap_or(prime.first),
            backwards: backwards.unwrap_or(prime.backwards),
        };
        Ok(self.statements.push(own, at.0, Statement { row, form })?)
    }

    /// A line of a guide, which tells what holds from a beat on, or a sign.
    fn entry(&mut self, kind: &str, at: (usize, Words<'_>), mut words: Words<'_>) -> Result<(), Stop> {
        let Some((own, _, _, content)) = &mut self.open else {
            return Err(Fault::Place.into());
        };
        let own = Some(*own);
        if let (Content::Signs(signs), "sign") = (&mut *content, kind) {
            let (name, raises) = (words.read(name)?, words.read(real)?);
            let mut glyphs = Vec::new();
            while let Some(word) = words.try_next()? {
                glyphs.try_reserve(1)?;
                glyphs.push(self::name(word)?);
            }
            let unknown = attributes(words, |_, _| Ok(false))?;
            let told = format_args!("sign {}", signs.len());
            self.keeper.told(1, at, (own, told), unknown)?;
            signs.try_reserve(1)?;
            signs.push(Sign { name, raises, glyphs });
            return Ok(());
        }
        let beat = words.read(beats)?;
        // Points of a tempo and of metres may stand at one beat, though that is wrong: they are told by their numbers.
        let told = match &*content {
            Content::Tempo(tempo) => written(format_args!("{kind} {}", tempo.points.len())),
            Content::Metres(points) => written(format_args!("{kind} {}", points.len())),
            _ => written(format_args!("{kind} {}", told(beat))),
        }
        .map_err(Fault::from)?;
        let mut bass = None;
        let mut rest = |words| {
            attributes(words, |attribute, value| match attribute {
                "bass" if kind == "notes" => once(&mut bass, pitch(value)?),
                _ => Ok(false),
            })
        };
        match (content, kind) {
            (Content::Tempo(tempo), "point") => {
                let (from, shape) = (words.read(number)?, shape(&mut words)?);
                self.keeper.told(1, at, (own, told), rest(words)?)?;
                tempo.points.try_reserve(1)?;
                tempo.points.push(TempoPoint {
                    at: beat,
                    tempo: from,
                    shape,
                });
            }
            (Content::Metres(points), "metre") => {
                let is_none = is_none(&mut words)?;
                let word = if is_none { None } else { words.try_next()? };
                if word.is_none() && !is_none {
                    let (parts, unknown) = (Parts::Groups(Vec::new()), rest(words)?);
                    self.filling = Some(Filling::new(beat, at, ("", parts), unknown)?);
                    return Ok(());
                }
                let metre = word.map(metre).transpose()?;
                self.keeper.told(1, at, (own, told), rest(words)?)?;
                points.try_reserve(1)?;
                points.push(MetrePoint { at: beat, metre });
            }
            (Content::Harmony(points), "notes") => {
                let is_none = is_none(&mut words)?;
                let rooted = if is_none {
                    None
                } else {
                    Some((words.read(pitch)?, words.read(id)?))
                };
                let unknown = rest(words)?;
                if is_none && bass.is_some() {
                    return Err(Fault::Surplus.into());
                }
                self.keeper.told(1, at, (own, told), unknown)?;
                let rooted = rooted.map(|(root, scale)| Rooted { root, scale, bass });
                points.push(beat, at.0, rooted)?;
            }
            (Content::Tuning(points), "tuned") => {
                let tuned = if is_none(&mut words)? {
                    None
                } else {
                    let (root, scale) = (words.read(spelling)?, words.read(id)?);
                    let ((spelling, octave), hertz) = (words.read(note)?, words.read(real)?);
                    let reference = Reference {
                        spelling,
                        octave,
                        hertz,
                    };
                    Some(Tuned { scale, root, reference })
                };
                self.keeper.told(1, at, (own, told), rest(words)?)?;
                points.push(beat, at.0, tuned)?;
            }
            _ => return Err(Fault::Place.into()),
        }
        Ok(())
    }
}

impl Reader for Place {
    type Target = Beats;

    const KINDS: &[&str] = &[
        "by",
        "statement",
        "tempo",
        "metres",
        "harmony",
        "tuning",
        "signs",
        "point",
        "metre",
        "notes",
        "tuned",
        "sign",
        "group",
    ];

    fn keeper(&mut self) -> &mut Keeper {
        &mut self.keeper
    }

    fn filling(&mut self) -> &mut Option<Filling<Beats>> {
        &mut self.filling
    }

    fn level(&self, kind: &str) -> Option<usize> {
        let content = self.open.as_ref().map(|(.., content)| content);
        match (kind, content) {
            ("by" | "statement" | "tempo" | "metres" | "harmony" | "tuning" | "signs", _) => Some(0),
            ("point", Some(Content::Tempo(_)))
            | ("metre", Some(Content::Metres(_)))
            | ("notes", Some(Content::Harmony(_)))
            | ("tuned", Some(Content::Tuning(_)))
            | ("sign", Some(Content::Signs(_))) => Some(1),
            _ => None,
        }
    }

    fn known(&mut self, line: usize, kind: &str, words: Words<'_>) -> Result<(), Stop> {
        let at = (line, words);
        let kind = match kind {
            "tempo" => "tempo",
            "metres" => "metres",
            "harmony" => "harmony",
            "tuning" => "tuning",
            "signs" => "signs",
            "by" => {
                self.end_guide()?;
                return self.by(at, words);
            }
            "statement" => {
                self.end_guide()?;
                return self.statement(at, words);
            }
            "group" => return Err(Fault::Place.into()),
            _ => return self.entry(kind, at, words),
        };
        self.end_guide()?;
        self.guide(kind, at, words)
    }

    fn filled(&mut self, at: (usize, Words<'_>), beat: Beats, whole: Whole, unknown: Unknown) -> Result<(), Stop> {
        let (Some((own, _, _, Content::Metres(points))), Whole::Metre(metre)) = (&mut self.open, whole) else {
            return Err(Fault::Place.into());
        };
        let told = format_args!("metre {}", points.len());
        self.keeper.told(1, at, (Some(*own), told), unknown)?;
        points.try_reserve(1)?;
        points.push(MetrePoint {
            at: beat,
            metre: Some(metre),
        });
        Ok(())
    }
}

impl GuidesFile {
    /// Reads the file.
    ///
    /// # Errors
    ///
    /// Where a line stands in nothing, a number comes twice, or the file is not whole. That the guides are right, this does
    /// not tell: `Timeline::check` does.
    pub fn read(text: &str) -> Result<Read<Self>, Wrong> {
        Self::read_with(text, &mut Numbering::default())
    }

    /// Reads the file as someone may have written it by hand: things without a number get one.
    ///
    /// # Errors
    ///
    /// Likewise.
    pub fn read_with(text: &str, numbers: &mut Numbering) -> Result<Read<Self>, Wrong> {
        let mut place = Place {
            numbers: *numbers,
            ..Place::default()
        };
        place.read_all(text, "guides")?;
        let given = place.numbers;
        let mut end = || {
            place.end_guide()?;
            let (goes_by, guides) = (place.goes_by.take()?, place.guides.take()?);
            let statements = place.statements.take()?;
            let keeper = std::mem::take(&mut place.keeper);
            let read = keeper.finish(|kept| Self {
                goes_by,
                guides,
                statements,
                kept,
            });
            Ok(read?)
        };
        let read = end().map_err(|stop: Stop| stop.at(text.lines().count()))?;
        *numbers = given;
        Ok(read)
    }

    /// Writes the file: of the same contents always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn write(&self) -> Result<String, fmt::Error> {
        Writer { kept: &self.kept }.file(&self.goes_by, &self.guides, &self.statements)
    }
}

/// How the things that lanes go by are written: with what this version does not know of them.
pub(crate) struct Writer<'a> {
    pub(crate) kept: &'a Kept,
}

impl Writer<'_> {
    pub(crate) fn file(
        &self,
        goes_by: &Table<Role, Id>,
        guides: &Table<Id, Guide>,
        statements: &Table<Id, Statement>,
    ) -> Result<String, fmt::Error> {
        let mut page = Page::new("guides")?;
        self.kept.head(&mut page)?;
        for (role, guide) in goes_by.entries() {
            self.by(&mut page, role, *guide)?;
        }
        for (id, guide) in guides.entries() {
            self.guide(&mut page, *id, guide)?;
        }
        for (id, statement) in statements.entries() {
            self.statement(&mut page, *id, *statement)?;
        }
        self.kept.within(&mut page, 0, None, "")?;
        Ok(page.finish())
    }

    /// The guide by which all lanes go for a role that do not tell it.
    pub(crate) fn by(&self, page: &mut Page, role: &Role, guide: Id) -> fmt::Result {
        write!(page, "by {} #{guide}", role.name())?;
        self.kept.whole(page, 0, None, format_args!("by {}", role.name()))
    }

    pub(crate) fn guide(&self, page: &mut Page, id: Id, Guide { name, content }: &Guide) -> fmt::Result {
        self.kept.before(page, 0, id)?;
        let kind = match content {
            GuideContent::Tempo(_) => "tempo",
            GuideContent::Metres(_) => "metres",
            GuideContent::Harmony(_) => "harmony",
            GuideContent::Tuning(_) => "tuning",
            GuideContent::Signs(_) => "signs",
        };
        write!(page, "{kind} #{id}")?;
        named(page, name)?;
        if let GuideContent::Tempo(tempo) = content
            && tempo.origin != Seconds::ZERO
        {
            write!(page, " origin={}", told(tempo.origin))?;
        }
        self.kept.end(page, Some(id), kind)?;
        self.content(page, id, content)?;
        self.kept.within(page, 1, Some(id), kind)
    }

    pub(crate) fn statement(&self, page: &mut Page, id: Id, statement: Statement) -> fmt::Result {
        let Statement { row, form } = statement;
        self.kept.before(page, 0, id)?;
        write!(page, "statement #{id} #{row}")?;
        let prime = Form::PRIME;
        if form.times != prime.times {
            write!(page, " times={}", form.times)?;
        }
        if form.plus != prime.plus {
            write!(page, " plus={}", form.plus)?;
        }
        if form.first != prime.first {
            write!(page, " first={}", form.first)?;
        }
        page.write_str(if form.backwards { " backwards=on" } else { "" })?;
        self.kept.whole(page, 0, Some(id), "statement")
    }

    fn content(&self, page: &mut Page, id: Id, content: &GuideContent) -> fmt::Result {
        let own = Some(id);
        match content {
            GuideContent::Tempo(tempo) => {
                for (nth, TempoPoint { at, tempo, shape }) in tempo.points.iter().enumerate() {
                    write!(page, "  point {} {}{}", told(*at), Decimal(*tempo), Onwards(shape))?;
                    self.kept.whole(page, 1, own, format_args!("point {nth}"))?;
                }
            }
            GuideContent::Metres(points) => {
                for (nth, MetrePoint { at, metre }) in points.iter().enumerate() {
                    write!(page, "  metre {}", told(*at))?;
                    // Where a group has something that is not known, each has its line.
                    let mut groups = 0..metre.as_ref().map_or(0, |metre| metre.groups().len());
                    let has_more = groups.try_fold(false, |others, at| {
                        let own = self.kept.has(own, format_args!("metre {nth} group {at}"))?;
                        Ok(others || own)
                    })?;
                    let plain = metre.as_ref().map(|metre| plain(metre).filter(|_| !has_more));
                    match &plain {
                        None => page.write_str(" none"),
                        Some(Some(plain)) => write!(page, " {plain}"),
                        Some(None) => Ok(()),
                    }?;
                    self.kept.end(page, own, format_args!("metre {nth}"))?;
                    let groups = metre.iter().flat_map(Metre::groups);
                    for (at, group) in groups.filter(|_| matches!(plain, Some(None))).enumerate() {
                        write!(page, "    group {}/{}", group.notes, group.unit)?;
                        if group.level != 1 {
                            write!(page, " level={}", group.level)?;
                        }
                        let name = group.name.as_ref();
                        name.map_or(Ok(()), |name| write!(page, " name={}", Quoted(name)))?;
                        self.kept.end(page, own, format_args!("metre {nth} group {at}"))?;
                    }
                    self.kept.within(page, 2, own, format_args!("metre {nth}"))?;
                }
            }
            GuideContent::Harmony(points) => {
                for (at, rooted) in points.entries() {
                    let at = told(*at);
                    write!(page, "  notes {at} ")?;
                    match rooted {
                        None => page.write_str("none"),
                        Some(rooted) => write!(page, "{} #{}", Sounding(&rooted.root), rooted.scale),
                    }?;
                    let bass = rooted.as_ref().and_then(|rooted| rooted.bass.as_ref());
                    bass.map_or(Ok(()), |bass| write!(page, " bass={}", Sounding(bass)))?;
                    self.kept.whole(page, 1, own, format_args!("notes {at}"))?;
                }
            }
            GuideContent::Tuning(points) => {
                for (at, tuned) in points.entries() {
                    let at = told(*at);
                    write!(page, "  tuned {at} ")?;
                    match tuned {
                        None => page.write_str("none"),
                        Some(Tuned { scale, root, reference }) => write!(
                            page,
                            "{} #{scale} {}{} {}",
                            Spelled(root),
                            Spelled(&reference.spelling),
                            reference.octave,
                            Decimal(reference.hertz.get())
                        ),
                    }?;
                    self.kept.whole(page, 1, own, format_args!("tuned {at}"))?;
                }
            }
            GuideContent::Signs(signs) => {
                for (at, sign) in signs.0.iter().enumerate() {
                    write!(page, "  sign {} {}", sign.name, Decimal(sign.raises.get()))?;
                    sign.glyphs.iter().try_for_each(|glyph| write!(page, " {glyph}"))?;
                    self.kept.whole(page, 1, own, format_args!("sign {at}"))?;
                }
            }
        }
        Ok(())
    }
}
