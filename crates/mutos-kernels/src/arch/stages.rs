// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The stages of the complex transform (`crate::fft`) by the kernels: those whose numbers lie in blocks of 8 real and 8
//! imaginary parts. Each makes the operations of its portable form in `fft::stages`, and the bound of their errors is that
//! of the plan (`crate::fft`).
//!
//! The blocks between two stages may lie in two halves, apart from one another, as the caller's own arrays of real and of
//! imaginary parts give room for: a stage writes the outputs of the first groups to one and those of the others to the
//! other, and the next one, of an even radix, finds the first half of its inputs in the one and the others in the other.

use std::mem::{MaybeUninit, offset_of};
use std::ptr;

use super::Choice;
use super::set::{self, Kernel};
use crate::level::Level;

/// The lanes of a block.
const LANES: usize = 8;

/// The numbers of a block, its real parts and then its imaginary ones.
const BLOCK: usize = 2 * LANES;

/// The bytes of a number.
const NUMBER: usize = size_of::<f64>();

/// The radix of the first stage.
const FIRST: usize = 8;

/// What a kernel goes by, and where it keeps numbers for a while.
#[repr(C, align(64))]
pub struct Call {
    /// The first input: its blocks, or, of the first stage, its pairs or its real parts.
    inputs: *const f64,
    /// Input R/2 of an even radix R, as `inputs`; of the first stage the imaginary parts of the first input, where they
    /// lie apart.
    others: *const f64,
    /// The first output's real parts, or its blocks.
    re: *mut f64,
    /// The first output's imaginary parts.
    im: *mut f64,
    /// A block for each input but the first, for each block of a group.
    twiddles: *const f64,
    /// How many bytes lie from an input to the next, from an output to the next, and from one place of eight numbers of an
    /// output to the next.
    inputs_apart: usize,
    outputs_apart: usize,
    onward: usize,
    /// How many blocks of each input a group takes; of the first stage how many turns.
    span: usize,
    groups: usize,
    /// The registers of its caller that a kernel takes.
    saved: [MaybeUninit<u64>; 6],
    kept: [MaybeUninit<[f64; 4]>; 8],
    /// √½.
    half: f64,
    /// The cosines and then the sines of an odd radix's fractions of a turn.
    roots: *const f64,
    unused: [MaybeUninit<f64>; 2],
    /// 1, for the sums that are fused steps.
    ones: [f64; 4],
    /// Of the first stage, [`EXCHANGES`].
    exchanges: MaybeUninit<[[u64; 8]; 2]>,
}

/// The places of two vectors that the first stage brings together where it writes the halves of its outputs apart: in each
/// half, the first two numbers of the half of each vector, and the second two.
const EXCHANGES: [[u64; 8]; 2] = [[0, 1, 8, 9, 4, 5, 12, 13], [2, 3, 10, 11, 6, 7, 14, 15]];

const _: () = assert!(
    offset_of!(Call, others) == 8
        && offset_of!(Call, re) == 16
        && offset_of!(Call, im) == 24
        && offset_of!(Call, twiddles) == 32
        && offset_of!(Call, inputs_apart) == 40
        && offset_of!(Call, outputs_apart) == 48
        && offset_of!(Call, onward) == 56
        && offset_of!(Call, span) == 64
        && offset_of!(Call, groups) == 72
        && offset_of!(Call, saved) == 80
        && offset_of!(Call, kept) == 128
        && offset_of!(Call, half) == 384
        && offset_of!(Call, roots) == 392
        && offset_of!(Call, ones) == 416
        && offset_of!(Call, exchanges) == 448,
    "the places that the kernels know"
);

impl Call {
    /// A call of no inputs and outputs yet.
    const fn new() -> Self {
        Self {
            inputs: ptr::null(),
            others: ptr::null(),
            re: ptr::null_mut(),
            im: ptr::null_mut(),
            twiddles: ptr::null(),
            inputs_apart: 0,
            outputs_apart: 0,
            onward: 0,
            span: 0,
            groups: 1,
            saved: [MaybeUninit::uninit(); 6],
            kept: [MaybeUninit::uninit(); 8],
            half: std::f64::consts::FRAC_1_SQRT_2,
            roots: ptr::null(),
            unused: [MaybeUninit::uninit(); 2],
            ones: [1.0; 4],
            exchanges: MaybeUninit::uninit(),
        }
    }
}

/// The kernels of the first stage, of radix 8.
#[derive(Debug)]
pub struct First {
    /// Of real parts and imaginary ones in arrays of their own, and of pairs of the two.
    pub apart: Kernel<Call>,
    pub pairs: Kernel<Call>,
    /// How many butterflies run side by side, a power of 2, and the fewest that the kernels are taken for, no fewer: more
    /// where a kernel later in the list takes less time on fewer.
    pub together: usize,
    pub least: usize,
}

