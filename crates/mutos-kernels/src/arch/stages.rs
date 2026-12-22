// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The stages of the complex transform (`crate::fft`) by the kernels: those whose numbers lie in blocks of 8 real and 8
//! imaginary parts. Each makes the operations of its portable form in `fft::stages`, and so its bits.
//!
//! The blocks between two stages may lie in two halves, apart from one another, as the caller's own arrays of real and of
//! imaginary parts give room for: a stage writes the outputs of the first groups to one and those of the others to the
//! other, and the next one, of an even radix, finds the first half of its inputs in the one and the others in the other.

use std::mem::{MaybeUninit, offset_of};
use std::ptr;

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
    /// The places of two vectors that the first stage brings together where it writes the halves of its outputs apart: in
    /// each half, the first two numbers of the half of each vector, and the second two.
    exchanges: [[u64; 8]; 2],
}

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
            exchanges: [[0, 1, 8, 9, 4, 5, 12, 13], [2, 3, 10, 11, 6, 7, 14, 15]],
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
}

/// How the numbers lie that a transform takes.
#[derive(Clone, Copy, Debug)]
pub enum Inputs<'a> {
    /// The real parts and the imaginary parts.
    Apart(&'a [f64], &'a [f64]),
    /// A real part and an imaginary one in turn.
    Pairs(&'a [f64]),
}

/// A later stage of a transform.
#[derive(Clone, Copy, Debug)]
pub struct Stage<'a> {
    pub radix: usize,
    /// How many blocks of each input a group takes, and how many groups there are.
    pub span: usize,
    pub groups: usize,
    /// A block for each input but the first, for each block of a group.
    pub twiddles: &'a [f64],
    /// The cosines and then the sines of an odd radix's fractions of a turn.
    pub roots: &'a [f64],
}

impl Stage<'_> {
    /// The numbers of the blocks of a group.
    const fn group(&self) -> usize {
        BLOCK * self.radix * self.span
    }
}

