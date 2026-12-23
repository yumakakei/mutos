// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The butterflies of the transform's stages (`mixed`), and the loops that run them.
//!
//! The numbers between two stages lie in blocks of W ([`Block`]), the real parts of W neighbours and
//! then their imaginary parts, and so do a stage's twiddles: a butterfly runs over the W lanes of
//! its blocks alike, so that vectors of any length serve it without rearranging a number, and it
//! follows one pointer for each input and output however long the transform.
//!
//! The twiddles of the first stage ([`first`]) are 1, and the outputs of each of its butterflies make
//! a block, whose further places, where the radix is below W, hold zeros, of which the later stages
//! make zeros. These take whole blocks ([`middle`]). Where the blocks are full, the last stage writes
//! the transform as arrays of real and of imaginary parts ([`last`]), and where they are not, the
//! numbers are taken out of them at the end ([`unpack`]).

#![expect(
    clippy::inline_always,
    reason = "a butterfly has to be part of the loop over its lanes for the compiler to take them as vectors"
)]

use crate::aligned;

/// W complex numbers, their real parts and then their imaginary parts.
pub type Block<const W: usize> = [[f64; W]; 2];

/// The real and the imaginary part of a number.
type Parts = (f64, f64);

/// a + b, each part rounded once.
#[inline(always)]
fn plus(a: Parts, b: Parts) -> Parts {
    (a.0 + b.0, a.1 + b.1)
}

/// a − b, each part rounded once.
#[inline(always)]
fn minus(a: Parts, b: Parts) -> Parts {
    (a.0 - b.0, a.1 - b.1)
}

/// a − ib and a + ib, each part rounded once.
#[inline(always)]
fn turned(a: Parts, b: Parts) -> [Parts; 2] {
    [(a.0 + b.1, a.1 - b.0), (a.0 - b.1, a.1 + b.0)]
}

/// c·a + b, each part one fused step.
#[inline(always)]
fn fused(c: f64, a: Parts, b: Parts) -> Parts {
    (c.mul_add(a.0, b.0), c.mul_add(a.1, b.1))
}

/// v·w, each part one product rounded and one fused step: within 2u of the product normwise
/// (Jeannerod, Kornerup, Louvet and Muller, "Error Bounds on Complex Floating-Point Multiplication
/// with an FMA", *Mathematics of Computation* 86, 2017, whose algorithm this is on iw and v, but for
/// a factor −i).
#[inline(always)]
pub fn times(v: Parts, w: Parts) -> Parts {
    ((-v.1).mul_add(w.1, v.0 * w.0), v.0.mul_add(w.1, v.1 * w.0))
}

/// The real and the imaginary parts of W numbers, one of the inputs of the butterflies of W lanes.
type Input<'a, const W: usize> = [&'a [f64; W]; 2];

/// The real and the imaginary parts of W numbers that the butterflies of W lanes give.
type Output<'a, const W: usize> = [&'a mut [f64; W]; 2];

/// What the inputs of a butterfly but the first are taken times.
pub trait Twiddles: Copy {
    /// v, input s of a lane, times its twiddle.
    fn on(self, s: usize, lane: usize, v: Parts) -> Parts;
}

/// Twiddles that are all 1, those of the first stage.
#[derive(Clone, Copy)]
struct One;

impl Twiddles for One {
    #[inline(always)]
    fn on(self, _: usize, _: usize, v: Parts) -> Parts {
        v
    }
}

/// A block of twiddles for each input after the first.
impl<const W: usize, const M: usize> Twiddles for &[Block<W>; M] {
    #[inline(always)]
    fn on(self, s: usize, lane: usize, v: Parts) -> Parts {
        if s == 0 {
            v
        } else {
            times(v, (self[s - 1][0][lane], self[s - 1][1][lane]))
        }
    }
}

/// A radix R, M = R − 1 of whose inputs take a twiddle.
pub trait Radix<const R: usize, const M: usize>: Copy {
    /// The transform of R numbers.
    fn butterfly(self, v: [Parts; R]) -> [Parts; R];

