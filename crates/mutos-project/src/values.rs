// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! How values are written, each in one form alone, and read (docs/DESIGN.md §11.3): numbers, fractions, the values of all
//! spaces, spaces and channel layouts.

use std::fmt::{self, Write as _};
use std::num::NonZeroUsize;
use std::sync::Arc;

use mutos_graph::{
    Channel, Constant, CurvePoint, Digest, Ear, Id, Layout, Line, Name, NameError, Normalization, Place, Real, Slot,
    Space, Unit, Value,
};
use mutos_timeline::{Handle, Rational};

use crate::kept::Kept;
use crate::music::Drawn;
use crate::words::{Fault, Page, Quoted, id, text, whole};

/// A name.
pub(crate) fn name(word: &str) -> Result<Name, Fault> {
    Name::new(word).map_err(|error| match error {
        NameError::Characters => Fault::Word,
        NameError::Memory(_) => Fault::Memory,
    })
}

/// A port or a parameter: `level`, or `level#8` for the row 8.
pub(crate) fn slot(word: &str) -> Result<Slot, Fault> {
    let (port, row) = word.split_at(word.find('#').unwrap_or(word.len()));
    Ok(Slot {
        name: name(port)?,
        row: if row.is_empty() { None } else { Some(id(row)?) },
    })
}

/// A fraction: `4`, `-1/2`.
pub(crate) fn fraction(word: &str) -> Result<Rational, Fault> {
    let (numerator, denominator) = word.split_once('/').unwrap_or((word, "1"));
    let denominator: i64 = whole(denominator)?;
    if denominator < 1 {
        return Err(Fault::Number);
    }
    Rational::new(whole(numerator)?, denominator).ok_or(Fault::Number)
}

/// A fraction as it is written.
pub(crate) struct Fraction(pub(crate) Rational);

impl fmt::Display for Fraction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.denominator() {
            1 => write!(f, "{}", self.0.numerator()),
            denominator => write!(f, "{}/{denominator}", self.0.numerator()),
        }
    }
}

/// A number: `800.0`, `1e-300`, `-inf`, and a whole one without a point as well. It is the binary64 number nearest to what
/// is written.
pub(crate) fn number(word: &str) -> Result<f64, Fault> {
    match word {
        "inf" => return Ok(f64::INFINITY),
        "-inf" => return Ok(f64::NEG_INFINITY),
        _ => {}
    }
    let (digits, exponent) = word.split_once('e').unwrap_or((word, "0"));
    let (before, behind) = digits.split_once('.').unwrap_or((digits, "0"));
    let before = before.strip_prefix('-').unwrap_or(before);
    let exponent = exponent.strip_prefix('-').unwrap_or(exponent);
    let are_digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if ![before, behind, exponent].into_iter().all(are_digits) {
        return Err(Fault::Number);
    }
    // The shortest digits that Rust writes come back as the number itself, and any others as the nearest one.
    let number: f64 = word.parse().map_err(|_| Fault::Number)?;
    if number.is_finite() {
        Ok(number)
    } else {
        Err(Fault::Number)
    }
}

/// A number that is not a whole one by its looks.
pub(crate) fn real(word: &str) -> Result<Real, Fault> {
    Real::new(number(word)?).ok_or(Fault::Number)
}

/// A number as it is written: by the fewest digits that lead back to it, with a point or an exponent.
pub(crate) struct Decimal(pub(crate) f64);

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

/// Several numbers in parentheses.
fn numbers<const N: usize>(within: &str) -> Result<Option<[Real; N]>, Fault> {
    if within.split(',').count() != N {
        return Ok(None);
    }
    let mut numbers = [Real::new(0.0).ok_or(Fault::Number)?; N];
    for (number, word) in numbers.iter_mut().zip(within.split(',')) {
        *number = real(word)?;
    }
    Ok(Some(numbers))
}

