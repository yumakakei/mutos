// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Tunings (docs/DESIGN.md §4.5): how high the notes sound that tell their names. Of all that the timeline holds of scales and
//! keys, they alone change a sound.

use std::cmp::Ordering;

use mutos_graph::{Id, Real};
use mutos_math::dd::DoubleDouble;
use mutos_math::elementary::log2_dd;

use crate::bezier::below;
use crate::pitch::{nominal, steps, whole};
use crate::{Letter, Scale, Spelling};

/// A note whose frequency is told, by which the others go: A in the fourth octave at 440 Hz, or at 415.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reference {
    /// How it is written.
    pub spelling: Spelling,
    /// Its octave, of which that of middle C is the fourth.
    pub octave: i32,
    /// Its frequency in hertz.
    pub hertz: Real,
}

impl Reference {
    /// A in the fourth octave, at a frequency in hertz; none where that is not finite and above 0.
    #[must_use]
    pub fn a(hertz: f64) -> Option<Self> {
        let hertz = Real::finite(hertz).filter(|hertz| *hertz > Real::ZERO)?;
        Some(Self {
            spelling: Spelling::new(Letter::A, 0.0)?,
            octave: 4,
            hertz,
        })
    }
}

/// A tuning as a timeline holds it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tuned {
    /// The number of the [`Scale`] that has its notes: as many as a piece needs names, as 21 for each letter without a sign,
    /// with a sharp and with a flat.
    pub scale: Id,
    /// The note that is the root of the scale.
    pub root: Spelling,
    /// The note by which the others go.
    pub reference: Reference,
}

/// How high the notes of a tuning sound.
#[derive(Clone, Copy, Debug)]
pub struct Tuning<'a> {
    /// The scale and its root; none for twelve equal semitones.
    of: Option<(&'a Scale, &'a Spelling)>,
    /// How many semitones all of it lies above where the scale has it.
    above: DoubleDouble,
}

impl<'a> Tuning<'a> {
    /// Twelve equal semitones to the octave, and A at 440 Hz.
    pub const EQUAL: Self = Self {
        of: None,
        above: DoubleDouble::from_f64(0.0),
    };

    /// The tuning of a scale on a root; none where the scale has a fault, or the frequency is not finite and above 0.
    #[must_use]
    pub fn new(scale: &'a Scale, root: &'a Spelling, reference: &Reference) -> Option<Self> {
        let hertz = Real::finite(reference.hertz.get()).filter(|hertz| *hertz > Real::ZERO)?;
        let own = Self {
            of: Some((scale, root)),
            ..Self::EQUAL
        };
        let height = DoubleDouble::from_f64(69.0) + octaves(hertz.get()).mul_f64(12.0);
        let above = height - own.height(&reference.spelling, reference.octave);
        scale.fault().is_none().then_some(Self { above, ..own })
    }

    /// How high a note with this name in an octave sounds, in semitones, 69 being 440 Hz: within 2⁻⁹⁷ of what the numbers of
    /// which it comes make up without their signs, the 69 among them.
    ///
    /// Of a letter that the tuning does not have with the sign, the note with the nearest sign counts, and what the two signs
    /// differ by is told by equal semitones; so is all of a letter that it does not have. Of two signs as near, as those of E♭
    /// and E for one a quarter tone below E, the one counts that alters the letter less, and then the lower one.
    #[must_use]
    pub fn height(&self, spelling: &Spelling, octave: i32) -> DoubleDouble {
        let Some((scale, root)) = self.of else {
            return nominal(spelling, octave) + self.above;
        };
        // The interval from the root in the fourth octave to the note, as it is written.
        let place = root.letter().place();
        let letters = spelling.letter().place() - place + 7 * (i64::from(octave) - 4);
        let natural = steps(place + letters) - steps(place) - steps(letters);
        let [own, of_root, natural] = [spelling.alteration(), root.alteration(), natural].map(DoubleDouble::from_f64);
        let alteration = (own - of_root) + natural;
        let notes = scale.up.iter().chain(&scale.down).filter_map(|degree| {
            let own = degree.written.as_ref()?;
            let away = letters - i64::from(own.letters);
            let higher = match scale.period {
                Some(period) if away % 7 == 0 => DoubleDouble::from_f64(period.get()).mul_f64(whole(away / 7)),
                None if away == 0 => DoubleDouble::from_f64(0.0),
                _ => return None,
            };
            let height = DoubleDouble::from_f64(degree.height.get()) + higher;
            Some((height, alteration - DoubleDouble::from_f64(own.alteration.get())))
        });
        // What the letter itself is raised by where the scale has it.
        let sign = |differs: DoubleDouble| (own - differs).abs();
        let nearest = notes.min_by(|&(_, one), &(_, other)| {
            let nearer = order(one.abs(), other.abs()).then_with(|| order(sign(one), sign(other)));
            nearer.then_with(|| order(other, one))
        });
        let equal = || (DoubleDouble::from_f64(steps(letters)), alteration);
        let (height, differs) = nearest.unwrap_or_else(equal);
        nominal(root, 4) + height + differs + self.above
    }
}

