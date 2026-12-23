// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The complex transform in stages of mixed radices, in Stockham's self-sorting form.
//!
//! n = R₁R₂⋯Rₛ, in the order [`factors`] fixes. Stage i, of radix R = Rᵢ, takes the transforms of
//! length L = R₁⋯Rᵢ₋₁ that the stages before it left, interleaved, and makes those of length L·R: the
//! value at a·L·R + b + r·L, a below n/(L·R), b below L and r below R, is the length-R transform
//! over s of the value at (a + s·n/(L·R))·L + b times the twiddle e^(−2πi·sb/(L·R)). The values go
//! from one buffer to the other at each stage, every read and write in order, and the last stage
//! leaves the transform in its natural order, with no bit-reversed permutation.
//!
//! The numbers between the stages lie in blocks of W, which the stages' loops (`stages`) take as
//! vectors, the first R₁ places of each holding numbers and the others zeros: W is 8 for a first
//! radix of 8, 7 or 5, 4 for one of 4 or 3, 2 for 2, and 1 for a greater prime. Every operation runs
//! in each lane of a block alike, so that the vectors change no result.
//!
//! Blocks of 8 go through the kernels in assembly (`arch::stages`) where the plan's level has one for the radix, by
//! the same operations. They may also lie in the caller's own arrays, half of them in each: where a stage of an even
//! radix takes them from there, a transform goes back and forth between these and one buffer rather than two, and more
//! of its numbers stay in the cache.
//!
//! Each stage errs by at most η of its output's 2-norm: the twiddles' products, which the first
//! stage has none of, by 2u + μ(1 + 2u), μ = u·(1 + 2⁻⁴⁰) the error of a twiddle, and the butterfly
//! by c(R)·u, c(R) = 1, 2 and 4.615715 for radices 2, 4 and 8, 4.163332, 5.774946 and 7.399778 for
//! 3, 5 and 7, and [`prime_constant`] for a greater prime, as `scripts/fft_constants.py` derives
//! them. As each stage's map is √R times a unitary one, the stages' errors compound to
//! ε = ∏(1 + ηᵢ) − 1 of the transform's 2-norm, √n·‖x‖₂.

use std::collections::TryReserveError;

use super::stages::{self, Block, Eight, Four, Odd, Prime, Radix, Two};
use super::{ErrorBound, MU, TINY, U, raised, turns};
use crate::aligned::{self, LINE, Table};
use crate::arch;
use crate::dd::exact_f64;
use crate::level::Level;

/// How many numbers lie between the two buffers of the stages, forty-one cache lines: a processor that
/// finds an earlier write by the last 12 bits of its address takes a write at the same place of a
/// buffer that starts 4096 bytes away, or a multiple of it, for one to the number that it reads. So
/// a write comes about half a page after the read of the same step, where all outputs of a stage lie whole pages
/// apart, and half of 1 KB where they lie as much apart: of the distances timed in the stage of radix 4, those from
/// 1600 to 3136 bytes were the fastest on every processor with AVX-512, and 64 bytes either way the slowest on AMD's.
const APART: usize = 41 * LINE;

/// The radices of a transform of length n, at least 1, in the order of its stages. Of its factors 2,
/// as many 8s as leave a power of 4 over, and then the 4s, at most two; where there are 1 or 4 of
/// them, for which that leaves no 8 or a first radix of 4, a 2 after the 8. Then its other prime
/// factors from the least. Where there are fewer than two factors 2, the greatest of the factors 7, 5
/// and 3 comes first of all, as the first radix is how many numbers a block holds.
#[must_use]
pub fn factors(n: usize) -> Vec<usize> {
    let twos = n.trailing_zeros();
    let (eights, fours, two) = match (twos / 3, twos % 3) {
        (eights @ (0 | 1), 1) => (eights, 0, 1),
        (eights, 1) => (eights - 1, 2, 0),
        (eights, 2) => (eights, 1, 0),
        (eights, _) => (eights, 0, 0),
    };
    let mut radices = Vec::new();
    for (radix, count) in [(8, eights), (4, fours), (2, two)] {
        radices.extend((0..count).map(|_| radix));
    }
    let mut rest = n >> twos;
    let mut p = 3;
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
    if twos < 2
        && let Some(place) = [7, 5, 3]
            .iter()
            .find_map(|p| radices.iter().position(|radix| radix == p))
    {
        radices[..=place].rotate_right(1);
    }
    radices
}

