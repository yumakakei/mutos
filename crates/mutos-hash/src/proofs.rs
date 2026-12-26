// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What Kani proves of the hash (ci/kani.sh, docs/DESIGN.md §13.4): however many bytes have come, finishing neither
//! overflows nor goes beyond a block. What the blocks do to the state is left out. That any part goes in, the tests show by
//! trying every place in a block with every length of a part up to two of them.

use crate::{BLOCK, Sha512};

fn taken(_: &mut [u64; 8], _: &[[u8; BLOCK]]) {}

#[kani::proof]
#[kani::stub(crate::compress::blocks, taken)]
#[kani::unwind(9)]
fn any_hash_comes_to_an_end() {
    let hash = Sha512 {
        state: [0; 8],
        rest: [0; BLOCK],
        length: kani::any(),
    };
    assert!(hash.finish().len() == 64);
}
