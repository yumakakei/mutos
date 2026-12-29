// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What all files of text have in common as they are read: lines that are known, in whatever order, others that are kept, and
//! things that the lines below their own tell: the rows of a list of numbers, the points of a curve, the groups of a metre.

use std::fmt::Write as _;
use std::num::NonZeroUsize;

use mutos_graph::{Constant, Curve, CurvePoint, Line, Numbers, Real};
use mutos_timeline::{Group, Metre};

use crate::kept::{Keeper, Unknown, attributes, once};
use crate::music::{notes, onwards};
use crate::values::{Begun, Decimal, constant, real};
use crate::words::{BLANKS, Fault, Gathered, Page, Stop, Words, Wrong, lines, text, whole, written};

/// What the lines below that of a thing tell, as far as they have come.
pub(crate) enum Parts {
    Numbers(NonZeroUsize, Vec<Real>),
    Curve(Gathered<Real, CurvePoint>),
    Groups(Vec<Group>),
    /// What this version cannot read, for this reason. Whatever stands further in is a part of it.
    Unknown(Fault),
}

/// The same, whole.
pub(crate) enum Whole {
    Constant(Constant),
    Metre(Metre),
    /// What this version cannot read, as it stands: its words, and then all lines below it, each behind a line end and as many
    /// blanks as it stands further in.
    Unknown(String),
}

/// A thing whose own line does not tell all of it.
pub(crate) struct Filling<T> {
    /// To what the thing belongs.
    target: T,
    line: usize,
    /// The words with which it begins, for one that cannot be read.
    first: String,
    /// The line itself and all that stands below it, each with how far in: where one cannot be read, all of them are kept.
    all: Vec<(usize, String)>,
    /// Those of these that are not known, and comments, by their numbers and their places in the list, and whether one is a part
    /// of the one before it.
    strange: Vec<(usize, usize, bool)>,
    /// How far in the last that is not known stands: what stands further in is a part of it, whatever its kind.
    inner: Option<usize>,
    /// Comments behind all of these that stand no further in than the thing, each by its number and with how far in, and the
    /// empty lines behind the first of them. They stand among these if one more comes, and else before what comes next.
    after: Vec<(usize, Option<(usize, String)>)>,
    /// What of its own attributes is not known, and of those of the lines that tell its parts, each with that part.
    unknown: Unknown,
    /// The parts whose lines have such attributes, or are marked, each with its number and its place in the list.
    of_parts: Vec<(usize, usize, String, Unknown)>,
    parts: Parts,
    fault: Option<Fault>,
}

fn copied(words: Words<'_>) -> Result<(usize, String), Fault> {
    let mut line = String::new();
    line.try_reserve_exact(words.line().len())?;
    line.push_str(words.line());
    Ok((words.indent(), line))
}

impl<T> Filling<T> {
    fn keep(&mut self, words: Words<'_>) -> Result<(), Fault> {
        self.all.try_reserve(1)?;
        self.all.push(copied(words)?);
        Ok(())
    }

    /// Keeps a line that is not known, or a comment.
    fn keep_strange(&mut self, line: usize, words: Words<'_>, is_part: bool) -> Result<(), Fault> {
        self.strange.try_reserve(1)?;
        self.strange.push((line, self.all.len(), is_part));
        self.keep(words)
    }

