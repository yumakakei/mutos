// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The scales that MUTOS brings (docs/DESIGN.md §4.5), each with where it is from.
//!
//! They are files like that of the scales of a project ([`ScalesFile`]), and so is whatever library a user makes: any project's
//! file of scales can serve as one. A project takes the notes of a scale and not its name alone, so that nothing in it changes
//! where a library does. Within one of these files, a scale keeps its number.

use mutos_graph::{Id, Table};
use mutos_timeline::{About, Degree, Interval, Scale};

use crate::scales::ScalesFile;
use crate::words::{Fault, Wrong, written};

/// Scales that belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    /// What they are, in English.
    pub name: &'static str,
    from: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    File(&'static str),
    /// The 72 melakartas, which a rule makes.
    Melakartas,
}

macro_rules! group {
    ($name:literal, $file:literal) => {
        Group {
            name: $name,
            from: Origin::File(include_str!(concat!("library/", $file, ".txt"))),
        }
    };
}

/// All groups of the library.
pub const LIBRARY: [Group; 20] = [
    group!("Modes, scales of five notes and blues", "modes"),
    group!("Scales of jazz", "jazz"),
    group!("Scales of modern composers", "modern"),
    group!("Scales by Western names", "names"),
    group!("Chords", "chords"),
    group!("Temperaments", "temperaments"),
    group!("Tunings by ratios, and steps without an octave", "just"),
    group!("Genera of ancient Greece", "greek"),
    group!("Scales of Byzantine chant", "byzantine"),
    group!("Scales of Arabic maqamat", "arabic"),
    group!("Scales of Turkish makams", "turkish"),
    group!("Scales of Persian dastgahs", "persian"),
    group!("Scales of Hindustani thaats and ragas", "hindustani"),
    group!("Scales of Carnatic ragas", "carnatic"),
    Group {
        name: "Melakartas",
        from: Origin::Melakartas,
    },
    group!("Scales and tunings of Japan", "japanese"),
    group!("Scales of China", "chinese"),
    group!("Tunings of Java, Bali and Thailand", "southeast-asian"),
    group!("Scales and tunings of Africa", "african"),
    group!("Modes of Jewish music", "jewish"),
];

impl Group {
    /// The scales, by their numbers.
    ///
    /// # Errors
    ///
    /// Where there is no memory for them.
    pub fn scales(self) -> Result<Table<Id, Scale>, Wrong> {
        match self.from {
            Origin::File(text) => ScalesFile::read(text).map(|read| read.file.scales),
            Origin::Melakartas => melakartas().map_err(|what| Wrong { line: 0, what }),
        }
    }
}

