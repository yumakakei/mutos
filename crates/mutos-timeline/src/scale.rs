// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Notes above a root, as data (docs/DESIGN.md §4.5): a mode, a scale, a chord and a tuning are all such lists.
//!
//! They need not have twelve equal steps, nor repeat at the octave, nor be the same going up and down. So the modes of the
//! church and of jazz, a blues with a neutral third, a maqam of two octaves that differ, a raga that turns back on its way,
//! the five notes of a gamelan as they were measured and the overtones of a string are all told in the same way.

use std::num::NonZeroU32;

use mutos_graph::{Name, Real};
use mutos_math::dd::DoubleDouble;

use crate::Spelling;
use crate::pitch::{letter, steps, whole};

/// A distance as it is written: from the root to a letter, whose sign may alter it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Interval {
    /// How many letters it goes up: 0 for the root's own, 2 for a third, 7 for an octave.
    pub letters: i32,
    /// By how many semitones it is wider than that of a major scale: −1 for a minor third.
    pub alteration: Real,
    /// The name of the sign that a note without one takes by it, if it is not the usual one ([`Spelling::by`]).
    pub sign: Option<Name>,
}

impl Interval {
    /// So many letters up, and by so many semitones wider than in a major scale; none where that is not finite.
    #[must_use]
    pub fn new(letters: i32, alteration: f64) -> Option<Self> {
        let (alteration, sign) = (Real::finite(alteration)?, None);
        Some(Self {
            letters,
            alteration,
            sign,
        })
    }

    /// How many semitones it has where an octave has twelve equal ones.
    #[must_use]
    pub fn semitones(&self) -> f64 {
        steps(self.letters.into()) + self.alteration.get()
    }
}

/// A note of a scale.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Degree {
    /// How many semitones above the root it sounds.
    pub height: Real,
    /// How it is written, if letters write it.
    pub written: Option<Interval>,
    /// What it is called: Sa, nem, 5.
    pub name: Option<String>,
}

impl Degree {
    /// The note that is written so, as high as twelve equal semitones to the octave have it.
    #[must_use]
    pub fn of(interval: Interval) -> Self {
        Self {
            height: Real::new(interval.semitones()).unwrap_or(Real::ZERO),
            written: Some(interval),
            name: None,
        }
    }
}

/// What there is to say of a scale. It is for people: nothing is computed by it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct About {
    /// What else it is called, with a comma between one name and the next ([`Self::names`]).
    pub also: String,
    /// Where it is from: a book, a site, whoever measured it.
    pub source: String,
    /// What else there is to say.
    pub note: String,
}

impl About {
    /// The other names.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.also.split(',').map(str::trim).filter(|name| !name.is_empty())
    }
}

/// Notes above a root.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Scale {
    /// What it is called.
    pub name: String,
    /// What there is to say of it.
    pub about: About,
    /// Its notes going up, at least one, in the order in which they are played: most rise, but some turn back on their way.
    pub up: Vec<Degree>,
    /// Its notes going down, in the order in which they are played, where they are others or in another order; without one,
    /// they are those going up. Where the scale repeats, those of the next period come after the last one, as they do going up.
    pub down: Vec<Degree>,
    /// After how many semitones all of it repeats: 12 for an octave. None where it does not, so that each note stands in it
    /// once.
    pub period: Option<Real>,
}

/// Which way a melody goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Motion {
    /// Up.
    Up,
    /// Down.
    Down,
}

/// What is wrong with a scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScaleFault {
    /// It has no note.
    Empty,
    /// The height of a note is infinite.
    Height,
    /// It repeats after no distance above 0, or after an infinite one.
    Period,
}

/// The note of a scale that is nearest to a height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    /// Its place in the scale, counted from 0.
    pub degree: usize,
    /// How many periods it lies above the note that is told in the scale, as a whole number.
    pub periods: f64,
    /// How many semitones the height lies above it.
    pub off: f64,
}

/// The harmonic chromatic scale: how many letters above that of the root each of its twelve notes has its own. Beside the
/// major scale, it has the minor second, the minor third, the augmented fourth, the minor sixth and the minor seventh.
const HARMONIC: [i64; 12] = [0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6];

/// How a note of a scale on a root is written, and how far the note that is asked for lies above it.
struct Candidate<'a> {
    letters: i64,
    alteration: f64,
    off: DoubleDouble,
    written: Option<&'a Interval>,
}

