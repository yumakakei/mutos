// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt). It follows Keptone's properties of its
// parsers, by the same author, under the same license.

//! What the kernels make of any bytes, held to what they promise: a property of an input of any
//! bytes for each kernel, which panics where the kernel breaks its promise. The tests of
//! mutos-kernels check them on inputs made at random, and the fuzz targets of fuzz/libfuzzer, which
//! take this file by its path, on what libFuzzer makes up: the two check the same.

#![allow(dead_code, reason = "each fuzz target takes the property of its own kernel")]

pub mod exact;

use mutos_kernels::sum;

use exact::Exact;

/// The unit of rounding of binary64, u = 2⁻⁵³.
const U: f64 = f64::EPSILON / 2.0;

/// The bytes from which [`sum`] reads n inputs and the `numbers`: n in the first two bytes,
/// little-endian, and each number in eight more.
#[must_use]
pub fn sum_input(n: u16, numbers: &[f64]) -> Vec<u8> {
    let mut bytes = n.to_le_bytes().to_vec();
    for number in numbers {
        bytes.extend_from_slice(&number.to_le_bytes());
    }
    bytes
}

/// The sum by the tree of fixed shape (`mutos_kernels::sum`) of the inputs that any bytes give,
/// held to what it promises.
///
/// The first two bytes, little-endian, are the number of inputs n, and every eight bytes after
/// them a binary64 number of any bits: NaN, the infinities, the zeros and the subnormal numbers
/// among them. With n inputs, each takes ⌊m/n⌋ of the m numbers, the first input the first of them,
/// the second the next, and so on; with none, the sum is m long all the same. Then:
///
/// - every element of the sum is the sum that the tree gives with the first ⌈k/2⌉ of any k ≥ 2
///   inputs on the left, built here apart from the kernel, and +0 for no input: the same bits, or
///   NaN where that is NaN ([`same`]);
/// - where the inputs of an element are finite and the sum of their magnitudes is at most a quarter
///   of the largest binary64, so that no partial sum overflows, the element is within
///   γ(d)·Σ|xᵢ| of the exact sum, d = ⌈log₂ n⌉ and γ(d) = du/(1 − du), raised by 8u of itself and
///   by d times the least subnormal for the bound's own roundings;
/// - the sum taken in two calls, divided at an element that the input chooses, is the same numbers
///   ([`same`]).
pub fn sum(bytes: &[u8]) {
    let (head, rest) = bytes.split_at(bytes.len().min(2));
    let mut n_bytes = [0; 2];
    n_bytes[..head.len()].copy_from_slice(head);
    let n = usize::from(u16::from_le_bytes(n_bytes));
    let numbers: Vec<f64> = rest
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| f64::from_le_bytes(*chunk))
        .collect();
    let length = numbers.len() / n.max(1);
    let inputs: Vec<&[f64]> = (0..n).map(|i| &numbers[i * length..(i + 1) * length]).collect();

    let mut output = vec![f64::from_bits(0x7FF4_0000_0000_0001); length];
    sum::tree_sum(&inputs, &mut output);

    let mut depth = 0u32;
    while (1usize << depth) < n {
        depth += 1;
    }
    assert_eq!(sum::depth(n), depth, "the depth of the tree over {n} inputs");
    let gamma = f64::from(depth) * U / (1.0 - f64::from(depth) * U);
    let mut column = Vec::with_capacity(n);
    for (j, &computed) in output.iter().enumerate() {
        column.clear();
        column.extend(inputs.iter().map(|input| input[j]));
        let expected = tree(&column);
        assert!(
            same(computed, expected),
            "element {j} of {n} inputs: {computed:e} where the tree gives {expected:e}"
        );

        let magnitude = Exact::of(column.iter().map(|x| x.abs())).approximate();
        if column.iter().all(|x| x.is_finite()) && magnitude <= f64::MAX / 4.0 {
            let mut error = Exact::of(column.iter().copied());
            error.add(-computed);
            let error = error.approximate().abs();
            let bound = gamma * magnitude * (1.0 + 8.0 * U) + f64::from(depth) * f64::from_bits(1);
            assert!(
                error <= bound,
                "element {j} of {n} inputs: an error of {error:e}, beyond the bound {bound:e}"
            );
        }
    }

    if length > 0 {
        let at = usize::from(rest.first().copied().unwrap_or(0)) % (length + 1);
        let mut first = vec![0.0; at];
        let mut second = vec![0.0; length - at];
        let heads: Vec<&[f64]> = inputs.iter().map(|input| &input[..at]).collect();
        let tails: Vec<&[f64]> = inputs.iter().map(|input| &input[at..]).collect();
        sum::tree_sum(&heads, &mut first);
        sum::tree_sum(&tails, &mut second);
        for (j, (whole, parted)) in output.iter().zip(first.iter().chain(second.iter())).enumerate() {
            assert!(
                same(*whole, *parted),
                "element {j} of {n} inputs, divided at {at}: {whole:e} and {parted:e}"
            );
        }
    }
}

/// Whether `a` and `b` are the same number: the same bits, or both NaN. Rust leaves the sign and
/// the payload of a NaN that an operation makes unspecified (RFC 3514), and a compiler may take the
/// operands of an addition in either order, so that the promises of the kernels hold of a NaN that
/// it is NaN, and of every other number that it is the same bits.
#[must_use]
pub fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// The tree's sum of `column`, built apart from the kernel: the first ⌈k/2⌉ of k ≥ 2 numbers summed
/// on the left, the rest on the right, the left's sum plus the right's.
fn tree(column: &[f64]) -> f64 {
    match column {
        [] => 0.0,
        [only] => *only,
        _ => {
            let (left, right) = column.split_at(column.len().div_ceil(2));
            tree(left) + tree(right)
        }
    }
}
