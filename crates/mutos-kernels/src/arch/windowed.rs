// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The windowed halfband stages by the kernels.

use std::collections::TryReserveError;
use std::mem::offset_of;
use std::ptr;

use super::Choice;
use super::set::{Kernel, STRIDE, run};
use crate::aligned::Table;
use crate::level::Level;
use crate::scratch::Room;

/// What a kernel goes by.
#[repr(C)]
pub struct Call {
    /// The rows of taps, M + W − 1 of W.
    rows: *const f64,
    /// The oldest input of the first output.
    inputs: *const f64,
    /// The first output's middle input.
    middle: *const f64,
    outputs: *mut f64,
    /// How many of the rows that the older inputs are taken by, from the first on, every lane takes, at least 1.
    older: usize,
    /// The set's own constants.
    others: *const u64,
    /// The middle input's tap.
    center: f64,
    /// The last row.
    last: *const f64,
    /// The newest input of the last output, for the kernels whose vectors count from the last one on the way back.
    newest: *const f64,
    /// How many of the rows that the newer inputs are taken by, from the last back, every lane takes, at least 1: together with
    /// the others, all rows but the first W − 1 and the last.
    newer: usize,
    /// The newest input of the first vector's last output, for the kernels whose vectors count from the first one.
    first_newest: *const f64,
}

const _: () = assert!(
    offset_of!(Call, older) == 32
        && offset_of!(Call, others) == 40
        && offset_of!(Call, center) == 48
        && offset_of!(Call, last) == 56
        && offset_of!(Call, newest) == 64
        && offset_of!(Call, newer) == 72
        && offset_of!(Call, first_newest) == 80,
    "the places that the kernels know"
);

/// The kernels of the stages at one level. They take an output's inputs from both ends towards the middle, in two sums, as the
/// taps grow that way: the sums are small, and so are the units that they are rounded in, until their last terms.
#[derive(Clone, Copy, Debug)]
pub struct Kernels {
    /// W, the lanes of a vector.
    pub lanes: usize,
    /// Down by 2, for 1 vector of outputs, 2 and so on.
    pub down: &'static [Kernel<Call>],
    /// Up by 2, for 1 vector of the taps' sums, 2 and so on.
    pub up: &'static [Kernel<Call>],
    /// The constants that they take besides the rows.
    pub others: &'static [u64],
}

/// A windowed stage's taps, laid out for the kernels of one level.
#[derive(Debug)]
pub struct Windowed {
    kernels: Kernels,
    /// The rows: row s holds in lane l the tap with which output l of W takes input s, the first being the
    /// oldest that output 0 takes, and −1 where output l does not take it.
    rows: Table,
    /// M, how many inputs an output takes besides its middle one.
    taps: usize,
    /// How many of the rows that every lane takes go to each of the two sums, as [`split`] gives them.
    split: [usize; 2],
    center: f64,
}

/// The most lanes of a vector.
const WIDEST: usize = 8;

/// How many of the rows that every lane takes each of the two sums has, of so many taps in vectors of so many lanes: that of the
/// older inputs, from the first row on, and that of the newer ones, from the last back. The rows of the newer inputs are about
/// half of all, and an odd number, by which two lanes take them in pairs but the last one. None where a sum would have none:
/// the kernels begin each with such a row, and count from there.
fn split(taps: usize, lanes: usize) -> Option<[usize; 2]> {
    let newer = ((taps + lanes - 1) / 2) | 1;
    let split = [taps.checked_sub(newer)?, (newer + 1).checked_sub(lanes)?];
    split.iter().all(|&rows| rows > 0).then_some(split)
}

impl Windowed {
    /// How many numbers lie from one input that the taps take to the next, as a decimator holds them.
    pub const STRIDE: usize = STRIDE;

    /// How many numbers beyond the last input of a line the kernels may read, whose places in a vector
    /// make no output.
    pub const SLACK: usize = STRIDE * WIDEST;