/// The names of the melakartas of Carnatic music in their order, each with other spellings of it.
const MELAKARTAS: [(&str, &str); 72] = [
    ("Kanakangi", "Kanakāngi"),
    ("Ratnangi", "Ratnāngi"),
    ("Ganamurti", "Gānamūrti"),
    ("Vanaspati", ""),
    ("Manavati", "Mānavati"),
    ("Tanarupi", "Tānarūpi"),
    ("Senavati", "Senāvati"),
    ("Hanumatodi", ""),
    ("Dhenuka", "Dhenukā"),
    ("Natakapriya", "Nātakapriyā"),
    ("Kokilapriya", "Kokilapriyā"),
    ("Rupavati", "Rūpavati"),
    ("Gayakapriya", "Gāyakapriyā"),
    ("Vakulabharanam", "Vakuḷābharaṇam"),
    ("Mayamalavagowla", "Māyāmāḻavagowla, Mayamalava gowla"),
    ("Chakravakam", "Chakravākam, Cakravakam"),
    ("Suryakantam", "Sūryakāntam"),
    ("Hatakambari", "Hātakāmbari"),
    ("Jhankaradhvani", "Jhankāradhvani, Jhankaradhwani"),
    ("Natabhairavi", "Naṭabhairavi"),
    ("Kiravani", "Kīravāṇi"),
    ("Kharaharapriya", "Kharaharapriyā"),
    ("Gourimanohari", "Gowri manohari"),
    ("Varunapriya", "Varuṇapriyā"),
    ("Mararanjani", "Māraranjani"),
    ("Charukesi", "Chārukesi, Carukeshi"),
    ("Sarasangi", "Sarasāngi"),
    ("Harikambhoji", "Harikāmbhōji"),
    ("Dhirashankarabharanam", "Dhīraśankarābharaṇam, Dhira shankarabharanam"),
    ("Naganandini", "Nāganandini"),
    ("Yagapriya", "Yāgapriyā"),
    ("Ragavardhini", "Rāgavardhini, Ragavardhani"),
    ("Gangeyabhushani", "Gāngeyabhuśani, Gangayabhushani"),
    ("Vagadhishvari", "Vāgadhīśvari, Vagadishwari"),
    ("Shulini", "Śūlini"),
    ("Chalanata", "Chalanāṭa, Calanattai"),
    ("Salagam", "Sālagam"),
    ("Jalarnavam", "Jalārnavam"),
    ("Jhalavarali", "Jhālavarāḷi"),
    ("Navanitam", "Navanītam"),
    ("Pavani", "Pāvani"),
    ("Raghupriya", "Raghupriyā"),
    ("Gavambhodi", "Gavāmbhodi, Ghavambhodi"),
    ("Bhavapriya", "Bhavapriyā"),
    ("Shubhapantuvarali", "Śubhapantuvarāḷi"),
    ("Shadvidhamargini", "Shaḍvidhamārgini, Shadvidamargini"),
    ("Suvarnangi", "Suvarnāngi"),
    ("Divyamani", "Divyamaṇi"),
    ("Dhavalambari", "Dhavaḻāmbari"),
    ("Namanarayani", "Nāmanārāyaṇi"),
    ("Kamavardhini", "Kāmavardhini, Pantuvarali"),
    ("Ramapriya", "Rāmapriyā"),
    ("Gamanashrama", "Gamanāśrama"),
    ("Vishvambari", "Viśvambari, Vishvambhari"),
    ("Shamalangi", "Śāmaḻāngi, Shyamalangi"),
    ("Shanmukhapriya", "Śanmukhapriyā, Shanmugapriya"),
    ("Simhendramadhyamam", "Simhendra madhyamam"),
    ("Hemavati", ""),
    ("Dharmavati", ""),
    ("Nitimati", "Nītimati"),
    ("Kantamani", "Kāntāmaṇi"),
    ("Rishabhapriya", "Riśabhapriyā, Rishabapriya"),
    ("Latangi", "Latāngi"),
    ("Vachaspati", "Vāchaspati, Vacaspati"),
    ("Mechakalyani", "Mechakalyāni, Mecakalyani"),
    ("Chitrambari", "Chitrāmbari, Citrambari"),
    ("Sucharitra", "Sucharitrā, Sucaritra"),
    ("Jyoti svarupini", "Jyotiswarupini"),
    ("Dhathuvardhani", "Dhāthuvardhani, Dhatuvardani"),
    ("Nasikabhushani", "Nāsikābhūśaṇi"),
    ("Kosalam", "Kōsalam"),
    ("Rasikapriya", "Rasikapriyā"),
];

/// Of the second and the third note, and of the sixth and the seventh, each comes in three heights, by which the pairs of them
/// change fastest. The lower one of a pair is never the higher in its row.
const PAIRS: [(u8, u8); 6] = [(1, 1), (1, 2), (1, 3), (2, 2), (2, 3), (3, 3)];

/// The melakartas: Sa and Pa stay, the fourth is perfect in the first 36 and augmented in the others, and for each of its two
/// heights every pair of the second and the third comes with every pair of the sixth and the seventh.
fn melakartas() -> Result<Table<Id, Scale>, Fault> {
    let mut scales = Vec::new();
    scales.try_reserve_exact(MELAKARTAS.len())?;
    for ((name, also), number) in MELAKARTAS.into_iter().zip(1_u8..) {
        let place = usize::from(number - 1);
        let ((second, third), (sixth, seventh)) = (PAIRS[place % 36 / 6], PAIRS[place % 6]);
        let fourth = if place < 36 { 1 } else { 2 };
        // Each note by its letter, by which of its heights it has, and by which of them is that of a major scale.
        let notes = [
            ("S", 0, None),
            ("R", 1, Some((second, 2))),
            ("G", 2, Some((third, 3))),
            ("M", 3, Some((fourth, 1))),
            ("P", 4, None),
            ("D", 5, Some((sixth, 2))),
            ("N", 6, Some((seventh, 3))),
        ];
        let mut up = Vec::new();
        up.try_reserve_exact(notes.len())?;
        for (note, letters, height) in notes {
            let (alteration, name) = match height {
                None => (0.0, written(note)?),
                Some((own, major)) => (f64::from(own) - f64::from(major), written(format_args!("{note}{own}"))?),
            };
            let interval = Interval::new(letters, alteration).ok_or(Fault::Number)?;
            up.push(Degree {
                name: Some(name),
                ..Degree::of(interval)
            });
        }
        let id = Id::new(number.into()).ok_or(Fault::Number)?;
        let scale = Scale {
            name: written(name)?,
            about: About {
                also: written(also)?,
                source: written("Wikipedia: Melakarta")?,
                note: written(format_args!("Melakarta {number}."))?,
            },
            up,
            period: mutos_graph::Real::new(12.0),
            ..Scale::default()
        };
        scales.push((id, scale));
    }
    Table::of(scales).map_err(|_| Fault::Twice)
}
