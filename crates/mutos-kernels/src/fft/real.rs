// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! The transform of real numbers.
//!
//! Of an even length n = 2m, through the complex transform of length m: zⱼ = x₂ⱼ + i·x₂ⱼ₊₁,
//! Z = FFT(z), and then, with Aₖ = Zₖ and Bₖ = conj(Z₍ₘ₋ₖ₎), the even part Eₖ = (Aₖ + Bₖ)/2 and
//! the odd part Oₖ = −i(Aₖ − Bₖ)/2 give Xₖ = Eₖ + e^(−2πik/n)·Oₖ for k from 1 to m − 1,
//! X₀ = Re Z₀ + Im Z₀ and Xₘ = Re Z₀ − Im Z₀. The inverse undoes it: the sum of Xₖ + conj X₍ₘ₋ₖ₎
//! and i·e^(2πik/n)·(Xₖ − conj X₍ₘ₋ₖ₎) is 2Zₖ, whose inverse transform of length m is n·z. Of an
//! odd length, through the complex transform of the same length, the imaginary parts 0; its inverse
//! fills the other half of the spectrum with the conjugates. As FFTW's, the inverse takes the real
//! parts of X₀ and of the bin n/2 alone, and is not normalized: of the transform of x it gives n·x.

use super::{Complex, ComplexFft, ErrorBound, MU, PlanError, TINY, U, raised, turns};
use crate::dd::exact_f64;

/// The plan of the transform of real numbers of one length, and of its inverse.
#[derive(Debug)]
pub struct RealFft {
    /// The length of the transform, n.
    length: usize,
    /// The complex transform inside: of length n/2 for an even n, of n for an odd one.
    inner: ComplexFft,
    /// e^(−2πik/n) for k from 0 to n/2, for an even n; empty for an odd one.
    twiddles: Vec<Complex>,
    /// The bound of the forward transform's error, against the input's 2-norm.
    forward_bound: ErrorBound,
    /// The bound of the inverse transform's error, against the 2-norm of the bins given.
    inverse_bound: ErrorBound,
}

impl RealFft {
    /// The plan of the transform of `length` real numbers.
    ///
    /// # Errors
    ///
    /// [`PlanError::ZeroLength`] for a length of 0, [`PlanError::TooLong`] beyond 2⁵¹, and
    /// [`PlanError::Memory`] where the plan's memory cannot be had.
    pub fn new(length: usize) -> Result<Self, PlanError> {
        if length == 0 {
            return Err(PlanError::ZeroLength);
        }
        if length > super::LONGEST {
            return Err(PlanError::TooLong);
        }
        if length % 2 == 1 {
            let inner = ComplexFft::new(length)?;
            let ErrorBound { scale, floor } = inner.error_bound();
            let forward_bound = ErrorBound { scale, floor };
            let inverse_bound = ErrorBound {
                scale: raised(scale * std::f64::consts::SQRT_2),
                floor,
            };
            return Ok(Self {
                length,
                inner,
                twiddles: Vec::new(),
                forward_bound,
                inverse_bound,
            });
        }
        let half = length / 2;
        let inner = ComplexFft::new(half)?;
        let mut twiddles = turns::twiddles(u64::try_from(length).map_err(|_| PlanError::TooLong)?)?;
        twiddles.truncate(half + 1);
        twiddles.shrink_to_fit();
        let (forward_bound, inverse_bound) = bounds(half, inner.error_bound());
        Ok(Self {
            length,
            inner,
            twiddles,
            forward_bound,
            inverse_bound,
        })
    }

    /// The length of the transform, n.
    #[must_use]
    pub fn length(&self) -> usize {
        self.length
    }

    /// The number of bins, n/2 + 1, rounded down.
    #[must_use]
    pub fn bins(&self) -> usize {
        self.length / 2 + 1
    }

    /// How many complex numbers the scratch buffer of [`forward`](Self::forward) and
    /// [`inverse`](Self::inverse) holds at least.
    #[must_use]
    pub fn scratch_length(&self) -> usize {
        self.inner.length() + self.inner.scratch_length()
    }

    /// The bound of the error of [`forward`](Self::forward), against the input's 2-norm.
    #[must_use]
    pub fn error_bound(&self) -> ErrorBound {
        self.forward_bound
    }

    /// The bound of the error of [`inverse`](Self::inverse), against the 2-norm of its bins, the
    /// imaginary parts of the first and of the last of an even length not counted.
    #[must_use]
    pub fn inverse_error_bound(&self) -> ErrorBound {
        self.inverse_bound
    }

