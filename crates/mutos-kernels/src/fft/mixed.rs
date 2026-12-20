// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! The complex transform in stages of mixed radices, in Stockham's self-sorting form.
//!
//! n = R₁R₂⋯Rₛ, in the order [`factors`] fixes. Stage i, of radix R = Rᵢ, takes the transforms of
//! length L = R₁⋯Rᵢ₋₁ that the stages before it left, interleaved, and makes those of length L·R: the
//! value at a·L·R + b + r·L, a below n/(L·R), b below L and r below R, is the length-R transform
//! over s of the value at (a + s·n/(L·R))·L + b times the twiddle e^(∓2πi·sb/(L·R)). The values go
//! from one buffer to the other at each stage, every read and write in order, and the last stage
//! leaves the transform in its natural order, with no bit-reversed permutation.
//!
//! The butterflies of radices 2, 3, 4 and 5 are written out; a larger prime p takes the plain sum
//! of p terms, each two fused steps a part. Each stage errs by at most η of its output's 2-norm:
//! the twiddles' products by 2u + μ(1 + 2u), μ = u·(1 + 2⁻⁴⁰) the error of a twiddle, and the
//! butterfly by c(R)·u, c(R) = 1, 4.163332, 2.121321 and 5.774946 for radices 2, 3, 4 and 5 as
//! `scripts/fft_constants.py` derives them, and 2√((p − 1)(3p − 1)) for the plain sum of a prime p.
//! As each stage's map is √R times a unitary one, the stages' errors compound to
//! ε = ∏(1 + ηᵢ) − 1 of the transform's 2-norm, √n·‖x‖₂.

use std::collections::TryReserveError;

use super::{Complex, ErrorBound, MU, TINY, U, raised, turns};
use crate::dd::exact_f64;

/// The radices of a transform of length n, in the order of its stages: as many 4s as divide it,
/// then a 2 where one is left, then its 3s and its 5s, then its other prime factors from the least.
#[must_use]
pub fn factors(n: usize) -> Vec<usize> {
    let mut radices = Vec::new();
    let mut rest = n;
    while rest.is_multiple_of(4) {
        radices.push(4);
        rest /= 4;
    }
    if rest.is_multiple_of(2) {
        radices.push(2);
        rest /= 2;
    }
    for radix in [3, 5] {
        while rest.is_multiple_of(radix) {
            radices.push(radix);
            rest /= radix;
        }
    }
    let mut p = 7;
    while p <= rest / p {
        while rest.is_multiple_of(p) {
            radices.push(p);
            rest /= p;
        }
        p += 2;
    }
    if rest > 1 {
        radices.push(rest);
    }
    radices
}

/// The count of operations of a transform of length n in stages of `radices`, per number: for
/// each stage, the twiddles' products, 4 operations each for (R − 1)/R of the numbers, and the
/// butterfly's, 2, 14/3, 4 and 36/5 for radices 2, 3, 4 and 5, and 4(p − 1) for the plain sum of a
/// prime p. It compares plans; it is never measured.
#[must_use]
pub fn cost(n: usize, radices: &[usize]) -> f64 {
    let per_number: f64 = radices
        .iter()
        .map(|&radix| {
            let r = float(radix);
            let butterfly = match radix {
                2 => 2.0,
                3 => 14.0 / 3.0,
                4 => 4.0,
                5 => 36.0 / 5.0,
                _ => 4.0 * (r - 1.0),
            };
            4.0 * (r - 1.0) / r + butterfly
        })
        .sum();
    float(n) * per_number
}

/// `n` as a binary64, which holds every length of a transform exactly.
fn float(n: usize) -> f64 {
    exact_f64(u64::try_from(n).expect("a length that fits in 64 bits"))
}

/// The plan of a transform in stages.
#[derive(Debug)]
pub struct Mixed {
    /// The length of the transform.
    length: usize,
    /// The radices of the stages, in order.
    radices: Vec<usize>,
    /// The stages, in order.
    stages: Vec<Stage>,
    /// The scratch buffer that running takes: the other buffer of the stages, and the inputs and
    /// outputs of the plain sum of the largest prime radix.
    scratch: usize,
    /// ε, the bound of the error relative to the transform's 2-norm.
    epsilon: f64,
    /// The bound of what underflow adds.
    floor: f64,
}

