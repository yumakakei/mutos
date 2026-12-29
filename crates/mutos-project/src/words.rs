// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Lines and their words, of which all text files of a project are made (docs/DESIGN.md §11.3).
//!
//! A file begins with a line that names its form and the version of that. Each line after it tells of one thing: a first word
//! says of which kind, more words follow in an order of their own, and behind them attributes, `name=value`. Words are
//! separated by blanks, which count only within quotation marks. In what a line stands that is known, its kind tells, however
//! far in it is. Of one that is not known, all lines that stand further in below it are a part.

use std::collections::TryReserveError;
use std::fmt;

use mutos_graph::{Id, Table};

/// Why a file cannot be read, and at which of its lines, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrong {
    /// The line.
    pub line: usize,
    /// What is wrong with it.
    pub what: Fault,
}

/// What is wrong with a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// It is the first one, and does not name this form in a version that is known.
    Heading,
    /// It is the last one, and does not end as a line does.
    End,
    /// A word is missing.
    Missing,
    /// It has a word more than it can have.
    Surplus,
    /// A word is none of those that can stand there.
    Word,
    /// A number is none, or beyond its range.
    Number,
    /// A text does not end, or has something that texts do not have.
    Text,
    /// What it tells of can only lie in something that does not stand above it.
    Place,
    /// It tells a second time what has been told.
    Twice,
    /// It is that of another lane than the name of the file tells.
    Lane,
    /// It is the last one, and its digest is not that of all before it.
    Digest,
    /// There is no memory for it.
    Memory,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Heading => "the file is not of the form that it should have, or of a later version",
            Self::End => "the last line has no end: the file is not whole",
            Self::Missing => "a word is missing",
            Self::Surplus => "there is a word too much",
            Self::Word => "a word is none of those that can stand there",
            Self::Number => "a number is none, or beyond its range",
            Self::Text => "a text does not end, or has something that texts do not have",
            Self::Place => "the line belongs to something that does not stand above it",
            Self::Twice => "this has been told before",
            Self::Lane => "the lane is another one than the name of the file tells",
            Self::Digest => "the file is not whole, or was not changed by MUTOS",
            Self::Memory => "there is no memory for it",
        })
    }
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.what)
    }
}

impl std::error::Error for Wrong {}

impl From<TryReserveError> for Fault {
    fn from(_: TryReserveError) -> Self {
        Self::Memory
    }
}

/// A text that is being made has no fault but that there is no memory for it.
impl From<fmt::Error> for Fault {
    fn from(_: fmt::Error) -> Self {
        Self::Memory
    }
}

impl Fault {
    /// Whether a line with it may be one of a later version, in which other words can stand there. Such a line is kept as it
    /// stands, and does not keep the file from being read.
    pub(crate) const fn is_of_words(self) -> bool {
        matches!(
            self,
            Self::Missing | Self::Surplus | Self::Word | Self::Number | Self::Text
        )
    }
}

/// Why the reading of a file stops: for a fault of the line that is being read, or of one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    Here(Fault),
    At(Wrong),
}

impl Stop {
    /// The same, where the line that is being read is this one.
    pub(crate) fn at(self, line: usize) -> Wrong {
        match self {
            Self::Here(what) => Wrong { line, what },
            Self::At(wrong) => wrong,
        }
    }
}

impl From<Fault> for Stop {
    fn from(what: Fault) -> Self {
        Self::Here(what)
    }
}

impl From<TryReserveError> for Stop {
    fn from(_: TryReserveError) -> Self {
        Self::Here(Fault::Memory)
    }
}

/// Things as a file tells them, in whatever order, each with its key and its line.
#[derive(Debug)]
pub(crate) struct Gathered<K, V>(Vec<(K, usize, V)>);

impl<K, V> Default for Gathered<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: Ord, V> Gathered<K, V> {
    pub(crate) fn push(&mut self, key: K, line: usize, value: V) -> Result<(), TryReserveError> {
        self.0.try_reserve(1)?;
        self.0.push((key, line, value));
        Ok(())
    }