impl Scale {
    /// What is wrong with it.
    #[must_use]
    pub fn fault(&self) -> Option<ScaleFault> {
        let height = |degree: &Degree| degree.height.get().is_finite();
        let period = |period: Real| period > Real::ZERO && period.get().is_finite();
        if self.up.is_empty() {
            Some(ScaleFault::Empty)
        } else if !self.up.iter().chain(&self.down).all(height) {
            Some(ScaleFault::Height)
        } else if !self.period.is_none_or(period) {
            Some(ScaleFault::Period)
        } else {
            None
        }
    }

    /// The scale of so many equal steps to a period of so many semitones, none of which letters write; none where the period
    /// is none, or where there is no memory for it.
    #[must_use]
    pub fn equal(name: String, count: NonZeroU32, period: f64) -> Option<Self> {
        let whole = DoubleDouble::from_f64(period);
        let step = |at: u32| whole.mul_f64(at.into()).div_f64(count.get().into()).to_f64();
        let degree = |at| {
            Some(Degree {
                height: Real::finite(step(at))?,
                written: None,
                name: None,
            })
        };
        let scale = Self {
            name,
            up: gathered((0..count.get()).map(degree))?,
            period: Real::new(period),
            ..Self::default()
        };
        scale.fault().is_none().then_some(scale)
    }

    /// The scale of notes that lie so many fifths above the root, from the first of these numbers on, each in the octave in
    /// which its letter lies above that of the root: a tuning whose fifths all have as many semitones. With 7 of these it is that of twelve equal
    /// semitones, with the pure fifth that of Pythagoras, and with 18 × 12/31 that of 31 steps to the octave. None where the
    /// fifth is not finite, or where there is no memory for it.
    #[must_use]
    pub fn of_fifths(name: String, fifth: f64, first: i32, count: NonZeroU32) -> Option<Self> {
        let note = |up: i64| {
            // A fifth goes up by four letters, and by seven equal semitones.
            let fifths = i64::from(first).checked_add(up)?;
            let octaves = (4 * fifths).div_euclid(7);
            let letters = 4 * fifths - 7 * octaves;
            let [fifths, octaves] = [fifths, octaves].map(whole);
            let height = DoubleDouble::from_f64(fifth).mul_f64(fifths) - DoubleDouble::from_f64(12.0 * octaves);
            Some(Degree {
                height: Real::finite(height.to_f64())?,
                written: Interval::new(
                    i32::try_from(letters).ok()?,
                    7.0 * fifths - 12.0 * octaves - steps(letters),
                ),
                name: None,
            })
        };
        Some(Self {
            name,
            up: gathered((0..i64::from(count.get())).map(note))?,
            period: Real::finite(12.0),
            ..Self::default()
        })
    }

    /// Its notes on the way up or down.
    #[must_use]
    pub fn notes(&self, motion: Motion) -> &[Degree] {
        match motion {
            Motion::Down if !self.down.is_empty() => &self.down,
            _ => &self.up,
        }
    }

    /// The same notes from another one of them on, which becomes the root: the seventh mode of the ascending melodic minor
    /// scale is the altered scale. None where the scale does not repeat, or has no such note, or where there is no memory.
    ///
    /// Notes that letters write stay written so where the period is an octave or several, to within a quarter tone, so that
    /// seven letters lie in each.
    #[must_use]
    pub fn mode(&self, first: usize, name: String) -> Option<Self> {
        let period = self.period?;
        let root = self.up.get(first)?;
        let is_near = |octaves: &u8| (12.0 * f64::from(*octaves) - period.get()).abs() < 0.5;
        let octaves = (1..=u8::MAX).find(is_near);
        let written = |degree: &Degree, octaves: u8| {
            let (root, own) = (root.written.as_ref()?, degree.written.as_ref()?);
            let letters = 7 * i32::from(octaves);
            let up = own.letters.checked_add(letters)?.checked_sub(root.letters)?;
            let wide = own.semitones() + steps(letters.into()) - root.semitones();
            Interval::new(up, wide - steps(up.into()))
        };
        let turn = |degree: &Degree, over: bool| {
            let (octaves, more) = if over {
                (octaves, period.get())
            } else {
                (octaves.map(|_| 0), 0.0)
            };
            let height = DoubleDouble::from_f64(degree.height.get()) - DoubleDouble::from_f64(root.height.get());
            Some(Degree {
                height: Real::finite((height + DoubleDouble::from_f64(more)).to_f64())?,
                written: octaves.and_then(|octaves| written(degree, octaves)),
                name: match &degree.name {
                    Some(name) => Some(copied(name)?),
                    None => None,
                },
            })
        };
        let after = self.up[first..].iter().map(|degree| turn(degree, false));
        let up = after.chain(self.up[..first].iter().map(|degree| turn(degree, true)));
        Some(Self {
            name,
            up: gathered(up)?,
            period: self.period,
            ..Self::default()
        })
    }

