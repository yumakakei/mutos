// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The properties that the fuzz target `edits` holds (`properties::edits`), on bytes that are drawn.

mod properties;

/// SplitMix64, by which the bytes are drawn.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[test]
fn steps_are_made_as_a_whole_or_not_at_all() {
    let mut state = std::env::var("STATE").map_or(1, |state| state.parse().expect("a number"));
    let mut counts = properties::Counts::default();
    for _ in 0..1_500 {
        let words = next(&mut state) % 120;
        let bytes: Vec<u8> = (0..words).flat_map(|_| next(&mut state).to_le_bytes()).collect();
        let more = properties::edits(&bytes);
        counts.by_hand += more.by_hand;
        counts.wrong += more.wrong;
        for (count, more) in counts.weights.iter_mut().zip(more.weights) {
            *count += more;
        }
        counts.made += more.made;
        counts.refused += more.refused;
        counts.undone += more.undone;
        for (kind, more) in more.kinds {
            let count = counts.kinds.entry(kind).or_default();
            *count = [count[0] + more[0], count[1] + more[1]];
        }
    }
    println!("{counts:#?}");
    assert!(
        counts.made > 1_000 && counts.refused > 1_000 && counts.undone > 200 && counts.wrong > 100,
        "{counts:?}"
    );
    // What is wrong after a change by hand weighs anything that it can.
    assert!(counts.weights.iter().all(|count| *count > 10), "{counts:?}");
}