/// A value, by its looks alone: what its space is, a file may not tell.
pub(crate) fn value(word: &str) -> Result<Value, Fault> {
    if let Some(within) = word.strip_prefix('(').and_then(|word| word.strip_suffix(')')) {
        if let Some(place) = numbers(within)? {
            return Ok(Value::Position(place));
        }
        return numbers(within)?.map(Value::Orientation).ok_or(Fault::Word);
    }
    Ok(match word {
        "on" => Value::Switch(true),
        "off" => Value::Switch(false),
        "inf" | "-inf" => Value::Number(real(word)?),
        _ if word.starts_with(|c: char| c.is_ascii_alphabetic()) => Value::Choice(name(word)?),
        _ if word.contains(['.', 'e']) => Value::Number(real(word)?),
        _ => match word.split_once('/') {
            None => Value::Whole(whole(word)?),
            Some((numerator, denominator)) => quotient(whole(numerator)?, whole(denominator)?).ok_or(Fault::Number)?,
        },
    })
}

/// A quotient of two whole numbers, the second above 0: a fraction, or a whole number where it is one.
fn quotient(numerator: i64, denominator: i64) -> Option<Value> {
    if denominator < 1 {
        return None;
    }
    let whole = (numerator % denominator == 0).then(|| Value::Whole(numerator / denominator));
    whole.or_else(|| mutos_graph::Fraction::new(numerator, denominator).map(Value::Fraction))
}

/// A value as it is written.
pub(crate) struct Told<'a>(pub(crate) &'a Value);

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let several = |f: &mut fmt::Formatter<'_>, numbers: &[Real]| {
            for (at, number) in numbers.iter().enumerate() {
                let before = if at == 0 { "(" } else { "," };
                write!(f, "{before}{}", Decimal(number.get()))?;
            }
            f.write_str(")")
        };
        match self.0 {
            Value::Number(number) => Decimal(number.get()).fmt(f),
            Value::Whole(number) => number.fmt(f),
            Value::Fraction(number) => write!(f, "{}/{}", number.numerator(), number.denominator()),
            Value::Switch(on) => f.write_str(if *on { "on" } else { "off" }),
            Value::Choice(name) => name.fmt(f),
            Value::Position(place) => several(f, place),
            Value::Orientation(parts) => several(f, parts),
        }
    }
}

/// A space: `log/Hz`, `choice(low,high)`.
pub(crate) fn space(word: &str) -> Result<Space, Fault> {
    if let Some(within) = word.strip_prefix("choice(").and_then(|word| word.strip_suffix(')')) {
        let mut names = Vec::new();
        for word in within.split(',').filter(|_| !within.is_empty()) {
            names.try_reserve(1)?;
            names.push(name(word)?);
        }
        return Ok(Space::Choice(Arc::new(names)));
    }
    let (kind, unit) = match word.split_once('/') {
        Some((kind, unit)) => (kind, Unit::of(name(unit)?)),
        None => (word, Unit::One),
    };
    Ok(match (kind, unit) {
        ("linear", unit) => Space::Linear(unit),
        ("log", unit) => Space::Logarithmic(unit),
        ("whole", unit) => Space::Whole(unit),
        ("level", Unit::One) => Space::Decibels,
        ("switch", Unit::One) => Space::Switch,
        ("angle", Unit::One) => Space::Angle,
        ("position", Unit::One) => Space::Position,
        ("orientation", Unit::One) => Space::Orientation,
        _ => return Err(Fault::Word),
    })
}

/// A space as it is written.
pub(crate) struct Kind<'a>(pub(crate) &'a Space);

impl fmt::Display for Kind<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut of = |kind: &str, unit: &Unit| match unit.name() {
            Some(unit) => write!(f, "{kind}/{unit}"),
            None => f.write_str(kind),
        };
        match self.0 {
            Space::Linear(unit) => of("linear", unit),
            Space::Logarithmic(unit) => of("log", unit),
            Space::Whole(unit) => of("whole", unit),
            Space::Decibels => f.write_str("level"),
            Space::Switch => f.write_str("switch"),
            Space::Angle => f.write_str("angle"),
            Space::Position => f.write_str("position"),
            Space::Orientation => f.write_str("orientation"),
            Space::Choice(names) => {
                f.write_str("choice(")?;
                for (at, name) in names.iter().enumerate() {
                    write!(f, "{}{name}", if at == 0 { "" } else { "," })?;
                }
                f.write_str(")")
            }
        }
    }
}