    /// The note nearest to a height so many semitones above the root, on the way up or down; of two as near, the first. None
    /// of a scale with a fault, or where the height is infinite.
    #[must_use]
    pub fn nearest(&self, motion: Motion, above: f64) -> Option<Nearest> {
        if self.fault().is_some() || !above.is_finite() {
            return None;
        }
        let notes = self.notes(motion).iter().enumerate();
        let each = notes.map(|(degree, note)| {
            let far = DoubleDouble::from_f64(above) - DoubleDouble::from_f64(note.height.get());
            let (periods, off) = match self.period {
                Some(period) => {
                    let off = remainder(far, period.get());
                    (((far - off).hi / period.get()).round_ties_even(), off)
                }
                None => (0.0, far),
            };
            let off = off.to_f64();
            Nearest { degree, periods, off }
        });
        each.min_by(|one, other| one.off.abs().total_cmp(&other.off.abs()))
    }

    /// How its notes are written on a root, in their order going up; none for one that letters do not write.
    pub fn written(&self, root: &Spelling) -> impl Iterator<Item = Option<Spelling>> {
        self.up.iter().map(|degree| {
            let interval = degree.written.as_ref()?;
            let (place, alteration) = on(root, interval);
            let spelling = Spelling::new(letter(place), alteration)?;
            Some(match sign(root, interval, alteration) {
                Some(sign) => spelling.by(sign.clone()),
                None => spelling,
            })
        })
    }

    /// The signs that stand beside the clef where it is the key on a root: that of each letter, from C to B, on which all of
    /// its notes that have the letter agree, if it raises or lowers it.
    #[must_use]
    pub fn signature(&self, root: &Spelling) -> [Option<Spelling>; 7] {
        let mut signature: [Option<Spelling>; 7] = Default::default();
        let mut differs = [false; 7];
        for spelling in self.written(root).flatten() {
            let place = usize::try_from(spelling.letter().place()).unwrap_or(0);
            match &signature[place] {
                Some(other) => differs[place] |= *other != spelling,
                None => signature[place] = Some(spelling),
            }
        }
        for (own, differs) in signature.iter_mut().zip(differs) {
            if differs || own.as_ref().is_some_and(|own| own.alteration().to_bits() == 0) {
                *own = None;
            }
        }
        signature
    }

    /// How a note is written that does not tell it, so many semitones above a root on which this is the key: as it sounds, by
    /// the letter of the nearest one of the scale's own notes and of the twelve of the harmonic chromatic scale, but for those
    /// of these in whose place the scale has its own.
    ///
    /// A quarter tone lies halfway between two of them, and takes the letter that it alters less, or else the lower one. A
    /// scale with a fault has no notes of its own here.
    #[must_use]
    pub fn spelling(&self, root: &Spelling, above: DoubleDouble) -> Spelling {
        let is_right = self.fault().is_none();
        let own = || {
            let degrees = self.up.iter().chain(&self.down).filter(move |_| is_right);
            degrees.filter_map(|degree| Some((degree, degree.written.as_ref()?)))
        };
        let of_scale = own().map(|(degree, interval)| {
            let far = above - DoubleDouble::from_f64(degree.height.get());
            let (letters, alteration) = on(root, interval);
            Candidate {
                letters,
                alteration,
                off: self.period.map_or(far, |period| remainder(far, period.get())),
                written: Some(interval),
            }
        });
        let harmonic = HARMONIC.into_iter().zip(0_u8..).filter_map(|(letters, semitones)| {
            let height = f64::from(semitones);
            let has = |(degree, _): (&Degree, _)| ((degree.height.get() - height) % 12.0).abs().to_bits() == 0;
            let place = root.letter().place();
            let natural = steps(place + letters) - steps(place);
            (!own().any(has)).then(|| Candidate {
                letters: place + letters,
                alteration: root.alteration() + (height - natural),
                off: remainder(above - DoubleDouble::from_f64(height), 12.0),
                written: None,
            })
        });
        let nearest = of_scale.chain(harmonic).min_by(|one, other| {
            let sounds = |of: &Candidate<'_>| (of.alteration + of.off.hi).abs();
            let nearer = one.off.hi.abs().total_cmp(&other.off.hi.abs());
            let less = || sounds(one).total_cmp(&sounds(other));
            nearer.then_with(less).then(other.off.hi.total_cmp(&one.off.hi))
        });
        let written = nearest.and_then(|nearest| {
            let sounds = (DoubleDouble::from_f64(nearest.alteration) + nearest.off).to_f64();
            let spelling = Spelling::new(letter(nearest.letters), sounds)?;
            let sign = nearest.written.and_then(|interval| sign(root, interval, sounds));
            Some(match sign {
                Some(sign) => spelling.by(sign.clone()),
                None => spelling,
            })
        });
        written.unwrap_or_else(|| root.clone())
    }
}