    /// The beginning of a thing, by its line, and by the words of that which tell it.
    pub(crate) fn new(
        target: T,
        (line, words): (usize, Words<'_>),
        (first, parts): (&str, Parts),
        unknown: Unknown,
    ) -> Result<Self, Fault> {
        let first = written(first)?;
        let (all, strange, inner, after) = (Vec::new(), Vec::new(), None, Vec::new());
        let (of_parts, fault) = (Vec::new(), None);
        let mut filling = Self {
            target,
            line,
            first,
            all,
            strange,
            inner,
            after,
            unknown,
            of_parts,
            parts,
            fault,
        };
        filling.keep(words)?;
        Ok(filling)
    }

    /// Takes a line, if it belongs to the thing: one of the kind that it needs, or one of none of the file's kinds that stands
    /// further in. A comment ends neither it nor a line in it that is not known, wherever it stands, and has no parts.
    fn take(&mut self, line: usize, kind: &str, words: Words<'_>, kinds: &[&str]) -> Result<bool, Fault> {
        if kind.is_empty() {
            if !self.after.is_empty() {
                self.after.try_reserve(1)?;
                self.after.push((line, None));
            }
            return Ok(true);
        }
        let is_unread = self.fault.is_some() || matches!(self.parts, Parts::Unknown(_));
        if is_unread && words.indent() > self.all[0].0 {
            self.go_on()?;
            self.keep(words)?;
            return Ok(true);
        }
        if self.inner.is_some_and(|inner| words.indent() > inner) {
            self.go_on()?;
            self.keep_strange(line, words, true)?;
            return Ok(true);
        }
        let is_comment = kind.starts_with("//");
        if is_comment && words.indent() <= self.all[0].0 {
            self.after.try_reserve(1)?;
            self.after.push((line, Some(copied(words)?)));
            return Ok(true);
        }
        let own = match self.parts {
            Parts::Numbers(..) => "numbers",
            Parts::Curve(_) => "point",
            Parts::Groups(_) => "group",
            Parts::Unknown(_) => return Ok(false),
        };
        let kind = kind.strip_prefix('!').unwrap_or(kind);
        let is_known = kinds.contains(&kind);
        if kind != own && (is_known || words.indent() <= self.all[0].0) {
            return Ok(false);
        }
        self.go_on()?;
        if is_comment {
            self.keep_strange(line, words, false)?;
            return Ok(true);
        }
        self.inner = (kind != own).then(|| words.indent());
        if kind == own {
            // One that is wrong makes the whole so, which is told when it ends.
            if let Err(fault) = self.part(line, words) {
                self.fault = self.fault.or(Some(fault));
            }
            self.keep(words)?;
        } else {
            self.keep_strange(line, words, false)?;
        }
        Ok(true)
    }

    /// Takes the comments that have come among the lines of the thing, as another one of these comes.
    fn go_on(&mut self) -> Result<(), Fault> {
        for (line, comment) in std::mem::take(&mut self.after) {
            if let Some((indent, text)) = comment {
                self.keep_strange(line, Words::new(&text).at(indent), false)?;
            }
        }
        Ok(())
    }

    fn part(&mut self, line: usize, mut words: Words<'_>) -> Result<(), Fault> {
        let is_marked = words.is_marked();
        let (part, unknown) = match &mut self.parts {
            Parts::Numbers(columns, all) => {
                let mut count = 0;
                while let Some(word) = words.try_next()? {
                    all.try_reserve(1)?;
                    all.push(real(word)?);
                    count += 1;
                }
                if count != columns.get() {
                    return Err(Fault::Number);
                }
                let row = all.len() / columns.get() - 1;
                (
                    written(format_args!("numbers {row}"))?,
                    attributes(words, |_, _| Ok(false))?,
                )
            }
            Parts::Curve(points) => {
                let (at, value) = (words.read(real)?, words.read(real)?);
                let line_of = match onwards(&mut words)? {
                    None => Line::Level,
                    Some(("line", None, to)) => Line::Straight(real(to)?),
                    Some(("curve", Some(handles), to)) => {
                        let number = |x| Real::new(x).ok_or(Fault::Number);
                        let [first, second] = handles.map(|handle| [number(handle.at), number(handle.value)]);
                        let ([a, b], [c, d]) = (first, second);
                        Line::Bezier {
                            handles: [[a?, b?], [c?, d?]],
                            to: real(to)?,
                        }
                    }
                    Some(_) => return Err(Fault::Word),
                };
                points.push(at, line, CurvePoint { value, line: line_of })?;
                let part = written(format_args!("point {}", Decimal(at.get())))?;
                (part, attributes(words, |_, _| Ok(false))?)
            }
            Parts::Groups(groups) => {
                let group = words.read(notes)?;
                let (mut level, mut name) = (None, None);
                let unknown = attributes(words, |attribute, value| match attribute {
                    "level" => once(&mut level, whole(value)?),
                    "name" => once(&mut name, text(value)?),
                    _ => Ok(false),
                })?;
                groups.try_reserve(1)?;
                groups.push(Group {
                    level: level.unwrap_or(group.level),
                    name,
                    ..group
                });
                (written(format_args!("group {}", groups.len() - 1))?, unknown)
            }
            Parts::Unknown(fault) => return Err(*fault),
        };
        if !unknown.is_empty() || is_marked {
            self.of_parts.try_reserve(1)?;
            self.of_parts.push((line, self.all.len(), part, unknown));
        }
        Ok(())
    }

    fn whole(parts: Parts) -> Result<Whole, Fault> {
        Ok(match parts {
            Parts::Numbers(columns, all) => {
                Whole::Constant(Constant::Numbers(Numbers::new(columns, all).ok_or(Fault::Number)?))
            }
            Parts::Curve(mut points) => {
                let points = points.take().map_err(|stop| match stop {
                    Stop::Here(Fault::Memory) => Fault::Memory,
                    _ => Fault::Number,
                })?;
                Whole::Constant(Constant::Curve(Curve::new(points).ok_or(Fault::Missing)?))
            }
            Parts::Groups(groups) if groups.is_empty() => return Err(Fault::Missing),
            Parts::Groups(groups) => Whole::Metre(Metre::new(groups).ok_or(Fault::Number)?),
            Parts::Unknown(fault) => return Err(fault),
        })
    }
}

/// These words, and all lines below that in which they stand, which is the first of these, as [`Whole::Unknown`] has them.
fn unread(first: &str, all: &[(usize, String)]) -> Result<String, Fault> {
    let mut text = Page::bare();
    write!(text, "{first}")?;
    for (indent, line) in &all[1..] {
        // What does not stand further in is a part of it nonetheless.
        let further = indent.saturating_sub(all[0].0).max(1);
        write!(text, "\n{:further$}{line}", "")?;
    }
    Ok(text.finish())
}

/// A constant that a line tells, or the beginning of one that others tell.
pub(crate) enum Told {
    Whole(Constant),
    Below(Parts),
}

/// The constant of a word.
pub(crate) fn told(word: &str) -> Result<Told, Fault> {
    Ok(match constant(word)? {
        Begun::Whole(constant) => Told::Whole(constant),
        Begun::Numbers(columns) => Told::Below(Parts::Numbers(columns, Vec::new())),
        Begun::Curve => Told::Below(Parts::Curve(Gathered::default())),
    })
}

/// The constant of the words of a line up to its attributes, and these words. Where they are no constant that this version
/// can read, a later one may have written them.
pub(crate) fn told_by<'a>(words: &mut Words<'a>) -> Result<(&'a str, Told), Fault> {
    let before = *words;
    let mut told = told(words.next()?);
    while words.try_next()?.is_some() {
        told = told.and(Err(Fault::Surplus));
    }
    let told = match told {
        Err(fault) if fault.is_of_words() => Ok(Told::Below(Parts::Unknown(fault))),
        told => told,
    };
    Ok((words.since(before), told?))
}

