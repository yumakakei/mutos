// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! How the timeline writes what lies on it: points and how a value goes on from one to the next, notes by their names,
//! intervals, metres, controllers and fades.

use std::fmt::{self, Write as _};
use std::num::NonZeroU32;

use mutos_graph::{Name, Real, Space, Value};
use mutos_timeline::{
    Beats, ChannelController, ControlPoint, Fade, FadeShape, Group, Handle, Interval, Letter, Metre, NoteController,
    Pad, Pitch, Rational, Seconds, Shape, Span, Spelling, Way,
};

use crate::values::{Decimal, Fraction, Kind, Told, fraction, name, number, real, space, value};
use crate::words::{Fault, Words, whole};

/// A handle: where it stands and its value, `0.42,900.0`.
pub(crate) fn handle(word: &str) -> Result<Handle, Fault> {
    let (at, value) = word.split_once(',').ok_or(Fault::Word)?;
    Ok(Handle {
        at: number(at)?,
        value: number(value)?,
    })
}

pub(crate) struct Drawn(pub(crate) [Handle; 2]);

impl fmt::Display for Drawn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [first, second] = self.0;
        let numbers = [first.at, first.value, second.at, second.value].map(Decimal);
        write!(f, "{},{} {},{}", numbers[0], numbers[1], numbers[2], numbers[3])
    }
}

/// The word that tells how a value goes on, the handles of a curve, and to what it leads.
type Going<'a> = (&'a str, Option<[Handle; 2]>, &'a str);

/// How a value goes on, as the last words of a line tell it: nothing where it stays, or `line`, `curve`, `swell` or `around`.
pub(crate) fn onwards<'a>(words: &mut Words<'a>) -> Result<Option<Going<'a>>, Fault> {
    let Some(kind) = words.try_next()? else {
        return Ok(None);
    };
    let first = match kind {
        "line" | "around" => return Ok(Some((kind, None, words.next()?))),
        "curve" | "swell" => words.next()?,
        _ => return Err(Fault::Word),
    };
    // A swell may do without handles, and its first word is that to which it leads then.
    let Some(second) = words.try_next()? else {
        let is_whole = kind == "swell";
        return is_whole.then_some(Some((kind, None, first))).ok_or(Fault::Missing);
    };
    Ok(Some((kind, Some([handle(first)?, handle(second)?]), words.next()?)))
}

/// A point of a control behind its place: its value, and how it goes on.
pub(crate) fn point(words: &mut Words<'_>) -> Result<ControlPoint, Fault> {
    let from = words.read(value)?;
    let way = match onwards(words)? {
        None => Way::Hold,
        Some(("curve", Some(handles), to)) => Way::Curve {
            handles,
            to: value(to)?,
        },
        Some(("swell", handles, to)) => Way::Swell {
            handles,
            to: value(to)?,
        },
        Some(("line", _, to)) => Way::Straight { to: value(to)? },
        Some((_, _, to)) => Way::Around { to: value(to)? },
    };
    Ok(ControlPoint { value: from, way })
}

/// The same as it is written.
pub(crate) struct Point<'a>(pub(crate) &'a ControlPoint);

impl fmt::Display for Point<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", Told(&self.0.value))?;
        match &self.0.way {
            Way::Hold => Ok(()),
            Way::Straight { to } => write!(f, " line {}", Told(to)),
            Way::Curve { handles, to } => write!(f, " curve {} {}", Drawn(*handles), Told(to)),
            Way::Swell { handles: None, to } => write!(f, " swell {}", Told(to)),
            Way::Swell {
                handles: Some(handles),
                to,
            } => write!(f, " swell {} {}", Drawn(*handles), Told(to)),
            Way::Around { to } => write!(f, " around {}", Told(to)),
        }
    }
}

/// The value as one of a space, wherever it stands in a point.
pub(crate) fn settle(point: &mut ControlPoint, space: &Space) {
    let settle = |value: &mut Value| {
        let old = std::mem::replace(value, Value::Switch(false));
        *value = space.settle(old);
    };
    settle(&mut point.value);
    match &mut point.way {
        Way::Hold => {}
        Way::Straight { to } | Way::Curve { to, .. } | Way::Swell { to, .. } | Way::Around { to } => settle(to),
    }
}

