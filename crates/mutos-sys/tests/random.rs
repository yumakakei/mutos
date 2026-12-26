// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The random bits of the system: all bytes come, and nothing comes twice.

use std::collections::BTreeSet;

use mutos_sys::random;

#[test]
fn nothing_comes_twice() {
    let all: Vec<[u8; 64]> = (0..200).map(|_| random::bytes().expect("random bits")).collect();
    assert_eq!(all.iter().collect::<BTreeSet<_>>().len(), all.len());
    // Each place has many values, up to the last one, and each value comes somewhere. By chance that would fail less than once in
    // 10^18 runs: a place with fewer than 50 values of 200, or a value that none of 12,800 bytes has.
    for place in 0..64 {
        assert!(
            all.iter().map(|own| own[place]).collect::<BTreeSet<_>>().len() > 50,
            "{place}"
        );
    }
    assert_eq!(all.iter().flatten().collect::<BTreeSet<_>>().len(), 256);
}

#[test]
fn any_number_of_them_can_be_asked_for() {
    assert_eq!(random::bytes().expect("nothing"), [0_u8; 0]);
    let all: [u8; 256] = random::bytes().expect("random bits");
    // 256 bytes have fewer than 100 values less than once in 10^18 runs.
    assert!(all.iter().collect::<BTreeSet<_>>().len() > 100);
}