    /// The table of all of them, and nothing here any more. A key that comes a second time is a fault of its line.
    pub(crate) fn take(&mut self) -> Result<Table<K, V>, Stop> {
        let mut entries = std::mem::take(&mut self.0);
        if !entries.is_sorted_by(|(a, ..), (b, ..)| a < b) {
            entries.sort_unstable_by(|(a, one, _), (b, other, _)| a.cmp(b).then(one.cmp(other)));
            let twice = entries.windows(2).filter(|pair| pair[0].0 == pair[1].0);
            if let Some(line) = twice.map(|pair| pair[1].1).min() {
                let what = Fault::Twice;
                return Err(Stop::At(Wrong { line, what }));
            }
        }
        let mut sorted = Vec::new();
        sorted.try_reserve_exact(entries.len())?;
        sorted.extend(entries.into_iter().map(|(key, _, value)| (key, value)));
        Table::of(sorted).map_err(|_| Stop::Here(Fault::Twice))
    }
}

/// The words of a line that have not been read yet.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Words<'a> {
    /// The whole line.
    line: &'a str,
    rest: &'a str,
    /// How many blanks stand before the first one.
    indent: usize,
}

/// What stands between words. Some editors end a line by a carriage return before the line feed.
pub(crate) const BLANKS: [char; 3] = [' ', '\t', '\r'];

const fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r')
}

impl<'a> Words<'a> {
    pub(crate) fn new(line: &'a str) -> Self {
        let own = line.trim_start_matches(BLANKS);
        let indent = line.len() - own.len();
        let line = own.trim_end_matches(BLANKS);
        Self {
            line,
            rest: line,
            indent,
        }
    }

    /// The same line, so far in.
    pub(crate) const fn at(self, indent: usize) -> Self {
        Self { indent, ..self }
    }

    /// How many blanks stand before the line.
    pub(crate) const fn indent(self) -> usize {
        self.indent
    }

    /// The whole line, read or not, without the blanks around it.
    pub(crate) const fn line(self) -> &'a str {
        self.line
    }

    /// Whether the kind of the line has `!` before it: without the line, something would not sound right.
    pub(crate) fn is_marked(self) -> bool {
        self.line.starts_with('!')
    }

    /// What has not been read yet.
    pub(crate) const fn rest(self) -> &'a str {
        self.rest
    }

    /// What has been read since some of the same line was left.
    pub(crate) fn since(self, before: Self) -> &'a str {
        before.rest[..before.rest.len() - self.rest.len()].trim_end_matches(BLANKS)
    }

    /// Takes the next word or attribute off.
    fn take(&mut self) -> Result<Option<&'a str>, Fault> {
        if self.rest.is_empty() {
            return Ok(None);
        }
        // All that counts here are characters of one byte, and no byte of a longer one is one of these.
        let bytes = self.rest.as_bytes();
        let plain = bytes.iter().position(|byte| is_blank(*byte) || *byte == b'"');
        let mut end = plain.unwrap_or(bytes.len());
        if bytes.get(end) == Some(&b'"') {
            let (mut quoted, mut escaped) = (false, false);
            let within = bytes[end..].iter().position(|byte| {
                let ends = !quoted && is_blank(*byte);
                quoted ^= *byte == b'"' && !escaped;
                escaped = quoted && *byte == b'\\' && !escaped;
                ends
            });
            if quoted {
                return Err(Fault::Text);
            }
            end = within.map_or(bytes.len(), |within| end + within);
        }
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest.trim_start_matches(BLANKS);
        Ok(Some(word))
    }

    /// The next word, if the line has one more before its attributes.
    pub(crate) fn try_next(&mut self) -> Result<Option<&'a str>, Fault> {
        let mut later = *self;
        let word = later.take()?.filter(|word| attribute(word).is_none());
        if word.is_some() {
            *self = later;
        }
        Ok(word)
    }

    /// The next word.
    pub(crate) fn next(&mut self) -> Result<&'a str, Fault> {
        self.try_next()?.ok_or(Fault::Missing)
    }

    /// The next word, read in a way of its own.
    pub(crate) fn read<T>(&mut self, read: impl FnOnce(&'a str) -> Result<T, Fault>) -> Result<T, Fault> {
        read(self.next()?)
    }

    /// The next attribute, where no word is left before it: its name, its value, and both as they stand.
    pub(crate) fn attribute(&mut self) -> Result<Option<(&'a str, &'a str, &'a str)>, Fault> {
        let Some(word) = self.take()? else {
            return Ok(None);
        };
        let (name, value) = attribute(word).ok_or(Fault::Surplus)?;
        Ok(Some((name, value, word)))
    }

    /// Nothing, as the line must have come to its end.
    pub(crate) fn end(mut self) -> Result<(), Fault> {
        match self.take()? {
            None => Ok(()),
            Some(_) => Err(Fault::Surplus),
        }
    }
}