/// How a tempo goes on.
pub(crate) fn shape(words: &mut Words<'_>) -> Result<Shape, Fault> {
    Ok(match onwards(words)? {
        None => Shape::Hold,
        Some(("curve", Some(handles), to)) => Shape::Curve {
            handles,
            to: number(to)?,
        },
        Some(("line", None, to)) => Shape::Line { to: number(to)? },
        Some(_) => return Err(Fault::Word),
    })
}

/// The same as it is written, with a blank before it.
pub(crate) struct Onwards<'a>(pub(crate) &'a Shape);

impl fmt::Display for Onwards<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Shape::Hold => Ok(()),
            Shape::Line { to } => write!(f, " line {}", Decimal(*to)),
            Shape::Curve { handles, to } => write!(f, " curve {} {}", Drawn(*handles), Decimal(*to)),
        }
    }
}

const LETTERS: [(char, Letter); 7] = [
    ('C', Letter::C),
    ('D', Letter::D),
    ('E', Letter::E),
    ('F', Letter::F),
    ('G', Letter::G),
    ('A', Letter::A),
    ('B', Letter::B),
];

/// How a sign is written by which something is raised by so many semitones: up to three `#` or `b`, or else the number in
/// parentheses, where the name of the sign may stand as well.
struct Raised<'a>(f64, Option<&'a Name>);

/// The signs that need no parentheses.
const SIGNS: [(&str, f64); 7] = [
    ("", 0.0),
    ("#", 1.0),
    ("b", -1.0),
    ("##", 2.0),
    ("bb", -2.0),
    ("###", 3.0),
    ("bbb", -3.0),
];

impl fmt::Display for Raised<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let known = SIGNS.iter().find(|(_, raised)| Real::new(*raised) == Real::new(self.0));
        match (known, self.1) {
            (Some((signs, _)), None) => f.write_str(signs),
            (_, None) => write!(f, "({})", Decimal(self.0)),
            (_, Some(name)) => write!(f, "({},{name})", Decimal(self.0)),
        }
    }
}

/// By how much the signs at the beginning of a word raise what stands behind them, and by which sign, if they tell it.
fn raised(word: &str) -> Result<(f64, Option<Name>, &str), Fault> {
    if let Some(within) = word.strip_prefix('(') {
        let (within, rest) = within.split_once(')').ok_or(Fault::Word)?;
        let (raised, sign) = match within.split_once(',') {
            Some((raised, sign)) => (raised, Some(name(sign)?)),
            None => (within, None),
        };
        return Ok((number(raised)?, sign, rest));
    }
    let (sign, raises) = if word.starts_with('b') { ('b', -1.0) } else { ('#', 1.0) };
    let rest = word.trim_start_matches(sign);
    let count = u32::try_from(word.len() - rest.len()).map_err(|_| Fault::Number)?;
    Ok((raises * f64::from(count), None, rest))
}

/// A letter and its sign, `F#`, `Bbb`, `E(-0.5)` or `E(-0.5,koron)`; and what stands behind them.
fn spelled(word: &str) -> Result<(Spelling, &str), Fault> {
    let mut rest = word.chars();
    let first = rest.next().ok_or(Fault::Word)?;
    let known = LETTERS.iter().find(|(letter, _)| *letter == first);
    let letter = known.map(|(_, letter)| *letter).ok_or(Fault::Word)?;
    let (alteration, sign, rest) = raised(rest.as_str())?;
    let spelling = Spelling::new(letter, alteration).ok_or(Fault::Number)?;
    let spelling = match sign {
        Some(sign) => spelling.by(sign),
        None => spelling,
    };
    Ok((spelling, rest))
}

/// A letter and its sign alone.
pub(crate) fn spelling(word: &str) -> Result<Spelling, Fault> {
    match spelled(word)? {
        (spelling, "") => Ok(spelling),
        _ => Err(Fault::Word),
    }
}

/// The same as it is written.
pub(crate) struct Signs<'a>(pub(crate) &'a Spelling);

impl fmt::Display for Signs<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}{}", self.0.letter(), Raised(self.0.alteration(), self.0.sign()))
    }
}

/// The name of a note in an octave: `C#4`.
pub(crate) fn note(word: &str) -> Result<(Spelling, i32), Fault> {
    let (spelling, octave) = spelled(word)?;
    Ok((spelling, whole(octave)?))
}