/// The count of operations of a transform of length n in stages of `radices`, by vectors of 4: for
/// each stage but the first, the twiddles' products, 4 operations each for (R − 1)/R of the numbers,
/// and for each the butterfly's, per number 2, 4 and 13/2 for radices 2, 4 and 8, and (10h + 4h²)/p,
/// h = (p − 1)/2, for an odd p; and all of them as many times over as the vectors of a block have
/// places for each number that it holds. It compares plans; it is never measured.
#[must_use]
pub fn cost(n: usize, radices: &[usize]) -> f64 {
    let per_number: f64 = radices
        .iter()
        .enumerate()
        .map(|(stage, &radix)| {
            let r = float(radix);
            let half = float(radix / 2);
            let butterfly = match radix {
                2 => 2.0,
                4 => 4.0,
                8 => 6.5,
                _ => (10.0 * half + 4.0 * half * half) / r,
            };
            let twiddles = if stage == 0 { 0.0 } else { 4.0 * (r - 1.0) / r };
            twiddles + butterfly
        })
        .sum();
    let (_, used) = block(radices);
    float(n) * per_number * float(used.next_multiple_of(4)) / float(used)
}

/// W, how many places a block has for a transform in stages of `radices`, and how many of them hold
/// numbers.
fn block(radices: &[usize]) -> (usize, usize) {
    match radices.first() {
        Some(&radix @ (8 | 7 | 5)) => (8, radix),
        Some(&radix @ (4 | 3)) => (4, radix),
        Some(2) => (2, 2),
        _ => (1, 1),
    }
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
    /// How many numbers a block holds ([`block`]).
    used: usize,
    /// The constants of the first stage's butterfly ([`Stage::roots`]), where that makes the blocks.
    first: Vec<f64>,
    /// The stages, in order, but the first where it makes the blocks.
    stages: Vec<Stage>,
    /// The scratch buffer that running takes: a buffer of the numbers, a second one where a stage
    /// takes them from one to the other, and the blocks of the largest radix above 7.
    scratch: usize,
    /// ε, the bound of the error relative to the transform's 2-norm.
    epsilon: f64,
    /// The bound of what underflow adds.
    floor: f64,
    /// The numbers of a buffer.
    buffer: usize,
    /// The first stage by a kernel, where it is of radix 8 and the plan's level has one for so many butterflies.
    kernel: Option<arch::FirstStage>,
    /// Whether the kernels serve inputs of two arrays, and not those of pairs alone.
    apart: bool,
}

/// One stage of radix R, taking the transforms of a span L to those of L·R.
#[derive(Debug)]
struct Stage {
    /// R.
    radix: usize,
    /// How many blocks of each input a group takes, and how many groups there are.
    span: usize,
    groups: usize,
    /// e^(−2πi·sb/(L·R)) for b from 0 to L − 1, a block for as many of them as a block of the numbers
    /// holds, and s from 1 to R − 1, s the faster.
    twiddles: Table,
    /// cos 2πk/p and then sin 2πk/p for k from 0 to p − 1, of an odd radix p.
    roots: Vec<f64>,
    /// The stage by a kernel, for blocks of 8, where the plan's level has one for the radix.
    kernel: Option<arch::LaterStage>,
}

impl Mixed {
    /// The plan of the transform of length n in stages of `radices` ([`factors`]).
    ///
    /// # Errors
    ///
    /// If the plan's memory cannot be had.
    pub fn new(n: usize, radices: &[usize]) -> Result<Self, TryReserveError> {
        let table = turns::twiddles(u64::try_from(n).expect("a length that fits in 64 bits"))?;
        let (width, used) = block(radices);
        let mut stages = Vec::new();
        stages.try_reserve_exact(radices.len())?;
        let mut span = used;
        for &radix in &radices[usize::from(used > 1)..] {
            // e^(−2πi·sb/(L·R)) is the n-th root's power s·b·n/(L·R), below n; a place without a number
            // has none.
            let groups = n / (span * radix);
            let blocks = (0..span / used).flat_map(|b| (1..radix).map(move |s| (b, s)));
            let numbers = blocks.flat_map(|(b, s)| {
                let powers = (0..width).map(move |lane| (lane < used).then_some(s * (b * used + lane) * groups));
                let (cosines, sines) = (powers.clone(), powers);
                cosines
                    .map(|power| power.map_or(0.0, |power| table[power].re))
                    .chain(sines.map(|power| power.map_or(0.0, |power| table[power].im)))
            });
            stages.push(Stage {
                radix,
                span: span / used,
                groups,
                twiddles: Table::new(2 * (radix - 1) * (span / used) * width, numbers)?,
                roots: roots(radix)?,
                kernel: None,
            });
            span *= radix;
        }
        let mut owned = Vec::new();
        owned.try_reserve_exact(radices.len())?;
        owned.extend_from_slice(radices);
        let buffer = 2 * (n / used) * width;
        let buffers = if stages.len() > usize::from(used == width) {
            2 * buffer + APART
        } else {
            buffer
        };
        let spare = radices.iter().copied().filter(|&radix| radix > 8).max().unwrap_or(0);
        let (epsilon, floor) = error(n, radices);
        Ok(Self {
            length: n,
            radices: owned,
            used,
            first: if used > 1 { roots(used)? } else { Vec::new() },
            stages,
            scratch: LINE - 1 + buffers + 2 * width * spare,
            epsilon,
            floor,
            buffer,
            kernel: None,
            apart: false,
        })
    }