/// The name and the value of an attribute. One without which the thing is not right has `!` before its name.
fn attribute(word: &str) -> Option<(&str, &str)> {
    let (name, value) = word.split_once('=')?;
    let plain = name.strip_prefix('!').unwrap_or(name);
    let belongs = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    let is_name = plain.starts_with(|c: char| c.is_ascii_lowercase()) && plain.bytes().all(belongs);
    is_name.then_some((name, value))
}

/// Goes through the lines of a file: its heading, which names a form, and then each, by its number, its first word, which is
/// empty where there is none, and the others.
pub(crate) fn lines<'a>(
    text: &'a str,
    form: &str,
    mut line: impl FnMut(usize, &'a str, Words<'a>) -> Result<(), Stop>,
) -> Result<(), Wrong> {
    let at = |line: usize| move |what| Wrong { line, what };
    let mut rest = text;
    for number in 1.. {
        let Some((now, later)) = rest.split_once('\n') else {
            let is_whole = rest.is_empty() && number > 1;
            return if is_whole { Ok(()) } else { Err(at(number)(Fault::End)) };
        };
        rest = later;
        let mut words = Words::new(now);
        if number == 1 {
            let heading = [words.next(), words.next(), words.next()];
            if heading != [Ok("mutos"), Ok(form), Ok("1")] || words.end().is_err() {
                return Err(at(1)(Fault::Heading));
            }
        } else {
            // A line of a kind that is not known may have words that are none.
            let kind = words.take().ok().flatten().unwrap_or(words.line());
            line(number, kind, words).map_err(|stop| stop.at(number))?;
        }
    }
    Ok(())
}

/// A text without its quotation marks.
pub(crate) fn text(word: &str) -> Result<String, Fault> {
    let within = word.strip_prefix('"').and_then(|word| word.strip_suffix('"'));
    let within = within.ok_or(Fault::Text)?;
    let mut text = String::new();
    text.try_reserve(within.len())?;
    let mut rest = within.chars();
    while let Some(c) = rest.next() {
        let plain = match c {
            '\\' => match rest.next() {
                Some(c @ ('"' | '\\')) => c,
                Some('u') => {
                    let (code, later) = rest
                        .as_str()
                        .strip_prefix('{')
                        .and_then(|rest| rest.split_once('}'))
                        .ok_or(Fault::Text)?;
                    let is_code = !code.is_empty() && code.bytes().all(|byte| byte.is_ascii_hexdigit());
                    let code = u32::from_str_radix(code, 16).ok().filter(|_| is_code);
                    rest = later.chars();
                    code.and_then(char::from_u32).ok_or(Fault::Text)?
                }
                _ => return Err(Fault::Text),
            },
            '"' => return Err(Fault::Text),
            c if c.is_control() => return Err(Fault::Text),
            c => c,
        };
        text.push(plain);
    }
    Ok(text)
}

/// A text between quotation marks: what would end it or the line, and other characters without a shape, are told by their
/// codes.
pub(crate) struct Quoted<'a>(pub(crate) &'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"")?;
        let mut rest = self.0;
        while let Some(at) = rest.find(|c: char| c == '"' || c == '\\' || c.is_control()) {
            let (plain, later) = rest.split_at(at);
            f.write_str(plain)?;
            let mut later = later.chars();
            match later.next() {
                Some(c @ ('"' | '\\')) => write!(f, "\\{c}")?,
                Some(c) => write!(f, "\\u{{{:x}}}", u32::from(c))?,
                None => {}
            }
            rest = later.as_str();
        }
        write!(f, "{rest}\"")
    }
}

