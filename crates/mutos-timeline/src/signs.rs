// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The signs that raise and lower notes (docs/DESIGN.md §4.5), as data: which there are differs from one tradition to the next,
//! and several signs may mean the same.

use mutos_graph::{Name, Real};

use crate::Spelling;

/// A sign.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Sign {
    /// Its name, by which a [`Spelling`] calls it.
    pub name: Name,
    /// By how many semitones it raises a note.
    pub raises: Real,
    /// What is drawn: glyphs by the names that the Standard Music Font Layout gives them, from left to right.
    pub glyphs: Vec<Name>,
}

/// The signs of a tradition, or a user's own, the usual ones first: where several raise a note by as much, the first one is
/// taken for a note that does not tell which it has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Signs(pub Vec<Sign>);

/// A sign of a tradition: its name, by how much it raises a note, and its glyph.
type Told = (&'static str, f64, &'static str);

/// A traditions' signs, by its name.
type Tradition = (&'static str, &'static [Told]);

/// Those that all music of the staff has.
const COMMON: [Told; 7] = [
    ("natural", 0.0, "accidentalNatural"),
    ("flat", -1.0, "accidentalFlat"),
    ("sharp", 1.0, "accidentalSharp"),
    ("double-flat", -2.0, "accidentalDoubleFlat"),
    ("double-sharp", 2.0, "accidentalDoubleSharp"),
    ("triple-flat", -3.0, "accidentalTripleFlat"),
    ("triple-sharp", 3.0, "accidentalTripleSharp"),
];

/// A comma of 53 to the octave, in semitones.
const COMMA: f64 = 12.0 / 53.0;

/// What traditions have before the common signs, and one that has no others. The glyphs and what they mean are those of the
/// tables of the Standard Music Font Layout 1.4.
const TRADITIONS: [Tradition; 7] = [
    ("common", &[]),
    (
        "reversed-flats",
        &[
            ("reversed-flat", -0.5, "accidentalQuarterToneFlatStein"),
            ("half-sharp", 0.5, "accidentalQuarterToneSharpStein"),
            (
                "reversed-flat-and-flat",
                -1.5,
                "accidentalThreeQuarterTonesFlatZimmermann",
            ),
            ("sharp-and-a-half", 1.5, "accidentalThreeQuarterTonesSharpStein"),
        ],
    ),
    (
        "arrows",
        &[
            ("flat-up", -0.5, "accidentalQuarterToneFlatArrowUp"),
            ("sharp-down", 0.5, "accidentalQuarterToneSharpArrowDown"),
            ("flat-down", -1.5, "accidentalThreeQuarterTonesFlatArrowDown"),
            ("sharp-up", 1.5, "accidentalThreeQuarterTonesSharpArrowUp"),
            ("natural-down", -0.5, "accidentalQuarterToneFlatNaturalArrowDown"),
            ("natural-up", 0.5, "accidentalQuarterToneSharpNaturalArrowUp"),
        ],
    ),
    (
        "arabic",
        &[
            ("natural", 0.0, "accidentalNaturalArabic"),
            ("half-flat", -0.5, "accidentalQuarterToneFlatArabic"),
            ("flat", -1.0, "accidentalFlatArabic"),
            ("flat-and-a-half", -1.5, "accidentalThreeQuarterTonesFlatArabic"),
            ("double-flat", -2.0, "accidentalDoubleFlatArabic"),
            ("half-sharp", 0.5, "accidentalQuarterToneSharpArabic"),
            ("sharp", 1.0, "accidentalSharpArabic"),
            ("sharp-and-a-half", 1.5, "accidentalThreeQuarterTonesSharpArabic"),
            ("double-sharp", 2.0, "accidentalDoubleSharpArabic"),
        ],
    ),
    (
        "persian",
        &[("koron", -0.5, "accidentalKoron"), ("sori", 0.5, "accidentalSori")],
    ),
    (
        // Of Arel, Ezgi and Uzdilek, for the makams of Turkey: 1, 4, 5 and 8 commas either way.
        "makam",
        &[
            ("koma-flat", -COMMA, "accidentalKomaFlat"),
            ("bakiye-flat", -4.0 * COMMA, "accidentalBakiyeFlat"),
            ("kucuk-mucenneb-flat", -5.0 * COMMA, "accidentalKucukMucennebFlat"),
            ("buyuk-mucenneb-flat", -8.0 * COMMA, "accidentalBuyukMucennebFlat"),
            ("koma-sharp", COMMA, "accidentalKomaSharp"),
            ("bakiye-sharp", 4.0 * COMMA, "accidentalBakiyeSharp"),
            ("kucuk-mucenneb-sharp", 5.0 * COMMA, "accidentalKucukMucennebSharp"),
            ("buyuk-mucenneb-sharp", 8.0 * COMMA, "accidentalBuyukMucennebSharp"),
        ],
    ),
    (
        // Of the folk music of Turkey, by numbers of commas.
        "commas",
        &[
            ("flat-1", -COMMA, "accidental1CommaFlat"),
            ("flat-2", -2.0 * COMMA, "accidental2CommaFlat"),
            ("flat-3", -3.0 * COMMA, "accidental3CommaFlat"),
            ("flat-4", -4.0 * COMMA, "accidental4CommaFlat"),
            ("sharp-1", COMMA, "accidental1CommaSharp"),
            ("sharp-2", 2.0 * COMMA, "accidental2CommaSharp"),
            ("sharp-3", 3.0 * COMMA, "accidental3CommaSharp"),
            ("sharp-5", 5.0 * COMMA, "accidental5CommaSharp"),
        ],
    ),
];

