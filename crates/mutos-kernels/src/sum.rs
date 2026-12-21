// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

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
const PASS: usize = 512;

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
/// most [`PASS`] elements long: a subtree of up to 8 inputs in the processor's registers alone, a
/// greater one its left subtree's sums first and then its right's added.
fn node(inputs: &[&[f64]], start: usize, out: &mut [f64]) {
    match inputs {
        [] => out.fill(0.0),
        [only] => out.copy_from_slice(&only[start..start + out.len()]),
        _ => {
            if !leaf(inputs, start, out, |_, sum| sum) {
                let (left, right) = inputs.split_at(left_size(inputs.len()));
                node(left, start, out);
                onto(right, start, out);
            }
        }
    }
}

/// The tree's sum of `inputs`, at least one, added to the left subtree's sums in `out`.
fn onto(inputs: &[&[f64]], start: usize, out: &mut [f64]) {
    if !leaf(inputs, start, out, |left, sum| left + sum) {
        let mut sums = Aligned([0.0; PASS]);
        let sums = &mut sums.0[..out.len()];
        node(inputs, start, sums);
        for (out, sum) in out.iter_mut().zip(sums) {
            *out += *sum;
        }
    }
}

/// The tree over 1 to 8 inputs, each element's additions in the tree's order without its partial
/// sums leaving the registers, `join`ed with what `out` holds; `false` for more inputs, which it
/// leaves.
fn leaf(inputs: &[&[f64]], start: usize, out: &mut [f64], join: impl Fn(f64, f64) -> f64 + Copy) -> bool {
    /// `out[j]` = `join`(`out[j]`, the sum of the inputs' elements at `start` + j) for every j. A
    /// macro, as the sum of an array's elements by a closure is a call for each in some builds.
    macro_rules! each {
        ([$($x:ident)+], $sum:expr) => {{
            let length = out.len();
            $(let $x = &$x[start..start + length];)+
            for (j, out) in out.iter_mut().enumerate() {
                $(let $x = $x[j];)+
                *out = join(*out, $sum);
            }
        }};
    }
    match *inputs {
        [x0] => each!([x0], x0),
        [x0, x1] => each!([x0 x1], x0 + x1),
        [x0, x1, x2] => each!([x0 x1 x2], (x0 + x1) + x2),
        [x0, x1, x2, x3] => each!([x0 x1 x2 x3], (x0 + x1) + (x2 + x3)),
        [x0, x1, x2, x3, x4] => each!([x0 x1 x2 x3 x4], ((x0 + x1) + x2) + (x3 + x4)),
        [x0, x1, x2, x3, x4, x5] => each!([x0 x1 x2 x3 x4 x5], ((x0 + x1) + x2) + ((x3 + x4) + x5)),
        [x0, x1, x2, x3, x4, x5, x6] => {
            each!([x0 x1 x2 x3 x4 x5 x6], ((x0 + x1) + (x2 + x3)) + ((x4 + x5) + x6));
        }
        [x0, x1, x2, x3, x4, x5, x6, x7] => {
            each!([x0 x1 x2 x3 x4 x5 x6 x7], ((x0 + x1) + (x2 + x3)) + ((x4 + x5) + (x6 + x7)));
        }
        _ => return false,
    }
    true
}
