// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The steps of the real transform (`fft::real`) around the complex one of half its length, by the kernels: its bins from
//! both ends at a time, and its numbers in pairs out of two arrays. Each makes the operations of its portable form, and the
//! bound of their errors is that of the plan (`crate::fft`).

use std::mem::{MaybeUninit, offset_of};

use super::Choice;
use super::set::{self, Kernel};
use crate::level::Level;

/// The lanes of a vector.
const LANES: usize = 8;

/// The bytes of a number.
const NUMBER: usize = size_of::<f64>();

/// What the kernels of the bins go by.
#[repr(C, align(64))]
pub struct Call {
    /// The real and the imaginary parts of the first bins, and of the eight that end with the last one.
    ahead: [*const f64; 2],
    behind: [*const f64; 2],
    /// Where the results of either go.
    to_ahead: [*mut f64; 2],
    to_behind: [*mut f64; 2],
    /// The real and the imaginary parts of the twiddles.
    twiddles: [*const f64; 2],
    /// How many times eight pairs of bins there are, and how many more.
    whole: usize,
    rest: usize,
    /// The registers of its caller that a kernel takes.
    saved: [MaybeUninit<u64>; 4],
    /// 7 to 0, by which a vector turns round.
    order: [u64; LANES],
}

const _: () = assert!(
    offset_of!(Call, behind) == 16
        && offset_of!(Call, to_ahead) == 32
        && offset_of!(Call, to_behind) == 48
        && offset_of!(Call, twiddles) == 64
        && offset_of!(Call, whole) == 80
        && offset_of!(Call, rest) == 88
        && offset_of!(Call, saved) == 96
        && offset_of!(Call, order) == 128,
    "the places that the kernels know"
);

/// What the kernel of the pairs goes by.
#[repr(C, align(64))]
pub struct Pairs {
    re: *const f64,
    im: *const f64,
    to: *mut f64,
    /// How many times eight pairs, at least one.
    whole: usize,
    /// Which numbers of the two vectors stand beside one another: those of the first four pairs, and of the others.
    order: [[u64; LANES]; 2],
}

const _: () = assert!(
    offset_of!(Pairs, im) == 8
        && offset_of!(Pairs, to) == 16
        && offset_of!(Pairs, whole) == 24
        && offset_of!(Pairs, order) == 32,
    "the places that the kernel knows"
);

/// The kernels of one level.
#[derive(Debug)]
pub struct Kernels {
    /// The real transform's bins out of the complex transform's, and back.
    pub separate: Kernel<Call>,
    pub join: Kernel<Call>,
    /// Pairs out of two arrays, where it takes less time than the portable form.
    pub pairs: Option<Kernel<Pairs>>,
    /// The fewest numbers of the complex transform for which the forward transform's step, and the inverse's two, take less
    /// time than the portable forms.
    pub least: [usize; 2],
}

/// The kernels at a level that has some.
#[derive(Clone, Copy, Debug)]
pub struct Bins(&'static Kernels);

impl Bins {
    /// Those of this level, which this processor has, for the forward transform and for the inverse one, where they serve a
    /// complex transform of so many numbers.
    pub fn new(level: Level, length: usize) -> [Option<Self>; 2] {
        let kernels = level.set().bins();
        [0, 1].map(|way| kernels.filter(|kernels| length >= kernels.least[way]).map(Self))
    }

    /// The bins k and m − k of the real transform, k from 1 below m/2, from Zₖ and Z₍ₘ₋ₖ₎ at their places in re + i·im, m
    /// numbers.
    pub fn separate(self, re: &mut [f64], im: &mut [f64], twiddles: [&[f64]; 2]) {
        assert_eq!(re.len(), im.len(), "the parts of the same bins");
        let (kernel, length) = (self.0.separate, re.len());
        let to = [re.as_mut_ptr(), im.as_mut_ptr()];
        let from = to.map(<*mut f64>::cast_const);
        // SAFETY: both hold `length` numbers, which nothing else reaches; the kernel reads all numbers of a vector before it
        // writes to their places.
        unsafe { Self::run(kernel, length, from, to, twiddles) };
    }

    /// 2Zₖ and 2Z₍ₘ₋ₖ₎, k from 1 below m/2, from the bins of the real transform, 0 to m, into z, of m numbers.
    pub fn join(self, [re, im]: [&[f64]; 2], twiddles: [&[f64]; 2], z_re: &mut [f64], z_im: &mut [f64]) {
        let length = z_re.len();
        assert!(
            z_im.len() == length && re.len() > length && im.len() == re.len(),
            "the bins of twice as many real numbers"
        );
        let (from, to) = ([re.as_ptr(), im.as_ptr()], [z_re.as_mut_ptr(), z_im.as_mut_ptr()]);
        // SAFETY: all four hold `length` numbers at least, and nothing else reaches those to write to.
        unsafe { Self::run(self.0.join, length, from, to, twiddles) };
    }

    /// The pairs k and m − k through a kernel, m the `length`.
    ///
    /// # Safety
    ///
    /// The pointers have to be ones to `length` numbers each, those of `to` to numbers that no other reference reaches.
    unsafe fn run(
        kernel: Kernel<Call>,
        length: usize,
        from: [*const f64; 2],
        to: [*mut f64; 2],
        [w_re, w_im]: [&[f64]; 2],
    ) {
        let count = length.saturating_sub(1) / 2;
        assert!(w_re.len() == count && w_im.len() == count, "a twiddle for each pair");
        if count == 0 {
            return;
        }
        // The eight bins that end with bin m − 1, of which the first may lie before the numbers, where none is read.
        let last = length.wrapping_sub(LANES).wrapping_mul(NUMBER);
        let mut call = Call {
            ahead: from.map(|part| part.wrapping_add(1)),
            behind: from.map(|part| part.wrapping_byte_add(last)),
            to_ahead: to.map(|part| part.wrapping_add(1)),
            to_behind: to.map(|part| part.wrapping_byte_add(last)),
            twiddles: [w_re.as_ptr(), w_im.as_ptr()],
            whole: count / LANES,
            rest: count % LANES,
            saved: [MaybeUninit::uninit(); 4],
            order: [7, 6, 5, 4, 3, 2, 1, 0],
        };
        // SAFETY: the kernel is one of a level that this processor has. It reads bins 1 to `count` and as many up to bin
        // m − 1, writes to the same places of `to`, and reads `count` twiddles: `count` is below m/2, so that these are all
        // among the `length` numbers, for which the caller answers; and it writes to the call, by a pointer that may.
        unsafe { set::run(kernel, (&raw mut call).cast_const()) };
    }

    /// The numbers re and im in turn, as far as whole vectors go, and how many of each that is.
    pub fn pairs(self, re: &[f64], im: &[f64], pairs: &mut [f64]) -> usize {
        assert!(
            re.len() == im.len() && pairs.len() == 2 * re.len(),
            "a pair for each two numbers"
        );
        let whole = re.len() / LANES;
        let Some(kernel) = self.0.pairs.filter(|_| whole > 0) else {
            return 0;
        };
        let call = Pairs {
            re: re.as_ptr(),
            im: im.as_ptr(),
            to: pairs.as_mut_ptr(),
            whole,
            order: [[0, 8, 1, 9, 2, 10, 3, 11], [4, 12, 5, 13, 6, 14, 7, 15]],
        };
        // SAFETY: the kernel is one of a level that this processor has. It reads `whole` times eight numbers of each array and
        // writes as many pairs, which the slices hold.
        unsafe { set::run(kernel, &raw const call) };
        LANES * whole
    }
}
