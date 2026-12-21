// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! The sum of blocks by a binary tree of fixed shape (docs/ALGORITHMS.md §2.7, docs/DESIGN.md
//! §6.2).
//!
//! A mixer sums its inputs element by element by a binary tree whose shape the number of inputs
//! alone decides, not in the order in which the threads that compute them finish. Each node of the
//! tree is one addition, of its left subtree's sum and its right subtree's in that order, so that
//! the sum is the same number however the nodes are scheduled: the engine makes each node a step
//! that any thread can take once its two children are done, and [`tree_sum`] takes them all in
//! turn.
//!
//! The tree over n ≥ 2 inputs, in their order, sums the first ⌈n/2⌉ of them ([`left_size`]) in its
//! left subtree and the rest in its right, each subtree shaped by the same rule. Its depth is
//! ⌈log₂ n⌉ ([`depth`]), the most additions through which an input passes, so that the computed
//! sum is within γ(d)·Σ|xᵢ| of the exact one, d the depth, γ(d) = du/(1 − du) and u = 2⁻⁵³
//! (Higham, *Accuracy and Stability of Numerical Algorithms*, 2nd ed., §4.2), where a sequential
//! sum would be within γ(n − 1)·Σ|xᵢ|. An addition whose result is subnormal is exact, so the bound
//! needs no term for underflow; it holds wherever no partial sum overflows.

/// How many elements of each input one pass of [`tree_sum`] takes through the tree: each level of
/// the tree that a pass is in holds this many partial sums on the stack. It changes no result, as
/// every element is summed apart from the others.
const PASS: usize = 64;

/// A pass's partial sums on the stack, at a cache line's start: a processor's wide loads and
/// stores then never straddle two lines, whatever the stack's place, which changes from one run of a
/// program to the next.
#[repr(align(64))]
struct Aligned([f64; PASS]);

/// The number of the first inputs that the left subtree of the tree over `n` inputs sums: ⌈n/2⌉ for
/// `n` of 2 or more, and 0 for none and for one input, which no addition sums.
#[must_use]
pub const fn left_size(n: usize) -> usize {
    if n < 2 { 0 } else { n / 2 + n % 2 }
}

/// The depth of the tree over `n` inputs, ⌈log₂ n⌉: the most additions through which one input
/// passes, 0 for none and for one input.
#[must_use]
pub const fn depth(n: usize) -> u32 {
    if n < 2 { 0 } else { (n - 1).bit_width() }
}

/// Sums `inputs` element by element into `output` by the tree over their number: `output[j]` is the
/// tree's sum of `inputs[i][j]` over every i, the first ⌈n/2⌉ inputs summed in the left subtree and
/// the rest in the right. With no input, `output` is +0 throughout; with one, a copy of it.
///
/// It allocates nothing, and the result does not depend on how `output` is divided between calls,
/// as each element is summed apart from the others.
///
/// # Panics
///
/// If an input is shorter than `output`.
pub fn tree_sum(inputs: &[&[f64]], output: &mut [f64]) {
    let length = output.len();
    assert!(
        inputs.iter().all(|input| input.len() >= length),
        "every input holds at least as many elements as the output"
    );
    for (start, part) in (0..).step_by(PASS).zip(output.chunks_mut(PASS)) {
        node(inputs, start, part);
    }
}

/// The tree's sum of `inputs[i][start..start + out.len()]` over every i, into `out`, which is at
/// most [`PASS`] elements long.
fn node(inputs: &[&[f64]], start: usize, out: &mut [f64]) {
    let end = start + out.len();
    match inputs {
        [] => out.fill(0.0),
        [only] => out.copy_from_slice(&only[start..end]),
        [left, right] => {
            for ((sum, left), right) in out.iter_mut().zip(&left[start..end]).zip(&right[start..end]) {
                *sum = *left + *right;
            }
        }
        _ => {
            let (left, right) = inputs.split_at(left_size(inputs.len()));
            node(left, start, out);
            if let [only] = right {
                add(out, &only[start..end]);
            } else {
                let mut right_sums = Aligned([0.0; PASS]);
                let right_sums = &mut right_sums.0[..out.len()];
                node(right, start, right_sums);
                add(out, right_sums);
            }
        }
    }
}

/// Adds the right subtree's sums to the left's.
fn add(sums: &mut [f64], right_sums: &[f64]) {
    for (sum, right_sum) in sums.iter_mut().zip(right_sums) {
        *sum += *right_sum;
    }
}
