// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The transform of real numbers.
//!
//! Of an even length n = 2m, through the complex transform of length m: zⱼ = x₂ⱼ + i·x₂ⱼ₊₁,
//! Z = FFT(z), and then, with w = e^(−2πik/n)/2, the sum S = Zₖ + conj Z₍ₘ₋ₖ₎ and the difference
//! D = −i(Zₖ − conj Z₍ₘ₋ₖ₎) give both Xₖ = S/2 + wD and X₍ₘ₋ₖ₎ = conj(S/2 − wD), for k from 1 below m/2;
//! X₀ = Re Z₀ + Im Z₀, Xₘ = Re Z₀ − Im Z₀ and, for an even m, X₍ₘ/₂₎ = conj Z₍ₘ/₂₎. The inverse undoes
//! it: with S = Xₖ + conj X₍ₘ₋ₖ₎ and H = (Xₖ − conj X₍ₘ₋ₖ₎)·conj w, S + 2iH is 2Zₖ and conj(S − 2iH) is
//! 2Z₍ₘ₋ₖ₎, whose inverse transform of length m is n·z. Of an odd length, through the complex
//! transform of the same length, the imaginary parts 0; its inverse fills the other half of the
//! spectrum with the conjugates. As FFTW's, the inverse takes the real parts of X₀ and of the bin n/2
//! alone, and is not normalized: of the transform of x it gives n·x.

use super::stages::times;
use super::{ComplexFft, ErrorBound, MU, PlanError, TINY, U, raised, turns};
use crate::aligned::{self, LINE};
use crate::arch;
use crate::level::Level;
use mutos_math::dd::exact_f64;