/// A file that is being written. The only thing that can go wrong is that there is no memory for it.
#[derive(Debug)]
pub(crate) struct Page(String);

impl fmt::Write for Page {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.try_reserve(text.len()).map_err(|_| fmt::Error)?;
        self.0.push_str(text);
        Ok(())
    }
}

impl Page {
    /// One with its heading.
    pub(crate) fn new(form: &str) -> Result<Self, fmt::Error> {
        let mut page = Self(String::new());
        fmt::Write::write_fmt(&mut page, format_args!("mutos {form} 1\n\n"))?;
        Ok(page)
    }

    /// One of a few lines, which has none.
    pub(crate) const fn bare() -> Self {
        Self(String::new())
    }

    /// Puts `!` before the last line, behind the blanks with which it begins.
    pub(crate) fn mark(&mut self) -> fmt::Result {
        let begins = self.0.rfind('\n').map_or(0, |end| end + 1);
        let blanks = self.0[begins..].bytes().take_while(|byte| *byte == b' ').count();
        self.0.try_reserve(1).map_err(|_| fmt::Error)?;
        self.0.insert(begins + blanks, '!');
        Ok(())
    }

    /// Begins another part of the file, behind one empty line.
    pub(crate) fn part(&mut self) -> fmt::Result {
        fmt::Write::write_str(self, if self.0.ends_with("\n\n") { "" } else { "\n" })
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn finish(self) -> String {
        self.0
    }
}

/// What something tells, as a text of its own.
///
/// # Errors
///
/// Where there is no memory for it.
pub(crate) fn written(told: impl fmt::Display) -> Result<String, fmt::Error> {
    let mut page = Page::bare();
    fmt::Write::write_fmt(&mut page, format_args!("{told}"))?;
    Ok(page.0)
}

/// The numbers for things that were written by hand without one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Numbering {
    next: Option<Id>,
}

impl Numbering {
    /// None at all: every thing has to have its number, as in the files that MUTOS writes.
    pub const NONE: Self = Self { next: None };

    /// Those from a project's next one on, and above all that stand in its files, among them such as were written by hand.
    pub fn after<'a>(next: Id, files: impl IntoIterator<Item = &'a str>) -> Self {
        let mut last = next.get() - 1;
        for part in files.into_iter().flat_map(|file| file.split('#').skip(1)) {
            let digits = part.find(|c: char| !c.is_ascii_digit()).unwrap_or(part.len());
            last = last.max(part[..digits].parse().unwrap_or(0));
        }
        Self {
            next: last.checked_add(1).and_then(Id::new),
        }
    }

    /// The number that the next thing gets.
    #[must_use]
    pub const fn next(self) -> Option<Id> {
        self.next
    }

    /// The number of a thing: that which its line has as its first word, or else the next one.
    pub(crate) fn read(&mut self, words: &mut Words<'_>) -> Result<Id, Fault> {
        let mut later = *words;
        match (later.try_next()?, self.next) {
            (Some(first), next) if first.starts_with('#') || next.is_none() => {
                *words = later;
                id(first)
            }
            (_, Some(next)) => {
                self.next = next.next();
                Ok(next)
            }
            (_, None) => Err(Fault::Missing),
        }
    }
}

/// The number of a thing: `#12`.
pub(crate) fn id(word: &str) -> Result<Id, Fault> {
    let digits = word.strip_prefix('#').ok_or(Fault::Word)?;
    Id::new(whole(digits)?).ok_or(Fault::Number)
}

/// A whole number without a sign or with −, and without a zero before it.
pub(crate) fn whole<T: std::str::FromStr>(word: &str) -> Result<T, Fault> {
    let digits = word.strip_prefix('-').unwrap_or(word);
    let is_plain = digits.bytes().all(|byte| byte.is_ascii_digit()) && (digits.len() == 1 || !digits.starts_with('0'));
    if !is_plain || digits.is_empty() || word == "-0" {
        return Err(Fault::Number);
    }
    word.parse().map_err(|_| Fault::Number)
}

#[cfg(test)]
mod tests {
    use super::{Fault, Quoted, Words, Wrong, lines, text, whole};