    /// The bins 0 to ⌊n/2⌋ of the transform of `input`, into `output`.
    ///
    /// # Panics
    ///
    /// If `input` is not n long, `output` not [`bins`](Self::bins) long, or `scratch` shorter
    /// than [`scratch_length`](Self::scratch_length).
    pub fn forward(&self, input: &[f64], output: &mut [Complex], scratch: &mut [Complex]) {
        assert_eq!(
            input.len(),
            self.length,
            "the input of a transform of the plan's length"
        );
        assert_eq!(
            output.len(),
            self.bins(),
            "the bins of a transform of the plan's length"
        );
        assert!(
            scratch.len() >= self.scratch_length(),
            "a scratch buffer as long as the plan asks"
        );
        let (work, inner_scratch) = scratch.split_at_mut(self.inner.length());
        if self.length % 2 == 1 {
            for (slot, &x) in work.iter_mut().zip(input) {
                *slot = Complex::new(x, 0.0);
            }
            self.inner.forward(work, inner_scratch);
            output.copy_from_slice(&work[..output.len()]);
            return;
        }
        let half = self.inner.length();
        for (slot, pair) in work.iter_mut().zip(input.as_chunks::<2>().0) {
            *slot = Complex::new(pair[0], pair[1]);
        }
        self.inner.forward(work, inner_scratch);
        let first = work[0];
        output[0] = Complex::new(first.re + first.im, 0.0);
        output[half] = Complex::new(first.re - first.im, 0.0);
        for k in 1..half {
            let a = work[k];
            let b = work[half - k].conj();
            let even = a.add(b).scale(0.5);
            let odd = a.sub(b).times_minus_i().scale(0.5);
            output[k] = even.add(odd.mul(self.twiddles[k], false));
        }
    }

    /// The inverse transform of the bins `input`, 0 to ⌊n/2⌋, into `output`, not normalized.
    ///
    /// # Panics
    ///
    /// If `input` is not [`bins`](Self::bins) long, `output` not n long, or `scratch` shorter than
    /// [`scratch_length`](Self::scratch_length).
    pub fn inverse(&self, input: &[Complex], output: &mut [f64], scratch: &mut [Complex]) {
        assert_eq!(input.len(), self.bins(), "the bins of a transform of the plan's length");
        assert_eq!(
            output.len(),
            self.length,
            "the output of a transform of the plan's length"
        );
        assert!(
            scratch.len() >= self.scratch_length(),
            "a scratch buffer as long as the plan asks"
        );
        let (work, inner_scratch) = scratch.split_at_mut(self.inner.length());
        if self.length % 2 == 1 {
            work[0] = Complex::new(input[0].re, 0.0);
            for k in 1..input.len() {
                work[k] = input[k];
                work[self.length - k] = input[k].conj();
            }
            self.inner.inverse(work, inner_scratch);
            for (x, value) in output.iter_mut().zip(work.iter()) {
                *x = value.re;
            }
            return;
        }
        let half = self.inner.length();
        let (first, last) = (input[0].re, input[half].re);
        work[0] = Complex::new(first + last, first - last);
        for k in 1..half {
            let a = input[k];
            let b = input[half - k].conj();
            let sum = a.add(b);
            let odd = a.sub(b).mul(self.twiddles[k], true);
            work[k] = sum.add(odd.times_i());
        }
        self.inner.inverse(work, inner_scratch);
        for (pair, value) in output.as_chunks_mut::<2>().0.iter_mut().zip(work.iter()) {
            pair[0] = value.re;
            pair[1] = value.im;
        }
    }
}

/// The bounds of the forward and inverse transforms of an even length 2m through a complex
/// transform of length m whose bound is `inner`.
///
/// Forward: the complex transform's error, at most S‖x‖₂ + F (S and F the inner bound's scale and
/// floor, ‖z‖₂ = ‖x‖₂), reaches the bins through a map of norm √2, unitary on each pair of bins k and
/// m − k and √2 on bins 0 and m. The bins' own roundings, a sum, a difference, a twiddle's product
/// and a last sum for each, add at most (u + (3u + μ) + √2·u)·‖Ẑ‖₂, ‖Ẑ‖₂ ≤ (√m + S)‖x‖₂: the scale is
/// √2·S + (6u + μ)(√m + S). Inverse: the bins' roundings make Z' within (10u + 2μ)‖X‖₂ of itself,
/// ‖Z'‖₂ ≤ 2‖X‖₂, which the inverse transform carries by √m and adds S‖Z'‖₂ to: the scale is
/// √m(10u + 2μ) + S(2 + 10u + 2μ). Below the normal numbers the bins' roundings add at most
/// 8√(m + 1)·2⁻¹⁰⁷⁴ more, carried by √m in the inverse.
fn bounds(half: usize, inner: ErrorBound) -> (ErrorBound, ErrorBound) {
    let m = exact_f64(u64::try_from(half).expect("a length that fits in 64 bits"));
    let root = m.sqrt();
    let s = inner.scale;
    let forward = ErrorBound {
        scale: raised(std::f64::consts::SQRT_2 * s + (6.0 * U + MU) * (root + s)),
        floor: raised(std::f64::consts::SQRT_2 * inner.floor + 8.0 * (m + 1.0).sqrt() * TINY + 2.0 * TINY),
    };
    let rounding = 10.0 * U + 2.0 * MU;
    let inverse = ErrorBound {
        scale: raised(root * rounding + s * (2.0 + rounding)),
        floor: raised(inner.floor + 8.0 * root * (m + 1.0).sqrt() * TINY + 2.0 * TINY),
    };
    (forward, inverse)
}
