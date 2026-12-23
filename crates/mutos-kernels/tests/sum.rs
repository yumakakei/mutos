// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The sum by a binary tree (`mutos_kernels::sum`, docs/ALGORITHMS.md §2.7): its shape, and its error against exact sums,
//! through the property that the fuzz target checks as well (`properties::sum`), on special numbers, on numbers of every
//! size, on many inputs, on long ones, and on one input far greater than the others; that it allocates nothing; and the
//! property on inputs made at random and on the inputs that once made the fuzzing fail (fuzz/regressions/sum/).

mod common;
mod properties;

use std::path::Path;

use common::Random;
use mutos_kernels::sum::{depth, left_size, tree_sum};
use properties::errors::U;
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
fn special_numbers_are_within_the_bound_or_not_finite() {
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
    for (j, &computed) in output.iter().enumerate() {
        let magnitude = Exact::of(inputs.iter().map(|input| input[j].abs())).approximate();
        let mut error = Exact::of(inputs.iter().map(|input| input[j]));
        error.add(-computed);
        let error = error.approximate().abs();
        let bound = d * U / (1.0 - d * U) * magnitude * (1.0 + 8.0 * U);
        assert!(error <= bound, "element {j}: an error of {error:e}, beyond {bound:e}");
    }
}

#[test]
fn long_inputs_err_as_independent_roundings_do() {
    // Noise, in one call and in many, whose sums err by what the roundings of the tree's nodes add up to: each of the d levels
    // rounds sums that together are of the size of the whole, by some 0.39u of it in the root mean square.
    let mut random = Random::new(4);
    let length = 1 << 14;
    for n in [2, 3, 7, 16, 33, 100] {
        let inputs: Vec<Vec<f64>> = (0..n).map(|_| (0..length).map(|_| random.signed()).collect()).collect();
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
        for (made, how) in [(&whole, "in one call"), (&parted, "divided")] {
            let (mut errors, mut sums) = (0.0, 0.0);
            for (j, &computed) in made.iter().enumerate() {
                let mut error = Exact::of(inputs.iter().map(|input| input[j]));
                sums += error.approximate() * error.approximate();
                error.add(-computed);
                errors += error.approximate() * error.approximate();
            }
            let over = (errors / sums).sqrt() / (U * f64::from(depth(n)).sqrt());
            assert!(over <= 0.5, "{n} inputs {how}: {over} times u√d of the sums' size");
        }
    }
}

#[test]
fn no_input_goes_through_more_roundings_than_the_depth() {
    // An input of 1 beside others of up to a unit of its last place, all of them multiples of 2⁻⁷²: every addition that the 1
    // goes through rounds a sum a little above 1, and errs by any amount up to u alike. After D additions the error's root mean
    // square is u√(D/3), whatever the order, so that it tells D, which is at most the depth. One addition more than the depth
    // makes it 1.06 times as large at the depth of 8, and the noise of so many sums some 0.5 %.
    let mut random = Random::new(5);
    let length = 1 << 14;
    let unit = 2.0_f64.powi(-72);
    let ones = vec![1.0; length];
    for n in [2, 3, 5, 8, 9, 17, 33, 100, 129] {
        let mut small = || f64::from(u32::try_from(random.below(1 << 20)).expect("20 bits")) * unit;
        let others: Vec<Vec<f64>> = (0..n).map(|_| (0..length).map(|_| small()).collect()).collect();
        // Exact, as all sums of the others are, and those of the errors: multiples of the unit below 2⁵³ of it.
        let sums: Vec<f64> = (0..length).map(|j| others.iter().map(|other| other[j]).sum()).collect();
        for great in 0..n {
            let inputs: Vec<&[f64]> = (0..n)
                .map(|i| if i == great { &ones[..] } else { &others[i][..] })
                .collect();
            let mut output = vec![0.0; length];
            tree_sum(&inputs, &mut output);
            let squares: f64 = output
                .iter()
                .zip(sums.iter().zip(&others[great]))
                .map(|(&computed, (&all, &own))| {
                    let error = ((computed - 1.0) - (all - own)) / U;
                    error * error
                })
                .sum();
            let count = f64::from(u32::try_from(length).expect("a count"));
            let additions = 3.0 * squares / count;
            let over = (additions / f64::from(depth(n))).sqrt();
            assert!(
                over <= 1.03,
                "input {great} of {n} errs as after {additions} additions, beyond {}",
                depth(n)
            );
        }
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