    /// The stages by the kernels of this level, or by the portable forms where it has none.
    pub fn set(&mut self, level: Level) {
        let (width, used) = block(&self.radices);
        self.apart = self.length >= arch::least(level);
        self.kernel = (used == 8)
            .then(|| arch::FirstStage::new(level, self.length / 8))
            .flatten();
        for stage in &mut self.stages {
            stage.kernel = (width == 8)
                .then(|| arch::LaterStage::new(level, stage.radix, stage.span, stage.groups))
                .flatten();
        }
    }

    /// The length of the transform.
    pub fn length(&self) -> usize {
        self.length
    }

    /// The radices of the stages.
    pub fn radices(&self) -> &[usize] {
        &self.radices
    }

    /// How many numbers the scratch buffer of [`run`](Self::run) holds.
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

    /// The transform of re + i·im, in place.
    pub fn run(&self, re: &mut [f64], im: &mut [f64], scratch: &mut [f64]) {
        let first = || prime(self.used, &self.first);
        // The second of the constants: as many butterflies side by side as took the least time with
        // AVX2, of the counts for which the compiler makes vectors of them on every system.
        match self.used {
            8 => self.in_blocks::<8, 4, 8, 7>(Eight, re, im, scratch),
            7 => self.in_blocks::<8, 4, 7, 6>(Odd::<7>::new(first()), re, im, scratch),
            5 => self.in_blocks::<8, 8, 5, 4>(Odd::<5>::new(first()), re, im, scratch),
            4 => self.in_blocks::<4, 16, 4, 3>(Four, re, im, scratch),
            3 => self.in_blocks::<4, 16, 3, 2>(Odd::<3>::new(first()), re, im, scratch),
            2 => self.in_blocks::<2, 32, 2, 1>(Two, re, im, scratch),
            _ => {
                let buffers = self.buffers::<1>(scratch);
                for (y, (&re, &im)) in buffers[0].iter_mut().zip(re.iter().zip(&*im)) {
                    *y = [[re], [im]];
                }
                self.rest::<1, 1>(buffers, re, im, false);
            }
        }
    }

    /// The transform of the numbers whose real and imaginary parts are the `pairs`, in turn, into re + i·im. The result is
    /// `false`, and nothing is written, where the plan has no kernel that takes them so.
    pub fn run_pairs(&self, pairs: &[f64], re: &mut [f64], im: &mut [f64], scratch: &mut [f64]) -> bool {
        let Some(kernel) = &self.kernel else {
            return false;
        };
        let buffers = self.buffers::<8>(scratch);
        kernel.run(arch::Inputs::Pairs(pairs), numbers_of_mut(buffers[0]));
        self.rest::<8, 8>(buffers, re, im, true);
        true
    }

    /// The transform whose first stage, of `radix`, makes the blocks of the others, L of them at a
    /// time.
    fn in_blocks<const W: usize, const L: usize, const R: usize, const M: usize>(
        &self,
        radix: impl Radix<R, M>,
        re: &mut [f64],
        im: &mut [f64],
        scratch: &mut [f64],
    ) {
        let buffers = self.buffers::<W>(scratch);
        match &self.kernel {
            Some(kernel) if W == 8 && R == 8 && self.apart => {
                kernel.run(arch::Inputs::Apart(re, im), numbers_of_mut(buffers[0]));
            }
            _ => stages::first::<W, L, R, M, _>(radix, re, im, buffers[0]),
        }
        self.rest::<W, R>(buffers, re, im, self.apart);
    }

