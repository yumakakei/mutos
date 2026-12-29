// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Wherever memory runs out while a timeline is checked, that is told, and nothing else is found; and no scale and no table of
//! signs comes out short of anything.

use std::num::NonZeroU32;

use mutos_timeline::{Refusal, Scale, Signs};

mod properties;
#[path = "../../mutos-graph/tests/scarce/mod.rs"]
mod scarce;

use scarce::whatever_is_refused;

#[test]
fn timelines_are_checked_with_any_memory() {
    let mut state = 8;
    let mut right = 0;
    for _ in 0..150 {
        let mut bytes = scarce::drawn(&mut state, 120);
        bytes.insert(0, 4);
        let timeline = properties::lanes::made_of(&bytes).expect("a timeline");
        let what = format!("{timeline:?}");
        let found = whatever_is_refused(&what, || match timeline.check() {
            Ok(_) => Some(Ok(())),
            Err(Refusal::Problems(problems)) => Some(Err(problems)),
            Err(Refusal::Memory) => None,
        });
        right += usize::from(found.is_ok());
        let heard = whatever_is_refused(&what, || match timeline.rest() {
            Ok(heard) => Some(Ok(heard.aside)),
            Err(Refusal::Problems(problems)) => Some(Err(problems)),
            Err(Refusal::Memory) => None,
        });
        let all = heard.unwrap_or_else(|problems| problems);
        assert_eq!(all, found.err().unwrap_or_default(), "{what}");
        for (_, scale) in timeline.scales.entries() {
            for first in 0..scale.up.len() {
                if scale.mode(first, String::new()).is_some() {
                    whatever_is_refused(&what, || scale.mode(first, String::new()));
                }
            }
        }
    }
    assert!(right > 10, "{right}");
}

#[test]
fn scales_and_signs_are_made_with_any_memory() {
    let count = NonZeroU32::MIN.saturating_add(52);
    whatever_is_refused("equal steps", || Scale::equal(String::new(), count, 12.0));
    whatever_is_refused("fifths", || Scale::of_fifths(String::new(), 7.0, -26, count));
    for tradition in Signs::traditions() {
        whatever_is_refused(tradition, || Signs::of_tradition(tradition));
    }
}