/// The kernels of the later stages, by their radix.
pub type Later = [Option<Kernel<Call>>; 9];

/// The kernels of the stages at one level.
#[derive(Debug)]
pub struct Kernels {
    /// Those of the first stage, the ones of the most butterflies side by side first.
    pub firsts: &'static [First],
    pub later: Later,
    /// The fewest numbers of a transform for which they take less time than the portable forms, where these come in two
    /// arrays: a call of a kernel takes as long as a few butterflies. Where they come as pairs, which the portable forms
    /// take apart first, the kernels take less time from the first length on that they serve.
    pub least: usize,
}

/// [`Kernels::least`] at a level, which no transform is long enough for where it has none.
pub fn least(level: Level) -> usize {
    level.set().stages().map_or(usize::MAX, |kernels| kernels.least)
}

/// How the numbers lie that a transform takes.
#[derive(Clone, Copy, Debug)]
pub enum Inputs<'a> {
    /// The real parts and the imaginary parts.
    Apart(&'a [f64], &'a [f64]),
    /// A real part and an imaginary one in turn.
    Pairs(&'a [f64]),
}

/// The first stage of a transform by the kernels of a level, with what each run of it goes by, which is found once: a short
/// transform would wait for it as long as for its butterflies.
#[derive(Clone, Copy, Debug)]
pub struct FirstStage {
    kernels: &'static First,
    /// How many butterflies there are, and how many turns take them, each as many as run side by side.
    count: usize,
    turns: usize,
}

impl FirstStage {
    /// The one of so many butterflies at `level`; none where this has no kernel for so few.
    pub fn new(level: Level, count: usize) -> Option<Self> {
        let mut firsts = level.set().stages()?.firsts.iter();
        let kernels = firsts.find(|first| count >= first.together.max(first.least))?;
        Some(Self {
            kernels,
            count,
            turns: count / kernels.together,
        })
    }

    /// The stage, of radix 8: butterfly a takes the numbers a + s·n/8, s from 0 to 7, and its outputs are block a.
    pub fn run(&self, inputs: Inputs<'_>, blocks: &mut [f64]) {
        let Self { kernels, count, turns } = *self;
        let (kernel, size, long_enough) = match inputs {
            Inputs::Apart(re, im) => (kernels.apart, NUMBER, re.len() == FIRST * count && im.len() == re.len()),
            Inputs::Pairs(pairs) => (kernels.pairs, 2 * NUMBER, pairs.len() == 2 * FIRST * count),
        };
        assert!(
            long_enough && blocks.len() == BLOCK * count,
            "eight inputs and a block of outputs for each butterfly"
        );
        let mut run = |from: usize, turns: usize| {
            let (inputs, others) = match inputs {
                Inputs::Apart(re, im) => (re.as_ptr().wrapping_add(from), im.as_ptr().wrapping_add(from)),
                Inputs::Pairs(pairs) => (pairs.as_ptr().wrapping_add(2 * from), ptr::null()),
            };
            let mut call = Call {
                inputs,
                others,
                re: blocks.as_mut_ptr().wrapping_add(BLOCK * from),
                inputs_apart: size * count,
                span: turns,
                exchanges: MaybeUninit::new(EXCHANGES),
                ..Call::new()
            };
            // SAFETY: the kernel is one of a level that this processor has. It reads the inputs of `turns` times as many
            // butterflies as run together, from `from` on, each input's `count` numbers after the last one's, and writes a
            // block for each of these: all lie in the slices, as the last butterfly is before `count`. It writes to the call
            // too, by a pointer that may.
            unsafe { set::run(kernel, (&raw mut call).cast_const()) };
        };
        run(0, turns);
        if count != turns * kernels.together {
            // The last butterflies, too few for the vectors, and some before them once more.
            run(count - kernels.together, 1);
        }
    }
}

/// A later stage of a transform by a kernel of a level, with the sizes of what it takes, which are found once, as those of
/// [`FirstStage`].
#[derive(Clone, Copy, Debug)]
pub struct LaterStage {
    kernel: Kernel<Call>,
    /// How many blocks of each input a group takes, and how many groups there are.
    span: usize,
    groups: usize,
    /// The numbers of a group's outputs.
    group: usize,
    /// The numbers of all groups' inputs, in the first half of them and in the second one; of an odd radix all of them and none.
    inputs: [usize; 2],
    /// The numbers of its twiddles, a block for each input but the first and each block of a group, and of its roots, the
    /// cosines and then the sines of an odd radix's fractions of a turn.
    constants: [usize; 2],
}

