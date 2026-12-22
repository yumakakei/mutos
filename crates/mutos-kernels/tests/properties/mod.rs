// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt). It follows Keptone's properties of its
// parsers, by the same author.

//! What the kernels make of any bytes, held to what they promise: a property of an input of any
//! bytes for each kernel, which panics where the kernel breaks its promise. The tests of
//! mutos-kernels check them on inputs made at random, and the fuzz targets of fuzz/libfuzzer, which
//! take this file by its path, on what libFuzzer makes up: the two check the same.

#![allow(dead_code, reason = "each fuzz target takes the property of its own kernel")]

pub mod exact;
pub mod filter;
pub mod reference;
pub mod resample;

use mutos_kernels::fft::{Complex, ComplexFft, PlanError, RealFft};
use mutos_kernels::level::Level;
use mutos_kernels::sum;

use exact::Exact;
use reference::Wide;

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

/// The bytes from which [`fft`] reads its choice and the `numbers`.
#[must_use]
pub fn fft_input(choice: u8, numbers: &[f64]) -> Vec<u8> {
    let mut bytes = vec![choice];
    for number in numbers {
        bytes.extend_from_slice(&number.to_le_bytes());
    }
    bytes
}

/// The FFT's plans (`mutos_kernels::fft`) on the numbers that any bytes give, held to what they
/// promise.
///
/// The first byte chooses the transform: bit 0 the real transform, bit 1 the inverse, and bit 2 an
/// odd length for the real inverse. Every eight bytes after it are a binary64 of any bits. The
/// complex transforms take the numbers in pairs, the real part first; the real forward transform
/// takes them as they are; and the real inverse takes them in pairs as its bins, whose number b
/// makes a length of 2(b − 1), or of 2b − 1 for an odd one. A plan of length 0 is refused. Then:
///
/// - the transform taken twice, the second time with a scratch buffer that starts elsewhere, gives the
///   same numbers ([`same`]), whatever the buffers held before;
/// - where the numbers are finite and below 2⁴⁰⁰ in size, the transform lies within its bound of the
///   reference in double-double ([`reference`]), raised by 2⁻²⁰ of itself for the roundings of the
///   measure.
pub fn fft(bytes: &[u8]) {
    let Some((&choice, rest)) = bytes.split_first() else {
        return;
    };
    let numbers: Vec<f64> = rest
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| f64::from_le_bytes(*chunk))
        .collect();
    let pairs: Vec<Complex> = numbers
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| Complex::new(pair[0], pair[1]))
        .collect();
    let tame = numbers.iter().all(|x| x.is_finite() && x.abs() < 2.0f64.powi(400));
    let (real, inverse, odd) = (choice & 1 != 0, choice & 2 != 0, choice & 4 != 0);
    match (real, inverse) {
        (false, _) => complex_fft(&pairs, inverse, tame),
        (true, false) => real_forward(&numbers, tame),
        (true, true) => {
            let length = match pairs.len() {
                0 => 0,
                bins if odd => 2 * bins - 1,
                bins => 2 * (bins - 1),
            };
            real_inverse(&pairs, length, tame);
        }
    }
}

/// The complex transform of `data`, forward or inverse, held to its promises.
fn complex_fft(data: &[Complex], inverse: bool, tame: bool) {
    let mut plan = match ComplexFft::new(data.len()) {
        Ok(plan) => plan,
        Err(PlanError::ZeroLength) if data.is_empty() => return,
        Err(error) => panic!("a plan of length {} refused: {error}", data.len()),
    };
    let mut runs = Vec::new();
    for level in Level::available() {
        plan = plan.at(level);
        for start in [0, 1] {
            let mut scratch = vec![f64::NAN; start + plan.scratch_length()];
            let [mut re, mut im] = parts(data);
            if inverse {
                plan.inverse(&mut re, &mut im, &mut scratch[start..]);
            } else {
                plan.forward(&mut re, &mut im, &mut scratch[start..]);
            }
            runs.push(numbers(&re, &im));
            assert!(
                alike(&runs[0], &runs[runs.len() - 1]),
                "a transform of length {} taken again, by {}, gives other numbers",
                data.len(),
                level.name()
            );
        }
    }
    if tame {
        let expected = reference::transform(data, inverse);
        let bound = plan.error_bound();
        within(&runs[0], &expected, bound.scale * norm(data) + bound.floor, data.len());
    }
}