/// The layouts that go by a name.
const NAMED: [&str; 9] = [
    "mono", "stereo", "mid-side", "5.1", "7.1", "5.1.2", "5.1.4", "7.1.4", "22.2",
];

/// The parts of a list, separated by commas that lie in no parentheses.
fn parts(list: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0_u32;
    list.split(move |c| {
        match c {
            '(' => depth = depth.saturating_add(1),
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        c == ',' && depth == 0
    })
}

/// A digest: `sha512-` and 128 digits.
pub(crate) fn digest(word: &str) -> Result<Digest, Fault> {
    let digits = word.strip_prefix("sha512-").ok_or(Fault::Word)?.as_bytes();
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(Fault::Word),
    };
    let mut digest = Digest([0; 64]);
    let (pairs, []) = digits.as_chunks() else {
        return Err(Fault::Word);
    };
    if pairs.len() != digest.0.len() {
        return Err(Fault::Word);
    }
    for (byte, [high, low]) in digest.0.iter_mut().zip(pairs) {
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Ok(digest)
}

/// A digest as it is written.
pub(crate) struct Named(pub(crate) Digest);

impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sha512-{:?}", self.0)
    }
}

/// How the components of Ambisonics may be normalized.
const NORMALIZATIONS: [(Normalization, &str); 3] = [
    (Normalization::Sn3d, "sn3d"),
    (Normalization::N3d, "n3d"),
    (Normalization::FuMa, "fuma"),
];

fn channel(word: &str) -> Result<Channel, Fault> {
    let Some((kind, within)) = word.strip_suffix(')').and_then(|word| word.split_once('(')) else {
        return match word {
            "mono" => Ok(Channel::Mono),
            "mid" => Ok(Channel::Mid),
            "side" => Ok(Channel::Side),
            _ => whole(word).map(Channel::Numbered),
        };
    };
    let mut words = within.split(',');
    let mut next = || words.next().ok_or(Fault::Missing);
    let channel = match kind {
        "speaker" | "low" => {
            let (azimuth, elevation) = (number(next()?)?, number(next()?)?);
            let distance = words.next().map(number).transpose()?;
            let place = Place::new(azimuth, elevation, distance).ok_or(Fault::Number)?;
            if kind == "low" {
                Channel::LowFrequency(place)
            } else {
                Channel::Speaker(place)
            }
        }
        "ambisonic" => {
            let (degree, order, normalization) = (whole(next()?)?, whole(next()?)?, next()?);
            let known = NORMALIZATIONS.iter().find(|(_, written)| *written == normalization);
            Channel::Ambisonic {
                degree,
                order,
                normalization: known.map(|(normalization, _)| *normalization).ok_or(Fault::Word)?,
            }
        }
        "ear" => Channel::Ear {
            ear: match next()? {
                "left" => Ear::Left,
                "right" => Ear::Right,
                _ => return Err(Fault::Word),
            },
            response: words.next().map(digest).transpose()?,
        },
        _ => return Err(Fault::Word),
    };
    if words.next().is_some() {
        Err(Fault::Surplus)
    } else {
        Ok(channel)
    }
}

/// A layout: `stereo`, `[speaker(30.0,0.0),ambisonic(1,-1,sn3d)]`.
pub(crate) fn layout(word: &str) -> Result<Layout, Fault> {
    let Some(within) = word.strip_prefix('[').and_then(|word| word.strip_suffix(']')) else {
        let is_named = NAMED.contains(&word);
        return Layout::named(word)?.filter(|_| is_named).ok_or(Fault::Word);
    };
    let mut channels = Vec::new();
    for word in parts(within) {
        channels.try_reserve(1)?;
        channels.push(channel(word)?);
    }
    Layout::new(&channels)?.ok_or(Fault::Word)
}

/// A layout as it is written: by its name, if it has one.
pub(crate) struct Channels<'a>(pub(crate) &'a Layout);

