// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! Bluestein's algorithm: the transform of a length with large prime factors as a convolution,
//! taken by transforms of a length of radices 2, 3 and 5 alone.
//!
//! As jk = (j² + k² − (k − j)²)/2, with the chirp wₘ = e^(−πi·m²/n),
//! Xₖ = wₖ·Σⱼ (xⱼ·wⱼ)·w̄₍ₖ₋ⱼ₎: the chirp's products, the convolution c of aⱼ = xⱼ·wⱼ with
//! bₘ = w̄ₘ for m from −(n − 1) to n − 1, and the chirp's products again. The convolution is
//! circular of length L, the least number of radices 2, 3 and 5 alone at least 2n − 1:
//! c = IFFT(A·B), A = FFT(a) and B = FFT(b)/L, which the plan computes once. Each wₘ takes its
//! phase from the integer m² mod 2n, exactly, so that its error is the twiddles' μ alone. The
//! inverse transform is the forward one of the conjugates, conjugated, exactly.

use std::collections::TryReserveError;

use super::{Complex, ErrorBound, MU, TINY, U, mixed, raised, turns};
use crate::dd::exact_f64;

/// Whether the transform of length n, of these `radices`, is taken by Bluestein's algorithm: where
/// a radix is a prime above 5 and the count of operations of the algorithm, two transforms of
/// length L, the products by B and the chirp's products, is below that of the stages
/// (`mixed::cost`). The choice is a function of n alone, never of time measured.
#[must_use]
pub fn chosen(n: usize, radices: &[usize]) -> bool {
    if radices.iter().all(|&radix| radix <= 5) {
        return false;
    }
    let inner = smooth_length(2 * n - 1);
    let inner_cost = mixed::cost(inner, &mixed::factors(inner));
    2.0 * inner_cost + 4.0 * float(inner) + 8.0 * float(n) < mixed::cost(n, radices)
}

/// The least number at least `target` whose prime factors are 2, 3 and 5 alone.
#[must_use]
pub fn smooth_length(target: usize) -> usize {
    let mut best = usize::MAX;
    let mut five = 1usize;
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
    /// wₘ = e^(−πi·m²/n) for m from 0 to n − 1.
    chirp: Vec<Complex>,
    /// B = FFT(b)/L.
    spectrum: Vec<Complex>,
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
        let mut chirp = Vec::new();
        chirp.try_reserve_exact(n)?;
        for m in 0..n {
            let m = u128::try_from(m).expect("an index that fits in 128 bits");
            let index = usize::try_from((m * m) % u128::from(twice)).expect("an index below 2n");
            chirp.push(table[index]);
        }
        drop(table);
        let mut spectrum = Vec::new();
        spectrum.try_reserve_exact(inner_length)?;
        spectrum.resize(inner_length, Complex::ZERO);
        spectrum[0] = chirp[0].conj();
        for m in 1..n {
            spectrum[m] = chirp[m].conj();
            spectrum[inner_length - m] = chirp[m].conj();
        }
        let mut scratch = Vec::new();
        scratch.try_reserve_exact(inner.scratch_length())?;
        scratch.resize(inner.scratch_length(), Complex::ZERO);
        inner.run(false, &mut spectrum, &mut scratch);
        let reciprocal = 1.0 / float(inner_length);
        let mut peak: f64 = 0.0;
        for value in &mut spectrum {
            *value = value.scale(reciprocal);
            peak = peak.max(value.re.abs() + value.im.abs());
        }
        let bound = bound(n, &inner, raised(peak));
        Ok(Self {
            length: n,
            inner,
            chirp,
            spectrum,
            bound,
        })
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

    /// The scratch buffer that [`run`](Self::run) takes: L numbers, and the scratch of the
    /// transforms inside.
    pub fn scratch_length(&self) -> usize {
        self.inner.length() + self.inner.scratch_length()
    }

    /// The bound of the error.
    pub fn bound(&self) -> ErrorBound {
        self.bound
    }

    /// The transform of `data`, forward or inverse, in place.
    pub fn run(&self, inverse: bool, data: &mut [Complex], scratch: &mut [Complex]) {
        let (work, inner_scratch) = scratch.split_at_mut(self.inner.length());
        for ((slot, &x), &w) in work.iter_mut().zip(data.iter()).zip(&self.chirp) {
            let x = if inverse { x.conj() } else { x };
            *slot = x.mul(w, false);
        }
        work[self.length..].fill(Complex::ZERO);
        self.inner.run(false, work, inner_scratch);
        for (value, &b) in work.iter_mut().zip(&self.spectrum) {
            *value = value.mul(b, false);
        }
        self.inner.run(true, work, inner_scratch);
        for ((x, &c), &w) in data.iter_mut().zip(work.iter()).zip(&self.chirp) {
            let y = c.mul(w, false);
            *x = if inverse { y.conj() } else { y };
        }
    }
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