/// Which of two numbers is the smaller one.
fn order(one: DoubleDouble, other: DoubleDouble) -> Ordering {
    match (below(one, other), below(other, one)) {
        (true, _) => Ordering::Less,
        (_, true) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

/// How many octaves a frequency above 0 lies above 440 Hz.
fn octaves(hertz: f64) -> DoubleDouble {
    /// What lifts the least numbers to where both parts of a double-double are normal ones.
    const LIFT: i32 = 200;
    let (hertz, lifted) = if hertz < 1e-200 {
        (hertz * 2.0_f64.powi(LIFT), LIFT)
    } else {
        (hertz, 0)
    };
    log2_dd(DoubleDouble::from_f64(hertz))
        - log2_dd(DoubleDouble::from_f64(440.0))
        - DoubleDouble::from_f64(lifted.into())
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use mutos_graph::Real;
    use mutos_math::dd::DoubleDouble;

    use super::{Reference, Tuning};
    use crate::{Degree, Interval, Letter, Scale, Spelling};

    fn spelling(letter: Letter, alteration: f64) -> Spelling {
        Spelling::new(letter, alteration).expect("a spelling")
    }

    fn a(hertz: f64) -> Reference {
        Reference::a(hertz).expect("a frequency")
    }

    /// Whether two heights are the same but for the rounding of what is expected, and of two notes of an octave to binary64.
    fn same(height: DoubleDouble, expected: f64) {
        let off = (height - DoubleDouble::from_f64(expected)).hi.abs();
        assert!(
            off <= f64::EPSILON * expected.abs().max(8.0),
            "{height:?}, not {expected}"
        );
    }

    #[test]
    fn names_go_with_their_tuning() {
        for (letter, alteration, octave, height) in [
            (Letter::A, 0.0, 4, 69.0),
            (Letter::C, 0.0, 4, 60.0),
            (Letter::B, -0.5, 3, 58.5),
            (Letter::E, 1.0, 5, 77.0),
        ] {
            same(Tuning::EQUAL.height(&spelling(letter, alteration), octave), height);
        }
        // Fifths narrowed by a quarter of a comma, so that thirds are pure: from middle C at 5/4 of its frequency, and an
        // augmented second is no minor third.
        let meantone = Scale::of_fifths(
            "1/4 comma".to_owned(),
            3.0 * 5.0_f64.log2(),
            -10,
            NonZeroU32::MIN.saturating_add(20),
        );
        let meantone = meantone.expect("a scale");
        let tuning = Tuning::new(&meantone, &Spelling::C, &a(440.0)).expect("a tuning");
        let [c, e] = [Letter::C, Letter::E].map(|letter| tuning.height(&spelling(letter, 0.0), 4));
        same(e - c, 12.0 * 1.25_f64.log2());
        let flat = tuning.height(&spelling(Letter::E, -1.0), 4) - c;
        let sharp = tuning.height(&spelling(Letter::D, 1.0), 4) - c;
        same(flat - sharp, 12.0 * (128.0_f64 / 125.0).log2());
        // The reference has its frequency in any tuning, and all else goes with it.
        same(tuning.height(&spelling(Letter::A, 0.0), 4), 69.0);
        let low = Tuning::new(&meantone, &Spelling::C, &a(415.0)).expect("a tuning");
        for (letter, octave) in [(Letter::A, 4), (Letter::F, -3), (Letter::B, 9)] {
            let [low, high] = [low, tuning].map(|tuning| tuning.height(&spelling(letter, 0.0), octave));
            same(high - low, 12.0 * (440.0_f64 / 415.0).log2());
        }
        for hertz in [0.0, -1.0, f64::INFINITY] {
            let reference = Reference {
                hertz: Real::new(hertz).expect("a number"),
                ..a(440.0)
            };
            assert!(Tuning::new(&meantone, &Spelling::C, &reference).is_none(), "{hertz}");
        }
        assert!(Tuning::new(&Scale::default(), &Spelling::C, &a(440.0)).is_none());
    }

    #[test]
    fn a_tuning_without_a_name_has_it_from_the_nearest() {
        // Two notes of an octave that is a little wide, on E♭ at the frequency that it has among equal semitones.
        let degree = |letters, height: f64| Degree {
            height: Real::new(height).expect("a number"),
            written: Interval::new(letters, 0.0),
            name: None,
        };
        let scale = Scale {
            up: vec![degree(0, 0.0), degree(2, 4.1)],
            period: Real::new(12.08),
            ..Scale::default()
        };
        let root = spelling(Letter::E, -1.0);
        let reference = Reference {
            spelling: root.clone(),
            octave: 4,
            hertz: Real::new(440.0 * 2.0_f64.powf(-0.5)).expect("a number"),
        };
        let tuning = Tuning::new(&scale, &root, &reference).expect("a tuning");
        for (letter, alteration, octave, height) in [
            (Letter::E, -1.0, 4, 63.0),
            (Letter::G, 0.0, 4, 67.1),
            (Letter::G, 0.0, 5, 79.18),
            // G♭ and G♯ by the nearest, B♭ by none.
            (Letter::G, -1.0, 4, 66.1),
            (Letter::G, 1.0, 3, 56.02),
            (Letter::B, -1.0, 4, 70.0),
        ] {
            same(tuning.height(&spelling(letter, alteration), octave), height);
        }
    }

    #[test]
    fn frequencies_of_any_size_have_a_height() {
        for (hertz, octaves) in [
            (5e-324, -1074.0 - 440.0_f64.log2()),
            (f64::MAX, 1024.0 - 440.0_f64.log2()),
            (440.0, 0.0),
        ] {
            same(super::octaves(hertz) + DoubleDouble::from_f64(1e-9), octaves + 1e-9);
        }
    }
}
