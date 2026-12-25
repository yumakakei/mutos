// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What Kani proves of the graph (ci/kani.sh, docs/DESIGN.md §13.4): whatever the sizes of definitions are, their places in
//! an expansion are counted without an overflow, or refused.

use crate::wiring::lay_out;

/// Of four things of any sizes, from any place on.
#[kani::proof]
#[kani::unwind(6)]
fn places_are_counted_or_refused() {
    let (from, sizes): (usize, [usize; 4]) = (kani::any(), kani::any());
    let mut places = [0; 4];
    let mut told = 0;
    let end = lay_out(from, sizes.into_iter(), |place| {
        places[told] = place;
        told += 1;
    });
    let sum = sizes.iter().try_fold(from, |sum, size| sum.checked_add(*size));
    assert_eq!(end, sum);
    if let Some(end) = end {
        // Each begins where the one before it ends, and none lies beyond the end.
        assert!(told == 4 && places[0] == from);
        assert!((0..3).all(|at| places[at + 1] - places[at] == sizes[at]));
        assert!(end - places[3] == sizes[3]);
    }
}
