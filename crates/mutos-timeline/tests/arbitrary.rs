// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The property that the fuzz target `tempo` holds (`properties::timeline`), on bytes that SplitMix64 draws, on the target's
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

/// The property on inputs of up to 320 bytes, whose first byte chooses one of its parts.
fn draw(part: u8, seed: u64, inputs: usize) {
    let mut state = seed;
    for _ in 0..inputs {
        let words = usize::try_from(next(&mut state) % 40).expect("a small number");
        let mut bytes = vec![part];
        bytes.extend((0..words).flat_map(|_| next(&mut state).to_le_bytes()));
        properties::timeline(&bytes);
    }
}

#[test]
fn fractions_of_any_integers_keep_their_promises() {
    draw(0, 1, 40_000);
}

#[test]
fn metres_of_any_numbers_keep_their_promises() {
    draw(1, 2, 20_000);
}

#[test]
fn tempi_of_any_numbers_keep_their_promises() {
    draw(2, 3, 2_000);
}

#[test]
fn the_seeds_and_the_inputs_that_once_failed_keep_their_promises() {
    for kind in ["seeds", "regressions"] {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/tempo"));
        for entry in std::fs::read_dir(&directory).expect("the inputs kept for the fuzz target") {
            let input = std::fs::read(entry.expect("a directory entry").path()).expect("an input");
            properties::timeline(&input);
        }
    }
}
