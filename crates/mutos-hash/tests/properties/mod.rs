// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the hash keeps, whatever message comes in whatever parts, for the tests, which draw bytes, and for the fuzz target,
//! which is given any: its digest is the one that comes of the words of FIPS 180-4, taken one by one, and the code that of
//! FIPS 198-1.

#![allow(dead_code, reason = "the fuzz target and each file of tests take what they need")]

use mutos_hash::{HmacSha512, Sha512, sha512};

/// The first 64 bits of the fractional part of a root of a number, the second or the third, by integers alone: of all
/// numbers x of 64 bits, the largest for which (whole + x/2⁶⁴)ⁿ is not above it.
fn root(of: u64, power: u32) -> u64 {
    let whole = (1..64_u64)
        .find(|whole| (whole + 1).pow(power) > of)
        .expect("the root of a small number");
    let mut fraction = 0;
    for bit in (0..64).rev() {
        let more = fraction | 1 << bit;
        if !is_above(whole, more, of, power) {
            fraction = more;
        }
    }
    fraction
}

/// Whether (whole + fraction/2⁶⁴)ⁿ is above a number, by the digits of long multiplication, each of 32 bits.
fn is_above(whole: u64, fraction: u64, of: u64, power: u32) -> bool {
    let digits = [fraction & 0xFFFF_FFFF, fraction >> 32, whole];
    let mut product = vec![1];
    for _ in 0..power {
        let mut next = vec![0_u64; product.len() + 4];
        for (at, digit) in digits.iter().enumerate() {
            let mut carry = 0;
            for (place, other) in product.iter().chain(&[0, 0]).enumerate() {
                let sum = next[at + place] + digit * other + carry;
                next[at + place] = sum & 0xFFFF_FFFF;
                carry = sum >> 32;
            }
        }
        product = next;
    }
    // Two digits for each factor stand behind the point.
    let point = 2 * usize::try_from(power).expect("a small number");
    let (behind, before) = product.split_at(point);
    let before = before.iter().rev().fold(0, |all, digit| all << 32 | digit);
    before > of || (before == of && behind.iter().any(|digit| *digit > 0))
}

/// SHA-512 as the standard tells it, and the constants from the primes.
pub struct Plain {
    start: [u64; 8],
    constants: Vec<u64>,
}

impl Plain {
    pub fn new() -> Self {
        let is_prime = |n: &u64| (2..*n).all(|d| !n.is_multiple_of(d));
        let primes: Vec<u64> = (2..).filter(is_prime).take(80).collect();
        Self {
            start: std::array::from_fn(|at| root(primes[at], 2)),
            constants: primes.iter().map(|prime| root(*prime, 3)).collect(),
        }
    }

    pub fn digest(&self, message: &[u8]) -> Vec<u8> {
        let mut padded = message.to_vec();
        padded.push(0x80);
        while padded.len() % 128 != 112 {
            padded.push(0);
        }
        let bits = 8 * u128::try_from(message.len()).expect("a length");
        padded.extend(bits.to_be_bytes());
        let mut hash = self.start;
        for block in padded.chunks(128) {
            let number = |bytes: &[u8]| bytes.iter().fold(0, |all, byte| all << 8 | u64::from(*byte));
            let mut words: Vec<u64> = block.chunks(8).map(number).collect();
            for t in 16..80 {
                let (x, y) = (words[t - 15], words[t - 2]);
                let small = x.rotate_right(1) ^ x.rotate_right(8) ^ x >> 7;
                let large = y.rotate_right(19) ^ y.rotate_right(61) ^ y >> 6;
                let sum = u128::from(large) + u128::from(words[t - 7]) + u128::from(small) + u128::from(words[t - 16]);
                words.push(low(sum));
            }
            let mut v = hash;
            for t in 0..80 {
                let choice = v[4] & v[5] ^ !v[4] & v[6];
                let majority = v[0] & v[1] ^ v[0] & v[2] ^ v[1] & v[2];
                let of_e = v[4].rotate_right(14) ^ v[4].rotate_right(18) ^ v[4].rotate_right(41);
                let of_a = v[0].rotate_right(28) ^ v[0].rotate_right(34) ^ v[0].rotate_right(39);
                let first = [v[7], of_e, choice, self.constants[t], words[t]]
                    .map(u128::from)
                    .iter()
                    .sum::<u128>();
                let second = u128::from(of_a) + u128::from(majority);
                v.rotate_right(1);
                v[4] = low(u128::from(v[4]) + first);
                v[0] = low(first + second);
            }
            for (hash, word) in hash.iter_mut().zip(v) {
                *hash = low(u128::from(*hash) + u128::from(word));
            }
        }
        hash.iter().flat_map(|word| word.to_be_bytes()).collect()
    }

    pub fn code(&self, key: &[u8], message: &[u8]) -> Vec<u8> {
        let mut block = if key.len() > 128 {
            self.digest(key)
        } else {
            key.to_vec()
        };
        block.resize(128, 0);
        let masked = |mask: u8| block.iter().map(|byte| byte ^ mask).collect::<Vec<u8>>();
        let inner = self.digest(&[&masked(0x36), message].concat());
        self.digest(&[masked(0x5C), inner].concat())
    }
}

/// A sum modulo 2⁶⁴.
fn low(sum: u128) -> u64 {
    u64::try_from(sum & u128::from(u64::MAX)).expect("64 bits")
}

/// The property that the fuzz target holds: the first two bytes tell how long the key is and how the message comes in parts.
pub fn hash(plain: &Plain, bytes: &[u8]) {
    let (head, rest) = bytes.split_at(bytes.len().min(2));
    let [first, second] = [0, 1].map(|at| head.get(at).copied().map_or(0, usize::from));
    let (key, message) = rest.split_at(rest.len().min(first));
    let (digest, code) = (plain.digest(message), plain.code(key, message));
    assert_eq!(digest, sha512(message));
    let (mut hash, mut authentic) = (Sha512::new(), HmacSha512::new(key));
    // Parts whose lengths rise, from an empty one on, by a step that is told.
    let (mut rest, mut length) = (message, 0);
    while !rest.is_empty() {
        let (part, later) = rest.split_at(rest.len().min(length));
        hash.update(part);
        authentic.update(part);
        rest = later;
        length += 1 + second;
    }
    assert_eq!(digest, hash.finish());
    assert!(authentic.clone().verify(&code));
    assert_eq!(code, authentic.finish());
}
