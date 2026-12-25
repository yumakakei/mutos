// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! How high the names of notes sound in tunings that music has and in others, against mpmath
//! (`scripts/tuning_references.py`).

use std::str::Split;

use mutos_graph::Real;
use mutos_math::dd::DoubleDouble;
use mutos_timeline::{Degree, Interval, Letter, Reference, Scale, Spelling, Tuning};

/// The words of a part of a line.
struct Words<'a>(Split<'a, char>);

impl Words<'_> {
    fn word(&mut self) -> &str {
        self.0.next().expect("a word")
    }

    fn binary64(&mut self) -> f64 {
        f64::from_bits(u64::from_str_radix(self.word(), 16).expect("a binary64 in hexadecimal"))
    }

    fn real(&mut self) -> Real {
        Real::new(self.binary64()).expect("a number")
    }

    fn integer(&mut self) -> i32 {
        self.word().parse().expect("an integer")
    }

    /// A letter and by how much it is raised.
    fn spelling(&mut self) -> Spelling {
        let word = self.word();
        let letter = Letter::ALL.into_iter().find(|letter| word == format!("{letter:?}"));
        Spelling::new(letter.expect("a letter"), self.binary64()).expect("a spelling")
    }
}

/// The parts of a line behind its first word.
fn parts(line: &str) -> Vec<Words<'_>> {
    let (_, rest) = line.split_once(' ').expect("a word and more");
    rest.split(" : ").map(|part| Words(part.split(' '))).collect()
}

/// A tuning, and the names that are asked for: each with its octave, its height, and the size of the numbers of which that
/// comes.
struct Case {
    scale: Scale,
    root: Spelling,
    reference: Reference,
    notes: Vec<(Spelling, i32, DoubleDouble, f64)>,
}

fn cases() -> Vec<Case> {
    let mut cases: Vec<Case> = Vec::new();
    for line in include_str!("data/tuning.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let mut parts = parts(line);
        if line.starts_with("tuning ") {
            let period = (!line.starts_with("tuning none")).then(|| parts[0].real());
            let reference = Reference {
                spelling: parts[2].spelling(),
                octave: parts[2].integer(),
                hertz: parts[2].real(),
            };
            cases.push(Case {
                scale: Scale {
                    period,
                    ..Scale::default()
                },
                root: parts[1].spelling(),
                reference,
                notes: Vec::new(),
            });
            continue;
        }
        let case = cases.last_mut().expect("a tuning before its notes");
        if line.starts_with("degree ") || line.starts_with("down ") {
            let (height, letters) = (parts[0].real(), parts[0].integer());
            let is_down = line.starts_with("down ");
            let degrees = if is_down {
                &mut case.scale.down
            } else {
                &mut case.scale.up
            };
            degrees.push(Degree {
                height,
                written: Interval::new(letters, parts[0].binary64()),
                name: None,
            });
        } else {
            let (spelling, octave) = (parts[0].spelling(), parts[0].integer());
            let height = DoubleDouble {
                hi: parts[1].binary64(),
                lo: parts[1].binary64(),
            };
            case.notes.push((spelling, octave, height, parts[2].binary64()));
        }
    }
    cases
}

#[test]
fn names_sound_as_their_tuning_has_them() {
    let (mut worst, mut count) = (0.0_f64, 0);
    for mut case in cases() {
        if case.scale.up.is_empty() {
            // Notes that no letters write, as those of a gamelan, leave all names to equal semitones.
            let five = std::num::NonZeroU32::MIN.saturating_add(4);
            case.scale = Scale::equal("slendro".to_owned(), five, 12.0).expect("a scale");
        }
        let tuning = Tuning::new(&case.scale, &case.root, &case.reference).expect("a tuning");
        for (spelling, octave, height, size) in &case.notes {
            let off = (tuning.height(spelling, *octave) - *height).hi.abs();
            let allowed = 2.0_f64.powi(-97) * size;
            assert!(
                off <= allowed,
                "{off:e}, not {allowed:e}, for {spelling:?} in octave {octave} of {:?} on {:?} by {:?}",
                case.scale,
                case.root,
                case.reference
            );
            worst = worst.max(off / allowed);
            count += 1;
        }
    }
    println!("{count} heights; at most {worst} of what is allowed");
}
