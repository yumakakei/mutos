// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a file has beside what this version of MUTOS knows (docs/DESIGN.md §11.2): lines and attributes of a later version, of
//! scripts and of users, and comments. They stay where they are, however often the file is read and written.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, TryReserveError};
use std::fmt::{self, Write as _};
use std::hash::Hash;

use mutos_graph::Id;

use crate::words::{Fault, Page, Words, id, written};

/// In what a line stands: in the file itself or in the thing of a number, and there in which line, as that begins. The line of
/// the thing itself is told by its kind, for what may stand in one of a kind may stand in no other of that number: a node may
/// go, and a definition get its number, where someone else tells of it.
type Place = (Option<Id>, Cow<'static, str>);

/// A line that is not known, and all lines that stand further in below it, each with how much further.
type Block = Vec<(usize, String)>;

/// The lines, attributes and comments of a file that are kept as they stand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// Comments before all else, with an empty line behind them.
    head: Vec<String>,
    /// Other comments, by the thing before whose line they stand.
    before: HashMap<Id, Vec<String>>,
    /// Other lines, by where they stand. They come behind all that is known there.
    blocks: HashMap<Place, Vec<Block>>,
    /// Attributes, by the line that they end.
    attributes: HashMap<Place, String>,
    /// The lines of known kinds that have `!` before them, as a later version writes what it puts into one of these: without
    /// it, something would not sound right.
    marked: HashSet<Place>,
}

/// Something in a file that this version of MUTOS does not understand. It is kept, and not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The line, counted from 1.
    pub line: usize,
    /// Why a line of a kind that is known cannot be read. None for a kind or an attribute that is not known.
    pub why: Option<Fault>,
    /// Whether the file tells that without it the project does not sound right: its name has `!` before it.
    pub is_vital: bool,
}

/// What a file holds, and what in it is not understood.
#[derive(Debug, PartialEq, Eq)]
pub struct Read<T> {
    /// What it holds.
    pub file: T,
    /// What is not understood, in the order of its lines. What users and scripts write for themselves is not told: its names
    /// begin with `x-`.
    pub notices: Vec<Notice>,
}

fn add<K: Eq + Hash, V>(map: &mut HashMap<K, Vec<V>>, key: K, item: V) -> Result<(), Fault> {
    map.try_reserve(1)?;
    let items = map.entry(key).or_default();
    items.try_reserve(1)?;
    items.push(item);
    Ok(())
}

fn owned(line: &str) -> Result<String, Fault> {
    let mut text = String::new();
    text.try_reserve_exact(line.len())?;
    text.push_str(line);
    Ok(text)
}

fn copied((within, told): &Place) -> Result<Place, Fault> {
    let told = match told {
        Cow::Borrowed(told) => Cow::Borrowed(*told),
        Cow::Owned(told) => Cow::Owned(owned(told)?),
    };
    Ok((*within, told))
}

/// The same, by what the line tells.
fn place(within: Option<Id>, told: impl fmt::Display) -> Result<Place, fmt::Error> {
    Ok((within, Cow::Owned(written(told)?)))
}

/// A line below which none has come yet.
fn alone(line: String) -> Result<Block, Fault> {
    let mut block = Block::new();
    block.try_reserve(1)?;
    block.push((0, line));
    Ok(block)
}

/// Attributes that are not known, as they stand.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Unknown {
    text: String,
    /// Whether one of them is not that of a user, and whether one has `!` before it.
    is_told: bool,
    is_vital: bool,
}

impl Unknown {
    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The text, if there is any.
    pub(crate) fn into_text(self) -> Option<String> {
        (!self.text.is_empty()).then_some(self.text)
    }
}

/// Goes through the attributes of a line: those that `known` takes, each at most once, and the others as they stand.
pub(crate) fn attributes<'a>(
    mut words: Words<'a>,
    mut known: impl FnMut(&'a str, &'a str) -> Result<bool, Fault>,
) -> Result<Unknown, Fault> {
    let mut unknown = Unknown::default();
    while let Some((name, value, word)) = words.attribute()? {
        let plain = name.strip_prefix('!').unwrap_or(name);
        if known(plain, value)? {
            continue;
        }
        let all = &mut unknown.text;
        all.try_reserve(word.len() + 1)?;
        if !all.is_empty() {
            all.push(' ');
        }
        all.push_str(word);
        unknown.is_vital |= plain.len() < name.len();
        unknown.is_told |= !plain.starts_with("x-");
    }
    Ok(unknown)
}

