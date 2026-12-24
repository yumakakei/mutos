// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Bluestein's algorithm: the transform of a length with large prime factors as a convolution,
//! taken by transforms of a length whose only prime factors are 2, 3 and 5.
//!
//! As jk = (j² + k² − (k − j)²)/2, with the chirp wₘ = e^(−πi·m²/n),
//! Xₖ = wₖ·Σⱼ (xⱼ·wⱼ)·w̄₍ₖ₋ⱼ₎: the chirp's products, the convolution c of aⱼ = xⱼ·wⱼ with
//! bₘ = w̄ₘ for m from −(n − 1) to n − 1, and the chirp's products again. The convolution is
//! circular of length L, the least multiple of 8 at least 2n − 1 whose prime factors are 2, 3 and 5
//! alone, so that its stages run in whole blocks (`mixed`): c = IFFT(A·B), A = FFT(a) and
//! B = FFT(b)/L, which the plan computes once. Each wₘ takes its phase from the integer m² mod 2n,
//! exactly, so that its error is the twiddles' μ alone.

use std::collections::TryReserveError;

use super::stages::times;
use super::{ErrorBound, MU, TINY, U, mixed, raised, turns};
use crate::level::Level;
use mutos_math::dd::exact_f64;

/// Whether the transform of length n, of these `radices`, is taken by Bluestein's algorithm: where
/// a radix is a prime above 7 and the count of operations of the algorithm, two transforms of
/// length L, the products by B and the chirp's products, is below that of the stages
/// (`mixed::cost`). The choice is a function of n alone, never of time measured.
#[must_use]
pub fn chosen(n: usize, radices: &[usize]) -> bool {
    if radices.iter().all(|&radix| radix <= 8) {
        return false;
    }
    let inner = smooth_length(2 * n - 1);
    let inner_cost = mixed::cost(inner, &mixed::factors(inner));
    2.0 * inner_cost + 4.0 * float(inner) + 8.0 * float(n) < mixed::cost(n, radices)
}

/// The least multiple of 8 at least `target` whose prime factors are 2, 3 and 5 alone.
#[must_use]
pub fn smooth_length(target: usize) -> usize {
    let mut best = usize::MAX;
    let mut five = 8;
    loop {
        let mut three = five;
        loop {
            let mut length = three;
            while length < target {
                length *= 2;
            }
            best = best.min(length);
            if three >= target {
                break;
            }
            three *= 3;
        }
        if five >= target {
            break;
        }
        five *= 5;
    }
    best
}

/// `n` as a binary64, exactly.
fn float(n: usize) -> f64 {
    exact_f64(u64::try_from(n).expect("a length that fits in 64 bits"))
}

/// The plan of a transform by Bluestein's algorithm.
#[derive(Debug)]
pub struct Bluestein {
    /// The length of the transform, n.
    length: usize,
    /// The plan of the transforms of length L.
    inner: mixed::Mixed,
    /// wₘ = e^(−πi·m²/n) for m from 0 to n − 1, the real parts and the imaginary parts.
    chirp: [Vec<f64>; 2],
    /// B = FFT(b)/L, likewise.
    spectrum: [Vec<f64>; 2],
    /// The bound of the error.
    bound: ErrorBound,
}

impl Bluestein {
    /// The plan of the transform of length n.
    ///
    /// # Errors
    ///
    /// If the plan's memory cannot be had.
    pub fn new(n: usize) -> Result<Self, TryReserveError> {
        let inner_length = smooth_length(2 * n - 1);
        let inner = mixed::Mixed::new(inner_length, &mixed::factors(inner_length))?;
        let twice = u64::try_from(2 * n).expect("a length that fits in 64 bits");
        // e^(−πi·m²/n) = e^(−2πi·(m² mod 2n)/2n), the table's entry m² mod 2n.
        let table = turns::twiddles(twice)?;
        let [mut chirp_re, mut chirp_im] = [zeros(n)?, zeros(n)?];
        for (m, (re, im)) in (0u128..).zip(chirp_re.iter_mut().zip(&mut chirp_im)) {
            let index = usize::try_from((m * m) % u128::from(twice)).expect("an index below 2n");
            (*re, *im) = (table[index].re, table[index].im);
        }
        drop(table);
        let [mut re, mut im] = [zeros(inner_length)?, zeros(inner_length)?];
        for (m, (&w_re, &w_im)) in chirp_re.iter().zip(&chirp_im).enumerate() {
            for place in [m, (inner_length - m) % inner_length] {
                (re[place], im[place]) = (w_re, -w_im);
            }
        }
        let mut scratch = zeros(inner.scratch_length())?;
        inner.run(&mut re, &mut im, &mut scratch);
        let reciprocal = 1.0 / float(inner_length);
        let mut peak: f64 = 0.0;
        for (re, im) in re.iter_mut().zip(&mut im) {
            (*re, *im) = (*re * reciprocal, *im * reciprocal);
            peak = peak.max(re.abs() + im.abs());
        }
        let bound = bound(n, &inner, raised(peak));
        Ok(Self {
            length: n,
            inner,
            chirp: [chirp_re, chirp_im],
            spectrum: [re, im],
            bound,
        })
    }

    /// The transforms inside by the kernels of this level.
    pub fn set(&mut self, level: Level) {
        self.inner.set(level);
    }

    /// The length of the transform.
    pub fn length(&self) -> usize {
        self.length
    }

    /// L, the length of the transforms inside.
    pub fn inner_length(&self) -> usize {
        self.inner.length()
    }

