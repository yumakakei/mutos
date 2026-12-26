// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The one hash of MUTOS, SHA-512 (docs/DESIGN.md §11.5), and authentication codes made with it, HMAC-SHA-512 (§11.8), as
//! FIPS 180-4 and FIPS 198-1 define them. Media, the states of plugins and the files of a project are named by it or checked
//! with it, and anyone can compute the same with `sha512sum`.
#![forbid(unsafe_code)]

mod compress;
mod hmac;
#[cfg(kani)]
mod proofs;

pub use hmac::HmacSha512;

/// The bytes of a digest.
pub const DIGEST: usize = 64;

/// The bytes of a block, by which a message is taken in.
const BLOCK: usize = 128;

/// The digest of a message.
#[must_use]
pub fn sha512(message: &[u8]) -> [u8; DIGEST] {
    let mut hash = Sha512::new();
    hash.update(message);
    hash.finish()
}

/// The digest of a message that comes in parts.
#[derive(Clone, Debug)]
pub struct Sha512 {
    state: [u64; 8],
    /// The last bytes that came, which do not fill a block yet, and what was there before.
    rest: [u8; BLOCK],
    /// How many bytes have come.
    length: u128,
}

impl Default for Sha512 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha512 {
    /// That of a message of which nothing has come yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: compress::START,
            rest: [0; BLOCK],
            length: 0,
        }
    }

    /// How many bytes of `rest` count.
    fn waiting(&self) -> usize {
        usize::try_from(self.length % 128).unwrap_or(0)
    }

    /// Takes the next part of the message in.
    pub fn update(&mut self, mut part: &[u8]) {
        let waiting = self.waiting();
        // No message of 2¹²⁸ bytes will ever come.
        self.length = self.length.wrapping_add(u128::try_from(part.len()).unwrap_or(0));
        if waiting > 0 {
            let (now, later) = part.split_at(part.len().min(BLOCK - waiting));
            self.rest[waiting..][..now.len()].copy_from_slice(now);
            if waiting + now.len() < BLOCK {
                return;
            }
            compress::blocks(&mut self.state, &[self.rest]);
            part = later;
        }
        let (blocks, rest) = part.as_chunks();
        compress::blocks(&mut self.state, blocks);
        self.rest[..rest.len()].copy_from_slice(rest);
    }

    /// The digest of all that has come.
    #[must_use]
    pub fn finish(mut self) -> [u8; DIGEST] {
        /// Where the length of the message stands in the last block.
        const LENGTH: usize = BLOCK - 16;
        let bits = self.length.wrapping_mul(8);
        let waiting = self.waiting();
        // A bit of 1 follows the message, then zeros up to the length.
        self.rest[waiting] = 0x80;
        self.rest[waiting + 1..].fill(0);
        if waiting >= LENGTH {
            compress::blocks(&mut self.state, &[self.rest]);
            self.rest.fill(0);
        }
        self.rest[LENGTH..].copy_from_slice(&bits.to_be_bytes());
        compress::blocks(&mut self.state, &[self.rest]);
        let mut digest = [0; DIGEST];
        let (words, _) = digest.as_chunks_mut();
        for (word, state) in words.iter_mut().zip(self.state) {
            *word = state.to_be_bytes();
        }
        digest
    }
}