    /// The transforms of the numbers of each lane of `x`, each times its twiddle.
    fn lanes<const W: usize>(self, x: [Input<'_, W>; R], w: impl Twiddles, y: [Output<'_, W>; R]);
}

/// [`Radix::lanes`]. The loop takes the parts of each output as arguments of its own, references that
/// it writes through as they are: by them the compiler knows, from Rust's rules, that no two outputs
/// overlap, and so that it may run the lanes together.
macro_rules! lanes {
    ($radix:literal, $twiddled:literal, $($re:ident $im:ident $r:literal),+) => {
        #[inline(always)]
        fn lanes<const W: usize>(self, x: [Input<'_, W>; $radix], w: impl Twiddles, y: [Output<'_, W>; $radix]) {
            #[allow(clippy::too_many_arguments, reason = "each output is an argument of its own")]
            #[inline(always)]
            fn apart<const W: usize, K: Radix<$radix, $twiddled>>(
                radix: K,
                x: [Input<'_, W>; $radix],
                w: impl Twiddles,
                $($re: &mut [f64; W], $im: &mut [f64; W]),+
            ) {
                for lane in 0..W {
                    let input = |s: usize| w.on(s, lane, (x[s][0][lane], x[s][1][lane]));
                    let outputs = radix.butterfly(std::array::from_fn(input));
                    $(($re[lane], $im[lane]) = outputs[$r];)+
                }
            }
            let [$([$re, $im]),+] = y;
            apart(self, x, w, $($re, $im),+);
        }
    };
}

/// Radix 2: y₀ = v₀ + v₁, y₁ = v₀ − v₁.
#[derive(Clone, Copy)]
pub struct Two;

impl Radix<2, 1> for Two {
    #[inline(always)]
    fn butterfly(self, [a, b]: [Parts; 2]) -> [Parts; 2] {
        [plus(a, b), minus(a, b)]
    }

    lanes!(2, 1, re0 im0 0, re1 im1 1);
}

/// Radix 4: t₀ = v₀ + v₂, t₁ = v₀ − v₂, t₂ = v₁ + v₃, t₃ = v₁ − v₃; y₀ = t₀ + t₂, y₂ = t₀ − t₂,
/// y₁ = t₁ − it₃ and y₃ = t₁ + it₃.
#[derive(Clone, Copy)]
pub struct Four;

impl Radix<4, 3> for Four {
    #[inline(always)]
    fn butterfly(self, [a, b, c, d]: [Parts; 4]) -> [Parts; 4] {
        let ([t0, t1], [t2, t3]) = (Two.butterfly([a, c]), Two.butterfly([b, d]));
        let ([y0, y2], [y1, y3]) = (Two.butterfly([t0, t2]), turned(t1, t3));
        [y0, y1, y2, y3]
    }

    lanes!(4, 3, re0 im0 0, re1 im1 1, re2 im2 2, re3 im3 3);
}

/// Radix 8: e the transform of radix 4 of v₀, v₂, v₄ and v₆ and o that of v₁, v₃, v₅ and v₇, then
/// y₀, y₄ = e₀ ± o₀ and y₂, y₆ = e₂ ∓ io₂; and with h = √½ and w = h(1 − i), y₁, y₅ = e₁ ± wo₁ and
/// y₃, y₇ = e₃ ± w³o₃, wo₁ = h(Re o₁ + Im o₁, Im o₁ − Re o₁) and w³o₃ = −h(Re o₃ − Im o₃, Re o₃ + Im o₃),
/// whose sums are rounded and then taken times ±h and added in one fused step.
#[derive(Clone, Copy)]
pub struct Eight;

impl Radix<8, 7> for Eight {
    #[inline(always)]
    fn butterfly(self, v: [Parts; 8]) -> [Parts; 8] {
        const H: f64 = std::f64::consts::FRAC_1_SQRT_2;
        let [e0, e1, e2, e3] = Four.butterfly([v[0], v[2], v[4], v[6]]);
        let [o0, o1, o2, o3] = Four.butterfly([v[1], v[3], v[5], v[7]]);
        let ([y0, y4], [y2, y6]) = (Two.butterfly([e0, o0]), turned(e2, o2));
        let turned1 = (o1.0 + o1.1, o1.1 - o1.0);
        let turned3 = (o3.0 - o3.1, o3.0 + o3.1);
        let (y1, y5) = (fused(H, turned1, e1), fused(-H, turned1, e1));
        let (y3, y7) = (fused(-H, turned3, e3), fused(H, turned3, e3));
        [y0, y1, y2, y3, y4, y5, y6, y7]
    }

    lanes!(8, 7, re0 im0 0, re1 im1 1, re2 im2 2, re3 im3 3, re4 im4 4, re5 im5 5, re6 im6 6, re7 im7 7);
}

/// An odd radix P with the cosines and the sines of 2πk/P for k from 0 to P − 1. With h = (P − 1)/2,
/// aₖ = vₖ + v₍P₋ₖ₎ and bₖ = vₖ − v₍P₋ₖ₎ for k from 1 to h, y₀ = ((v₀ + a₁) + a₂) + ⋯; and for j from 1
/// to h, tⱼ = v₀ + Σₖ cos(2πjk/P)·aₖ, k from 1 up, each term a fused step, uⱼ = Σₖ sin(2πjk/P)·bₖ,
/// its first term a product rounded and each other a fused step, yⱼ = tⱼ − iuⱼ and y₍P₋ⱼ₎ = tⱼ + iuⱼ.
#[derive(Clone, Copy)]
pub struct Odd<const P: usize> {
    /// cos 2πk/P.
    cosines: [f64; P],
    /// sin 2πk/P.
    sines: [f64; P],
}

impl<const P: usize> Odd<P> {
    /// The radix with its constants.
    pub fn new(prime: Prime) -> Self {
        Self {
            cosines: std::array::from_fn(|k| prime.cosines[k]),
            sines: std::array::from_fn(|k| prime.sines[k]),
        }
    }

    /// tⱼ − iuⱼ and tⱼ + iuⱼ from v₀, the aₖ and the bₖ, `places` jk mod P for each k. Written out for
    /// each term rather than as a loop over them, the butterfly is one that the compiler takes into the
    /// loop over the lanes.
    #[inline(always)]
    fn pair<const H: usize>(&self, zeroth: Parts, a: [Parts; H], b: [Parts; H], places: [usize; H]) -> [Parts; 2] {
        let [cosines, sines] = [&self.cosines, &self.sines].map(|parts| places.map(|place| parts[place]));
        let (mut even, mut odd) = (fused(cosines[0], a[0], zeroth), (sines[0] * b[0].0, sines[0] * b[0].1));
        if H > 1 {
            (even, odd) = (fused(cosines[1], a[1], even), fused(sines[1], b[1], odd));
        }
        if H > 2 {
            (even, odd) = (fused(cosines[2], a[2], even), fused(sines[2], b[2], odd));
        }
        turned(even, odd)
    }
}

impl Radix<3, 2> for Odd<3> {
    #[inline(always)]
    fn butterfly(self, v: [Parts; 3]) -> [Parts; 3] {
        let (a, b) = ([plus(v[1], v[2])], [minus(v[1], v[2])]);
        let [y1, y2] = self.pair(v[0], a, b, [1]);
        [plus(v[0], a[0]), y1, y2]
    }

    lanes!(3, 2, re0 im0 0, re1 im1 1, re2 im2 2);
}

impl Radix<5, 4> for Odd<5> {
    #[inline(always)]
    fn butterfly(self, v: [Parts; 5]) -> [Parts; 5] {
        let a = [plus(v[1], v[4]), plus(v[2], v[3])];
        let b = [minus(v[1], v[4]), minus(v[2], v[3])];
        let [y1, y4] = self.pair(v[0], a, b, [1, 2]);
        let [y2, y3] = self.pair(v[0], a, b, [2, 4]);
        [plus(plus(v[0], a[0]), a[1]), y1, y2, y3, y4]
    }

    lanes!(5, 4, re0 im0 0, re1 im1 1, re2 im2 2, re3 im3 3, re4 im4 4);
}

impl Radix<7, 6> for Odd<7> {
    #[inline(always)]
    fn butterfly(self, v: [Parts; 7]) -> [Parts; 7] {
        let a = [plus(v[1], v[6]), plus(v[2], v[5]), plus(v[3], v[4])];
        let b = [minus(v[1], v[6]), minus(v[2], v[5]), minus(v[3], v[4])];
        let [y1, y6] = self.pair(v[0], a, b, [1, 2, 3]);
        let [y2, y5] = self.pair(v[0], a, b, [2, 4, 6]);
        let [y3, y4] = self.pair(v[0], a, b, [3, 6, 2]);
        [plus(plus(plus(v[0], a[0]), a[1]), a[2]), y1, y2, y3, y4, y5, y6]
    }

    lanes!(7, 6, re0 im0 0, re1 im1 1, re2 im2 2, re3 im3 3, re4 im4 4, re5 im5 5, re6 im6 6);
}

/// The constants of an odd radix p, cos 2πk/p and sin 2πk/p for k from 0 to p − 1.
#[derive(Clone, Copy)]
pub struct Prime<'a> {
    /// The cosines.
    pub cosines: &'a [f64],
    /// The sines.
    pub sines: &'a [f64],
}