/// Whether one of the attributes that end some words has `!` before it.
pub(crate) fn has_mark(told: &str) -> bool {
    let mut words = Words::new(told);
    while let Ok(Some(_)) = words.try_next() {}
    std::iter::from_fn(|| words.attribute().ok().flatten()).any(|(name, ..)| name.starts_with('!'))
}

/// Sets what an attribute tells, which it can do once.
pub(crate) fn once<T>(place: &mut Option<T>, value: T) -> Result<bool, Fault> {
    if place.replace(value).is_some() {
        Err(Fault::Twice)
    } else {
        Ok(true)
    }
}

/// What has been kept so far of a file that is being read.
#[derive(Debug, Default)]
pub(crate) struct Keeper {
    kept: Kept,
    /// Of which sort the file is, where there are several of its form.
    sort: &'static str,
    notices: Vec<Notice>,
    /// Comments of which it is not known yet before what they stand: how far in, and where.
    comments: Vec<(usize, Place, String)>,
    /// Whether anything but comments has come.
    has_begun: bool,
    /// The numbers of the things that have come, none of which can come again.
    seen: HashSet<Id>,
    /// The known lines in which the next one may stand, from the outermost on, each with how far in it stands.
    open: Vec<(usize, Place)>,
    /// The line that is not known whose parts may still come: how far in it stands, and where it is kept, as which of those
    /// there.
    block: Option<(usize, Place, usize)>,
}

impl Keeper {
    /// Tells of which sort the file is. What has come before that in the file itself is that of one of this sort.
    pub(crate) fn is_of(&mut self, sort: &'static str) -> Result<(), Fault> {
        let old = self.whole();
        self.sort = sort;
        if let Some(blocks) = self.kept.blocks.remove(&old) {
            self.kept.blocks.try_reserve(1)?;
            self.kept.blocks.insert(self.whole(), blocks);
        }
        for (_, place, _) in &mut self.comments {
            // Nothing else is open yet in which they could stand.
            place.1 = Cow::Borrowed(sort);
        }
        Ok(())
    }

    /// The file itself.
    const fn whole(&self) -> Place {
        (None, Cow::Borrowed(self.sort))
    }

    /// Where a line that is not known stands, so far in: in the innermost line that is open and stands less far in.
    fn place(&self, indent: usize) -> Result<Place, Fault> {
        let around = self.open.iter().rev().find(|(own, _)| *own < indent);
        around.map_or_else(|| Ok(self.whole()), |(_, place)| copied(place))
    }

    /// Takes a line that is part of one that is not known, with the comments that have come before it. These end nothing, however
    /// far out they stand, so that they are parts of it as well.
    pub(crate) fn goes_on(&mut self, words: Words<'_>) -> Result<bool, Fault> {
        let Some((indent, place, at)) = &self.block else {
            return Ok(false);
        };
        let indent = *indent;
        if words.line().is_empty() {
            self.settle()?;
            return Ok(true);
        }
        if words.indent() <= indent {
            if !words.line().starts_with("//") {
                self.block = None;
            }
            return Ok(false);
        }
        let blocks = self.kept.blocks.get_mut(place);
        let block = blocks.and_then(|blocks| blocks.get_mut(*at)).ok_or(Fault::Place)?;
        block.try_reserve(self.comments.len() + 1)?;
        let comments = self.comments.drain(..);
        block.extend(comments.map(|(own, _, text)| (own.saturating_sub(indent).max(1), text)));
        block.push((words.indent() - indent, owned(words.line())?));
        Ok(true)
    }

    /// Tells of a line that this version reads as something unknown with these words, and why it does.
    pub(crate) fn unread(&mut self, line: usize, words: Words<'_>, told: &str, why: Fault) -> Result<(), Fault> {
        let (why, is_vital) = (Some(why), words.is_marked() || has_mark(told));
        self.notices.try_reserve(1)?;
        self.notices.push(Notice { line, why, is_vital });
        Ok(())
    }

    fn mark(&mut self, words: Words<'_>, place: &Place) -> Result<(), Fault> {
        if words.is_marked() {
            self.kept.marked.try_reserve(1)?;
            self.kept.marked.insert(copied(place)?);
        }
        Ok(())
    }