    /// The two buffers of the numbers, the second empty where no stage takes it, and the blocks of a
    /// radix above 7.
    fn buffers<'a, const W: usize>(&self, scratch: &'a mut [f64]) -> [&'a mut [Block<W>]; 3] {
        let start = aligned::offset(scratch);
        let scratch = &mut scratch[start..];
        let (first, rest) = scratch.split_at_mut(self.buffer);
        let (second, spare) = if self.stages.len() > usize::from(self.used == W) {
            rest[APART..].split_at_mut(self.buffer)
        } else {
            rest.split_at_mut(0)
        };
        [first, second, spare].map(|numbers| numbers.as_chunks_mut::<W>().0.as_chunks_mut::<2>().0)
    }

    /// The stages after the first, from one buffer to the other, and the last of them to re and im
    /// where the blocks hold W numbers; else the R numbers of each block after them: by their kernels, or all by the
    /// portable forms.
    fn rest<const W: usize, const R: usize>(
        &self,
        buffers: [&mut [Block<W>]; 3],
        re: &mut [f64],
        im: &mut [f64],
        kernels: bool,
    ) {
        let [mut from, mut to, spare] = buffers;
        let (last, between) = match self.stages.split_last() {
            Some((last, between)) if R == W => (Some(last), between),
            _ => (None, &self.stages[..]),
        };
        let mut stages_left = between.iter();
        while let Some(stage) = stages_left.next() {
            let Some(kernel) = stage.kernel.as_ref().filter(|_| kernels) else {
                stage.middle(from, to, spare);
                std::mem::swap(&mut from, &mut to);
                continue;
            };
            let inputs = halves(stage.radix, numbers_of(from));
            // By way of re and im, half of the blocks in each, where the next stage takes them from there: of an even radix,
            // which makes the groups here an even number too. Full blocks take as many places as the numbers, and the
            // vectors are to lie across no two lines there either.
            let next = stages_left
                .as_slice()
                .first()
                .filter(|next| R == W && next.radix % 2 == 0 && aligned::offset(re) == 0 && aligned::offset(im) == 0);
            if let Some((next, next_kernel)) = next.and_then(|next| Some((next, next.kernel.as_ref()?))) {
                kernel.middle(stage.constants(), inputs, [&mut *re, &mut *im]);
                next_kernel.middle(next.constants(), [re, im], [numbers_of_mut(from), &mut []]);
                stages_left.next();
            } else {
                kernel.middle(stage.constants(), inputs, [numbers_of_mut(to), &mut []]);
                std::mem::swap(&mut from, &mut to);
            }
        }
        match last {
            Some(last) => match last.kernel.as_ref().filter(|_| kernels) {
                Some(kernel) => kernel.last(last.constants(), halves(last.radix, numbers_of(from)), re, im),
                None => last.last(from, re, im, spare),
            },
            None => stages::unpack::<W, R>(from, re, im),
        }
    }
}

/// The numbers of these blocks.
fn numbers_of<const W: usize>(blocks: &[Block<W>]) -> &[f64] {
    blocks.as_flattened().as_flattened()
}

/// The numbers of these blocks, to write to.
fn numbers_of_mut<const W: usize>(blocks: &mut [Block<W>]) -> &mut [f64] {
    blocks.as_flattened_mut().as_flattened_mut()
}

/// The inputs of a stage of `radix`, as the kernels take them: the first half of them and the second, or, of an odd radix,
/// all of them.
fn halves(radix: usize, numbers: &[f64]) -> [&[f64]; 2] {
    let parts = if radix.is_multiple_of(2) { 2 } else { 1 };
    let (near, far) = numbers.split_at(numbers.len() / parts);
    [near, far]
}

/// The constants of the butterfly of `radix` out of its `roots` ([`Stage::roots`]).
fn prime(radix: usize, roots: &[f64]) -> Prime<'_> {
    let (cosines, sines) = roots.split_at(radix);
    Prime { cosines, sines }
}

/// The butterfly's constants for `radix` ([`Stage::roots`]), each rounded once from double-double.
fn roots(radix: usize) -> Result<Vec<f64>, TryReserveError> {
    let mut roots = Vec::new();
    if radix % 2 == 1 {
        let n = u64::try_from(radix).expect("a radix that fits in 64 bits");
        roots.try_reserve_exact(2 * radix)?;
        roots.extend((0..n).map(|k| turns::cos_sin_turns(k, n).0));
        roots.extend((0..n).map(|k| turns::cos_sin_turns(k, n).1));
    }
    Ok(roots)
}

/// c(R), the error of the butterfly of `radix` in units of u of its output's 2-norm, as
/// `scripts/fft_constants.py` derives it, rounded up.
fn butterfly_constant(radix: usize) -> f64 {
    match radix {
        2 => 1.0,
        3 => 4.163_332,
        4 => 2.0,
        5 => 5.774_946,
        7 => 7.399_778,
        8 => 4.615_715,
        p => prime_constant(p),
    }
}

