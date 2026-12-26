// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Authentication codes: only who knows the key can make that of a message, or tell whether one is right.

use std::fmt;
use std::hint::black_box;

use crate::{BLOCK, DIGEST, Sha512, sha512};

/// The authentication code of a message that comes in parts, under a key.
#[derive(Clone)]
pub struct HmacSha512 {
    /// The hash of the key, by one mask, and of the message.
    inner: Sha512,
    /// That of the key, by another mask, and then of what comes of the first.
    outer: Sha512,
}

impl fmt::Debug for HmacSha512 {
    /// Without the states, by which codes could be made as with the key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HmacSha512").finish_non_exhaustive()
    }
}

impl HmacSha512 {
    /// That of a message of which nothing has come yet, under a key of any length. One of fewer than 64 bytes makes codes
    /// weaker than they can be.
    #[must_use]
    pub fn new(key: &[u8]) -> Self {
        let mut block = [0; BLOCK];
        if key.len() > BLOCK {
            block[..DIGEST].copy_from_slice(&sha512(key));
        } else {
            block[..key.len()].copy_from_slice(key);
        }
        let masked = |mask: u8| {
            let mut hash = Sha512::new();
            hash.update(&block.map(|byte| byte ^ mask));
            hash
        };
        Self {
            inner: masked(0x36),
            outer: masked(0x5C),
        }
    }

    /// Takes the next part of the message in.
    pub fn update(&mut self, part: &[u8]) {
        self.inner.update(part);
    }

    /// The code of all that has come.
    #[must_use]
    pub fn finish(self) -> [u8; DIGEST] {
        let Self { inner, mut outer } = self;
        outer.update(&inner.finish());
        outer.finish()
    }

    /// Whether a code is that of all that has come. How long this takes does not tell where the two differ, from which one
    /// could find the right code byte by byte.
    #[must_use]
    pub fn verify(self, code: &[u8]) -> bool {
        let own = self.finish();
        let differ = own.iter().zip(code).fold(0, |all, (a, b)| black_box(all | (a ^ b)));
        code.len() == DIGEST && black_box(differ) == 0
    }
}