impl fmt::Display for Channels<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for name in NAMED {
            if Layout::named(name).map_err(|_| fmt::Error)?.as_ref() == Some(self.0) {
                return f.write_str(name);
            }
        }
        for (at, channel) in self.0.channels().iter().enumerate() {
            f.write_str(if at == 0 { "[" } else { "," })?;
            let place = |f: &mut fmt::Formatter<'_>, kind: &str, place: &Place| {
                write!(f, "{kind}({},{}", Decimal(place.azimuth()), Decimal(place.elevation()))?;
                place
                    .distance()
                    .map_or(Ok(()), |distance| write!(f, ",{}", Decimal(distance)))?;
                f.write_str(")")
            };
            match channel {
                Channel::Mono => f.write_str("mono"),
                Channel::Mid => f.write_str("mid"),
                Channel::Side => f.write_str("side"),
                Channel::Numbered(number) => number.fmt(f),
                Channel::Speaker(at) => place(f, "speaker", at),
                Channel::LowFrequency(at) => place(f, "low", at),
                Channel::Ambisonic {
                    degree,
                    order,
                    normalization,
                } => {
                    let written = NORMALIZATIONS.iter().find(|(other, _)| other == normalization);
                    write!(
                        f,
                        "ambisonic({degree},{order},{})",
                        written.map_or("", |(_, written)| written)
                    )
                }
                Channel::Ear { ear, response } => {
                    f.write_str(if *ear == Ear::Left { "ear(left" } else { "ear(right" })?;
                    response.map_or(Ok(()), |response| write!(f, ",{}", Named(response)))?;
                    f.write_str(")")
                }
            }?;
        }
        f.write_str("]")
    }
}

/// A constant as far as its own line tells it.
pub(crate) enum Begun {
    /// All of it.
    Whole(Constant),
    /// Rows of so many numbers, each on a line of its own.
    Numbers(NonZeroUsize),
    /// A curve, whose points have lines of their own.
    Curve,
}

/// A constant: a value; a text; the number of a thing; the digest of a medium; `layout:` or `space:` and one of these; or
/// `numbers:2` or `curve:`, whose contents follow on other lines.
pub(crate) fn constant(word: &str) -> Result<Begun, Fault> {
    let constant = if word.starts_with('"') {
        Constant::Text(Arc::new(text(word)?))
    } else if word.starts_with('#') {
        Constant::Thing(id(word)?)
    } else if let Some(word) = word.strip_prefix("layout:") {
        Constant::Layout(layout(word)?)
    } else if let Some(word) = word.strip_prefix("space:") {
        Constant::Space(space(word)?)
    } else if let Some(columns) = word.strip_prefix("numbers:") {
        return NonZeroUsize::new(whole(columns)?)
            .map(Begun::Numbers)
            .ok_or(Fault::Number);
    } else if word == "curve:" {
        return Ok(Begun::Curve);
    } else if let Ok(digest) = digest(word) {
        Constant::Medium(digest)
    } else {
        Constant::Value(value(word)?)
    };
    Ok(Begun::Whole(constant))
}

/// A constant as its own line has it.
pub(crate) struct Fixed<'a>(pub(crate) &'a Constant);

impl fmt::Display for Fixed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Constant::Value(value) => Told(value).fmt(f),
            Constant::Layout(layout) => write!(f, "layout:{}", Channels(layout)),
            Constant::Space(space) => write!(f, "space:{}", Kind(space)),
            Constant::Numbers(numbers) => write!(f, "numbers:{}", numbers.columns()),
            Constant::Curve(_) => f.write_str("curve:"),
            Constant::Medium(digest) => Named(*digest).fmt(f),
            Constant::Thing(id) => write!(f, "#{id}"),
            Constant::Text(text) => Quoted(text).fmt(f),
            Constant::Unknown(text) => f.write_str(first_line(text)),
        }
    }
}

/// The first line of something that this version cannot read.
pub(crate) fn first_line(text: &str) -> &str {
    text.split('\n').next().unwrap_or_default()
}

/// Writes the lines below the first one of something that this version cannot read, which stands so many steps in.
pub(crate) fn other_lines(page: &mut Page, depth: usize, text: &str) -> fmt::Result {
    let mut lines = text.split('\n').skip(1);
    lines.try_for_each(|line| writeln!(page, "{:1$}{line}", "", 2 * depth))
}

