// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Digests and codes against the examples of the standards and against OpenSSL (`scripts/hash_references.py`), whole and in
//! parts of any lengths.

use mutos_hash::{HmacSha512, Sha512, sha512};

fn hexadecimal(bytes: &[u8]) -> String {
    let digit = |four: u8| char::from_digit(four.into(), 16).expect("a digit");
    bytes
        .iter()
        .flat_map(|byte| [digit(byte >> 4), digit(byte & 15)])
        .collect()
}

/// SplitMix64, as the script has it.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The stream of which the messages and the keys are parts.
fn stream() -> Vec<u8> {
    let mut state = 20_261_225;
    (0..1 << 17).flat_map(|_| next(&mut state).to_le_bytes()).collect()
}

#[test]
fn the_examples_of_the_standard_come_out() {
    let million = vec![b'a'; 1_000_000];
    let longer = "abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu";
    for (message, digest) in [
        (
            "".as_bytes(),
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
             47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
        ),
        (
            b"abc",
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
        ),
        (
            longer.as_bytes(),
            "8e959b75dae313da8cf4f72814fc143f8f7779c6eb9f7fa17299aeadb6889018\
             501d289e4900f7e4331b99dec4b5433ac7d329eeb6dd26545e96e55b874be909",
        ),
        (
            &million,
            "e718483d0ce769644e2e42c7bc15b4638e1f98b13b2044285632a803afa973eb\
             de0ff244877ea60a4cb0432ce577c31beb009c5c2c49aa2e4eadb217ad8cc09b",
        ),
    ] {
        assert_eq!(hexadecimal(&sha512(message)), digest);
    }
}

#[test]
fn messages_of_every_length_come_out_as_openssl_has_them() {
    let stream = stream();
    let mut counts = [0, 0];
    let lines = include_str!("data/sha512.txt").lines();
    for line in lines.filter(|line| !line.starts_with('#')) {
        let words: Vec<&str> = line.split(' ').collect();
        let length = |at: usize| words[at].parse::<usize>().expect("a length");
        let expected = words[words.len() - 1];
        if words.len() == 2 {
            assert_eq!(hexadecimal(&sha512(&stream[..length(0)])), expected, "{line}");
        } else {
            let (key, rest) = stream.split_at(length(0));
            let message = &rest[..length(1)];
            let mut code = HmacSha512::new(key);
            code.update(message);
            let code = code.finish();
            assert_eq!(hexadecimal(&code), expected, "{line}");
        }
        counts[words.len() - 2] += 1;
    }
    assert_eq!(counts, [279, 60]);
}

#[test]
fn the_parts_in_which_a_message_comes_do_not_matter() {
    let stream = stream();
    let mut state = 1;
    let mut below = |limit: usize| usize::try_from(next(&mut state) % 1_000_003).expect("a small number") % limit;
    for _ in 0..2_000 {
        let message = &stream[..below(1_000)];
        let (mut hash, mut code) = (Sha512::new(), HmacSha512::new(b"key"));
        let mut rest = message;
        while !rest.is_empty() {
            let most = [1, 7, 130, 400][below(4)];
            let (part, later) = rest.split_at((1 + below(most)).min(rest.len()));
            hash.update(part);
            code.update(part);
            rest = later;
        }
        assert_eq!(hash.finish(), sha512(message));
        let mut whole = HmacSha512::new(b"key");
        whole.update(message);
        assert_eq!(code.finish(), whole.finish());
    }
}

#[test]
fn a_part_of_any_length_goes_in_wherever_a_block_stands() {
    let stream = stream();
    let whole: Vec<_> = (0..=128 + 258).map(|length| sha512(&stream[..length])).collect();
    for waiting in 0..=128 {
        let mut begun = Sha512::new();
        begun.update(&stream[..waiting]);
        for length in 0..=258 {
            let mut hash = begun.clone();
            hash.update(&stream[waiting..][..length]);
            assert_eq!(hash.finish(), whole[waiting + length], "{waiting} and {length}");
        }
    }
}

#[test]
fn only_the_right_code_is_right() {
    let mut code = HmacSha512::new(b"key");
    code.update(b"message");
    let right = code.clone().finish();
    assert!(code.clone().verify(&right));
    for at in 0..512 {
        let mut wrong = right;
        wrong[at / 8] ^= 1 << (at % 8);
        assert!(!code.clone().verify(&wrong), "bit {at}");
    }
    for part in [&right[..0], &right[..63], &[&right[..], &[0]].concat()] {
        assert!(!code.clone().verify(part), "{} bytes", part.len());
    }
    let mut other = HmacSha512::new(b"kez");
    other.update(b"message");
    assert!(!other.verify(&right));
    // What a program prints of it is not what codes could be made of.
    assert_eq!(format!("{code:?}"), "HmacSha512 { .. }");
}