    /// The radices of the transforms inside.
    pub fn radices(&self) -> &[usize] {
        self.inner.radices()
    }

    /// How many numbers the scratch buffer of [`run`](Self::run) holds: the parts of L complex ones,
    /// and the scratch buffer of the transforms inside.
    pub fn scratch_length(&self) -> usize {
        2 * self.inner.length() + self.inner.scratch_length()
    }

    /// The bound of the error.
    pub fn bound(&self) -> ErrorBound {
        self.bound
    }

    /// The transform of re + i·im, in place.
    pub fn run(&self, re: &mut [f64], im: &mut [f64], scratch: &mut [f64]) {
        let (work, scratch) = scratch.split_at_mut(2 * self.inner.length());
        let (work_re, work_im) = work.split_at_mut(self.inner.length());
        let (a_re, zeros_re) = work_re.split_at_mut(self.length);
        let (a_im, zeros_im) = work_im.split_at_mut(self.length);
        a_re.copy_from_slice(re);
        a_im.copy_from_slice(im);
        multiply(a_re, a_im, &self.chirp);
        zeros_re.fill(0.0);
        zeros_im.fill(0.0);
        self.inner.run(work_re, work_im, scratch);
        multiply(work_re, work_im, &self.spectrum);
        // The inverse transform, its parts exchanged before and after.
        self.inner.run(work_im, work_re, scratch);
        re.copy_from_slice(&work_re[..self.length]);
        im.copy_from_slice(&work_im[..self.length]);
        multiply(re, im, &self.chirp);
    }
}

/// The numbers re + i·im, each times the factor at its place.
fn multiply(re: &mut [f64], im: &mut [f64], [w_re, w_im]: &[Vec<f64>; 2]) {
    for ((re, im), (&w_re, &w_im)) in re.iter_mut().zip(im).zip(w_re.iter().zip(w_im)) {
        (*re, *im) = times((*re, *im), (w_re, w_im));
    }
}

/// A buffer of `length` zeros.
fn zeros(length: usize) -> Result<Vec<f64>, TryReserveError> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(length)?;
    buffer.resize(length, 0.0);
    Ok(buffer)
}

/// The bound of the error of the transform of length n through `inner`, of length L, with B's
/// largest part `peak` (an upper bound of every |Bⱼ|, as |re| + |im|, as computed).
///
/// With ε the bound of the transforms inside (`mixed`), χ = μ the chirp's error and p = 2u that of
/// a complex product, σ = χ + p(1 + χ) bounds a product by the chirp; J = 2n − 1 values of b are
/// not zero, each of size 1. Then a = x·w is within σ‖x‖ of itself, and A within
/// √L·‖x‖·δ, δ = σ + ε(1 + σ); FFT(b) within √(LJ)·(χ + ε(1 + χ)), and B, its parts each
/// multiplied by 1/L rounded, within √(J/L)·δ', δ' = χ + ε(1 + χ) + (2u + u²)(1 + χ + ε(1 + χ)).
/// The products A·B, with |Aⱼ| ≤ ‖x‖₁ ≤ √n·‖x‖₂, are within
/// e₁ = √L·δ·peak + √n·√(J/L)·δ' + p·√L·(1 + δ)·peak of themselves, times ‖x‖; the inverse transform
/// takes them to c within e₂ = √L(1 + ε)·e₁ + ε·L·(peak + √(J/L)·δ'); and the chirp's products to
/// X within σ√n + (1 + σ)·e₂, ‖c‖ over its first n values being ‖X‖ = √n·‖x‖ by Parseval's
/// identity.
///
/// Below the normal numbers each rounding adds at most 2⁻¹⁰⁷⁵: the chirp's products 2√2·2⁻¹⁰⁷⁵ a
/// value, which the transforms and B carry by L·peak; those of the transforms, which B and the
/// inverse carry by √L·peak + 1; and those of the products by B, 2√2·√L·2⁻¹⁰⁷⁵, carried by √L. The
/// floor is twice their sum.
fn bound(n: usize, inner: &mixed::Mixed, peak: f64) -> ErrorBound {
    let epsilon = inner.epsilon();
    let length = float(inner.length());
    let root_length = length.sqrt();
    let root_n = float(n).sqrt();
    let nonzero = float(2 * n - 1);
    let chi = MU;
    let p = 2.0 * U;
    let sigma = chi + p * (1.0 + chi);
    let delta = sigma + epsilon * (1.0 + sigma);
    let raw = chi + epsilon * (1.0 + chi);
    let delta_b = raw + (2.0 * U + U * U) * (1.0 + raw);
    let ratio = (nonzero / length).sqrt();
    let products = root_length * delta * peak + root_n * ratio * delta_b + p * root_length * (1.0 + delta) * peak;
    let convolution = root_length * (1.0 + epsilon) * products + epsilon * length * (peak + ratio * delta_b);
    let scale = sigma * root_n + (1.0 + sigma) * convolution;
    // 2√2·2⁻¹⁰⁷⁵ is below 2·2⁻¹⁰⁷⁴; each product that rounds below the normal numbers rounds by at
    // most half of the least subnormal, which the eight added cover.
    let tiny = 2.0 * TINY;
    let floor = 2.0
        * (tiny * root_n * length * peak
            + inner.floor() * (root_length * peak + 1.0)
            + tiny * root_length * root_length
            + tiny * root_n)
        + 8.0 * TINY;
    ErrorBound {
        scale: raised(raised(scale)),
        floor: raised(floor),
    }
}