    #[test]
    fn words_end_at_blanks_but_not_within_a_text() {
        let mut words = Words::new("  node\t #5  a\"b c\"d x=1 name=\"a \\\" b\" ");
        assert_eq!(words.next(), Ok("node"));
        assert_eq!(words.next(), Ok("#5"));
        assert_eq!(words.next(), Ok("a\"b c\"d"));
        assert_eq!((words.try_next(), words.next()), (Ok(None), Err(Fault::Missing)));
        assert_eq!(words.attribute(), Ok(Some(("x", "1", "x=1"))));
        assert_eq!(
            words.attribute(),
            Ok(Some(("name", "\"a \\\" b\"", "name=\"a \\\" b\"")))
        );
        assert_eq!((words.attribute(), words.end()), (Ok(None), Ok(())));
        let mut words = Words::new("a\r\rx=\"\r\"\r y=1\r\r");
        assert_eq!((words.next(), words.next()), (Ok("a"), Err(Fault::Missing)));
        let pairs = [words.attribute(), words.attribute(), words.attribute()];
        assert_eq!(
            pairs,
            [
                Ok(Some(("x", "\"\r\"", "x=\"\r\""))),
                Ok(Some(("y", "1", "y=1"))),
                Ok(None)
            ]
        );
        assert_eq!(Words::new("a \"b").end(), Err(Fault::Surplus));
        assert_eq!(Words::new("\"b").next(), Err(Fault::Text));
        assert_eq!(Words::new("a=1 b").attribute().map(|_| ()), Ok(()));
        for (word, is_one) in [
            ("!a=1", true),
            ("x-b2=", true),
            ("!=1", false),
            ("2=1", false),
            ("A4=1", false),
            ("a!=1", false),
        ] {
            assert_eq!(super::attribute(word).is_some(), is_one, "{word}");
        }
    }

    #[test]
    fn texts_come_back_from_their_quotation_marks() {
        for plain in ["", "ピアノ", "a \"b\" \\ c", "\n\t\u{0}\u{7f}\u{85}", "\\u{41}"] {
            let quoted = Quoted(plain).to_string();
            assert!(!quoted.contains('\n'), "{quoted}");
            assert_eq!(text(&quoted).as_deref(), Ok(plain));
        }
        assert_eq!(text("\"\\u{1F3B9}\"").as_deref(), Ok("🎹"));
        for wrong in [
            "a",
            "\"",
            "\"a",
            "\"a\"b\"",
            "\"\\n\"",
            "\"\\u{}\"",
            "\"\\u{d800}\"",
            "\"\\u{+41}\"",
            "\"\t\"",
        ] {
            assert_eq!(text(wrong), Err(Fault::Text), "{wrong}");
        }
    }

    #[test]
    fn whole_numbers_have_one_form() {
        assert_eq!(
            (whole("0"), whole("-12"), whole::<i64>("007")),
            (Ok(0_i64), Ok(-12), Err(Fault::Number))
        );
        for wrong in ["", "-", "-0", "+1", " 1", "1_000", "١", "9223372036854775808"] {
            assert_eq!(whole::<i64>(wrong), Err(Fault::Number), "{wrong}");
        }
    }

    #[test]
    fn a_file_has_a_heading_and_its_last_line_an_end() {
        let count = |text: &str| {
            let mut kinds = Vec::new();
            lines(text, "graph", |_, kind, _| {
                kinds.push(kind.to_owned());
                Ok(())
            })
            .map(|()| kinds)
        };
        let kinds = ["", "a", "b"].map(str::to_owned).to_vec();
        assert_eq!(count("mutos graph 1\n\na 1\r\n  b\n"), Ok(kinds));
        assert_eq!(count("mutos graph 1\n"), Ok(vec![]));
        for (text, line, what) in [
            ("", 1, Fault::End),
            ("mutos graph 1", 1, Fault::End),
            ("mutos lane 1\n", 1, Fault::Heading),
            ("mutos graph 2\n", 1, Fault::Heading),
            ("mutos graph 1 x\n", 1, Fault::Heading),
            ("mutos graph 1\na\nb", 3, Fault::End),
        ] {
            assert_eq!(count(text), Err(Wrong { line, what }), "{text}");
        }
    }
}
