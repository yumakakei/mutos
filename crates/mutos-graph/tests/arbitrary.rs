// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The property that the fuzz target `graph` holds (`properties::graph`), on bytes that SplitMix64 draws, on the target's
//! seeds and on the inputs that once failed.

use std::path::Path;

mod properties;

/// SplitMix64, by which the bytes are drawn.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[test]
fn any_graph_is_checked_and_expanded_as_going_through_it_does() {
    let mut state = 1;
    for _ in 0..20_000 {
        let words = usize::try_from(next(&mut state) % 40).expect("a small number");
        let bytes: Vec<u8> = (0..words).flat_map(|_| next(&mut state).to_le_bytes()).collect();
        properties::graph(&bytes);
    }
}

#[test]
fn the_seeds_and_the_inputs_that_once_failed_are_too() {
    for kind in ["seeds", "regressions"] {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/graph"));
        for entry in std::fs::read_dir(&directory).expect("the inputs kept for the fuzz target") {
            let input = std::fs::read(entry.expect("a directory entry").path()).expect("an input");
            properties::graph(&input);
        }
    }
}