/// The kernels of the stages at a level that has some.
#[derive(Clone, Copy, Debug)]
pub struct Stages(&'static Kernels);

impl Stages {
    /// Those of this level, which this processor has.
    pub fn new(level: Level) -> Option<Self> {
        level.set().stages().map(Self)
    }

    /// Whether there is a kernel for later stages of this radix.
    pub fn has(self, radix: usize) -> bool {
        self.0.later.get(radix).is_some_and(Option::is_some)
    }

    /// The first stage, of radix 8: butterfly a takes the numbers a + s·n/8, s from 0 to 7, and its outputs are block a.
    /// The result is `false`, and nothing is written, where there are fewer butterflies than any kernel takes.
    pub fn first(self, inputs: Inputs<'_>, blocks: &mut [f64]) -> bool {
        let count = blocks.len() / BLOCK;
        let long_enough = match inputs {
            Inputs::Apart(re, im) => re.len() == FIRST * count && im.len() == re.len(),
            Inputs::Pairs(pairs) => pairs.len() == 2 * FIRST * count,
        };
        assert!(
            long_enough && blocks.len() == BLOCK * count,
            "eight inputs and a block of outputs for each butterfly"
        );
        let Some(first) = self
            .0
            .firsts
            .iter()
            .find(|first| count >= first.together.max(first.least))
        else {
            return false;
        };
        let (kernel, size) = match inputs {
            Inputs::Apart(..) => (first.apart, NUMBER),
            Inputs::Pairs(_) => (first.pairs, 2 * NUMBER),
        };
        let mut run = |from: usize, turns: usize| {
            let (inputs, others) = match inputs {
                Inputs::Apart(re, im) => (re[from..].as_ptr(), im[from..].as_ptr()),
                Inputs::Pairs(pairs) => (pairs[2 * from..].as_ptr(), ptr::null()),
            };
            let mut call = Call {
                inputs,
                others,
                re: blocks[BLOCK * from..].as_mut_ptr(),
                inputs_apart: size * count,
                span: turns,
                ..Call::new()
            };
            // SAFETY: the kernel is one of a level that this processor has. It reads the inputs of `turns` times as many
            // butterflies as run together, from `from` on, each input's `count` numbers after the last one's, and writes a
            // block for each of these: all lie in the slices, as the last butterfly is before `count`. It writes to the call
            // too, by a pointer that may.
            unsafe { set::run(kernel, (&raw mut call).cast_const()) };
        };
        run(0, count >> first.together.trailing_zeros());
        if count & (first.together - 1) != 0 {
            // The last butterflies, too few for the vectors, and some before them once more.
            run(count - first.together, 1);
        }
        true
    }

    /// A stage between two others, of a radix that has a kernel: group a takes the blocks a·span to (a + 1)·span − 1 of
    /// each input, and its outputs of each r follow one another. The inputs lie in two halves, or for an odd radix all in
    /// the first slice; the outputs too, those of the first half of the groups in the one and the others in the other, or
    /// all in the first.
    pub fn middle(self, stage: Stage<'_>, inputs: [&[f64]; 2], outputs: [&mut [f64]; 2]) {
        let in_halves = !outputs[1].is_empty();
        let groups = if in_halves { stage.groups / 2 } else { stage.groups };
        assert!(
            groups << u32::from(in_halves) == stage.groups,
            "as many groups in each half"
        );
        for (half, blocks) in outputs.into_iter().take(1 + usize::from(in_halves)).enumerate() {
            assert_eq!(blocks.len(), groups * stage.group(), "the outputs of the groups");
            let re = blocks.as_mut_ptr();
            let im = blocks[LANES..].as_mut_ptr();
            let run = half * groups..(half + 1) * groups;
            // SAFETY: the outputs of each group and r are `span` blocks after one another, each block's imaginary parts after
            // its real ones: `groups * radix * span` blocks in all, which is what `blocks` holds.
            unsafe { self.run(stage, inputs, run, [re, im], BLOCK) };
        }
    }

    /// The last stage, of one group and a radix that has a kernel, its outputs the numbers re + i·im, and its inputs as
    /// [`middle`](Self::middle) takes them.
    pub fn last(self, stage: Stage<'_>, inputs: [&[f64]; 2], re: &mut [f64], im: &mut [f64]) {
        assert!(
            stage.groups == 1 && re.len() == im.len() && 2 * re.len() == stage.group(),
            "a group of outputs"
        );
        // SAFETY: the outputs of each r are `span` times eight numbers after one another in either slice, `radix` times as
        // many in all, which is what each holds.
        unsafe { self.run(stage, inputs, 0..1, [re.as_mut_ptr(), im.as_mut_ptr()], LANES) };
    }

    /// These of a stage's groups, their outputs from `re` and `im` on, `onward` numbers from each eight to the next.
    ///
    /// # Safety
    ///
    /// Each pointer has to be one to memory for as many times `radix * span` times eight numbers as groups run, so far
    /// apart, which no other reference reaches and which are not among the inputs.
    unsafe fn run(
        self,
        stage: Stage<'_>,
        [near, far]: [&[f64]; 2],
        run: std::ops::Range<usize>,
        [re, im]: [*mut f64; 2],
        onward: usize,
    ) {
        let Stage {
            radix,
            span,
            groups,
            twiddles,
            roots,
        } = stage;
        let kernel = self.0.later[radix].expect("a radix that has a kernel");
        // An input's numbers over all groups.
        let apart = BLOCK * span * groups;
        let even = radix.is_multiple_of(2);
        assert!(
            if even {
                near.len() == apart * (radix / 2) && far.len() == near.len()
            } else {
                near.len() == apart * radix && far.is_empty() && roots.len() == 2 * radix
            },
            "the inputs of all groups, and an odd radix's constants"
        );
        assert!(
            span > 0 && run.start < run.end && run.end <= groups && twiddles.len() == BLOCK * (radix - 1) * span,
            "groups of the stage, and a twiddle for each input but the first"
        );
        let from = BLOCK * span * run.start;
        let mut call = Call {
            inputs: near[from..].as_ptr(),
            others: if even { far[from..].as_ptr() } else { ptr::null() },
            re,
            im,
            twiddles: twiddles.as_ptr(),
            inputs_apart: NUMBER * apart,
            outputs_apart: NUMBER * onward * span,
            onward: NUMBER * onward,
            span,
            groups: run.len(),
            roots: roots.as_ptr(),
            ..Call::new()
        };
        // SAFETY: the kernel is one of a level that this processor has. Of each input it reads the blocks of the groups in
        // `run`, `span` for each, which lie in the slices as has just been found, the inputs from R/2 on, of an even radix,
        // in the second one; the twiddles of a group, a block for each input but the first and each block of a group; and an
        // odd radix's constants. It writes as many blocks for each output, to memory that the caller answers for, and to the
        // call, by a pointer that may. There is a group at least, and a block in each.
        unsafe { set::run(kernel, (&raw mut call).cast_const()) };
    }
}