/// One stage of radix R, taking the transforms of length `span` to those of length `span`·R.
#[derive(Debug)]
struct Stage {
    /// R.
    radix: usize,
    /// The length of the transforms that the stage takes.
    span: usize,
    /// e^(−2πi·sb/(span·R)) for b from 0 to span − 1 and s from 1 to R − 1, s the faster.
    twiddles: Vec<Complex>,
    /// The butterfly's constants: sin 2π/3 for radix 3; cos 2π/5, sin 2π/5, cos 4π/5 and sin 4π/5
    /// for radix 5; e^(−2πik/p) for k from 0 to p − 1 for the plain sum of a prime p.
    roots: Vec<f64>,
}

impl Mixed {
    /// The plan of the transform of length n in stages of `radices` ([`factors`]).
    ///
    /// # Errors
    ///
    /// If the plan's memory cannot be had.
    pub fn new(n: usize, radices: &[usize]) -> Result<Self, TryReserveError> {
        let table = turns::twiddles(u64::try_from(n).expect("a length that fits in 64 bits"))?;
        let mut stages = Vec::new();
        stages.try_reserve_exact(radices.len())?;
        let mut span = 1;
        let mut largest_plain = 0;
        for &radix in radices {
            // e^(−2πi·sb/(span·R)) is the n-th root's power s·b·n/(span·R), below n.
            let groups = n / (span * radix);
            let mut twiddles = Vec::new();
            twiddles.try_reserve_exact((radix - 1) * span)?;
            for b in 0..span {
                for s in 1..radix {
                    twiddles.push(table[s * b * groups]);
                }
            }
            let roots = roots(radix)?;
            if radix > 5 {
                largest_plain = largest_plain.max(radix);
            }
            stages.push(Stage {
                radix,
                span,
                twiddles,
                roots,
            });
            span *= radix;
        }
        let mut owned = Vec::new();
        owned.try_reserve_exact(radices.len())?;
        owned.extend_from_slice(radices);
        let (epsilon, floor) = error(n, radices);
        Ok(Self {
            length: n,
            radices: owned,
            stages,
            scratch: n + 2 * largest_plain,
            epsilon,
            floor,
        })
    }

    /// The length of the transform.
    pub fn length(&self) -> usize {
        self.length
    }

    /// The radices of the stages.
    pub fn radices(&self) -> &[usize] {
        &self.radices
    }

    /// The scratch buffer that [`run`](Self::run) takes.
    pub fn scratch_length(&self) -> usize {
        self.scratch
    }

    /// ε, the bound of the error relative to the transform's 2-norm.
    pub fn epsilon(&self) -> f64 {
        self.epsilon
    }

    /// The bound of what underflow adds.
    pub fn floor(&self) -> f64 {
        self.floor
    }

    /// The bound of the error relative to the input's 2-norm: ε times √n, the transform's norm.
    pub fn bound(&self) -> ErrorBound {
        ErrorBound {
            scale: raised(self.epsilon * float(self.length).sqrt()),
            floor: self.floor,
        }
    }

    /// The transform of `data`, forward or inverse, in place.
    pub fn run(&self, inverse: bool, data: &mut [Complex], scratch: &mut [Complex]) {
        let (buffer, temporaries) = scratch.split_at_mut(self.length);
        let mut in_data = true;
        for stage in &self.stages {
            if in_data {
                stage.run(inverse, data, buffer, temporaries);
            } else {
                stage.run(inverse, buffer, data, temporaries);
            }
            in_data = !in_data;
        }
        if !in_data {
            data.copy_from_slice(buffer);
        }
    }
}

/// The butterfly's constants for `radix` ([`Stage::roots`]), each rounded once from double-double.
fn roots(radix: usize) -> Result<Vec<f64>, TryReserveError> {
    let mut roots = Vec::new();
    match radix {
        2 | 4 => {}
        3 => roots.push(turns::cos_sin_turns(1, 3).1),
        5 => {
            let (c1, s1) = turns::cos_sin_turns(1, 5);
            let (c2, s2) = turns::cos_sin_turns(2, 5);
            roots.extend_from_slice(&[c1, s1, c2, s2]);
        }
        p => {
            let n = u64::try_from(p).expect("a radix that fits in 64 bits");
            roots.try_reserve_exact(2 * p)?;
            for k in 0..n {
                let (cosine, sine) = turns::cos_sin_turns(k, n);
                roots.extend_from_slice(&[cosine, -sine + 0.0]);
            }
        }
    }
    Ok(roots)
}

/// c(R), the error of the butterfly of `radix` in units of u of its output's 2-norm: those that
/// `scripts/fft_constants.py` derives for radices 2, 3, 4 and 5, rounded up, and
/// 2√((p − 1)(3p − 1)) for the plain sum of a prime p.
fn butterfly_constant(radix: usize) -> f64 {
    match radix {
        2 => 1.0,
        3 => 4.163_332,
        4 => 2.121_321,
        5 => 5.774_946,
        p => {
            let p = float(p);
            2.0 * ((p - 1.0) * (3.0 * p - 1.0)).sqrt()
        }
    }
}