/// A pitch: a name in an octave, `C#4`; a height in semitones, `61.0`; or a height and how it is written, `C#@60.774`.
pub(crate) fn pitch(word: &str) -> Result<Pitch, Fault> {
    if !word.starts_with(|c: char| c.is_ascii_uppercase()) {
        let (semitones, spelling) = (real(word)?, None);
        return Ok(Pitch::Height { semitones, spelling });
    }
    let (own, rest) = spelled(word)?;
    if let Some(semitones) = rest.strip_prefix('@') {
        let (semitones, spelling) = (real(semitones)?, Some(own));
        return Ok(Pitch::Height { semitones, spelling });
    }
    let (spelling, octave) = (own, whole(rest)?);
    Ok(Pitch::Named { spelling, octave })
}

/// The same as it is written.
pub(crate) struct Sounding<'a>(pub(crate) &'a Pitch);

impl fmt::Display for Sounding<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Pitch::Named { spelling, octave } => write!(f, "{}{octave}", Signs(spelling)),
            Pitch::Height {
                semitones,
                spelling: None,
            } => Decimal(semitones.get()).fmt(f),
            Pitch::Height {
                semitones,
                spelling: Some(spelling),
            } => write!(f, "{}@{}", Signs(spelling), Decimal(semitones.get())),
        }
    }
}

/// An interval above a root: its sign, and the number of its letter, that of the root being the first: `b3`, `(-0.5,koron)3`.
pub(crate) fn interval(word: &str) -> Result<Interval, Fault> {
    let (alteration, sign, letter) = raised(word)?;
    let letter: i64 = whole(letter)?;
    let letters = i32::try_from(letter - 1).map_err(|_| Fault::Number)?;
    let interval = Interval::new(letters, alteration).ok_or(Fault::Number)?;
    Ok(Interval { sign, ..interval })
}

/// The same as it is written.
pub(crate) struct Above<'a>(pub(crate) &'a Interval);

impl fmt::Display for Above<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let raised = Raised(self.0.alteration.get(), self.0.sign.as_ref());
        write!(f, "{raised}{}", i64::from(self.0.letters) + 1)
    }
}

/// A number above 0.
fn count(word: &str) -> Result<NonZeroU32, Fault> {
    whole(word).and_then(|number| NonZeroU32::new(number).ok_or(Fault::Number))
}

/// So many notes of a kind: `3/8`.
pub(crate) fn notes(word: &str) -> Result<Group, Fault> {
    let (notes, unit) = word.split_once('/').ok_or(Fault::Word)?;
    Ok(Group::new(count(notes)?, count(unit)?))
}

/// A metre whose groups have no names and all lie as deep: `3/4`, `2+2+3/8`, `3/4+1/16`. A group without a unit has that of
/// the next one.
pub(crate) fn metre(word: &str) -> Result<Metre, Fault> {
    let mut groups = Vec::new();
    let mut unit = None;
    for part in word.rsplit('+') {
        let group = match (part.contains('/'), unit) {
            (true, _) => notes(part)?,
            (false, Some(unit)) => Group::new(count(part)?, unit),
            (false, None) => return Err(Fault::Word),
        };
        unit = Some(group.unit);
        groups.try_reserve(1)?;
        groups.push(group);
    }
    groups.reverse();
    Metre::new(groups).ok_or(Fault::Number)
}

/// The same as it is written; none where a group has more to tell.
pub(crate) fn plain(metre: &Metre) -> Option<impl fmt::Display + '_> {
    let groups = metre.groups();
    let is_plain = groups.iter().all(|group| group.level == 1 && group.name.is_none());
    let write = move |f: &mut fmt::Formatter<'_>| {
        groups.iter().enumerate().try_for_each(|(at, group)| {
            f.write_str(if at == 0 { "" } else { "+" })?;
            write!(f, "{}", group.notes)?;
            let next = groups.get(at + 1).map(|next| next.unit);
            if next == Some(group.unit) {
                Ok(())
            } else {
                write!(f, "/{}", group.unit)
            }
        })
    };
    is_plain.then(|| fmt::from_fn(write))
}