impl LaterStage {
    /// The one of this radix, of `groups` groups that take `span` blocks of each input, at `level`; none where this has no
    /// kernel for the radix.
    pub fn new(level: Level, radix: usize, span: usize, groups: usize) -> Option<Self> {
        let kernel = (*level.set().stages()?.later.get(radix)?)?;
        let group = BLOCK * radix * span;
        let whole = group * groups;
        assert!(span > 0 && groups > 0, "blocks and groups of a stage");
        let odd = radix % 2 == 1;
        Some(Self {
            kernel,
            span,
            groups,
            group,
            inputs: if odd { [whole, 0] } else { [whole / 2; 2] },
            constants: [group - BLOCK * span, if odd { 2 * radix } else { 0 }],
        })
    }

    /// The stage between two others: group a takes the blocks a·span to (a + 1)·span − 1 of each input, and its outputs of
    /// each r follow one another. The inputs lie in two halves, or for an odd radix all in the first slice; the outputs
    /// too, those of the first half of the groups in the one and the others in the other, or all in the first. The
    /// constants are the twiddles and the roots.
    pub fn middle(&self, constants: [&[f64]; 2], inputs: [&[f64]; 2], outputs: [&mut [f64]; 2]) {
        let in_halves = !outputs[1].is_empty();
        let groups = if in_halves { self.groups / 2 } else { self.groups };
        assert!(
            groups << u32::from(in_halves) == self.groups,
            "as many groups in each half"
        );
        for (half, blocks) in outputs.into_iter().take(1 + usize::from(in_halves)).enumerate() {
            assert_eq!(blocks.len(), groups * self.group, "the outputs of the groups");
            let re = blocks.as_mut_ptr();
            let im = re.wrapping_add(LANES);
            // SAFETY: the outputs of each group and r are `span` blocks after one another, each block's imaginary parts after
            // its real ones: `groups` times a group's numbers in all, which is what `blocks` holds.
            unsafe { self.run(constants, inputs, (half * groups, groups), [re, im], BLOCK) };
        }
    }

    /// The last stage, of one group, its outputs the numbers re + i·im, and its constants and inputs as
    /// [`middle`](Self::middle) takes them.
    pub fn last(&self, constants: [&[f64]; 2], inputs: [&[f64]; 2], re: &mut [f64], im: &mut [f64]) {
        assert!(
            self.groups == 1 && re.len() == im.len() && 2 * re.len() == self.group,
            "a group of outputs"
        );
        // SAFETY: the outputs of each r are `span` times eight numbers after one another in either slice, as many times as
        // the radix in all, which is what each holds.
        unsafe { self.run(constants, inputs, (0, 1), [re.as_mut_ptr(), im.as_mut_ptr()], LANES) };
    }

    /// So many groups from one on, their outputs from `re` and `im` on, `onward` numbers from each eight to the next.
    ///
    /// # Safety
    ///
    /// Each pointer has to be one to memory for as many times eight numbers as the groups that run have blocks of outputs, so
    /// far apart, which no other reference reaches and which are not among the inputs.
    #[inline]
    unsafe fn run(
        &self,
        [twiddles, roots]: [&[f64]; 2],
        [near, far]: [&[f64]; 2],
        (first, count): (usize, usize),
        [re, im]: [*mut f64; 2],
        onward: usize,
    ) {
        assert!(
            [near.len(), far.len()] == self.inputs && [twiddles.len(), roots.len()] == self.constants,
            "the inputs of all groups, a twiddle for each input but the first, and an odd radix's constants"
        );
        assert!(
            count > 0 && first + count <= self.groups,
            "groups of the stage, one at least"
        );
        let from = BLOCK * self.span * first;
        let mut call = Call {
            inputs: near.as_ptr().wrapping_add(from),
            others: far.as_ptr().wrapping_add(from),
            re,
            im,
            twiddles: twiddles.as_ptr(),
            inputs_apart: NUMBER * BLOCK * self.span * self.groups,
            outputs_apart: NUMBER * onward * self.span,
            onward: NUMBER * onward,
            span: self.span,
            groups: count,
            roots: roots.as_ptr(),
            ..Call::new()
        };
        // SAFETY: the kernel is one of a level that this processor has. Of each input it reads the blocks of the groups that
        // run, `span` for each, which lie in the slices as has just been found, the inputs from R/2 on, of an even radix R,
        // in the second one; the twiddles of a group, a block for each input but the first and each block of a group; and an
        // odd radix's constants. It writes as many blocks for each output, to memory that the caller answers for, and to the
        // call, by a pointer that may. There is a group at least, and a block in each.
        unsafe { set::run(self.kernel, (&raw mut call).cast_const()) };
    }
}