/// A text of its own, where there is memory for it.
fn copied(text: &str) -> Option<String> {
    let mut own = String::new();
    own.try_reserve_exact(text.len()).ok()?;
    own.push_str(text);
    Some(own)
}

/// All of these, where each is something and there is memory for them.
fn gathered<T>(items: impl Iterator<Item = Option<T>>) -> Option<Vec<T>> {
    let mut all = Vec::new();
    all.try_reserve_exact(items.size_hint().0).ok()?;
    for item in items {
        all.try_reserve(1).ok()?;
        all.push(item?);
    }
    Some(all)
}

/// The letter that an interval above a root leads to, counted from the C below that, and by how much it is altered there.
fn on(root: &Spelling, interval: &Interval) -> (i64, f64) {
    let place = root.letter().place();
    let up = place + i64::from(interval.letters);
    // By how many semitones a major scale has it wider than the letters are apart without signs.
    let wider = steps(interval.letters.into()) - (steps(up) - steps(place));
    let (own, above) = (root.alteration(), interval.alteration.get());
    let alteration = own + above + wider;
    // The two amounts may have been rounded, and so may either sum, each by no more than one part in 2⁵³ of all of them. Where
    // no more is left, the signs cancel: a comma less and a comma more are no sign.
    let rounding = 2.0 * f64::EPSILON * (own.abs() + above.abs() + wider.abs());
    let is_none = alteration.abs() < rounding;
    (up, if is_none { 0.0 } else { alteration })
}

/// The sign that a note has by an interval above a root: that of the root an octave up, or that of the interval, where it
/// alters the note by as much as it does one without a sign.
fn sign<'a>(root: &'a Spelling, interval: &'a Interval, alteration: f64) -> Option<&'a Name> {
    let same = |other: f64| other.to_bits() == (alteration + 0.0).to_bits();
    if interval.letters % 7 == 0 && interval.alteration == Real::ZERO {
        root.sign().filter(|_| same(root.alteration()))
    } else {
        interval.sign.as_ref().filter(|_| same(interval.alteration.get()))
    }
}

