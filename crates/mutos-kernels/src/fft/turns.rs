// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! The cosine and the sine of k/n of a turn, for the twiddles and chirps of the FFT's plans.
//!
//! The angle is reduced with integers alone: k mod n, then its octant, ⌊8(k mod n)/n⌋, and the
//! remainder r = 8(k mod n) − octant·n, so that the angle is (π/4)(octant + r/n) exactly. Within an
//! octant the angle measured from the nearer of its two ends is θ = (π/4)·(r/n) or (π/4)·((n − r)/n)
//! in [0, π/4], whose cosine and sine double-double gives by their Taylor series; the octant's
//! symmetries take them to the angle's. Every value is within about 2⁻¹⁰⁰ of itself relatively, so
//! that rounded once to binary64 it is the nearest binary64 but where the exact value lies within
//! that of the midpoint between two, and errs by at most u·(1 + 2⁻⁴⁰) of itself, u = 2⁻⁵³: libm,
//! whose accuracy differs among systems, takes no part, and a plan holds the same bits everywhere.

use std::collections::TryReserveError;

use super::Complex;
use crate::dd::{DoubleDouble, QUARTER_PI};

/// The largest n that the reduction takes, below 2⁵³, so that n and every remainder below it are
/// exact binary64.
pub const LIMIT: u64 = (1 << 53) - 1;

/// (cos 2πk/n, sin 2πk/n) as double-doubles, each within about 2⁻¹⁰⁰ of itself relatively.
///
/// # Panics
///
/// If n is 0 or above [`LIMIT`].
#[must_use]
pub fn cos_sin_turns_dd(k: u64, n: u64) -> (DoubleDouble, DoubleDouble) {
    let (octant, numerator) = reduce(k, n);
    let (cosine, sine) = cos_sin_eighth(numerator, n);
    place(octant, cosine, sine)
}

/// (cos 2πk/n, sin 2πk/n), each the nearest binary64 but within 2⁻¹⁰⁰ of a midpoint, and +0 where
/// it is zero.
///
/// # Panics
///
/// If n is 0 or above [`LIMIT`].
#[must_use]
pub fn cos_sin_turns(k: u64, n: u64) -> (f64, f64) {
    let (cosine, sine) = cos_sin_turns_dd(k, n);
    (cosine.to_f64() + 0.0, sine.to_f64() + 0.0)
}

/// The n twiddles e^(−2πik/n), k from 0 to n − 1, each part rounded once from a double-double as
/// [`cos_sin_turns`] rounds it.
///
/// Each value comes from two of about √n angles in its octant: θ = θ₁ + θ₂, the multiples of
/// ⌈√n⌉ of the octant's step and the rest, both in [0, π/4], whose double-double cosines and sines
/// make θ's by the formulas of a sum of angles. As θ is at most π/4, no difference in them cancels
/// more than a factor √2, and the products and sums add only a few u² to the error of their parts.
///
/// # Errors
///
/// If the table's memory cannot be had.
///
/// # Panics
///
/// If n is 0 or above [`LIMIT`].
pub fn twiddles(n: u64) -> Result<Vec<Complex>, TryReserveError> {
    assert!(n > 0 && n <= LIMIT, "a number of twiddles from 1 to 2^53 - 1");
    let length = usize::try_from(n).expect("a number of twiddles that fits in memory's addresses");
    // The table first: a length that no memory holds fails here, before any work.
    let mut table = Vec::new();
    table.try_reserve_exact(length)?;
    let block = n.isqrt() + 1;
    let mut coarse = Vec::new();
    coarse.try_reserve_exact(usize::try_from(n / block + 1).expect("a table's length"))?;
    for i in 0..=n / block {
        coarse.push(cos_sin_eighth(i * block, n));
    }
    let mut fine = Vec::new();
    fine.try_reserve_exact(usize::try_from(block).expect("a table's length"))?;
    for j in 0..block {
        fine.push(cos_sin_eighth(j, n));
    }
    for k in 0..n {
        let (octant, numerator) = reduce(k, n);
        let (cosine_1, sine_1) = coarse[usize::try_from(numerator / block).expect("an index of the table")];
        let (cosine_2, sine_2) = fine[usize::try_from(numerator % block).expect("an index of the table")];
        let cosine = cosine_1 * cosine_2 - sine_1 * sine_2;
        let sine = sine_1 * cosine_2 + cosine_1 * sine_2;
        let (cosine, sine) = place(octant, cosine, sine);
        table.push(Complex::new(cosine.to_f64() + 0.0, -sine.to_f64() + 0.0));
    }
    Ok(table)
}

/// k/n of a turn as its octant and the numerator over n, from 0 to n, of the angle within it in
/// eighths of a turn: measured from the octant's start in even octants, from its end in odd ones.
fn reduce(k: u64, n: u64) -> (u8, u64) {
    assert!(n > 0 && n <= LIMIT, "a turn's denominator from 1 to 2^53 - 1");
    let eighths = u128::from(k % n) * 8;
    let octant = eighths / u128::from(n);
    let remainder = u64::try_from(eighths - octant * u128::from(n)).expect("a remainder below n");
    let octant = u8::try_from(octant).expect("an octant below 8");
    if octant.is_multiple_of(2) {
        (octant, remainder)
    } else {
        (octant, n - remainder)
    }
}

/// The cosine and sine of the octant's angle from the cosine and sine of θ, its distance from the
/// octant's start (even octants) or end (odd ones).
fn place(octant: u8, cosine: DoubleDouble, sine: DoubleDouble) -> (DoubleDouble, DoubleDouble) {
    match octant {
        0 => (cosine, sine),
        1 => (sine, cosine),
        2 => (-sine, cosine),
        3 => (-cosine, sine),
        4 => (-cosine, -sine),
        5 => (-sine, -cosine),
        6 => (sine, -cosine),
        _ => (cosine, -sine),
    }
}

/// The cosine and sine of θ = (π/4)·(numerator/n), numerator from 0 to n, as double-doubles.
fn cos_sin_eighth(numerator: u64, n: u64) -> (DoubleDouble, DoubleDouble) {
    let theta = DoubleDouble::ratio(numerator, n) * QUARTER_PI;
    cos_sin_series(theta)
}

/// The cosine and sine of θ in [0, π/4] by their Taylor series in double-double: the sine to its
/// term in θ²⁷/27! and the cosine to its term in θ²⁸/28!, after which the terms left out are below
/// 2⁻¹¹² of the sums; each term is the one before it times −θ² over the next two factorial factors.
fn cos_sin_series(theta: DoubleDouble) -> (DoubleDouble, DoubleDouble) {
    let square = theta * theta;
    let mut term = theta;
    let mut sine = theta;
    for k in 1..=13u32 {
        term = (term * square).div_f64(f64::from((2 * k) * (2 * k + 1)));
        sine = if k % 2 == 1 { sine - term } else { sine + term };
    }
    let mut term = DoubleDouble::from_f64(1.0);
    let mut cosine = term;
    for k in 1..=14u32 {
        term = (term * square).div_f64(f64::from((2 * k - 1) * (2 * k)));
        cosine = if k % 2 == 1 { cosine - term } else { cosine + term };
    }
    (cosine, sine)
}
