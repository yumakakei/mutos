// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The property that the fuzz target `hash` holds (`properties::hash`), on bytes that SplitMix64 draws, on the target's seeds
//! and on the inputs that once failed.

use std::path::Path;

mod properties;

use properties::{Plain, hash};

/// SplitMix64, by which the bytes are drawn.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[test]
fn any_message_has_the_digest_and_the_code_of_the_standards() {
    let (plain, mut state) = (Plain::new(), 1);
    for _ in 0..2_000 {
        let length = usize::try_from(next(&mut state) % 1_500).expect("a small number");
        let words = (0..length.div_ceil(8)).flat_map(|_| next(&mut state).to_le_bytes());
        let bytes: Vec<u8> = words.take(length).collect();
        hash(&plain, &bytes);
    }
}

#[test]
fn the_seeds_and_the_inputs_that_once_failed_hold_it_too() {
    let plain = Plain::new();
    for kind in ["seeds", "regressions"] {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/hash"));
        let Ok(entries) = std::fs::read_dir(&directory) else {
            // None has failed yet.
            assert_eq!(kind, "regressions");
            continue;
        };
        for entry in entries {
            let input = std::fs::read(entry.expect("a directory entry").path()).expect("an input");
            hash(&plain, &input);
        }
    }
}