/// What is left of a distance by the nearest whole number of periods, up to half of one either way. A period is above 0 and
/// finite.
fn remainder(x: DoubleDouble, period: f64) -> DoubleDouble {
    let whole = DoubleDouble::from_f64(period);
    // Remainders of binary64 are exact, and so no distance is too large.
    let mut rest = DoubleDouble::from_f64(x.hi % period) + DoubleDouble::from_f64(x.lo % period);
    while rest.hi > 0.5 * period {
        rest = rest - whole;
    }
    while rest.hi < -0.5 * period {
        rest = rest + whole;
    }
    rest
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use mutos_graph::{Name, Real};
    use mutos_math::dd::DoubleDouble;

    use super::{Degree, Interval, Motion, Scale, ScaleFault};
    use crate::{Letter, Spelling};

    /// The signs before a number or behind a letter: `#` and `b`, `+` and `d` for quarter tones.
    fn signs(text: &str) -> f64 {
        let each = |sign| match sign {
            '#' => 1.0,
            'b' => -1.0,
            '+' => 0.5,
            'd' => -0.5,
            other => panic!("{other} is no sign"),
        };
        text.chars().map(each).sum()
    }

    /// A letter and its signs: `F#`, `Ed`.
    fn spelling(text: &str) -> Spelling {
        let is = |letter: &Letter| text.starts_with(&format!("{letter:?}"));
        let letter = Letter::ALL.into_iter().find(is).expect("a letter");
        Spelling::new(letter, signs(&text[1..])).expect("a spelling")
    }

    fn spellings(text: &str) -> Vec<Spelling> {
        text.split(' ').map(spelling).collect()
    }

    /// Notes by their places in a major scale and their signs: `b3`.
    fn degrees(text: &str) -> Vec<Degree> {
        let degree = |word: &str| {
            let at = word.find(|c: char| c.is_ascii_digit()).expect("a number");
            let letters = word[at..].parse::<i32>().expect("a number") - 1;
            Degree::of(Interval::new(letters, signs(&word[..at])).expect("an interval"))
        };
        text.split_whitespace().map(degree).collect()
    }

    fn scale(up: &str, down: &str) -> Scale {
        Scale {
            name: up.to_owned(),
            up: degrees(up),
            down: degrees(down),
            period: Real::new(12.0),
            ..Scale::default()
        }
    }

    const MAJOR: &str = "1 2 3 4 5 6 7";

    fn wide(x: f64) -> DoubleDouble {
        DoubleDouble::from_f64(x)
    }

    #[test]
    fn keys_spell_the_chromatic_scale_of_harmony() {
        for (root, mode, expected) in [
            ("C", MAJOR, "C Db D Eb E F F# G Ab A Bb B"),
            ("A", "1 2 b3 4 5 b6 b7", "A Bb B C C# D D# E F F# G G#"),
            ("Eb", MAJOR, "Eb Fb F Gb G Ab A Bb Cb C Db D"),
            ("F#", "1 2 b3 4 5 b6 b7", "F# G G# A A# B B# C# D D# E E#"),
            ("D", "1 2 b3 4 5 6 b7", "D Eb E F F# G G# A Bb B C C#"),
            ("E", "1 b2 b3 4 5 b6 b7", "E F F# G G# A A# B C C# D D#"),
            ("F", "1 2 3 #4 5 6 7", "F Gb G Ab A Bb B C Db D Eb E"),
            // The fifth of this mode is diminished, and one of its notes.
            ("B", "1 b2 b3 4 b5 b6 b7", "B C C# D D# E F F# G G# A A#"),
            // The altered scale has two notes on its second letter and two on its fifth, as the chord has them on which it is
            // played.
            ("G", "1 b2 #2 3 b5 #5 b7", "G Ab A A# B C Db D D# E F F#"),
            // Without any note of its own, it is that of the major key.
            ("C", "", "C Db D Eb E F F# G Ab A Bb B"),
        ] {
            let (scale, root) = (scale(mode, ""), spelling(root));
            for octaves in [-60.0, 0.0, 36.0] {
                let above = (0..12).map(|semitones| wide(octaves + f64::from(semitones)));
                let spelled: Vec<Spelling> = above.map(|above| scale.spelling(&root, above)).collect();
                assert_eq!(spelled, spellings(expected), "{root:?} {mode}");
            }
            let own: Vec<Spelling> = scale.written(&root).map(|own| own.expect("a name")).collect();
            assert!(
                own.iter().all(|own| spellings(expected).contains(own)),
                "{own:?} of {mode}"
            );
        }
    }

    #[test]
    fn a_quarter_tone_takes_the_letter_that_it_alters_less() {
        for (root, expected) in [
            ("C", "C+ Dd D+ Ed E+ F+ Gd G+ Ad A+ Bd B+"),
            ("E", "E+ F+ Gd G+ Ad A+ Bd B+ C+ Dd D+ Ed"),
        ] {
            let above = (0..12).map(|semitones| wide(f64::from(semitones) + 0.5));
            let spelled: Vec<Spelling> = above
                .map(|above| scale(MAJOR, "").spelling(&spelling(root), above))
                .collect();
            assert_eq!(spelled, spellings(expected), "{root}");
        }
        // Where the scale has notes there, these tell it, and the sign that they have.
        let mut rast = scale("1 2 d3 4 5 6 d7", "1 2 d3 4 5 6 b7");
        let slashed = Name::new("half-flat").ok();
        for degree in &mut rast.up {
            let interval = degree.written.as_mut().expect("an interval");
            if interval.alteration < Real::ZERO {
                interval.sign.clone_from(&slashed);
            }
        }
        let third = rast.spelling(&Spelling::C, wide(3.5));
        assert_eq!(
            (third.letter(), third.alteration().to_bits(), third.sign()),
            (Letter::E, (-0.5_f64).to_bits(), slashed.as_ref())
        );
        // On D, the same note of the scale is a half sharp, which the sign does not mean.
        let third = rast.spelling(&spelling("D"), wide(3.5));
        assert_eq!(third, spelling("F+"));
    }

    #[test]
    fn a_root_an_octave_up_has_its_sign() {
        let koron = Name::new("koron").expect("a name");
        let root = spelling("Ed").by(koron);
        assert_eq!(scale(MAJOR, "").spelling(&root, wide(-24.0)), root);
        assert_eq!(scale(MAJOR, "").written(&root).next(), Some(Some(root.clone())));
    }

    #[test]
    fn any_note_is_written_as_it_sounds() {
        let major = scale(MAJOR, "");
        // The third and the seventh of the harmonic series, a sharp of 31 steps to the octave, and others.
        for (above, letter, alteration) in [
            (3.863_137_138_648_35, Letter::E, -0.136_862_861_351_65),
            (9.688_259_064_691_25, Letter::B, -1.311_740_935_308_75),
            (24.0 / 31.0, Letter::D, 24.0 / 31.0 - 2.0),
            (-60.0 + 1e-17, Letter::C, 0.0),
            (-0.25, Letter::C, -0.25),
        ] {
            let written = major.spelling(&Spelling::C, wide(above));
            assert_eq!(written.letter(), letter, "{above}");
            assert!(
                (written.alteration() - alteration).abs() < 1e-13,
                "{written:?} of {above}"
            );
        }
        // Whatever the numbers, something is written.
        let far = Spelling::new(Letter::F, -f64::MAX).expect("a finite number");
        for root in [far, Spelling::C] {
            for above in [f64::MAX, f64::MIN, 1e300, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
                let written = major.spelling(&root, wide(above));
                assert!(written.alteration().is_finite(), "{written:?}");
            }
        }
    }

    #[test]
    fn a_mode_begins_on_another_note() {
        let same = |a: &Scale, b: &Scale| {
            a.up.iter()
                .map(|note| note.height)
                .eq(b.up.iter().map(|note| note.height))
        };
        // The seventh mode of the ascending melodic minor scale has the notes of the altered scale, and other names for them.
        let minor = scale("1 2 b3 4 5 6 7", "");
        let mode = minor.mode(6, "super-Locrian".to_owned()).expect("a mode");
        assert_eq!(mode.up, degrees("1 b2 b3 b4 b5 b6 b7"));
        let altered = scale("1 b2 #2 3 b5 #5 b7", "");
        assert!(same(&mode, &altered) && mode.up != altered.up);
        let lydian = scale(MAJOR, "").mode(3, String::new()).expect("a mode");
        assert_eq!(lydian.up, degrees("1 2 3 #4 5 6 7"));
        // Five notes of a gamelan, whose octave is a little wide, have no letters, but keep their names.
        let five = [(0.0, "1"), (2.31, "2"), (4.74, "3"), (7.17, "5"), (9.55, "6")];
        let slendro = Scale {
            up: five
                .map(|(height, name)| Degree {
                    height: Real::new(height).expect("a number"),
                    written: None,
                    name: Some(name.to_owned()),
                })
                .to_vec(),
            period: Real::new(12.08),
            ..Scale::default()
        };
        let mode = slendro.mode(3, String::new()).expect("a mode");
        let names: Vec<&str> = mode.up.iter().filter_map(|degree| degree.name.as_deref()).collect();
        assert_eq!(names, ["5", "6", "1", "2", "3"]);
        assert!((mode.up[2].height.get() - (12.08 - 7.17)).abs() < 1e-14);
        assert_eq!(slendro.mode(5, String::new()), None);
        // A scale of two octaves that differ keeps its letters, and so does one whose octave is a little wide. One that
        // repeats at the twelfth has none for what lies a period higher.
        let over = |period| Scale {
            period: Real::new(period),
            ..scale("1 b2 b3 b4 5 b6 b7 8 b9 b10 11 12 b13 b14", "")
        };
        let mode = over(24.0).mode(7, String::new()).expect("a mode");
        assert_eq!(mode.up, degrees("1 b2 b3 4 5 b6 b7 8 b9 b10 b11 12 b13 b14"));
        for (period, stays) in [(24.3, true), (19.02, false), (23.4, false)] {
            let mode = over(period).mode(7, String::new()).expect("a mode");
            assert!(
                mode.up.iter().all(|degree| degree.written.is_some() == stays),
                "{period}"
            );
        }
        assert_eq!(
            Scale {
                period: None,
                ..slendro
            }
            .mode(1, String::new()),
            None
        );
    }

    #[test]
    fn a_comma_less_and_a_comma_more_are_no_sign() {
        let comma = 12.0 / 53.0;
        let of = |notes: &[(i32, f64)]| {
            let degree = |&(letters, alteration): &(i32, f64)| {
                Degree::of(Interval::new(letters, alteration).expect("an interval"))
            };
            Scale {
                up: notes.iter().map(degree).collect(),
                ..Scale::default()
            }
        };
        // The makam Segâh stands on B a comma lower, and has C, D and G as they are.
        let segah = [
            (0, 0.0),
            (1, comma - 1.0),
            (2, comma - 1.0),
            (3, 0.0),
            (4, 5.0 * comma - 1.0),
            (5, comma - 1.0),
            (6, 5.0 * comma - 1.0),
        ];
        let root = Spelling::new(Letter::B, -comma).expect("a note");
        let signature = of(&segah).signature(&root);
        let commas = signature.map(|sign| sign.map(|sign| (sign.alteration() / comma * 1e12).round() / 1e12));
        let expected = [None, None, Some(-1.0), Some(4.0), None, Some(4.0), Some(-1.0)];
        assert_eq!(commas, expected);
        // However many commas they are, or thirds of a semitone; and a sign that is small stays.
        for number in 1..=200 {
            for part in [comma, 1.0 / 3.0, 0.1] {
                let low = f64::from(number) * part;
                let root = Spelling::new(Letter::E, -low).expect("a note");
                assert_eq!(of(&[(1, low - 1.0)]).signature(&root)[3], None, "{number} times {part}");
            }
        }
        // Each amount is rounded by itself: 7/3 less and 4/3 more make −1.0000000000000002.
        let root = Spelling::new(Letter::E, -7.0 / 3.0).expect("a note");
        assert_eq!(of(&[(1, 4.0 / 3.0)]).signature(&root)[3], None);
        let small = of(&[(2, 1e-20)]).signature(&Spelling::C)[2].take();
        assert!(small.is_some_and(|sign| sign.alteration().to_bits() == 1e-20_f64.to_bits()));
    }

    #[test]
    fn a_sign_stays_with_what_it_alters() {
        let koron = || Name::new("koron").expect("a name");
        let own = |letters, alteration, sign| {
            let interval = Interval::new(letters, alteration).expect("an interval");
            Degree::of(Interval { sign, ..interval })
        };
        let key = Scale {
            up: vec![
                own(0, 0.0, None),
                own(2, -0.5, Some(koron())),
                own(7, 0.0, None),
                own(14, 1.0, None),
            ],
            ..Scale::default()
        };
        let plain = |letter, alteration| Spelling::new(letter, alteration).expect("a spelling");
        let lowered = |letter| plain(letter, -0.5).by(koron());
        let written = |root: &Spelling| -> Vec<Spelling> { key.written(root).flatten().collect() };
        // A third that is lowered by a koron, on C. On E by a koron it is G, which needs no sign, and the octave has that of
        // the root, but not where it is raised.
        assert_eq!(written(&Spelling::C)[1], lowered(Letter::E));
        let root = lowered(Letter::E);
        let expected = [root.clone(), plain(Letter::G, 0.0), root.clone(), plain(Letter::E, 0.5)];
        assert_eq!(written(&root), expected);
        // Notes that do not tell how they are written have the sign where they sound so, and nowhere else.
        let above = |root: &Spelling, semitones| key.spelling(root, wide(semitones));
        assert_eq!([above(&root, 0.0), above(&root, 12.0)], [root.clone(), root.clone()]);
        assert_eq!(above(&root, 0.125), plain(Letter::E, -0.375));
        assert_eq!(above(&Spelling::C, 3.5), lowered(Letter::E));
        assert_eq!(above(&Spelling::C, 3.625), plain(Letter::E, -0.375));
    }

    #[test]
    fn a_height_has_a_nearest_note() {
        let minor = scale("1 2 b3 4 5 6 7", "1 2 b3 4 5 b6 b7");
        let nearest = |scale: &Scale, motion, above: f64| {
            let found = scale.nearest(motion, above).expect("a note");
            assert!(
                (scale.notes(motion)[found.degree].height.get() + found.periods * 12.0 + found.off - above).abs()
                    < 1e-9
            );
            (found.degree, found.periods.to_bits(), found.off.to_bits())
        };
        let told = |degree, periods: f64, off: f64| (degree, periods.to_bits(), off.to_bits());
        // Up by A and B, and down by A♭ and B♭.
        assert_eq!(nearest(&minor, Motion::Up, 9.25), told(5, 0.0, 0.25));
        assert_eq!(nearest(&minor, Motion::Down, 9.25), told(6, 0.0, -0.75));
        assert_eq!(nearest(&minor, Motion::Up, -12.5), told(0, -1.0, -0.5));
        // A scale of two octaves that does not repeat, whose second one is another.
        let saba = Scale {
            period: None,
            ..scale("1 d2 b3 b4 5 b6 b7 b8 b9 10 11", "")
        };
        assert_eq!(nearest(&saba, Motion::Up, 1.5), told(1, 0.0, 0.0));
        assert_eq!(nearest(&saba, Motion::Up, 13.0), told(8, 0.0, 0.0));
        assert_eq!(nearest(&saba, Motion::Up, 99.0).0, 10);
        // Thirteen steps to the twelfth.
        let twelfth = 12.0 * 1.584_962_500_721_156;
        let bohlen =
            Scale::equal("Bohlen-Pierce".to_owned(), NonZeroU32::MIN.saturating_add(12), twelfth).expect("a scale");
        let found = bohlen.nearest(Motion::Up, 3.0 * twelfth + 1.0).expect("a note");
        assert_eq!((found.degree, found.periods.to_bits()), (1, 3.0_f64.to_bits()));
        assert!((found.off - (1.0 - twelfth / 13.0)).abs() < 1e-13);
        assert_eq!(bohlen.nearest(Motion::Up, f64::INFINITY), None);
        assert_eq!(Scale::default().nearest(Motion::Up, 0.0), None);
    }

    #[test]
    fn a_signature_is_that_of_the_scale() {
        let signature = |scale: &Scale, root: &str| -> Vec<Spelling> {
            scale.signature(&spelling(root)).into_iter().flatten().collect()
        };
        assert_eq!(signature(&scale(MAJOR, ""), "Eb"), spellings("Eb Ab Bb"));
        assert_eq!(signature(&scale(MAJOR, ""), "C"), []);
        // Half flats beside the clef, as a rast on C has them, and flats beside sharps.
        assert_eq!(signature(&scale("1 2 d3 4 5 6 d7", ""), "C"), spellings("Ed Bd"));
        assert_eq!(signature(&scale("1 b2 3 4 5 b6 7", ""), "D"), spellings("C# Eb F# Bb"));
        // Of the letters that an altered scale has twice none stands there.
        assert_eq!(signature(&scale("1 b2 #2 3 b5 #5 b7", ""), "C"), spellings("Bb"));
    }

    #[test]
    fn fifths_make_a_tuning() {
        let of = |first, count| Scale::of_fifths(String::new(), 7.0, first, NonZeroU32::MIN.saturating_add(count));
        // From F♭ to B♯, by fifths of 700 cents, and as many fifths up as there may be, by as many sharps as that takes.
        let equal = of(-8, 20).expect("a scale");
        let far = of(i32::MAX, 1).expect("a scale");
        for degree in equal.up.iter().chain(&far.up) {
            let written = degree.written.as_ref().expect("letters");
            assert_eq!(
                degree.height.get().to_bits(),
                written.semitones().to_bits(),
                "{written:?}"
            );
            assert!((0..7).contains(&written.letters));
        }
        let names: Vec<Spelling> = equal.written(&Spelling::C).flatten().collect();
        assert_eq!(names[..5], spellings("Fb Cb Gb Db Ab"));
        assert_eq!(names[8..15], spellings("C G D A E B F#"));
        assert_eq!(names[20], spelling("B#"));
        assert_eq!(Scale::of_fifths(String::new(), f64::NAN, 0, NonZeroU32::MIN), None);
    }

    #[test]
    fn faults_are_told() {
        let of = |heights: &[f64], period: Option<f64>| {
            let degree = |height: &f64| Degree {
                height: Real::new(*height).expect("a number"),
                written: None,
                name: None,
            };
            let scale = Scale {
                up: heights.iter().map(degree).collect(),
                period: period.map(|period| Real::new(period).expect("a number")),
                ..Scale::default()
            };
            scale.fault()
        };
        assert_eq!(of(&[], Some(12.0)), Some(ScaleFault::Empty));
        assert_eq!(of(&[0.0, f64::INFINITY], Some(12.0)), Some(ScaleFault::Height));
        for period in [0.0, -12.0, f64::INFINITY] {
            assert_eq!(of(&[0.0], Some(period)), Some(ScaleFault::Period), "{period}");
        }
        // Notes in any order, below the root and beyond the period, and twice.
        assert_eq!(of(&[0.0, -7.0, 30.0, 0.0], Some(12.0)), None);
        assert_eq!(of(&[5.0], None), None);
        assert_eq!(Scale::equal(String::new(), NonZeroU32::MIN, 0.0), None);
    }
}