/// ε and the floor of a transform of length n in stages of `radices`.
///
/// Each stage's η is 2u + μ(1 + 2u) for its twiddles' products and c(R)·u of its output, the latter
/// raised by the twiddles' error and by 2⁻³⁰ for the terms of second order; ε = ∏(1 + ηᵢ) − 1 is
/// summed as ε ← ε + η + εη, which cancels nothing. Each rounding below the normal numbers adds at
/// most 2⁻¹⁰⁷⁵ absolutely, which a stage's twiddles and butterflies carry to its output as at most
/// 64R·√n·2⁻¹⁰⁷⁵ in the 2-norm and the later stages grow by at most √n: the floor is
/// n·ΣR·2⁻¹⁰⁶⁹.
fn error(n: usize, radices: &[usize]) -> (f64, f64) {
    let twiddle = 2.0 * U + MU * (1.0 + 2.0 * U);
    let mut epsilon: f64 = 0.0;
    for &radix in radices {
        let eta = twiddle + butterfly_constant(radix) * U * (1.0 + twiddle) * (1.0 + 2.0f64.powi(-30));
        epsilon = epsilon + eta + epsilon * eta;
    }
    let sum: usize = radices.iter().sum();
    // 2⁻¹⁰⁶⁹ is 32 of the least subnormal; the product rounds by at most half of one, which the
    // one added covers.
    let floor = float(n) * float(sum) * 32.0 * TINY + TINY;
    (raised(epsilon), raised(floor))
}

impl Stage {
    /// The stage, from `source` to `target`.
    fn run(&self, inverse: bool, source: &[Complex], target: &mut [Complex], temporaries: &mut [Complex]) {
        let radix = self.radix;
        let span = self.span;
        let groups = source.len() / (span * radix);
        let stride = groups * span;
        for a in 0..groups {
            for b in 0..span {
                let from = a * span + b;
                let to = a * span * radix + b;
                match radix {
                    2 => {
                        let v = [source[from], self.twiddled(source[from + stride], b, 1, inverse)];
                        target[to] = v[0].add(v[1]);
                        target[to + span] = v[0].sub(v[1]);
                    }
                    3 => {
                        let v = [
                            source[from],
                            self.twiddled(source[from + stride], b, 1, inverse),
                            self.twiddled(source[from + 2 * stride], b, 2, inverse),
                        ];
                        let y = radix_3(v, self.roots[0], inverse);
                        for (r, value) in y.into_iter().enumerate() {
                            target[to + r * span] = value;
                        }
                    }
                    4 => {
                        let v = [
                            source[from],
                            self.twiddled(source[from + stride], b, 1, inverse),
                            self.twiddled(source[from + 2 * stride], b, 2, inverse),
                            self.twiddled(source[from + 3 * stride], b, 3, inverse),
                        ];
                        let y = radix_4(v, inverse);
                        for (r, value) in y.into_iter().enumerate() {
                            target[to + r * span] = value;
                        }
                    }
                    5 => {
                        let mut v = [source[from]; 5];
                        for (s, value) in v.iter_mut().enumerate().skip(1) {
                            *value = self.twiddled(source[from + s * stride], b, s, inverse);
                        }
                        let y = radix_5(v, &self.roots, inverse);
                        for (r, value) in y.into_iter().enumerate() {
                            target[to + r * span] = value;
                        }
                    }
                    p => {
                        let (inputs, outputs) = temporaries[..2 * p].split_at_mut(p);
                        inputs[0] = source[from];
                        for (s, value) in inputs.iter_mut().enumerate().skip(1) {
                            *value = self.twiddled(source[from + s * stride], b, s, inverse);
                        }
                        plain(inputs, outputs, &self.roots, inverse);
                        for (r, &value) in outputs.iter().enumerate() {
                            target[to + r * span] = value;
                        }
                    }
                }
            }
        }
    }

    /// `v` times the twiddle of b and s, conjugated where `inverse`; v itself where b is 0, whose
    /// twiddles are 1, so that the first value of every group is taken exactly.
    #[inline]
    fn twiddled(&self, v: Complex, b: usize, s: usize, inverse: bool) -> Complex {
        if b == 0 {
            v
        } else {
            v.mul(self.twiddles[b * (self.radix - 1) + s - 1], inverse)
        }
    }
}

/// ±i·v: −i·v forward and i·v inverse, exactly.
#[inline]
fn rotate(v: Complex, inverse: bool) -> Complex {
    if inverse { v.times_i() } else { v.times_minus_i() }
}

