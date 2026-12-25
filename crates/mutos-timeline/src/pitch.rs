// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The pitches of notes, and how they are written (docs/DESIGN.md §3.7, §4.4).
//!
//! A height is a number of semitones, and may lie anywhere between two keys of a keyboard. How it is written is another
//! matter. An augmented fourth and a diminished fifth are as wide on a keyboard, but not the same in counterpoint. And where
//! an octave has 31 steps, a sharp raises a note by less than a semitone, and is a sharp all the same.

use mutos_graph::{Name, Real};
use mutos_math::dd::{DoubleDouble, exact_f64};

/// The letter of a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(missing_docs, reason = "a letter needs no word more")]
pub enum Letter {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

/// How many semitones each of the seven letters lies above the first.
pub(crate) const NATURAL: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];

impl Letter {
    /// The letters, from C up.
    pub const ALL: [Self; 7] = [Self::C, Self::D, Self::E, Self::F, Self::G, Self::A, Self::B];

    /// Its place among them, from 0 for C.
    #[must_use]
    pub const fn place(self) -> i64 {
        match self {
            Self::C => 0,
            Self::D => 1,
            Self::E => 2,
            Self::F => 3,
            Self::G => 4,
            Self::A => 5,
            Self::B => 6,
        }
    }

    /// How many semitones above C its note lies without a sign.
    #[must_use]
    pub fn semitones(self) -> f64 {
        steps(self.place())
    }
}

/// An integer of 53 bits at most, exactly.
///
/// # Panics
///
/// If it has more.
pub(crate) fn whole(n: i64) -> f64 {
    let size = exact_f64(n.unsigned_abs());
    if n < 0 { -size } else { size }
}

/// How many semitones above C the note lies that is so many letters above it, without a sign. Letters and octaves are told by
/// 32 bits, and all numbers of them here are sums of a few of these, so that they have room.
pub(crate) fn steps(letters: i64) -> f64 {
    let within = usize::try_from(letters.rem_euclid(7)).map_or(0, |at| NATURAL[at]);
    12.0 * whole(letters.div_euclid(7)) + f64::from(within)
}

/// The letter so many letters above C.
pub(crate) fn letter(letters: i64) -> Letter {
    usize::try_from(letters.rem_euclid(7)).map_or(Letter::C, |at| Letter::ALL[at])
}

/// How a note is written, whatever its octave: a letter, and by how much its sign raises it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Spelling {
    letter: Letter,
    alteration: Real,
    sign: Option<Name>,
}

impl Spelling {
    /// C without a sign.
    pub const C: Self = Self {
        letter: Letter::C,
        alteration: Real::ZERO,
        sign: None,
    };

    /// A letter that is raised by so many semitones: by 1 for a sharp, by −1 for a flat, by 0.5 for a quarter tone up. None
    /// where that is not finite.
    #[must_use]
    pub fn new(letter: Letter, alteration: f64) -> Option<Self> {
        let (alteration, sign) = (Real::finite(alteration)?, None);
        Some(Self {
            letter,
            alteration,
            sign,
        })
    }

    /// The same by a sign with this name: several signs may raise a note by as much, as a reversed flat, one with a stroke
    /// through it and a koron all lower it by a quarter tone. Without one, the usual sign is meant
    /// ([`Signs`](crate::Signs)).
    #[must_use]
    pub fn by(self, sign: Name) -> Self {
        let sign = Some(sign);
        Self { sign, ..self }
    }

    /// The letter.
    #[must_use]
    pub const fn letter(&self) -> Letter {
        self.letter
    }

    /// By how many semitones the letter is raised.
    #[must_use]
    pub const fn alteration(&self) -> f64 {
        self.alteration.get()
    }

    /// The name of its sign, if it tells which.
    #[must_use]
    pub const fn sign(&self) -> Option<&Name> {
        self.sign.as_ref()
    }

    /// The height of the note that is written so in an octave, of which that of middle C is the fourth, where an octave has
    /// twelve equal semitones: to the nearest binary64, and 60 for middle C.
    #[must_use]
    pub fn height(&self, octave: f64) -> f64 {
        12.0 * (octave + 1.0) + self.letter.semitones() + self.alteration()
    }

    /// The octave of a note of this height that is written so, as a whole number: the one in which that which is written lies
    /// nearest to it. B♯ below middle C is of the third octave, though it sounds as middle C does.
    #[must_use]
    pub fn octave(&self, height: f64) -> f64 {
        // Divided before one is taken from the other: the difference is then never too large.
        let [height, alteration] = [height, self.alteration()].map(|semitones| semitones / 12.0);
        (height - alteration - self.letter.semitones() / 12.0).round_ties_even() - 1.0
    }
}

/// The pitch of a note.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pitch {
    /// That of a name in an octave: as high as the tuning has it, so that all notes that are told so go with that.
    Named {
        /// How it is written.
        spelling: Spelling,
        /// The octave, of which that of middle C is the fourth.
        octave: i32,
    },
    /// A height of its own.
    Height {
        /// In semitones, of which an octave has twelve equal ones: 69 is 440 Hz.
        semitones: Real,
        /// How it is written; if it does not tell, the key does in which it lies.
        spelling: Option<Spelling>,
    },
}

impl Pitch {
    /// The pitch of a letter without a sign, in an octave.
    #[must_use]
    pub const fn natural(letter: Letter, octave: i32) -> Self {
        Self::Named {
            spelling: Spelling { letter, ..Spelling::C },
            octave,
        }
    }