/// What the lines below that of a constant tell of it: the rows of a list, or the points of a curve. Beside it stands what is
/// kept, and where: in the thing of which number, and in which line there.
pub(crate) struct Below<'a>(
    pub(crate) &'a Constant,
    pub(crate) &'a Kept,
    pub(crate) Option<Id>,
    pub(crate) fmt::Arguments<'a>,
);

impl Below<'_> {
    /// Writes them so many steps in.
    pub(crate) fn write(&self, page: &mut Page, depth: usize) -> fmt::Result {
        let Self(constant, kept, within, told) = *self;
        match constant {
            Constant::Numbers(numbers) => {
                for (at, row) in numbers.rows().enumerate() {
                    write!(page, "{:1$}numbers", "", 2 * depth)?;
                    row.iter()
                        .try_for_each(|number| write!(page, " {}", Decimal(number.get())))?;
                    kept.end(page, within, format_args!("{told} numbers {at}"))?;
                }
            }
            Constant::Curve(curve) => {
                for (at, CurvePoint { value, line }) in curve.points().entries() {
                    let [at, value] = [at, value].map(|number| Decimal(number.get()));
                    write!(page, "{:1$}point {at} {value}", "", 2 * depth)?;
                    match line {
                        Line::Level => Ok(()),
                        Line::Straight(to) => write!(page, " line {}", Decimal(to.get())),
                        Line::Bezier { handles, to } => {
                            let handles = handles.map(|[at, value]| Handle {
                                at: at.get(),
                                value: value.get(),
                            });
                            write!(page, " curve {} {}", Drawn(handles), Decimal(to.get()))
                        }
                    }?;
                    kept.end(page, within, format_args!("{told} point {at}"))?;
                }
            }
            Constant::Unknown(text) => other_lines(page, depth - 1, text)?,
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use mutos_graph::Layout;
    use mutos_timeline::Rational;

    use super::{
        Begun, Channels, Decimal, Fixed, Fraction, Kind, Told, constant, fraction, layout, number, slot, space, value,
    };
    use crate::words::Fault;

    #[test]
    fn numbers_come_back_from_their_fewest_digits() {
        let mut bits = 1_u64;
        for _ in 0..20_000 {
            bits = bits.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(12_345);
            let x = f64::from_bits(bits);
            if x.is_nan() {
                continue;
            }
            let written = Decimal(x).to_string();
            assert_eq!(number(&written).map(f64::to_bits), Ok(bits), "{written}");
            assert!(x.is_infinite() || written.contains(['.', 'e']), "{written}");
        }
        for (written, x) in [
            ("800.0", 800.0),
            ("-2.5", -2.5),
            ("1e-300", 1e-300),
            ("1e300", 1e300),
            ("5e-324", 5e-324),
        ] {
            assert_eq!((Decimal(x).to_string().as_str(), number(written)), (written, Ok(x)));
        }
        // Any digits are taken for the nearest number, and a number needs none behind its point.
        assert_eq!(
            number("0.1000000000000000055511151231257827021181583404541015625"),
            Ok(0.1)
        );
        assert_eq!(number("4"), Ok(4.0));
        for wrong in [
            "", ".5", "5.", "+1.0", "1e", "1E5", "1e+5", "1e999", "nan", "NaN", "infinity", "0x1", "1_0.0", "--1",
        ] {
            assert_eq!(number(wrong), Err(Fault::Number), "{wrong}");
        }
    }

    #[test]
    fn fractions_are_told_in_lowest_terms() {
        let r = |numerator, denominator| Rational::new(numerator, denominator).expect("a fraction");
        for (written, x) in [
            ("4", r(4, 1)),
            ("-1/2", r(-1, 2)),
            ("0", Rational::ZERO),
            ("9223372036854775807/2", r(i64::MAX, 2)),
        ] {
            assert_eq!((Fraction(x).to_string().as_str(), fraction(written)), (written, Ok(x)));
        }
        assert_eq!(fraction("6/4"), Ok(r(3, 2)));
        for wrong in [
            "",
            "/2",
            "1/",
            "1/0",
            "1/-2",
            "1/2/3",
            "0.5",
            "1/9223372036854775808",
            " 1",
        ] {
            assert_eq!(fraction(wrong), Err(Fault::Number), "{wrong}");
        }
    }

    #[test]
    fn values_are_known_by_their_looks() {
        for written in [
            "on",
            "off",
            "lowpass",
            "4",
            "-17",
            "4.0",
            "-inf",
            "(1.0,-2.5,0.0)",
            "(1.0,0.0,0.0,1e-9)",
            "none",
            "1/3",
            "-48000000/1001",
            "9223372036854775807/2",
        ] {
            let read = value(written).expect("a value");
            assert_eq!(Told(&read).to_string(), written);
        }
        // A fraction is told in lowest terms, and a whole number as one.
        for (told, written) in [
            ("6/4", "3/2"),
            ("-6/9", "-2/3"),
            ("4/2", "2"),
            ("0/7", "0"),
            ("-9223372036854775808/1", "-9223372036854775808"),
            ("-9223372036854775808/6", "-4611686018427387904/3"),
        ] {
            assert_eq!(Told(&value(told).expect("a value")).to_string(), written, "{told}");
        }
        for wrong in [
            "",
            "4x",
            "(1.0,2.0)",
            "(1.0,2.0,3.0,4.0,5.0)",
            "(1.0,2.0,x)",
            "(",
            "-",
            "é",
            "3low",
            "1/0",
            "1/-3",
            "1/",
            "/3",
            "1/2/3",
            "0.5/2",
            "1/3s",
            "-9223372036854775808/3",
        ] {
            assert!(value(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn spaces_and_layouts_have_one_form() {
        for written in [
            "linear",
            "linear/bpm",
            "linear/dB-per-octave",
            "log/Hz",
            "whole/samples",
            "level",
            "switch",
            "angle",
            "choice(low,high)",
            "choice()",
        ] {
            let read = space(written).expect("a space");
            assert_eq!(Kind(&read).to_string(), written);
        }
        for wrong in [
            "",
            "level/Hz",
            "log/Hz/s",
            "linear/",
            "choice(",
            "choice(a,)",
            "choice(1)",
        ] {
            assert_eq!(space(wrong), Err(Fault::Word), "{wrong}");
        }
        let list = "[speaker(30.0,0.0),low(-45.0,-30.0,2.5),ambisonic(3,-2,n3d),ear(left),mid,17]";
        let ears = format!("[ear(left,sha512-{0}),ear(right,sha512-{0})]", "0f".repeat(64));
        for written in ["mono", "5.1.4", "22.2", list, ears.as_str()] {
            let read = layout(written).expect("a layout");
            assert_eq!(Channels(&read).to_string(), written);
        }
        assert_eq!(
            layout("[speaker(30,0),speaker(330,0)]"),
            Ok(Layout::named("stereo").expect("memory").expect("a layout"))
        );
        for wrong in [
            "",
            "[]",
            "[mono",
            "quad",
            "[ambisonic(1,2,n3d)]",
            "[speaker(30.0)]",
            "[speaker(1.0,2.0,3.0,4.0)]",
            "[ear(middle)]",
        ] {
            assert!(layout(wrong).is_err(), "{wrong}");
        }
        let digest = format!("sha512-{}", "0f".repeat(64));
        for written in [
            "layout:stereo",
            "space:log/Hz",
            "4",
            "low",
            "\"a \\\" b\"",
            "#12",
            digest.as_str(),
            "sha512-0f",
        ] {
            let Ok(Begun::Whole(read)) = constant(written) else {
                panic!("{written}");
            };
            assert_eq!(Fixed(&read).to_string(), written);
        }
        assert!(matches!(constant("numbers:3"), Ok(Begun::Numbers(columns)) if columns.get() == 3));
        assert!(matches!(constant("curve:"), Ok(Begun::Curve)));
        for wrong in ["numbers:0", "numbers:", "curve:1", "layout:", "\"", "#0"] {
            assert!(constant(wrong).is_err(), "{wrong}");
        }
        assert_eq!(slot("in#8").map(|slot| format!("{slot:?}")).as_deref(), Ok("in#8"));
        assert_eq!((slot("8"), slot("in#0")), (Err(Fault::Word), Err(Fault::Number)));
    }
}