/// The plan of the transform of real numbers of one length, and of its inverse.
#[derive(Debug)]
pub struct RealFft {
    /// The length of the transform, n.
    length: usize,
    /// The complex transform inside: of length n/2 for an even n, of n for an odd one.
    inner: ComplexFft,
    /// e^(−2πik/n)/2 for k from 1 below n/4, for an even n, the real parts and the imaginary parts;
    /// empty for an odd one.
    twiddles: [Vec<f64>; 2],
    /// The bound of the forward transform's error, against the input's 2-norm.
    forward_bound: ErrorBound,
    /// The bound of the inverse transform's error, against the 2-norm of the bins given.
    inverse_bound: ErrorBound,
    /// The kernels of the steps around the complex transform, forward and inverse, where the plan's level has some that take
    /// less time for this length.
    kernels: [Option<arch::Bins>; 2],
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
                twiddles: [Vec::new(), Vec::new()],
                forward_bound,
                inverse_bound,
                kernels: [None; 2],
            });
        }
        let half = length / 2;
        let inner = ComplexFft::new(half)?;
        let table = turns::twiddles(u64::try_from(length).map_err(|_| PlanError::TooLong)?)?;
        let count = pairs(half);
        let mut twiddles = [Vec::new(), Vec::new()];
        for part in &mut twiddles {
            part.try_reserve_exact(count)?;
        }
        for w in table.iter().skip(1).take(count) {
            twiddles[0].push(w.re / 2.0);
            twiddles[1].push(w.im / 2.0);
        }
        let (forward_bound, inverse_bound) = bounds(half, inner.error_bound());
        let plan = Self {
            length,
            inner,
            twiddles,
            forward_bound,
            inverse_bound,
            kernels: [None; 2],
        };
        Ok(plan.at(Level::best()))
    }

    /// The plan of the same transform for another level of instruction set, as [`ComplexFft::at`].
    #[must_use]
    pub fn at(mut self, level: Level) -> Self {
        self.inner = self.inner.at(level);
        self.kernels = arch::Bins::new(level, self.length / 2);
        self
    }

    /// The level of instruction set that the plan is for.
    #[must_use]
    pub fn level(&self) -> Level {
        self.inner.level()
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

    /// How many numbers the scratch buffer of [`forward`](Self::forward) and
    /// [`inverse`](Self::inverse) holds at least.
    #[must_use]
    pub fn scratch_length(&self) -> usize {
        LINE - 1 + 2 * self.inner.length() + self.inner.scratch_length()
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

    /// The bins 0 to ⌊n/2⌋ of the transform of `input`, into re + i·im.
    ///
    /// # Panics
    ///
    /// If `input` is not n long, `re` and `im` not [`bins`](Self::bins) long, or `scratch` shorter
    /// than [`scratch_length`](Self::scratch_length).
    pub fn forward(&self, input: &[f64], re: &mut [f64], im: &mut [f64], scratch: &mut [f64]) {
        self.check(input, [re, im], scratch);
        if self.length % 2 == 1 {
            let (work, scratch) = scratch.split_at_mut(2 * self.length);
            let (work_re, work_im) = work.split_at_mut(self.length);
            work_re.copy_from_slice(input);
            work_im.fill(0.0);
            self.inner.forward(work_re, work_im, scratch);
            re.copy_from_slice(&work_re[..re.len()]);
            im.copy_from_slice(&work_im[..im.len()]);
            return;
        }
        let half = self.length / 2;
        self.inner
            .forward_pairs(input, &mut re[..half], &mut im[..half], scratch);
        (re[half], im[half]) = (re[0] - im[0], 0.0);
        (re[0], im[0]) = (re[0] + im[0], 0.0);
        if half.is_multiple_of(2) {
            im[half / 2] = -im[half / 2];
        }
        if let Some(kernels) = self.kernels[0] {
            kernels.separate(
                &mut re[..half],
                &mut im[..half],
                self.twiddles.each_ref().map(Vec::as_slice),
            );
            return;
        }
        let (re, re_mirrored) = re[1..half].split_at_mut(half / 2);
        let (im, im_mirrored) = im[1..half].split_at_mut(half / 2);
        separate(re, im, re_mirrored, im_mirrored, &self.twiddles);
    }

    /// The inverse transform of the bins re + i·im, 0 to ⌊n/2⌋, into `output`, not normalized.
    ///
    /// # Panics
    ///
    /// If `re` and `im` are not [`bins`](Self::bins) long, `output` not n long, or `scratch` shorter
    /// than [`scratch_length`](Self::scratch_length).
    pub fn inverse(&self, re: &[f64], im: &[f64], output: &mut [f64], scratch: &mut [f64]) {
        self.check(output, [re, im], scratch);
        // From the start of a cache line, where the complex transform takes these places in turn with its own.
        let start = aligned::offset(scratch);
        let (work, scratch) = scratch[start..].split_at_mut(2 * self.inner.length());
        let (work_re, work_im) = work.split_at_mut(self.inner.length());
        if self.length % 2 == 1 {
            work_re[..re.len()].copy_from_slice(re);
            work_im[..im.len()].copy_from_slice(im);
            work_im[0] = 0.0;
            for (mirrored, &re) in work_re.iter_mut().rev().zip(&re[1..]) {
                *mirrored = re;
            }
            for (mirrored, &im) in work_im.iter_mut().rev().zip(&im[1..]) {
                *mirrored = -im;
            }
            self.inner.inverse(work_re, work_im, scratch);
            output.copy_from_slice(work_re);
            return;
        }
        let half = self.length / 2;
        (work_re[0], work_im[0]) = (re[0] + re[half], re[0] - re[half]);
        if half.is_multiple_of(2) {
            (work_re[half / 2], work_im[half / 2]) = (2.0 * re[half / 2], -2.0 * im[half / 2]);
        }
        if let Some(kernels) = self.kernels[1] {
            kernels.join([re, im], self.twiddles.each_ref().map(Vec::as_slice), work_re, work_im);
        } else {
            let (z_re, z_re_mirrored) = work_re[1..].split_at_mut(half / 2);
            let (z_im, z_im_mirrored) = work_im[1..].split_at_mut(half / 2);
            join(
                [&re[1..half], &im[1..half]],
                &self.twiddles,
                z_re,
                z_im,
                z_re_mirrored,
                z_im_mirrored,
            );
        }
        self.inner.inverse(work_re, work_im, scratch);
        let made = self.kernels[1].map_or(0, |kernels| kernels.pairs(work_re, work_im, output));
        // The rest cut off before they are zipped, which the compiler then takes in vectors: skipped after, they went one by
        // one.
        let pairs = &mut output.as_chunks_mut::<2>().0[made..];
        for ([even, odd], (&re, &im)) in pairs.iter_mut().zip(work_re[made..].iter().zip(&work_im[made..])) {
            (*even, *odd) = (re, im);
        }
    }

    /// Panics unless the real numbers, the parts of the bins and the scratch buffer are as long as a
    /// transform takes them.
    fn check(&self, real: &[f64], bins: [&[f64]; 2], scratch: &[f64]) {
        assert_eq!(
            real.len(),
            self.length,
            "the real numbers of a transform of the plan's length"
        );
        for part in bins {
            assert_eq!(part.len(), self.bins(), "the bins of a transform of the plan's length");
        }
        assert!(
            scratch.len() >= self.scratch_length(),
            "a scratch buffer as long as the plan asks"
        );
    }
}

/// The bins k and m − k of the real transform, k from 1 below m/2, from Zₖ and Z₍ₘ₋ₖ₎ at their places,
/// those of m − k in `re_mirrored` and `im_mirrored`, the last first. Each part is an argument of its
/// own, by which the compiler knows that they lie apart.
#[inline(never)]
fn separate(
    re: &mut [f64],
    im: &mut [f64],
    re_mirrored: &mut [f64],
    im_mirrored: &mut [f64],
    [w_re, w_im]: &[Vec<f64>; 2],
) {
    let ahead = re.iter_mut().zip(im);
    let behind = re_mirrored.iter_mut().rev().zip(im_mirrored.iter_mut().rev());
    let twiddles = w_re.iter().zip(w_im);
    for (((a_re, a_im), (b_re, b_im)), (&w_re, &w_im)) in ahead.zip(behind).zip(twiddles) {
        let sum = (*a_re + *b_re, *a_im - *b_im);
        let turned = times((*a_im + *b_im, *b_re - *a_re), (w_re, w_im));
        *a_re = 0.5f64.mul_add(sum.0, turned.0);
        *a_im = 0.5f64.mul_add(sum.1, turned.1);
        *b_re = 0.5f64.mul_add(sum.0, -turned.0);
        *b_im = (-0.5f64).mul_add(sum.1, turned.1);
    }
}

/// 2Zₖ and 2Z₍ₘ₋ₖ₎, k from 1 below m/2, from the bins 1 to m − 1, those of m − k as [`separate`] has them.
#[inline(never)]
fn join(
    [re, im]: [&[f64]; 2],
    [w_re, w_im]: &[Vec<f64>; 2],
    z_re: &mut [f64],
    z_im: &mut [f64],
    z_re_mirrored: &mut [f64],
    z_im_mirrored: &mut [f64],
) {
    let bins = re.iter().zip(im).zip(re.iter().rev().zip(im.iter().rev()));
    let ahead = z_re.iter_mut().zip(z_im);
    let behind = z_re_mirrored.iter_mut().rev().zip(z_im_mirrored.iter_mut().rev());
    let twiddles = w_re.iter().zip(w_im);
    for ((((&a_re, &a_im), (&b_re, &b_im)), ((z_re, z_im), (m_re, m_im))), (&w_re, &w_im)) in
        bins.zip(ahead.zip(behind)).zip(twiddles)
    {
        let sum = (a_re + b_re, a_im - b_im);
        let turned = times((a_re - b_re, a_im + b_im), (w_re, -w_im));
        *z_re = (-2.0f64).mul_add(turned.1, sum.0);
        *z_im = 2.0f64.mul_add(turned.0, sum.1);
        *m_re = 2.0f64.mul_add(turned.1, sum.0);
        *m_im = 2.0f64.mul_add(turned.0, -sum.1);
    }
}

/// How many pairs of bins k and m − k a transform of length 2m has with k from 1 below m/2.
const fn pairs(half: usize) -> usize {
    (half - 1) / 2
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