/// The first stage, of radix R, on the numbers re + i·im: butterfly a takes the numbers a + s·n/R,
/// s from 0 to R − 1, and its outputs are the first R numbers of block a, its others 0. L butterflies
/// run side by side, as many as make the loop over them one that the compiler takes vectors for.
#[inline(never)]
pub fn first<const W: usize, const L: usize, const R: usize, const M: usize, K: Radix<R, M>>(
    radix: K,
    re: &[f64],
    im: &[f64],
    y: &mut [Block<W>],
) {
    aligned::frame();
    let count = y.len();
    let re: [&[f64]; R] = std::array::from_fn(|s| &re[s * count..][..count]);
    let im: [&[f64]; R] = std::array::from_fn(|s| &im[s * count..][..count]);
    let (together, alone) = y.as_chunks_mut::<L>();
    let after = L * together.len();
    for (a, y) in together.iter_mut().enumerate() {
        side_by_side(radix, &re, &im, L * a, y);
    }
    for (a, y) in alone.as_chunks_mut::<1>().0.iter_mut().enumerate() {
        side_by_side(radix, &re, &im, after + a, y);
    }
}

/// The butterflies `from` to `from` + L − 1 of [`first`]: the outputs of the L of them side by side,
/// and then each one's as a block.
#[inline(always)]
fn side_by_side<const W: usize, const L: usize, const R: usize, const M: usize, K: Radix<R, M>>(
    radix: K,
    re: &[&[f64]; R],
    im: &[&[f64]; R],
    from: usize,
    y: &mut [Block<W>; L],
) {
    let x: [Input<'_, L>; R] =
        std::array::from_fn(|s| [re[s], im[s]].map(|part| part[from..].first_chunk().expect("L numbers")));
    let mut outputs = [[[0.0; L]; 2]; W];
    let made = outputs.first_chunk_mut::<R>().expect("a block of at least R places");
    radix.lanes(x, One, made.each_mut().map(<[_; 2]>::each_mut));
    let (fours, ones) = y.as_chunks_mut::<4>();
    let after = 4 * fours.len();
    for (four, y) in fours.iter_mut().enumerate() {
        exchange(&outputs, 4 * four, y);
    }
    for (one, y) in ones.as_chunks_mut::<1>().0.iter_mut().enumerate() {
        exchange(&outputs, after + one, y);
    }
}

/// N blocks out of the outputs of L butterflies, those from `from`: few enough at a time that the
/// compiler sees the whole exchange of rows and columns, and makes one of vectors.
#[inline(always)]
fn exchange<const W: usize, const L: usize, const N: usize>(
    outputs: &[[[f64; L]; 2]; W],
    from: usize,
    y: &mut [Block<W>; N],
) {
    for part in 0..2 {
        let rows: [&[f64; N]; W] =
            std::array::from_fn(|r| outputs[r][part][from..].first_chunk().expect("N of the L butterflies"));
        for lane in 0..N {
            for r in 0..W {
                y[lane][part][r] = rows[r][lane];
            }
        }
    }
}

/// The numbers re + i·im out of the first R places of each block.
#[inline(never)]
pub fn unpack<const W: usize, const R: usize>(x: &[Block<W>], re: &mut [f64], im: &mut [f64]) {
    let parts = re.as_chunks_mut::<R>().0.iter_mut().zip(im.as_chunks_mut::<R>().0);
    for (block, (re, im)) in x.iter().zip(parts) {
        *re = *block[0].first_chunk().expect("R real parts");
        *im = *block[1].first_chunk().expect("R imaginary parts");
    }
}

/// A stage of radix R between two others, `twiddles` M blocks for each block of the span: group a
/// takes the blocks a·span to (a + 1)·span − 1 of each R-th of `x`, and its outputs of each r follow
/// one another in `y`.
#[inline(never)]
pub fn middle<const W: usize, const R: usize, const M: usize, K: Radix<R, M>>(
    radix: K,
    twiddles: &[Block<W>],
    x: &[Block<W>],
    y: &mut [Block<W>],
) {
    aligned::frame();
    let w = twiddles.as_chunks::<M>().0;
    let stride = x.len() / R;
    let x: [&[Block<W>]; R] = std::array::from_fn(|s| &x[s * stride..][..stride]);
    if let [w] = w {
        for (a, y) in y.as_chunks_mut::<R>().0[..stride].iter_mut().enumerate() {
            radix.lanes(x.map(|x| x[a].each_ref()), w, y.each_mut().map(<[_; 2]>::each_mut));
            apart_from_the_next();
        }
        return;
    }
    let mut groups = x.map(|x| x.chunks_exact(w.len()));
    for mut y in y.chunks_exact_mut(R * w.len()) {
        let x = groups
            .each_mut()
            .map(|x| x.next().expect("as many groups of inputs as of outputs"));
        let y: [&mut [Block<W>]; R] =
            std::array::from_fn(|_| y.split_off_mut(..w.len()).expect("the outputs of a group"));
        group(radix, x, w, y);
    }
}

/// The last stage, of one group, its outputs the numbers re + i·im.
#[inline(never)]
pub fn last<const W: usize, const R: usize, const M: usize, K: Radix<R, M>>(
    radix: K,
    twiddles: &[Block<W>],
    x: &[Block<W>],
    re: &mut [f64],
    im: &mut [f64],
) {
    aligned::frame();
    let w = twiddles.as_chunks::<M>().0;
    let x: [&[Block<W>]; R] = std::array::from_fn(|s| &x[s * w.len()..][..w.len()]);
    let (mut re, mut im) = (re.as_chunks_mut::<W>().0, im.as_chunks_mut::<W>().0);
    if let ([w], Some(re), Some(im)) = (w, re.first_chunk_mut::<R>(), im.first_chunk_mut::<R>()) {
        let (mut re, mut im) = (re.each_mut().into_iter(), im.each_mut().into_iter());
        let y = std::array::from_fn(|_| [&mut re, &mut im].map(|parts| parts.next().expect("R outputs")));
        radix.lanes(x.map(|x| x[0].each_ref()), w, y);
        return;
    }
    let y: [[&mut [[f64; W]]; 2]; R] = std::array::from_fn(|_| {
        [
            re.split_off_mut(..w.len()).expect("the real parts of the outputs"),
            im.split_off_mut(..w.len()).expect("the imaginary parts of the outputs"),
        ]
    });
    group(radix, x, w, y);
}

/// Ends one block's butterflies in a loop over blocks. The lanes of a block fill the vectors, and the
/// compiler has no part of its own to take in that loop: of a few blocks at a time it would make
/// vectors that hold numbers of each, which it takes out of the blocks one by one and puts back.
#[inline(always)]
fn apart_from_the_next() {
    std::hint::black_box(());
}

/// Blocks that the outputs of a group fill, those of each r one after another.
trait Row<const W: usize> {
    /// Block b.
    fn at(&mut self, b: usize) -> Output<'_, W>;
}

impl<const W: usize> Row<W> for &mut [Block<W>] {
    #[inline(always)]
    fn at(&mut self, b: usize) -> Output<'_, W> {
        self[b].each_mut()
    }
}