/// c(p) of a prime p above 7: ‖G‖₂‖W‖₂/√p with ‖G‖₂² ≤ 5p/2 − 1 and
/// ‖W‖₂² ≤ 2 + 1/(2 sin²(π/(2p + 4))) + p(p − 1)/4 + 3p/2, G the ways by which the butterfly's
/// roundings reach its outputs and W the values that they round, as `scripts/fft_constants.py`
/// derives them. The sine is taken as x(1 − x²/6), at most itself.
fn prime_constant(p: usize) -> f64 {
    let p = float(p);
    let angle = std::f64::consts::PI / (2.0 * p + 4.0);
    let sine = angle * (1.0 - angle * angle / 6.0);
    let g = 2.5 * p - 1.0;
    let w = 2.0 + 0.5 / (sine * sine) + p * (p - 1.0) / 4.0 + 1.5 * p;
    raised((g * w / p).sqrt())
}

/// ε and the floor of a transform of length n in stages of `radices`.
///
/// Each stage's η is 2u + μ(1 + 2u) for its twiddles' products, which the first has none of, and
/// c(R)·u of its output, the latter raised by the twiddles' error and by 2⁻³⁰ for the terms of
/// second order; ε = ∏(1 + ηᵢ) − 1 is summed as ε ← ε + η + εη, which cancels nothing. Each rounding
/// below the normal numbers adds at most 2⁻¹⁰⁷⁵ absolutely, which a stage's twiddles and butterflies
/// carry to its output as at most 64R·√n·2⁻¹⁰⁷⁵ in the 2-norm and the later stages grow by at most
/// √n: the floor is n·ΣR·2⁻¹⁰⁶⁹.
fn error(n: usize, radices: &[usize]) -> (f64, f64) {
    let mut epsilon: f64 = 0.0;
    for (stage, &radix) in radices.iter().enumerate() {
        let twiddle = if stage == 0 {
            0.0
        } else {
            2.0 * U + MU * (1.0 + 2.0 * U)
        };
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
    /// The twiddles, in blocks.
    fn blocks<const W: usize>(&self) -> &[Block<W>] {
        self.twiddles.numbers().as_chunks::<W>().0.as_chunks::<2>().0
    }

    /// The twiddles and the roots, as a kernel takes them.
    fn constants(&self) -> [&[f64]; 2] {
        [self.twiddles.numbers(), &self.roots]
    }

    /// The butterfly's constants.
    fn prime(&self) -> Prime<'_> {
        prime(self.radix, &self.roots)
    }

    /// The stage, between two others. The radices that no plan has after the first in blocks of W are
    /// not compiled for them: 4 and 8 but in blocks of 8, and any below 11 in blocks of 1.
    fn middle<const W: usize>(&self, x: &[Block<W>], y: &mut [Block<W>], spare: &mut [Block<W>]) {
        let w = self.blocks::<W>();
        match self.radix {
            2 if W > 2 => stages::middle(Two, w, x, y),
            4 if W == 8 => stages::middle(Four, w, x, y),
            8 if W == 8 => stages::middle(Eight, w, x, y),
            3 if W > 2 => stages::middle(Odd::<3>::new(self.prime()), w, x, y),
            5 if W > 2 => stages::middle(Odd::<5>::new(self.prime()), w, x, y),
            7 if W > 2 => stages::middle(Odd::<7>::new(self.prime()), w, x, y),
            _ => stages::odd(self.prime(), w, x, spare, |place, block| y[place] = *block),
        }
    }

    /// The stage, the last one, to re and im, as [`middle`](Self::middle).
    fn last<const W: usize>(&self, x: &[Block<W>], re: &mut [f64], im: &mut [f64], spare: &mut [Block<W>]) {
        let w = self.blocks::<W>();
        match self.radix {
            2 if W > 2 => stages::last(Two, w, x, re, im),
            4 if W == 8 => stages::last(Four, w, x, re, im),
            8 if W == 8 => stages::last(Eight, w, x, re, im),
            3 if W > 2 => stages::last(Odd::<3>::new(self.prime()), w, x, re, im),
            5 if W > 2 => stages::last(Odd::<5>::new(self.prime()), w, x, re, im),
            7 if W > 2 => stages::last(Odd::<7>::new(self.prime()), w, x, re, im),
            _ => {
                let (re, im) = (re.as_chunks_mut::<W>().0, im.as_chunks_mut::<W>().0);
                stages::odd(self.prime(), w, x, spare, |place, block| {
                    re[place] = block[0];
                    im[place] = block[1];
                });
            }
        }
    }
}