    /// The layout of the stage of taps h₀, h₁ and so on for `level`; none where that has no kernel for it,
    /// as for the shortest stages.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn new(level: Level, taps: &[f64]) -> Result<Option<Self>, TryReserveError> {
        Self::of(level, taps, taps[0])
    }

    /// The same of the last one of these taps and every second one before it, without a middle one besides: the half of the
    /// taps of a filter that has none of 0, which every second input takes.
    ///
    /// # Errors
    ///
    /// Where its memory cannot be had.
    pub fn of_every_second(level: Level, taps: &[f64]) -> Result<Option<Self>, TryReserveError> {
        Self::of(level, taps, 0.0)
    }

    fn of(level: Level, taps: &[f64], center: f64) -> Result<Option<Self>, TryReserveError> {
        let half = taps.len() - 1;
        let count = half + 1;
        let Some(kernels) = level.set().windowed(count) else {
            return Ok(None);
        };
        let lanes = kernels.lanes;
        let Some(split) = split(count, lanes) else {
            return Ok(None);
        };
        // The tap of the input that is `age` inputs older than the output's newest.
        let tap = |age: usize| taps[half.abs_diff(2 * age)];
        let row = |s: usize| {
            (0..lanes).map(move |lane| {
                let taken = s >= lane && s - lane < count;
                if taken { tap(count - 1 + lane - s) } else { -1.0 }
            })
        };
        let rows = count + lanes - 1;
        Ok(Some(Self {
            kernels,
            rows: Table::new(rows * lanes, (0..rows).flat_map(row))?,
            taps: count,
            split,
            center,
        }))
    }

    /// The outputs of a decimating stage: `inputs` from the oldest input of the first of them and `middle` from
    /// its middle input, each [`Windowed::STRIDE`] numbers further on from one output to the next.
    pub fn down(&self, inputs: &[f64], middle: &[f64], outputs: Room<'_>) {
        self.run(self.kernels.down, STRIDE, 1, inputs, middle, outputs);
    }

    /// The outputs of an interpolating stage, twice the taps' sums and the middle inputs in turn: `inputs` from the
    /// oldest input of the first sum and `middle` from its middle input, one further on for each.
    pub fn up(&self, inputs: &[f64], middle: &[f64], outputs: Room<'_>) {
        self.run(self.kernels.up, 1, 2, inputs, middle, outputs);
    }

    /// The sums of as many vectors as `outputs` has room for, `made` numbers for each lane, and of one more in
    /// part, by tiles of as many vectors as the kernels take, as evenly divided as may be.
    fn run(
        &self,
        kernels: &[Kernel<Call>],
        stride: usize,
        made: usize,
        inputs: &[f64],
        middle: &[f64],
        mut outputs: Room<'_>,
    ) {
        let lanes = self.kernels.lanes;
        let count = outputs.len() / made;
        let vectors = count.div_ceil(lanes);
        let taken = stride * lanes * vectors;
        assert!(
            inputs.len() >= taken + stride * (self.taps - 1) && middle.len() >= taken && outputs.len() == made * count,
            "the inputs of whole vectors, and room for whole outputs"
        );
        let to = outputs.as_mut_ptr();
        let rows = self.taps + lanes - 1;
        let [older, newer] = self.split;
        let mut call = Call {
            rows: self.rows.numbers().as_ptr(),
            inputs: ptr::null(),
            middle: ptr::null(),
            outputs: ptr::null_mut(),
            older,
            others: self.kernels.others.as_ptr(),
            center: self.center,
            last: self.rows.numbers()[(rows - 1) * lanes..].as_ptr(),
            newest: ptr::null(),
            newer,
            first_newest: ptr::null(),
        };
        let (mut from, whole) = (0, count / lanes);
        let mut part = [0.0; 2 * WIDEST];
        while from < vectors {
            let (left, tiles) = (whole - from, (whole - from).div_ceil(kernels.len()));
            let tile = if left == 0 { 1 } else { left.div_ceil(tiles) };
            let at = from * lanes;
            call.inputs = inputs[stride * at..].as_ptr();
            call.newest = inputs[stride * (at + tile * lanes + self.taps - 2)..].as_ptr();
            call.first_newest = inputs[stride * (at + lanes + self.taps - 2)..].as_ptr();
            call.middle = middle[stride * at..].as_ptr();
            let to = to.wrapping_add(made * at);
            call.outputs = if left == 0 { part.as_mut_ptr() } else { to };
            // SAFETY: the level that the layout was made for is one that this processor has; the rows are in the
            // table; the inputs and the middle ones reach to the end of the vectors, by the assertion; and
            // there is room for the outputs of the vectors but the last, and for those of one in part in
            // `part`.
            unsafe { run(kernels[tile - 1], &raw const call) };
            if left == 0 {
                // SAFETY: there is room for the outputs that are left, fewer than `part` has.
                unsafe { ptr::copy_nonoverlapping(part.as_ptr(), to, made * (count - at)) };
            }
            from += tile;
        }
        // SAFETY: the vectors, whole ones and one in part, have every output.
        unsafe { outputs.fill() };
    }
}