/// The number of a controller after a slash.
fn parts<const N: usize>(numbers: &str) -> Result<[u8; N], Fault> {
    let mut parts = numbers.split('/');
    let mut all = [0; N];
    for number in &mut all {
        *number = whole(parts.next().ok_or(Fault::Word)?)?;
    }
    if parts.next().is_some() {
        Err(Fault::Word)
    } else {
        Ok(all)
    }
}

/// The controller of a channel: `pitch`, `bend`, `pressure`, `change/64`, `registered/0/6`, `assignable/1/2`, or a name and a
/// space.
pub(crate) fn controller(words: &mut Words<'_>) -> Result<ChannelController, Fault> {
    let word = words.next()?;
    if let Some(of) = words.try_next()? {
        return Ok(ChannelController::Named(name(word)?, space(of)?));
    }
    Ok(match word.split_once('/').unwrap_or((word, "")) {
        ("pitch", "") if word == "pitch" => ChannelController::Pitch,
        ("bend", "") if word == "bend" => ChannelController::Bend,
        ("pressure", "") if word == "pressure" => ChannelController::Pressure,
        ("change", number) => ChannelController::Change(parts::<1>(number)?[0]),
        ("registered", numbers) => {
            let [bank, index] = parts(numbers)?;
            ChannelController::Registered(bank, index)
        }
        ("assignable", numbers) => {
            let [bank, index] = parts(numbers)?;
            ChannelController::Assignable(bank, index)
        }
        _ => return Err(Fault::Word),
    })
}

/// The same as it is written.
pub(crate) struct Driven<'a>(pub(crate) &'a ChannelController);

impl fmt::Display for Driven<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            ChannelController::Pitch => f.write_str("pitch"),
            ChannelController::Bend => f.write_str("bend"),
            ChannelController::Pressure => f.write_str("pressure"),
            ChannelController::Change(number) => write!(f, "change/{number}"),
            ChannelController::Registered(bank, index) => write!(f, "registered/{bank}/{index}"),
            ChannelController::Assignable(bank, index) => write!(f, "assignable/{bank}/{index}"),
            ChannelController::Named(name, space) => write!(f, "{name} {}", Kind(space)),
        }
    }
}

/// The controller of a note: `pitch`, `pressure`, `registered/7`, `assignable/12`, or a name and a space.
pub(crate) fn note_controller(words: &mut Words<'_>) -> Result<NoteController, Fault> {
    let word = words.next()?;
    if let Some(of) = words.try_next()? {
        return Ok(NoteController::Named(name(word)?, space(of)?));
    }
    Ok(match word.split_once('/') {
        None if word == "pitch" => NoteController::Pitch,
        None if word == "pressure" => NoteController::Pressure,
        Some(("registered", number)) => NoteController::Registered(whole(number)?),
        Some(("assignable", number)) => NoteController::Assignable(whole(number)?),
        _ => return Err(Fault::Word),
    })
}

/// The same as it is written.
pub(crate) struct DrivenNote<'a>(pub(crate) &'a NoteController);

impl fmt::Display for DrivenNote<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            NoteController::Pitch => f.write_str("pitch"),
            NoteController::Pressure => f.write_str("pressure"),
            NoteController::Registered(number) => write!(f, "registered/{number}"),
            NoteController::Assignable(number) => write!(f, "assignable/{number}"),
            NoteController::Named(name, space) => write!(f, "{name} {}", Kind(space)),
        }
    }
}

/// The key that a note presses: its number or its name.
pub(crate) fn pad(word: &str) -> Result<Pad, Fault> {
    if word.starts_with(|c: char| c.is_ascii_digit()) {
        whole(word).map(Pad::Number)
    } else {
        name(word).map(Pad::Named)
    }
}

/// The same as it is written.
pub(crate) struct Pressed<'a>(pub(crate) &'a Pad);

impl fmt::Display for Pressed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Pad::Number(number) => number.fmt(f),
            Pad::Named(name) => name.fmt(f),
        }
    }
}

/// A length of time in beats, `1/16`, or in seconds, `1/100s`.
pub(crate) fn span(word: &str) -> Result<Span, Fault> {
    match word.strip_suffix('s') {
        Some(word) => seconds(word).map(Span::Seconds),
        None => beats(word).map(Span::Beats),
    }
}

/// The same as it is written.
pub(crate) struct Lasting(pub(crate) Span);

