// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The sum by a binary tree of fixed shape (`mutos_kernels::sum`, docs/ALGORITHMS.md §2.7): its
//! shape and its error, through the property that the fuzz target checks as well
//! (`properties::sum`), on special numbers, on numbers of every size, on many inputs and on long
//! ones; that it allocates nothing; and the property on inputs made at random and on the inputs
//! that once made the fuzzing fail (fuzz/regressions/sum/).

mod common;
mod properties;

use std::path::Path;

use common::Random;
use mutos_kernels::sum::{depth, left_size, tree_sum};
use properties::exact::Exact;

/// The numbers that a sum's rounding treats apart: the zeros of both signs, the infinities, NaNs
/// of both signs and of other payloads, the least and greatest subnormal numbers, the least normal
/// one, the greatest finite one, and ordinary ones.
const SPECIAL: [f64; 16] = [
    0.0,
    -0.0,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NAN,
    -f64::NAN,
    f64::from_bits(0x7FF0_0000_0000_0001),
    f64::from_bits(0xFFF8_0000_DEAD_BEEF),
    f64::from_bits(1),
    f64::from_bits(0x000F_FFFF_FFFF_FFFF),
    f64::MIN_POSITIVE,
    f64::MAX,
    -f64::MAX,
    1.0,
    -1.0,
    0.1,
];

#[test]
fn the_left_subtree_takes_the_first_half_rounded_up() {
    assert_eq!(left_size(0), 0);
    assert_eq!(left_size(1), 0);
    for n in 2..100_000 {
        assert_eq!(left_size(n), n.div_ceil(2), "{n} inputs");
        assert!(left_size(n) >= n - left_size(n), "{n} inputs");
    }
    assert_eq!(left_size(usize::MAX), usize::MAX / 2 + 1);
}

#[test]
fn the_depth_is_that_of_the_tree() {
    for n in 0..100_000 {
        let deeper = if n < 2 {
            0
        } else {
            1 + depth(left_size(n)).max(depth(n - left_size(n)))
        };
        assert_eq!(depth(n), deeper, "{n} inputs");
    }
    assert_eq!(depth(1 << 40), 40);
    assert_eq!(depth((1 << 40) + 1), 41);
    assert_eq!(depth(usize::MAX), usize::BITS);
}

#[test]
fn special_numbers_sum_as_the_tree_sums_them() {
    let mut random = Random::new(1);
    for n in 0..=40u16 {
        for _ in 0..20 {
            let numbers: Vec<f64> = (0..usize::from(n) * 8)
                .map(|_| SPECIAL[random.below(SPECIAL.len())])
                .collect();
            properties::sum(&properties::sum_input(n, &numbers));
        }
    }
}

#[test]
fn numbers_of_every_size_are_within_the_bound() {
    let mut random = Random::new(2);
    for n in (1..=130u16).chain([255, 256, 257, 1000, 4095, 4096, 4097]) {
        let length = 9;
        let count = usize::from(n) * length;
        let kinds: [&mut dyn FnMut(&mut Random) -> f64; 4] = [
            &mut |random| random.signed(),
            &mut |random| random.wide(-60, 60),
            &mut |random| random.wide(-1022, -900),
            &mut |random| random.wide(900, 1000),
        ];
        for draw in kinds {
            let numbers: Vec<f64> = (0..count).map(|_| draw(&mut random)).collect();
            properties::sum(&properties::sum_input(n, &numbers));
        }
        // Pairs that cancel but for a little, whose sum the bound measures against the sum of the
        // magnitudes, far above it.
        let numbers: Vec<f64> = (0..count)
            .map(|k| {
                let x = random.wide(-20, 20);
                if k % 2 == 0 {
                    x
                } else {
                    -x * (1.0 + random.signed() * 1e-12)
                }
            })
            .collect();
        properties::sum(&properties::sum_input(n, &numbers));
    }
}