impl<const W: usize> Row<W> for [&mut [[f64; W]]; 2] {
    #[inline(always)]
    fn at(&mut self, b: usize) -> Output<'_, W> {
        let [re, im] = self;
        [&mut re[b], &mut im[b]]
    }
}

/// One group of a stage, a block of each input and of each output at a time.
#[inline(always)]
fn group<const W: usize, const R: usize, const M: usize, K: Radix<R, M>, Y: Row<W>>(
    radix: K,
    x: [&[Block<W>]; R],
    w: &[[Block<W>; M]],
    mut y: [Y; R],
) {
    let x = x.map(|x| &x[..w.len()]);
    for (b, w) in w.iter().enumerate() {
        radix.lanes(x.map(|x| x[b].each_ref()), w, y.each_mut().map(|y| y.at(b)));
        apart_from_the_next();
    }
}

/// A stage of an odd radix p above 7, between two others or the last, its butterflies as [`Odd`] has
/// them: `put` takes each block of the outputs with its place among them. `spare`, of p blocks, holds
/// each aₖ and then bₖ, side by side, so that the compiler takes the two for one run of numbers to
/// write: apart, NEON's vectors would not do for it, as both read the same numbers.
#[inline(always)]
pub fn odd<const W: usize>(
    prime: Prime,
    twiddles: &[Block<W>],
    x: &[Block<W>],
    spare: &mut [Block<W>],
    mut put: impl FnMut(usize, &Block<W>),
) {
    let radix = prime.cosines.len();
    let (span, stride) = (twiddles.len() / (radix - 1), x.len() / radix);
    let spare = &mut spare.as_chunks_mut::<2>().0[..radix / 2];
    for from in 0..stride {
        let (group, at) = (from / span, from % span);
        let mut put = |r: usize, block: &Block<W>| put((group * radix + r) * span + at, block);
        let twiddles = &twiddles[at * (radix - 1)..][..radix - 1];
        let zeroth = &x[from];
        let mut first = *zeroth;
        for (k, [sum, difference]) in (1..).zip(&mut *spare) {
            let ahead = twiddled(&x[from + k * stride], &twiddles[k - 1]);
            let behind = twiddled(&x[from + (radix - k) * stride], &twiddles[radix - k - 1]);
            for part in 0..2 {
                for lane in 0..W {
                    sum[part][lane] = ahead[part][lane] + behind[part][lane];
                    difference[part][lane] = ahead[part][lane] - behind[part][lane];
                    first[part][lane] += sum[part][lane];
                }
            }
        }
        put(0, &first);
        for j in 1..=radix / 2 {
            let (mut even, mut odd) = (*zeroth, [[0.0; W]; 2]);
            for (k, [sum, difference]) in (1..).zip(&*spare) {
                let (cosine, sine) = (prime.cosines[j * k % radix], prime.sines[j * k % radix]);
                for part in 0..2 {
                    for lane in 0..W {
                        even[part][lane] = cosine.mul_add(sum[part][lane], even[part][lane]);
                        odd[part][lane] = sine.mul_add(difference[part][lane], odd[part][lane]);
                    }
                }
            }
            let (mut ahead, mut behind) = ([[0.0; W]; 2], [[0.0; W]; 2]);
            for lane in 0..W {
                let [y, mirrored] = turned((even[0][lane], even[1][lane]), (odd[0][lane], odd[1][lane]));
                (ahead[0][lane], ahead[1][lane]) = y;
                (behind[0][lane], behind[1][lane]) = mirrored;
            }
            put(j, &ahead);
            put(radix - j, &behind);
        }
    }
}

/// The numbers of `x`, each times its twiddle.
#[inline(always)]
fn twiddled<const W: usize>(x: &Block<W>, w: &Block<W>) -> Block<W> {
    let mut y = [[0.0; W]; 2];
    for lane in 0..W {
        (y[0][lane], y[1][lane]) = times((x[0][lane], x[1][lane]), (w[0][lane], w[1][lane]));
    }
    y
}