/// The butterfly of radix 3: s = v₁ + v₂, d = v₁ − v₂, y₀ = v₀ + s, t = v₀ − s/2 in one fused step,
/// u = sin(2π/3)·d, and y₁, y₂ = t ± (∓i)u.
#[inline]
fn radix_3(v: [Complex; 3], sine: f64, inverse: bool) -> [Complex; 3] {
    let sum = v[1].add(v[2]);
    let difference = v[1].sub(v[2]);
    let t = Complex::new((-0.5f64).mul_add(sum.re, v[0].re), (-0.5f64).mul_add(sum.im, v[0].im));
    let u = rotate(difference.scale(sine), inverse);
    [v[0].add(sum), t.add(u), t.sub(u)]
}

/// The butterfly of radix 4: t₀ = v₀ + v₂, t₁ = v₀ − v₂, t₂ = v₁ + v₃, t₃ = v₁ − v₃, then
/// y₀ = t₀ + t₂, y₂ = t₀ − t₂, and y₁, y₃ = t₁ ± (∓i)t₃.
#[inline]
fn radix_4(v: [Complex; 4], inverse: bool) -> [Complex; 4] {
    let t0 = v[0].add(v[2]);
    let t1 = v[0].sub(v[2]);
    let t2 = v[1].add(v[3]);
    let t3 = rotate(v[1].sub(v[3]), inverse);
    [t0.add(t2), t1.add(t3), t0.sub(t2), t1.sub(t3)]
}

/// The butterfly of radix 5, c₁, s₁, c₂ and s₂ the cosines and sines of 2π/5 and 4π/5:
/// a₁ = v₁ + v₄, b₁ = v₁ − v₄, a₂ = v₂ + v₃, b₂ = v₂ − v₃, y₀ = (v₀ + a₁) + a₂;
/// t₁ = c₂a₂ + (c₁a₁ + v₀) and t₂ = c₁a₂ + (c₂a₁ + v₀), each a fused step;
/// u₁ = s₂b₂ + s₁b₁ and u₂ = −s₁b₂ + s₂b₁, the first product of each rounded;
/// y₁, y₄ = t₁ ± (∓i)u₁ and y₂, y₃ = t₂ ± (∓i)u₂.
#[inline]
fn radix_5(v: [Complex; 5], roots: &[f64], inverse: bool) -> [Complex; 5] {
    let (c1, s1, c2, s2) = (roots[0], roots[1], roots[2], roots[3]);
    let a1 = v[1].add(v[4]);
    let b1 = v[1].sub(v[4]);
    let a2 = v[2].add(v[3]);
    let b2 = v[2].sub(v[3]);
    let y0 = v[0].add(a1).add(a2);
    let t1 = Complex::new(
        c2.mul_add(a2.re, c1.mul_add(a1.re, v[0].re)),
        c2.mul_add(a2.im, c1.mul_add(a1.im, v[0].im)),
    );
    let t2 = Complex::new(
        c1.mul_add(a2.re, c2.mul_add(a1.re, v[0].re)),
        c1.mul_add(a2.im, c2.mul_add(a1.im, v[0].im)),
    );
    let u1 = rotate(
        Complex::new(s2.mul_add(b2.re, s1 * b1.re), s2.mul_add(b2.im, s1 * b1.im)),
        inverse,
    );
    let u2 = rotate(
        Complex::new((-s1).mul_add(b2.re, s2 * b1.re), (-s1).mul_add(b2.im, s2 * b1.im)),
        inverse,
    );
    [y0, t1.add(u1), t2.add(u2), t2.sub(u2), t1.sub(u1)]
}

/// The plain sum of a prime radix p: yᵣ = v₀ + Σₛ w^(rs)·vₛ over s ≥ 1, w = e^(∓2πi/p), each term
/// added in two fused steps a part, s from 1 up.
fn plain(inputs: &[Complex], outputs: &mut [Complex], roots: &[f64], inverse: bool) {
    let p = inputs.len();
    for (r, output) in outputs.iter_mut().enumerate() {
        let mut re = inputs[0].re;
        let mut im = inputs[0].im;
        for (s, v) in inputs.iter().enumerate().skip(1) {
            let k = (r * s) % p;
            let c = roots[2 * k];
            let d = if inverse { -roots[2 * k + 1] } else { roots[2 * k + 1] };
            re = (-d).mul_add(v.im, c.mul_add(v.re, re));
            im = d.mul_add(v.re, c.mul_add(v.im, im));
        }
        *output = Complex::new(re, im);
    }
}
