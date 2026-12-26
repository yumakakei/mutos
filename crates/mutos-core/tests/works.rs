// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Someone works on a project, MUTOS ends or the power fails at any moment, and the work is taken up again: nothing is lost that is
//! kept (`world::works`), on bytes that are drawn.

use std::path::Path;

mod world;

use world::Counts;

/// SplitMix64, by which the bytes are drawn.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[test]
fn nothing_is_lost_that_is_kept() {
    let given = |name: &str| std::env::var(name).map(|text| text.parse().expect("a number"));
    let mut state = given("STATE").unwrap_or(1);
    let mut counts = Counts::default();
    let some = given("SOME").unwrap_or(if cfg!(debug_assertions) { 10 } else { 250 });
    for _ in 0..some {
        let words = next(&mut state) % 200;
        let bytes: Vec<u8> = (0..words).flat_map(|_| next(&mut state).to_le_bytes()).collect();
        let more = world::works(&bytes);
        counts.done += more.done;
        counts.saved += more.saved;
        counts.failed += more.failed;
        counts.in_trouble += more.in_trouble;
        counts.ended += more.ended;
        counts.without_power += more.without_power;
        counts.recovered += more.recovered;
        counts.nothing_to_recover += more.nothing_to_recover;
        counts.broken += more.broken;
        counts.gone_on += more.gone_on;
        counts.apart += more.apart;
    }
    println!("{counts:?}");
}

#[test]
fn the_seeds_and_the_inputs_that_once_failed_hold_it_too() {
    for kind in ["seeds", "regressions"] {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/works"));
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries {
            let entry = entry.expect("a directory entry");
            let is_one = world::anything(&std::fs::read(entry.path()).expect("an input"));
            // Each seed is a work or a journal, but for the one that shall be none.
            let is_wrong = entry.file_name() == "a-journal-that-is-none";
            assert!(kind != "seeds" || is_one != is_wrong, "{}", entry.path().display());
        }
    }
}