impl fmt::Display for Lasting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Span::Beats(beats) => told(beats).fmt(f),
            Span::Seconds(seconds) => write!(f, "{}s", told(seconds)),
        }
    }
}

/// A fade: its seconds and its shape, `1/100,power`, or `1/5,curve` and the numbers of the two handles.
pub(crate) fn fade(word: &str) -> Result<Fade, Fault> {
    let mut parts = word.split(',');
    let mut next = || parts.next().ok_or(Fault::Word);
    let length = Seconds(fraction(next()?)?);
    let shape = match next()? {
        "line" => FadeShape::Straight,
        "power" => FadeShape::EqualPower,
        "curve" => {
            let mut handle = || {
                let (at, value) = (number(next()?)?, number(next()?)?);
                Ok::<_, Fault>(Handle { at, value })
            };
            FadeShape::Curve([handle()?, handle()?])
        }
        _ => return Err(Fault::Word),
    };
    if parts.next().is_some() {
        Err(Fault::Word)
    } else {
        Ok(Fade { length, shape })
    }
}

/// The same as it is written.
pub(crate) struct Faded(pub(crate) Fade);

impl fmt::Display for Faded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},", Fraction(self.0.length.0))?;
        match &self.0.shape {
            FadeShape::Straight => f.write_str("line"),
            FadeShape::EqualPower => f.write_str("power"),
            FadeShape::Curve([first, second]) => {
                let numbers = [first.at, first.value, second.at, second.value].map(Decimal);
                write!(f, "curve,{},{},{},{}", numbers[0], numbers[1], numbers[2], numbers[3])
            }
        }
    }
}

/// A list without blanks, `0,11,3`, or `-` where it is empty.
pub(crate) fn list<T>(word: &str, read: impl Fn(&str) -> Result<T, Fault>) -> Result<Vec<T>, Fault> {
    let mut all = Vec::new();
    for word in word.split(',').filter(|_| word != "-") {
        all.try_reserve(1)?;
        all.push(read(word)?);
    }
    Ok(all)
}

/// The same as it is written.
pub(crate) struct Listed<'a, T>(pub(crate) &'a [T]);

impl<T: fmt::Display> fmt::Display for Listed<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_char('-');
        }
        let mut items = self.0.iter().enumerate();
        items.try_for_each(|(at, item)| write!(f, "{}{item}", if at == 0 { "" } else { "," }))
    }
}

/// A place in beats, or in seconds.
pub(crate) fn beats(word: &str) -> Result<Beats, Fault> {
    fraction(word).map(Beats)
}

pub(crate) fn seconds(word: &str) -> Result<Seconds, Fault> {
    fraction(word).map(Seconds)
}

/// The same as it is written.
pub(crate) fn told(place: impl Into<Rational>) -> Fraction {
    Fraction(place.into())
}

#[cfg(test)]
mod tests {
    use mutos_timeline::{Metre, Pitch};

    use super::{
        Above, Driven, DrivenNote, Faded, Lasting, Listed, Pressed, Signs, Sounding, controller, fade, interval, list,
        metre, note_controller, pad, pitch, plain, span, spelling,
    };
    use crate::words::{Fault, Words, whole};