/// The real forward transform of `data`, held to its promises.
fn real_forward(data: &[f64], tame: bool) {
    let mut plan = match RealFft::new(data.len()) {
        Ok(plan) => plan,
        Err(PlanError::ZeroLength) if data.is_empty() => return,
        Err(error) => panic!("a plan of length {} refused: {error}", data.len()),
    };
    let mut runs = Vec::new();
    for level in Level::available() {
        plan = plan.at(level);
        for start in [0, 1] {
            let mut scratch = vec![f64::NAN; start + plan.scratch_length()];
            let [mut re, mut im] = [vec![f64::NAN; plan.bins()], vec![f64::NAN; plan.bins()]];
            plan.forward(data, &mut re, &mut im, &mut scratch[start..]);
            runs.push(numbers(&re, &im));
            assert!(
                alike(&runs[0], &runs[runs.len() - 1]),
                "a real transform of length {} taken again, by {}, gives other numbers",
                data.len(),
                level.name()
            );
        }
    }
    if tame {
        let complex: Vec<Complex> = data.iter().map(|&x| Complex::new(x, 0.0)).collect();
        let expected = reference::transform(&complex, false);
        let bound = plan.error_bound();
        within(
            &runs[0],
            &expected[..plan.bins()],
            bound.scale * norm(&complex) + bound.floor,
            data.len(),
        );
    }
}

/// The real inverse transform of the bins `bins` to `length` numbers, held to its promises.
fn real_inverse(bins: &[Complex], length: usize, tame: bool) {
    let mut plan = match RealFft::new(length) {
        Ok(plan) => plan,
        Err(PlanError::ZeroLength) if length == 0 => return,
        Err(error) => panic!("a plan of length {length} refused: {error}"),
    };
    let [re, im] = parts(bins);
    let mut runs: Vec<Vec<f64>> = Vec::new();
    for level in Level::available() {
        plan = plan.at(level);
        for start in [0, 1] {
            let mut scratch = vec![f64::NAN; start + plan.scratch_length()];
            let mut output = vec![f64::NAN; length];
            plan.inverse(&re, &im, &mut output, &mut scratch[start..]);
            runs.push(output);
            assert!(
                runs[0].iter().zip(&runs[runs.len() - 1]).all(|(&a, &b)| same(a, b)),
                "a real inverse transform of length {length} taken again, by {}, gives other numbers",
                level.name()
            );
        }
    }
    if tame {
        // The spectrum that the bins stand for, the imaginary parts of bin 0 and of bin n/2 left out.
        let mut taken = bins.to_vec();
        taken[0].im = 0.0;
        if length.is_multiple_of(2) {
            taken[length / 2].im = 0.0;
        }
        let mut spectrum = vec![Complex::ZERO; length];
        for (k, &bin) in taken.iter().enumerate() {
            spectrum[k] = bin;
            if k > 0 && k < length - k {
                spectrum[length - k] = Complex::new(bin.re, -bin.im);
            }
        }
        let expected: Vec<Wide> = reference::transform(&spectrum, true)
            .into_iter()
            .map(|value| Wide {
                re: value.re,
                im: mutos_kernels::dd::DoubleDouble::from_f64(0.0),
            })
            .collect();
        let computed: Vec<Complex> = runs[0].iter().map(|&x| Complex::new(x, 0.0)).collect();
        let bound = plan.inverse_error_bound();
        within(&computed, &expected, bound.scale * norm(&taken) + bound.floor, length);
    }
}

/// Whether these are the same numbers, bit for bit but for what is not a number.
#[must_use]
pub fn alike(a: &[Complex], b: &[Complex]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a.re, b.re) && same(a.im, b.im))
}

/// Panics unless `computed` lies within `bound` of `expected`, raised by 2⁻²⁰ of itself.
fn within(computed: &[Complex], expected: &[Wide], bound: f64, length: usize) {
    let error = reference::distance(computed, expected);
    let allowed = bound * (1.0 + 2.0f64.powi(-20));
    assert!(
        error <= allowed,
        "a transform of length {length}: an error of {error:e}, beyond its bound {allowed:e}"
    );
}

/// The real and the imaginary parts of complex numbers, as the transforms take them.
#[must_use]
pub fn parts(x: &[Complex]) -> [Vec<f64>; 2] {
    [x.iter().map(|z| z.re).collect(), x.iter().map(|z| z.im).collect()]
}

/// The complex numbers of these parts.
#[must_use]
pub fn numbers(re: &[f64], im: &[f64]) -> Vec<Complex> {
    re.iter().zip(im).map(|(&re, &im)| Complex::new(re, im)).collect()
}

/// The 2-norm of complex numbers, scaled by the largest part so that no square underflows or
/// overflows.
#[must_use]
pub fn norm(x: &[Complex]) -> f64 {
    let largest = x.iter().map(|z| z.re.abs().max(z.im.abs())).fold(0.0, f64::max);
    if largest == 0.0 || !largest.is_finite() {
        return largest;
    }
    let sum: f64 = x
        .iter()
        .map(|z| {
            let (re, im) = (z.re / largest, z.im / largest);
            re * re + im * im
        })
        .sum();
    largest * sum.sqrt()
}