    /// Ends the line that is not known whose parts may still come: what comes next is none, however far in it stands.
    pub(crate) fn close(&mut self) {
        self.block = None;
    }

    fn begin(&mut self, indent: usize, place: Place, line: &str) -> Result<(), Fault> {
        let block = alone(owned(line)?)?;
        let at = self.kept.blocks.get(&place).map_or(0, Vec::len);
        self.block = Some((indent, copied(&place)?, at));
        add(&mut self.kept.blocks, place, block)
    }

    /// Keeps a line of a kind that is not known, which stands where its indentation tells, or a comment. Or one of a known
    /// kind that cannot be read, where it is told why, and in how many others such a line stands.
    pub(crate) fn line(&mut self, line: usize, words: Words<'_>, wrong: Option<(Fault, usize)>) -> Result<(), Fault> {
        let (text, why) = (words.line(), wrong.map(|(why, _)| why));
        if text.starts_with("//") {
            let place = self.place(words.indent())?;
            self.comments.try_reserve(1)?;
            self.comments.push((words.indent(), place, owned(text)?));
            return Ok(());
        }
        self.close();
        self.settle()?;
        let is_vital = text.starts_with('!');
        if why.is_some() || is_vital || !text.starts_with("x-") {
            self.notices.try_reserve(1)?;
            self.notices.push(Notice { line, why, is_vital });
        }
        let place = match wrong {
            Some((_, level)) => {
                let around = level.checked_sub(1).and_then(|level| self.open.get(level));
                around.map_or_else(|| Ok(self.whole()), |(_, place)| copied(place))
            }
            None => self.place(words.indent()),
        }?;
        self.begin(words.indent(), place, text)
    }

    /// Keeps a line that was thought to be known until what stands below it came, with all of that.
    pub(crate) fn lines(
        &mut self,
        line: usize,
        wrong: (Fault, usize),
        all: impl IntoIterator<Item = (usize, String)>,
    ) -> Result<(), Fault> {
        let mut all = all.into_iter();
        let Some((indent, first)) = all.next() else {
            return Ok(());
        };
        self.line(line, Words::new(&first).at(indent), Some(wrong))?;
        for (own, text) in all {
            // What has no indentation of its own is a part of it nonetheless.
            self.goes_on(Words::new(&text).at(own.max(indent + 1)))?;
        }
        Ok(())
    }

    fn enter(&mut self, level: usize, indent: usize, place: Place) -> Result<(), Fault> {
        self.open.truncate(level);
        self.open.try_reserve(1)?;
        self.open.push((indent, place));
        Ok(())
    }