    #[test]
    fn notes_are_named_as_musicians_name_them() {
        for word in [
            "C4",
            "B#3",
            "Bbb-1",
            "F###4",
            "C(0.5)4",
            "E(-0.5)4",
            "E(-0.5,koron)4",
            "E(-1.0,flat-arabic)4",
            "C(4.0)4",
            "61.0",
            "-1e300",
            "inf",
            "C#@60.774193548387096",
            "E(-0.5,koron)@63.4",
            "C2147483647",
        ] {
            assert_eq!(pitch(word).map(|read| Sounding(&read).to_string()).as_deref(), Ok(word));
        }
        // Other ways to write the same.
        for (word, same) in [
            ("61", "61.0"),
            ("C(1)4", "C#4"),
            ("C####4", "C(4.0)4"),
            ("C(-0)4", "C4"),
        ] {
            assert_eq!(
                pitch(word).map(|read| Sounding(&read).to_string()).as_deref(),
                Ok(same),
                "{word}"
            );
        }
        let Ok(Pitch::Named { spelling: read, octave }) = pitch("Eb-2") else {
            panic!("a name");
        };
        assert_eq!((Signs(&read).to_string().as_str(), octave), ("Eb", -2));
        assert_eq!(spelling("Eb"), Ok(read));
        for wrong in [
            "",
            "c4",
            "H4",
            "C",
            "C#",
            "C#b4",
            "Cb04",
            "C(0.5)",
            "C(4",
            "C()4",
            "C(x)4",
            "C(inf)4",
            "C(0.5,)4",
            "C(0.5,1)4",
            "C99999999999",
            "C4.5",
            "C4@60.0",
            "C@",
            "@60.0",
        ] {
            assert!(pitch(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn intervals_count_letters_from_the_root() {
        for word in [
            "1",
            "b3",
            "#4",
            "8",
            "(-0.5)3",
            "(-0.5,koron)3",
            "bb7",
            "0",
            "b-6",
            "-2147483647",
            "2147483648",
        ] {
            let read = interval(word).expect("an interval");
            assert_eq!(Above(&read).to_string(), word);
        }
        assert_eq!(
            interval("b3").map(|read| (read.letters, read.semitones().to_bits())),
            Ok((2, 3.0_f64.to_bits()))
        );
        for wrong in ["", "b", "3b", "#", "2147483649", "3.0"] {
            assert!(interval(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn metres_are_written_by_their_groups() {
        let written = |metre: &Metre| plain(metre).map(|plain| plain.to_string());
        for word in ["3/4", "2+2+3/8", "3/4+1/16", "2+2/8+3/4", "5/12", "1/8+1+1/16"] {
            let read = metre(word).expect("a metre");
            assert_eq!(written(&read).as_deref(), Some(word));
        }
        assert_eq!(
            metre("2/8+2/8+3/8").ok().and_then(|read| written(&read)).as_deref(),
            Some("2+2+3/8")
        );
        for wrong in ["", "3", "3/", "/4", "0/4", "3/0", "3/4+", "+3/4", "3/4+2", "3/4/4"] {
            assert!(metre(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn controllers_fades_and_the_rest_have_one_form() {
        for word in [
            "pitch",
            "bend",
            "pressure",
            "change/64",
            "registered/0/6",
            "assignable/1/2",
            "breath level",
            "pitch log/Hz",
        ] {
            let read = controller(&mut Words::new(word)).map(|read| Driven(&read).to_string());
            assert_eq!(read.as_deref(), Ok(word));
        }
        for word in ["pitch", "pressure", "registered/7", "assignable/255", "cutoff log/Hz"] {
            let read = note_controller(&mut Words::new(word)).map(|read| DrivenNote(&read).to_string());
            assert_eq!(read.as_deref(), Ok(word));
        }
        for wrong in [
            "change",
            "change/",
            "change/256",
            "change/1/2",
            "registered/0/6/1",
            "bend/",
            "bend/1",
            "registered/1",
            "sustain",
            "sustain log/",
        ] {
            assert!(controller(&mut Words::new(wrong)).is_err(), "{wrong}");
        }
        for word in ["1/100,power", "0,line", "2,curve,0.42,0.0,0.58,1.0"] {
            assert_eq!(fade(word).map(|read| Faded(read).to_string()).as_deref(), Ok(word));
        }
        for wrong in ["", "1", "1,", "1,sine", "1,line,2", "1,curve,0.1,0.2,0.3"] {
            let expected = if wrong.is_empty() { Fault::Number } else { Fault::Word };
            assert_eq!(fade(wrong).err(), Some(expected), "{wrong}");
        }
        for word in ["0", "36", "snare"] {
            assert_eq!(pad(word).map(|read| Pressed(&read).to_string()).as_deref(), Ok(word));
        }
        for word in ["1/16", "-1/100s", "0", "0s"] {
            assert_eq!(span(word).map(|read| Lasting(read).to_string()).as_deref(), Ok(word));
        }
        for word in ["-", "0", "0,11,3"] {
            assert_eq!(
                list(word, whole::<u32>)
                    .map(|read| Listed(&read).to_string())
                    .as_deref(),
                Ok(word)
            );
        }
        assert!(
            pad("-1").is_err()
                && span("s").is_err()
                && list("1,", whole::<u32>).is_err()
                && list("", whole::<u32>).is_err()
        );
    }
}
