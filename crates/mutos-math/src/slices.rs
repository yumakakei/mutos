// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The functions of signals of many numbers at once, in place: each is the function of the same name at the crate's
//! root for every number of a slice, within the same bounds, in loops that the compiler takes in vectors.
//!
//! The slices may have any length, and none is too short. No function allocates, waits or calls the system, so that the
//! audio thread may call them.

use crate::exponential::{
    db_to_gain_is_near, db_to_gain_near, exp_is_near, exp_near, exp2_is_near, exp2_near, exp2m1_is_near, exp2m1_near,
};
use crate::hyperbolic::{cosh_less_one, ln_cosh_of, ln_of_one_more};
use crate::logarithm::{gain_to_db_near, is_normal, log2_near, log2p1_is_near, log2p1_near};
use crate::turns::{cos2pi_near, sin_cos_2pi_near, sin2pi_near, tangent, tangent_parts, within_a_turn};

/// How many numbers are looked at before the function's own loop over them, and the room for what it keeps of them.
const PASS: usize = 64;

/// Each value by `near`, the function without the arguments at its ends, in passes; a pass that has one of these, by the
/// function for all.
#[inline]
fn each(values: &mut [f64], is_near: impl Fn(f64) -> bool, near: impl Fn(f64) -> f64, every: impl Fn(f64) -> f64) {
    for pass in values.chunks_mut(PASS) {
        if pass.iter().fold(true, |all, &x| all & is_near(x)) {
            for value in pass {
                *value = near(*value);
            }
        } else {
            for value in pass {
                *value = every(*value);
            }
        }
    }
}

/// [`crate::exp2`] of each value.
pub fn exp2(values: &mut [f64]) {
    each(values, exp2_is_near, exp2_near, crate::exp2);
}

/// [`crate::exp`] of each value.
pub fn exp(values: &mut [f64]) {
    each(values, exp_is_near, exp_near, crate::exp);
}

/// [`crate::exp2m1`] of each value.
pub fn exp2m1(values: &mut [f64]) {
    each(values, exp2m1_is_near, exp2m1_near, crate::exp2m1);
}

/// [`crate::db_to_gain`] of each value.
pub fn db_to_gain(values: &mut [f64]) {
    each(values, db_to_gain_is_near, db_to_gain_near, crate::db_to_gain);
}

/// [`crate::log2`] of each value.
pub fn log2(values: &mut [f64]) {
    each(values, is_normal, log2_near, crate::log2);
}

/// [`crate::log2p1`] of each value.
pub fn log2p1(values: &mut [f64]) {
    each(values, log2p1_is_near, log2p1_near, crate::log2p1);
}

/// [`crate::gain_to_db`] of each value.
pub fn gain_to_db(values: &mut [f64]) {
    each(values, is_normal, gain_to_db_near, crate::gain_to_db);
}

/// [`crate::sin2pi`] of each value.
pub fn sin2pi(values: &mut [f64]) {
    for value in values {
        *value = sin2pi_near(within_a_turn(*value));
    }
}

/// [`crate::cos2pi`] of each value.
pub fn cos2pi(values: &mut [f64]) {
    for value in values {
        *value = cos2pi_near(within_a_turn(*value));
    }
}

/// [`crate::sin_cos_2pi`] of each of the phases, in turns: the sines and the cosines, in their order.
///
/// # Panics
///
/// If there are not as many sines and cosines as phases.
pub fn sin_cos_2pi(turns: &[f64], sines: &mut [f64], cosines: &mut [f64]) {
    assert!(
        sines.len() == turns.len() && cosines.len() == turns.len(),
        "as many sines and cosines as phases"
    );
    for ((&x, sine), cosine) in turns.iter().zip(sines).zip(cosines) {
        (*sine, *cosine) = sin_cos_2pi_near(within_a_turn(x));
    }
}

/// [`crate::tanpi`] of each value.
pub fn tanpi(values: &mut [f64]) {
    // In two loops, the first of which looks into the table and the second divides: the compiler may find one that does
    // both too dear in vectors.
    let [mut n, mut n_lo, mut d, mut d_lo] = [[0.0; PASS]; 4];
    for pass in values.chunks_mut(PASS) {
        let numerators = n.iter_mut().zip(&mut n_lo);
        let denominators = d.iter_mut().zip(&mut d_lo);
        for ((&mut value, n), d) in pass.iter_mut().zip(numerators).zip(denominators) {
            [(*n.0, *n.1), (*d.0, *d.1)] = tangent_parts(within_a_turn(value));
        }
        let numerators = n.iter().zip(&n_lo);
        let denominators = d.iter().zip(&d_lo);
        for ((value, n), d) in pass.iter_mut().zip(numerators).zip(denominators) {
            *value = tangent((*n.0, *n.1), (*d.0, *d.1));
        }
    }
}

/// [`crate::tanh`] of each value.
pub fn tanh(values: &mut [f64]) {
    for value in values {
        *value = crate::tanh(*value);
    }
}

/// [`crate::ln_cosh`] of each value.
pub fn ln_cosh(values: &mut [f64]) {
    // In loops of their own, each of which looks into one table alone: the compiler finds one that looks into two too
    // dear in vectors.
    let mut firsts = [0.0; PASS];
    let mut seconds = [0.0; PASS];
    for pass in values.chunks_mut(PASS) {
        let (firsts, seconds) = (&mut firsts[..pass.len()], &mut seconds[..pass.len()]);
        for ((&mut value, first), second) in pass.iter_mut().zip(&mut *firsts).zip(&mut *seconds) {
            (*first, *second) = cosh_less_one(value);
        }
        for (first, &second) in firsts.iter_mut().zip(&*seconds) {
            *first = ln_of_one_more(*first, second);
        }
        for (value, &near) in pass.iter_mut().zip(&*firsts) {
            *value = ln_cosh_of(*value, near);
        }
    }
}