impl Signs {
    /// The names of the traditions that MUTOS brings.
    pub fn traditions() -> impl Iterator<Item = &'static str> {
        TRADITIONS.iter().map(|(name, _)| *name)
    }

    /// The signs of one of these, those that all music of the staff has among them; none of a name that is not among them, or
    /// where there is no memory for them.
    #[must_use]
    pub fn of_tradition(name: &str) -> Option<Self> {
        let (_, own) = TRADITIONS.iter().find(|(other, _)| *other == name)?;
        let mut signs: Vec<Sign> = Vec::new();
        signs.try_reserve_exact(own.len() + COMMON.len()).ok()?;
        for (name, raises, glyph) in own.iter().chain(&COMMON) {
            let name = Name::new(name).ok()?;
            if signs.iter().all(|sign| sign.name != name) {
                let raises = Real::finite(*raises)?;
                let mut glyphs = Vec::new();
                glyphs.try_reserve_exact(1).ok()?;
                glyphs.push(Name::new(glyph).ok()?);
                signs.push(Sign { name, raises, glyphs });
            }
        }
        Some(Self(signs))
    }

    /// The sign that raises a note by an amount that comes nearest to this one, of several the first.
    #[must_use]
    pub fn nearest(&self, alteration: f64) -> Option<&Sign> {
        let off = |sign: &Sign| (sign.raises.get() - alteration).abs();
        self.0.iter().min_by(|one, other| off(one).total_cmp(&off(other)))
    }

    /// The sign by which a note is written: the one that it tells, if it is among these, or else the nearest.
    #[must_use]
    pub fn of(&self, spelling: &Spelling) -> Option<&Sign> {
        let told = |name: &Name| self.0.iter().find(|sign| sign.name == *name);
        let own = spelling.sign().and_then(told);
        own.or_else(|| self.nearest(spelling.alteration()))
    }
}

#[cfg(test)]
mod tests {
    use mutos_graph::Name;

    use super::{COMMON, Signs, TRADITIONS};
    use crate::{Letter, Spelling};

    fn glyph(signs: &Signs, spelling: &Spelling) -> String {
        let sign = signs.of(spelling).expect("a sign");
        sign.glyphs.iter().map(Name::as_str).collect()
    }

    #[test]
    fn a_quarter_tone_has_the_sign_of_its_tradition() {
        let lower = Spelling::new(Letter::E, -0.5).expect("a spelling");
        for (tradition, expected) in [
            ("reversed-flats", "accidentalQuarterToneFlatStein"),
            ("arrows", "accidentalQuarterToneFlatArrowUp"),
            ("arabic", "accidentalQuarterToneFlatArabic"),
            ("persian", "accidentalKoron"),
        ] {
            let signs = Signs::of_tradition(tradition).expect("a tradition");
            assert_eq!(glyph(&signs, &lower), expected);
            // Without a sign of its own, a natural; and a flat as each has it.
            assert!(glyph(&signs, &Spelling::C).starts_with("accidentalNatural"));
        }
        // A note that tells its sign keeps it, among several that mean the same.
        let arrows = Signs::of_tradition("arrows").expect("a tradition");
        let own = lower.clone().by(Name::new("natural-down").expect("a name"));
        assert_eq!(glyph(&arrows, &own), "accidentalQuarterToneFlatNaturalArrowDown");
        // One that is not known here is written by the nearest.
        let other = lower.by(Name::new("koron").expect("a name"));
        assert_eq!(glyph(&arrows, &other), "accidentalQuarterToneFlatArrowUp");
        assert_eq!(Signs::default().of(&other), None);
        assert_eq!(Signs::of_tradition("none"), None);
    }

    #[test]
    fn traditions_have_names_that_differ() {
        for (tradition, own) in TRADITIONS {
            let signs = Signs::of_tradition(tradition).expect("a tradition");
            let mut names: Vec<&Name> = signs.0.iter().map(|sign| &sign.name).collect();
            names.sort_unstable();
            names.dedup();
            assert_eq!(names.len(), signs.0.len(), "{tradition}");
            // Its own signs come first, and take the place of common ones of the same name.
            assert!(signs.0.iter().zip(own).all(|(sign, told)| sign.name.as_str() == told.0));
            let common = COMMON
                .iter()
                .filter(|(name, ..)| own.iter().all(|(other, ..)| other != name));
            assert_eq!(signs.0.len(), own.len() + common.count());
        }
        assert_eq!(Signs::traditions().count(), TRADITIONS.len());
    }
}