    /// Opens a thing of a kind, in so many others, whose line stands so far in: gives it the comments that have come, if they
    /// stand as far in as it does, and keeps the attributes that are not known.
    pub(crate) fn thing(
        &mut self,
        level: usize,
        (line, words): (usize, Words<'_>),
        (kind, id): (&'static str, Id),
        unknown: Unknown,
    ) -> Result<(), Fault> {
        self.has_begun = true;
        self.seen.try_reserve(1)?;
        if !self.seen.insert(id) {
            return Err(Fault::Twice);
        }
        let indent = words.indent();
        for (own, place, text) in std::mem::take(&mut self.comments) {
            if own == indent {
                add(&mut self.kept.before, id, text)?;
            } else {
                add(&mut self.kept.blocks, place, alone(text)?)?;
            }
        }
        let place = (Some(id), Cow::Borrowed(kind));
        self.mark(words, &place)?;
        self.enter(level, indent, copied(&place)?)?;
        self.attributes(line, place, unknown)
    }

    /// The same of a line without a number, in the thing of one or in the file itself.
    pub(crate) fn told(
        &mut self,
        level: usize,
        (line, words): (usize, Words<'_>),
        (within, told): (Option<Id>, impl fmt::Display),
        unknown: Unknown,
    ) -> Result<(), Fault> {
        let place = place(within, told)?;
        self.mark(words, &place)?;
        self.open(level, words, copied(&place)?)?;
        self.attributes(line, place, unknown)
    }

    fn open(&mut self, level: usize, words: Words<'_>, place: Place) -> Result<(), Fault> {
        self.settle()?;
        self.enter(level, words.indent(), place)
    }

    /// Keeps the attributes of a line that tells a part of the one that was opened last, and whether it is marked.
    pub(crate) fn part(&mut self, line: usize, words: Words<'_>, part: &str, unknown: Unknown) -> Result<(), Fault> {
        let (within, told) = self
            .open
            .last()
            .map_or((None, ""), |(_, (within, told))| (*within, &**told));
        let place = place(within, format_args!("{told} {part}"))?;
        self.mark(words, &place)?;
        self.attributes(line, place, unknown)
    }

    /// The same of a line in the file itself that keeps its attributes with it: those that are not known.
    pub(crate) fn entry(
        &mut self,
        level: usize,
        (line, words): (usize, Words<'_>),
        told: impl fmt::Display,
        unknown: Unknown,
    ) -> Result<String, Fault> {
        self.open(level, words, place(None, told)?)?;
        self.tell(line, &unknown)?;
        Ok(unknown.text)
    }

    /// Tells of attributes that are not known.
    fn tell(&mut self, line: usize, unknown: &Unknown) -> Result<(), Fault> {
        if unknown.is_told || unknown.is_vital {
            let (why, is_vital) = (None, unknown.is_vital);
            self.notices.try_reserve(1)?;
            self.notices.push(Notice { line, why, is_vital });
        }
        Ok(())
    }

    fn attributes(&mut self, line: usize, place: Place, unknown: Unknown) -> Result<(), Fault> {
        self.tell(line, &unknown)?;
        if let Some(text) = unknown.into_text() {
            self.kept.attributes.try_reserve(1)?;
            self.kept.attributes.insert(place, text);
        }
        Ok(())
    }

    /// Keeps the comments that have come where they stand, as a line without a number comes, or none any more.
    fn settle(&mut self) -> Result<(), Fault> {
        self.has_begun = true;
        for (_, place, text) in std::mem::take(&mut self.comments) {
            add(&mut self.kept.blocks, place, alone(text)?)?;
        }
        Ok(())
    }

    /// An empty line parts comments from what comes after it. Those before all else stay there.
    pub(crate) fn blank(&mut self) -> Result<(), Fault> {
        if self.has_begun {
            return self.settle();
        }
        self.kept.head.try_reserve(self.comments.len())?;
        self.kept.head.extend(self.comments.drain(..).map(|(.., line)| line));
        Ok(())
    }

    /// The comments that are kept alone in the file itself stand before all else, if the file is written with nothing else
    /// before them: what comes after them there begins with an empty line.
    pub(crate) fn lead(&mut self) -> Result<(), Fault> {
        self.settle()?;
        let whole = self.whole();
        let Some(blocks) = self.kept.blocks.get(&whole) else {
            return Ok(());
        };
        let mut lines = blocks.iter().flatten();
        if lines.all(|(_, line)| line.starts_with("//")) {
            self.kept.head.try_reserve(blocks.iter().map(Vec::len).sum())?;
            let blocks = self.kept.blocks.remove(&whole);
            let lines = blocks.into_iter().flatten().flatten();
            self.kept.head.extend(lines.map(|(_, line)| line));
        }
        Ok(())
    }

    pub(crate) fn finish<T>(mut self, file: impl FnOnce(Kept) -> T) -> Result<Read<T>, Fault> {
        self.settle()?;
        Ok(Read {
            file: file(self.kept),
            notices: self.notices,
        })
    }
}

impl Kept {
    /// The numbers that lines which are not known have as their first word, in any order. Each may be that of a thing of a
    /// later version: what tells of it is not wrong for that this version finds none.
    pub fn numbers(&self) -> impl Iterator<Item = Id> {
        let lines = self.blocks.values().flatten().flatten();
        lines.filter_map(|(_, line)| id(line.split_whitespace().nth(1)?).ok())
    }

    /// Where something is kept without which that would not sound right in which it stands, in any order: a line or an attribute
    /// that is not known and has `!` before it.
    pub(crate) fn vital(&self) -> impl Iterator<Item = (Option<Id>, &str)> {
        let is_marked = |block: &Block| block.first().is_some_and(|(_, line)| line.starts_with('!'));
        let blocks = self
            .blocks
            .iter()
            .filter(move |(_, blocks)| blocks.iter().any(is_marked));
        let attributes = self.attributes.iter().filter(|(_, text)| has_mark(text));
        let places = blocks.map(|(place, _)| place).chain(attributes.map(|(place, _)| place));
        places.map(|(within, told)| (*within, &**told))
    }

    /// Whether a line of a known kind has `!` before it.
    pub(crate) fn is_marked(&self, within: Option<Id>, told: impl fmt::Display) -> Result<bool, fmt::Error> {
        Ok(!self.marked.is_empty() && self.marked.contains(&place(within, told)?))
    }

    /// Makes room for all that [`Self::join`] takes in, which needs no more of it then.
    pub(crate) fn make_room(&mut self, other: &Self) -> Result<(), TryReserveError> {
        self.before.try_reserve(other.before.len())?;
        self.blocks.try_reserve(other.blocks.len())?;
        self.attributes.try_reserve(other.attributes.len())?;
        self.marked.try_reserve(other.marked.len())
    }

    /// Takes what is kept of other lines in, in the place of what was kept of the same ones. There is room for it already.
    pub(crate) fn join(&mut self, other: Self) {
        // Comments before all else belong to no thing.
        let Self {
            before,
            blocks,
            attributes,
            marked,
            ..
        } = other;
        self.before.extend(before);
        self.blocks.extend(blocks);
        self.attributes.extend(attributes);
        self.marked.extend(marked);
    }

    /// Whether anything is kept of a line.
    pub(crate) fn has(&self, within: Option<Id>, told: impl fmt::Display) -> Result<bool, fmt::Error> {
        if self.blocks.is_empty() && self.attributes.is_empty() && self.marked.is_empty() {
            return Ok(false);
        }
        let place = place(within, told)?;
        let has_more = self.blocks.contains_key(&place) || self.attributes.contains_key(&place);
        Ok(has_more || self.marked.contains(&place))
    }

    /// Takes the lines out that are not known in a line of the file itself, each with its end.
    pub(crate) fn take(&mut self, told: impl fmt::Display) -> Result<String, fmt::Error> {
        if self.blocks.is_empty() {
            return Ok(String::new());
        }
        let blocks = self.blocks.remove(&place(None, told)?);
        let mut text = Page::bare();
        for (further, line) in blocks.iter().flatten().flatten() {
            writeln!(text, "{:1$}{line}", "", *further)?;
        }
        Ok(text.finish())
    }

    fn put(page: &mut Page, depth: usize, lines: Option<&Vec<String>>) -> fmt::Result {
        let mut lines = lines.into_iter().flatten();
        lines.try_for_each(|line| writeln!(page, "{:1$}{line}", "", 2 * depth))
    }

    /// Writes the comments before all else.
    pub(crate) fn head(&self, page: &mut Page) -> fmt::Result {
        Self::put(page, 0, Some(&self.head))?;
        page.part()
    }

    /// Writes the comments before the line of a thing.
    pub(crate) fn before(&self, page: &mut Page, depth: usize, id: Id) -> fmt::Result {
        Self::put(page, depth, self.before.get(&id))
    }

    /// Writes the lines that are not known in a thing, or in a line without a number, behind all that is known there.
    pub(crate) fn within(
        &self,
        page: &mut Page,
        depth: usize,
        within: Option<Id>,
        told: impl fmt::Display,
    ) -> fmt::Result {
        if self.blocks.is_empty() {
            return Ok(());
        }
        let blocks = self.blocks.get(&place(within, told)?);
        for (further, line) in blocks.into_iter().flatten().flatten() {
            writeln!(page, "{:1$}{line}", "", 2 * depth + further)?;
        }
        Ok(())
    }

    /// Writes the attributes that end a line, and ends it, with `!` before it if it had that.
    pub(crate) fn end(&self, page: &mut Page, within: Option<Id>, told: impl fmt::Display) -> fmt::Result {
        if !self.attributes.is_empty() || !self.marked.is_empty() {
            let place = place(within, told)?;
            if let Some(attributes) = self.attributes.get(&place) {
                write!(page, " {attributes}")?;
            }
            if self.marked.contains(&place) {
                page.mark()?;
            }
        }
        page.write_str("\n")
    }

    /// The same of a line in which no known one can stand, with the lines that are not known there.
    pub(crate) fn whole(
        &self,
        page: &mut Page,
        depth: usize,
        within: Option<Id>,
        told: impl fmt::Display,
    ) -> fmt::Result {
        self.end(page, within, &told)?;
        self.within(page, depth + 1, within, told)
    }
}
