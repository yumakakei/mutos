// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The properties that the fuzz targets `tempo` and `lanes` hold (`properties::timeline`, `properties::lanes::lanes`), on
//! bytes that SplitMix64 draws, on the targets' seeds and on the inputs that once failed.

use std::path::Path;

mod properties;

/// SplitMix64, by which the bytes are drawn.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A property on inputs of so many words of 8 bytes at most, whose first byte chooses one of its parts.
fn draw(property: fn(&[u8]), part: u8, seed: u64, inputs: usize, most: u64) {
    let mut state = seed;
    for _ in 0..inputs {
        let words = usize::try_from(next(&mut state) % most).expect("a small number");
        let mut bytes = vec![part];
        bytes.extend((0..words).flat_map(|_| next(&mut state).to_le_bytes()));
        property(&bytes);
    }
}

#[test]
fn fractions_of_any_integers_keep_their_promises() {
    draw(properties::timeline, 0, 1, 40_000, 40);
}

#[test]
fn metres_of_any_numbers_keep_their_promises() {
    draw(properties::timeline, 1, 2, 20_000, 40);
}

#[test]
fn tempi_of_any_numbers_keep_their_promises() {
    draw(properties::timeline, 2, 3, 5_000, 40);
}

#[test]
fn controls_of_any_values_keep_their_promises() {
    draw(properties::lanes::lanes, 0, 4, 20_000, 40);
}

#[test]
fn fades_and_scales_keep_their_promises() {
    draw(properties::lanes::lanes, 2, 5, 20_000, 10);
    draw(properties::lanes::lanes, 3, 6, 20_000, 24);
}

#[test]
fn timelines_of_any_lanes_keep_their_promises() {
    draw(properties::lanes::lanes, 4, 7, 5_000, 160);
}

#[test]
fn the_seeds_and_the_inputs_that_once_failed_keep_their_promises() {
    let properties: [fn(&[u8]); 2] = [properties::timeline, properties::lanes::lanes];
    for (target, property) in ["tempo", "lanes"].into_iter().zip(properties) {
        for kind in ["seeds", "regressions"] {
            let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/{target}"));
            for entry in std::fs::read_dir(&directory).expect("the inputs kept for the fuzz target") {
                let input = std::fs::read(entry.expect("a directory entry").path()).expect("an input");
                property(&input);
            }
        }
    }
}