    /// How it is written, if it tells.
    #[must_use]
    pub const fn spelling(&self) -> Option<&Spelling> {
        match self {
            Self::Named { spelling, .. } => Some(spelling),
            Self::Height { spelling, .. } => spelling.as_ref(),
        }
    }
}

/// The height of a name in an octave where an octave has twelve equal semitones, exactly.
pub(crate) fn nominal(spelling: &Spelling, octave: i32) -> DoubleDouble {
    // An integer of 36 bits, and what the sign adds.
    let letter = 12.0 * (f64::from(octave) + 1.0) + spelling.letter.semitones();
    DoubleDouble::from_f64(letter) + DoubleDouble::from_f64(spelling.alteration())
}

#[cfg(test)]
mod tests {
    use mutos_graph::Name;

    use super::{Letter, Pitch, Spelling, letter, nominal, steps};

    fn spelling(letter: Letter, alteration: f64) -> Spelling {
        Spelling::new(letter, alteration).expect("a finite number")
    }

    #[test]
    fn letters_go_on_from_one_octave_to_the_next() {
        let up: Vec<f64> = (-8..9).map(steps).collect();
        let expected = [
            -13.0, -12.0, -10.0, -8.0, -7.0, -5.0, -3.0, -1.0, 0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 11.0, 12.0, 14.0,
        ];
        assert!(up.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.5), "{up:?}");
        assert_eq!(
            [-1, 0, 6, 7, 16].map(letter),
            [Letter::B, Letter::C, Letter::B, Letter::C, Letter::E]
        );
        assert!((0..7).all(|place| letter(place).place() == place));
    }

    #[test]
    fn octaves_go_by_the_letter() {
        for (letter, alteration, height, octave, off) in [
            (Letter::C, 0.0, 60.0, 4.0_f64, 0.0),
            // B♯ and C♭, A of 440 Hz, and C𝄪 at the end of a keyboard.
            (Letter::B, 1.0, 60.0, 3.0, 0.0),
            (Letter::C, -1.0, 59.0, 4.0, 0.0),
            (Letter::A, 0.0, 69.0, 4.0, 0.0),
            (Letter::C, 0.0, 0.0, -1.0, 0.0),
            (Letter::D, -2.0, 0.0, -1.0, 0.0),
            (Letter::B, 1.0, 0.0, -2.0, 0.0),
            (Letter::G, 0.0, 127.0, 9.0, 0.0),
            (Letter::C, 1.0, 61.0, 4.0, 0.0),
            (Letter::D, -1.0, 61.0, 4.0, 0.0),
            // Quarter tones: one above middle C, and the third between the minor and the major one.
            (Letter::C, 0.5, 60.5, 4.0, 0.0),
            (Letter::E, -0.5, 63.5, 4.0, 0.0),
            // Where a height is not as it is written: C♯ of 31 steps to the octave, which is two of them above C, and notes
            // beyond the range of a keyboard.
            (Letter::C, 1.0, 60.0 + 24.0 / 31.0, 4.0, 24.0 / 31.0 - 1.0),
            (Letter::C, 0.0, 65.75, 4.0, 5.75),
            (Letter::C, 0.0, 66.25, 5.0, -5.75),
            (Letter::F, 0.0, -1206.75, -102.0, 0.25),
        ] {
            let spelling = spelling(letter, alteration);
            assert_eq!(
                spelling.octave(height).to_bits(),
                octave.to_bits(),
                "{spelling:?} as {height}"
            );
            let beyond = height - spelling.height(octave);
            assert!((beyond - off).abs() < 1e-14, "{spelling:?} as {height}: {beyond}");
        }
        assert_eq!(Spelling::new(Letter::C, f64::NAN), None);
        assert_eq!(Spelling::new(Letter::C, f64::INFINITY), None);
    }

    #[test]
    fn a_sign_belongs_to_what_is_written() {
        let koron = Name::new("koron").expect("a name");
        let (usual, own) = (spelling(Letter::E, -0.5), spelling(Letter::E, -0.5).by(koron.clone()));
        assert_ne!(usual, own);
        assert_eq!((usual.sign(), own.sign()), (None, Some(&koron)));
        assert_eq!(own.height(4.0).to_bits(), usual.height(4.0).to_bits());
    }

    #[test]
    fn names_have_the_height_of_equal_semitones() {
        for (letter, alteration, octave, height) in [
            (Letter::C, 0.0, 4, 60.0),
            (Letter::A, 0.0, 4, 69.0),
            (Letter::B, 1.0, 3, 60.0),
            (Letter::E, -0.5, 4, 63.5),
            (Letter::C, 0.0, -1, 0.0),
        ] {
            let height = f64::to_bits(height);
            assert_eq!(
                nominal(&spelling(letter, alteration), octave).to_f64().to_bits(),
                height
            );
        }
        // To the last digit, at any octave.
        let far = nominal(&spelling(Letter::B, 1e-9), i32::MIN);
        assert_eq!(
            (far.hi.to_bits(), far.lo.to_bits()),
            ((-25_769_803_753.0_f64).to_bits(), 1e-9_f64.to_bits())
        );
        let Pitch::Named { spelling, octave } = Pitch::natural(Letter::G, 2) else {
            panic!("a pitch with a name");
        };
        assert_eq!((spelling.letter(), octave), (Letter::G, 2));
    }
}