/// A file that is being read.
pub(crate) trait Reader: Sized {
    /// To what a thing belongs that the lines below its own tell.
    type Target;

    /// The kinds of its lines.
    const KINDS: &[&str];

    fn keeper(&mut self) -> &mut Keeper;

    fn filling(&mut self) -> &mut Option<Filling<Self::Target>>;

    /// In how many others a line of a known kind stands, as the file has come so far; none where it can stand in nothing that
    /// is open.
    fn level(&self, kind: &str) -> Option<usize>;

    /// Whether a line is of one of these.
    fn is_known(kind: &str, _: Words<'_>) -> bool {
        Self::KINDS.contains(&kind)
    }

    /// Reads a line of one of the kinds.
    fn known(&mut self, line: usize, kind: &str, words: Words<'_>) -> Result<(), Stop>;

    /// Gives a thing that is whole now to that to which it belongs, with its line.
    fn filled(
        &mut self,
        at: (usize, Words<'_>),
        target: Self::Target,
        whole: Whole,
        unknown: Unknown,
    ) -> Result<(), Stop>;

    /// Ends the thing whose lines have come.
    fn fill(&mut self) -> Result<(), Stop> {
        let Some(filling) = self.filling().take() else {
            return Ok(());
        };
        let Filling {
            target,
            line,
            first,
            all,
            strange,
            after,
            unknown,
            of_parts,
            parts,
            fault,
            ..
        } = filling;
        let has_constant = !matches!(parts, Parts::Groups(_));
        let words = |at: usize| Words::new(&all[at].1).at(all[at].0);
        match fault.map_or_else(|| Filling::<Self::Target>::whole(parts), Err) {
            Ok(whole) => {
                let indent = &all[0].0;
                self.filled((line, words(0)), target, whole, unknown)?;
                for (line, at, part, unknown) in of_parts {
                    self.keeper().part(line, words(at), &part, unknown)?;
                }
                for (line, at, is_part) in strange {
                    let (own, text) = &all[at];
                    let words = Words::new(text).at((*own).max(*indent + 1));
                    if !is_part || !self.keeper().goes_on(words)? {
                        self.keeper().line(line, words, None)?;
                    }
                }
                self.keeper().close();
            }
            Err(Fault::Memory) => return Err(Fault::Memory.into()),
            Err(fault) if has_constant => {
                self.keeper().unread(line, words(0), &first, fault)?;
                let whole = Whole::Unknown(unread(&first, &all)?);
                self.filled((line, words(0)), target, whole, unknown)?;
            }
            // Of a metre, nothing is told but that there is none.
            Err(fault) => {
                let kind = all[0].1.split(BLANKS).next().unwrap_or_default();
                let level = self.level(kind.strip_prefix('!').unwrap_or(kind));
                let level = level.ok_or(Stop::At(Wrong {
                    line,
                    what: Fault::Place,
                }))?;
                self.keeper().lines(line, (fault, level), all)?;
            }
        }
        for (line, comment) in after {
            match comment {
                Some((indent, text)) => self.keeper().line(line, Words::new(&text).at(indent), None)?,
                None => self.keeper().blank()?,
            }
        }
        Ok(())
    }

    fn line(&mut self, line: usize, kind: &str, words: Words<'_>) -> Result<(), Stop> {
        if let Some(filling) = self.filling() {
            if filling.take(line, kind, words, Self::KINDS)? {
                return Ok(());
            }
            self.fill()?;
        }
        if self.keeper().goes_on(words)? {
            return Ok(());
        }
        if kind.is_empty() {
            return Ok(self.keeper().blank()?);
        }
        let plain = kind.strip_prefix('!').unwrap_or(kind);
        if !Self::is_known(plain, words) {
            return Ok(self.keeper().line(line, words, None)?);
        }
        match self.known(line, plain, words) {
            Ok(()) => Ok(()),
            // One whose words cannot be read may be of a later version. It stands where one that can be read could stand, or
            // else it would come to stand elsewhere each time that the file is written.
            Err(Stop::Here(fault)) if fault.is_of_words() => {
                let level = self.level(plain).ok_or(Fault::Place)?;
                Ok(self.keeper().line(line, words, Some((fault, level)))?)
            }
            Err(stop) => Err(stop),
        }
    }

    /// Reads all lines of a file of this form.
    fn read_all(&mut self, all: &str, form: &str) -> Result<(), Wrong> {
        lines(all, form, |line, kind, words| self.line(line, kind, words))?;
        self.fill().map_err(|stop| stop.at(all.lines().count()))
    }
}