#[test]
fn many_inputs_are_within_the_bound() {
    let mut random = Random::new(3);
    let n = 50_000;
    let numbers: Vec<f64> = (0..n * 2).map(|_| random.wide(-30, 30)).collect();
    let inputs: Vec<&[f64]> = numbers.as_chunks::<2>().0.iter().map(<[f64; 2]>::as_slice).collect();
    let mut output = [0.0; 2];
    tree_sum(&inputs, &mut output);
    let d = f64::from(depth(n));
    let u = f64::EPSILON / 2.0;
    for (j, &computed) in output.iter().enumerate() {
        let magnitude = Exact::of(inputs.iter().map(|input| input[j].abs())).approximate();
        let mut error = Exact::of(inputs.iter().map(|input| input[j]));
        error.add(-computed);
        let error = error.approximate().abs();
        let bound = d * u / (1.0 - d * u) * magnitude * (1.0 + 8.0 * u);
        assert!(error <= bound, "element {j}: an error of {error:e}, beyond {bound:e}");
    }
}

#[test]
fn long_inputs_give_the_same_bits_however_they_are_divided() {
    let mut random = Random::new(4);
    let length = 1 << 16;
    // Numbers of every size between 2⁻³⁰ and 2³¹, whose sums round at almost every addition, so
    // that a tree of another shape gives other bits.
    let inputs: Vec<Vec<f64>> = (0..7)
        .map(|_| (0..length).map(|_| random.wide(-30, 30)).collect())
        .collect();
    let inputs: Vec<&[f64]> = inputs.iter().map(Vec::as_slice).collect();
    let mut whole = vec![0.0; length];
    tree_sum(&inputs, &mut whole);
    let mut parted = vec![0.0; length];
    let mut start = 0;
    while start < length {
        let end = (start + 1 + random.below(300)).min(length);
        let parts: Vec<&[f64]> = inputs.iter().map(|input| &input[start..end]).collect();
        tree_sum(&parts, &mut parted[start..end]);
        start = end;
    }
    assert!(whole.iter().zip(&parted).all(|(a, b)| a.to_bits() == b.to_bits()));
    for j in (0..length).step_by(997) {
        let column: Vec<f64> = inputs.iter().map(|input| input[j]).collect();
        let expected = ((column[0] + column[1]) + (column[2] + column[3])) + ((column[4] + column[5]) + column[6]);
        assert_eq!(whole[j].to_bits(), expected.to_bits(), "element {j}");
    }
}

#[test]
fn it_allocates_nothing() {
    let mut random = Random::new(5);
    for n in [0, 1, 2, 3, 100, 1000] {
        let numbers: Vec<f64> = (0..n * 300).map(|_| random.signed()).collect();
        let inputs: Vec<&[f64]> = if n == 0 {
            Vec::new()
        } else {
            numbers
                .as_chunks::<300>()
                .0
                .iter()
                .map(<[f64; 300]>::as_slice)
                .collect()
        };
        let mut output = vec![0.0; 300];
        let before = common::allocations();
        tree_sum(&inputs, &mut output);
        assert_eq!(common::allocations(), before, "{n} inputs");
    }
}

#[test]
#[should_panic(expected = "every input holds at least as many elements as the output")]
fn an_input_shorter_than_the_output_is_refused() {
    let short = [1.0];
    let long = [1.0, 2.0];
    tree_sum(&[&long, &short], &mut [0.0; 2]);
}

#[test]
fn the_property_holds_on_bytes_at_random() {
    let mut random = Random::new(6);
    for _ in 0..3000 {
        let length = random.below(2048);
        let mut bytes: Vec<u8> = (0..length).map(|_| random.next_u64().to_le_bytes()[0]).collect();
        if bytes.len() >= 2 {
            // Mostly a few inputs, as a mixer has, and now and then any number.
            let n = if random.below(4) == 0 {
                random.below(65_536)
            } else {
                random.below(70)
            };
            bytes[..2].copy_from_slice(&u16::try_from(n).expect("a count of inputs").to_le_bytes());
        }
        properties::sum(&bytes);
    }
}

#[test]
fn the_inputs_that_once_failed_hold_the_property() {
    for input in regressions("sum") {
        properties::sum(&input);
    }
}

/// The inputs kept in fuzz/regressions/<target>/, none where there are none.
fn regressions(target: &str) -> Vec<Vec<u8>> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fuzz/regressions")
        .join(target);
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Vec::new();
    };
    entries
        .map(|entry| std::fs::read(entry.expect("a directory entry").path()).expect("a regression input"))
        .collect()
}
