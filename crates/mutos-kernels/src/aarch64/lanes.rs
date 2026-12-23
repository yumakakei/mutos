// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels that run the sections of one signal, of two or of four side by side, two samples a step
//! ([`super::super::lanes`]), in two to four of NEON's vectors.
//!
//! A step takes the vectors from the last to the first, so that each finds the outputs of the step before in the
//! registers of the vector before it. The next states come first, whose recursion is what a step waits for: they gather
//! in registers that nothing needs any more, and the outputs then in those of the states that they end. So the
//! registers take turns in their roles, a pair of them each. Those of the states and of the outputs of every vector but
//! the last change places at each step. Of the last one four pairs take turns: one that is free, which the next states
//! take, the states, the outputs, and what the first vector takes: of one signal the last outputs but one, a lane on
//! and with the next samples, and of two the samples alone. After four steps every register has its role again.
//!
//! Four signals are two chains of two, each in registers of its own. The two lanes of their vectors hold the same
//! section, so that a sum takes its numbers by lanes, two from a register.
//!
//! x0 the call; x1, x9, x10 and x11 the signals' inputs, and x2, x12, x13 and x14 their outputs; x3 the sections'
//! numbers ([`super::super::lanes::ROWS`]); x4 the states that the sections begin with, x5 the masks of those that
//! begin at a step, and x6 where the states and the last outputs go after each step in which a section may end; x7 what
//! is left of the steps. v30 takes the states of a step before, and v31 the numbers that have no registers.

use super::super::lanes::{Call, Kernel, Kernels, Laid, Shape};

/// `$d` ← `$a` times `$c`, or that and what it had.
macro_rules! by {
    ($op:literal $d:tt $a:tt, $c:expr) => {
        concat!($op, " v", $d, ".2d, v", $a, ".2d, ", $c, "\n")
    };
}

/// An operation with number `$row` of a section whose numbers find no registers: two of them come together, and the
/// first one's operation right before that of the second.
#[rustfmt::skip] // A number a line.
macro_rules! from_memory {
    ($op:literal $d:tt $a:tt, $k:tt 0) => { from_memory!(@both $op $d $a, $k "0") };
    ($op:literal $d:tt $a:tt, $k:tt 2) => { from_memory!(@both $op $d $a, $k "2") };
    ($op:literal $d:tt $a:tt, $k:tt 4) => { from_memory!(@both $op $d $a, $k "4") };
    ($op:literal $d:tt $a:tt, $k:tt 6) => { from_memory!(@both $op $d $a, $k "6") };
    ($op:literal $d:tt $a:tt, $k:tt 8) => { from_memory!(@both $op $d $a, $k "8") };
    ($op:literal $d:tt $a:tt, $k:tt 10) => { from_memory!(@both $op $d $a, $k "10") };
    ($op:literal $d:tt $a:tt, $k:tt 12) => { from_memory!(@both $op $d $a, $k "12") };
    ($op:literal $d:tt $a:tt, $k:tt 14) => { from_memory!(@both $op $d $a, $k "14") };
    ($op:literal $d:tt $a:tt, $k:tt 16) => { from_memory!(@both $op $d $a, $k "16") };
    (@both $op:literal $d:tt $a:tt, $k:tt $row:literal) => {
        concat!("ldr q31, [x3, #8*(20*", $k, "+", $row, ")]\n", by!($op $d $a, "v31.d[0]"))
    };
    ($op:literal $d:tt $a:tt, $k:tt $row:tt) => { by!($op $d $a, "v31.d[1]") };
}

/// What each number of a kernel's sections is found by, a macro for each number of vectors: those of one signal lie in
/// rows, a number of each section in a vector, and those of more signals one after another; most of those that every
/// step takes have a register.
#[rustfmt::skip] // A number a line.
macro_rules! three_vectors {
    (enter) => {
        concat!(
            "ldr q24, [x3, #16*18]\n",
            "ldr q25, [x3, #16*(19+18)]\n",
            "ldr q26, [x3, #16*(19*2+18)]\n",
            "ldp q27, q28, [x3, #16*6]\n",
            "ldp q29, q8, [x3, #16*(19+6)]\n",
            "ldp q9, q10, [x3, #16*(19*2+6)]\n",
            "ldp q11, q12, [x3, #16*4]\n",
            "ldp q13, q14, [x3, #16*(19+4)]\n",
            "ldr q15, [x3, #16*(19*2+4)]\n",
        )
    };
    ($op:literal $d:tt $a:tt, 0 18) => { by!($op $d $a, "v24.2d") };
    ($op:literal $d:tt $a:tt, 1 18) => { by!($op $d $a, "v25.2d") };
    ($op:literal $d:tt $a:tt, 2 18) => { by!($op $d $a, "v26.2d") };
    ($op:literal $d:tt $a:tt, 0 6) => { by!($op $d $a, "v27.2d") };
    ($op:literal $d:tt $a:tt, 0 7) => { by!($op $d $a, "v28.2d") };
    ($op:literal $d:tt $a:tt, 1 6) => { by!($op $d $a, "v29.2d") };
    ($op:literal $d:tt $a:tt, 1 7) => { by!($op $d $a, "v8.2d") };
    ($op:literal $d:tt $a:tt, 2 6) => { by!($op $d $a, "v9.2d") };
    ($op:literal $d:tt $a:tt, 2 7) => { by!($op $d $a, "v10.2d") };
    ($op:literal $d:tt $a:tt, 0 4) => { by!($op $d $a, "v11.2d") };
    ($op:literal $d:tt $a:tt, 0 5) => { by!($op $d $a, "v12.2d") };
    ($op:literal $d:tt $a:tt, 1 4) => { by!($op $d $a, "v13.2d") };
    ($op:literal $d:tt $a:tt, 1 5) => { by!($op $d $a, "v14.2d") };
    ($op:literal $d:tt $a:tt, 2 4) => { by!($op $d $a, "v15.2d") };
    ($op:literal $d:tt $a:tt, $k:tt $row:tt) => {
        concat!("ldr q31, [x3, #16*(19*", $k, "+", $row, ")]\n", by!($op $d $a, "v31.2d"))
    };
}
#[rustfmt::skip] // A number a line.
macro_rules! four_vectors {
    (enter) => {
        concat!(
            "ldr q20, [x3, #16*18]\n",
            "ldr q21, [x3, #16*(19+18)]\n",
            "ldr q22, [x3, #16*(19*2+18)]\n",
            "ldr q23, [x3, #16*(19*3+18)]\n",
            "ldr q24, [x3, #16*6]\n",
            "ldr q25, [x3, #16*(19+6)]\n",
            "ldr q26, [x3, #16*(19*2+6)]\n",
            "ldr q27, [x3, #16*(19*3+6)]\n",
            "ldr q28, [x3, #16*7]\n",
            "ldr q29, [x3, #16*(19+7)]\n",
        )
    };
    ($op:literal $d:tt $a:tt, 0 18) => { by!($op $d $a, "v20.2d") };
    ($op:literal $d:tt $a:tt, 1 18) => { by!($op $d $a, "v21.2d") };
    ($op:literal $d:tt $a:tt, 2 18) => { by!($op $d $a, "v22.2d") };
    ($op:literal $d:tt $a:tt, 3 18) => { by!($op $d $a, "v23.2d") };
    ($op:literal $d:tt $a:tt, 0 6) => { by!($op $d $a, "v24.2d") };
    ($op:literal $d:tt $a:tt, 1 6) => { by!($op $d $a, "v25.2d") };
    ($op:literal $d:tt $a:tt, 2 6) => { by!($op $d $a, "v26.2d") };
    ($op:literal $d:tt $a:tt, 3 6) => { by!($op $d $a, "v27.2d") };
    ($op:literal $d:tt $a:tt, 0 7) => { by!($op $d $a, "v28.2d") };
    ($op:literal $d:tt $a:tt, 1 7) => { by!($op $d $a, "v29.2d") };
    ($op:literal $d:tt $a:tt, $k:tt $row:tt) => {
        concat!("ldr q31, [x3, #16*(19*", $k, "+", $row, ")]\n", by!($op $d $a, "v31.2d"))
    };
}
#[rustfmt::skip] // A number a line.
macro_rules! two_sections {
    (enter) => {
        concat!(
            "ldp q4, q5, [x3]\n",
            "ldp q6, q7, [x3, #8*4]\n",
            "ldr q24, [x3, #8*8]\n",
            "ldr q25, [x3, #8*18]\n",
            "ldp q26, q27, [x3, #8*20]\n",
            "ldp q28, q29, [x3, #8*(20+4)]\n",
            "ldr q8, [x3, #8*(20+8)]\n",
            "ldr q9, [x3, #8*(20+18)]\n",
        )
    };
    ($op:literal $d:tt $a:tt, 0 0) => { by!($op $d $a, "v4.d[0]") };
    ($op:literal $d:tt $a:tt, 0 1) => { by!($op $d $a, "v4.d[1]") };
    ($op:literal $d:tt $a:tt, 0 2) => { by!($op $d $a, "v5.d[0]") };
    ($op:literal $d:tt $a:tt, 0 3) => { by!($op $d $a, "v5.d[1]") };
    ($op:literal $d:tt $a:tt, 0 4) => { by!($op $d $a, "v6.d[0]") };
    ($op:literal $d:tt $a:tt, 0 5) => { by!($op $d $a, "v6.d[1]") };
    ($op:literal $d:tt $a:tt, 0 6) => { by!($op $d $a, "v7.d[0]") };
    ($op:literal $d:tt $a:tt, 0 7) => { by!($op $d $a, "v7.d[1]") };
    ($op:literal $d:tt $a:tt, 0 8) => { by!($op $d $a, "v24.d[0]") };
    ($op:literal $d:tt $a:tt, 0 9) => { by!($op $d $a, "v24.d[1]") };
    ($op:literal $d:tt $a:tt, 0 18) => { by!($op $d $a, "v25.d[0]") };
    ($op:literal $d:tt $a:tt, 1 0) => { by!($op $d $a, "v26.d[0]") };
    ($op:literal $d:tt $a:tt, 1 1) => { by!($op $d $a, "v26.d[1]") };
    ($op:literal $d:tt $a:tt, 1 2) => { by!($op $d $a, "v27.d[0]") };
    ($op:literal $d:tt $a:tt, 1 3) => { by!($op $d $a, "v27.d[1]") };
    ($op:literal $d:tt $a:tt, 1 4) => { by!($op $d $a, "v28.d[0]") };
    ($op:literal $d:tt $a:tt, 1 5) => { by!($op $d $a, "v28.d[1]") };
    ($op:literal $d:tt $a:tt, 1 6) => { by!($op $d $a, "v29.d[0]") };
    ($op:literal $d:tt $a:tt, 1 7) => { by!($op $d $a, "v29.d[1]") };
    ($op:literal $d:tt $a:tt, 1 8) => { by!($op $d $a, "v8.d[0]") };
    ($op:literal $d:tt $a:tt, 1 9) => { by!($op $d $a, "v8.d[1]") };
    ($op:literal $d:tt $a:tt, 1 18) => { by!($op $d $a, "v9.d[0]") };
    ($($other:tt)+) => { from_memory!($($other)+) };
}
#[rustfmt::skip] // A number a line.
macro_rules! three_sections {
    (enter) => {
        concat!(
            "ldr q24, [x3, #8*18]\n",
            "ldr q25, [x3, #8*(20+18)]\n",
            "ldr q26, [x3, #8*(20*2+18)]\n",
            "ldp q8, q27, [x3, #8*4]\n",
            "ldp q9, q28, [x3, #8*(20+4)]\n",
            "ldp q10, q29, [x3, #8*(20*2+4)]\n",
            "ldr q11, [x3, #8*8]\n",
            "ldr q12, [x3, #8*(20+8)]\n",
            "ldr q13, [x3, #8*(20*2+8)]\n",
            "ldr q14, [x3, #8*2]\n",
            "ldr q15, [x3, #8*(20+2)]\n",
        )
    };
    ($op:literal $d:tt $a:tt, 0 18) => { by!($op $d $a, "v24.d[0]") };
    ($op:literal $d:tt $a:tt, 1 18) => { by!($op $d $a, "v25.d[0]") };
    ($op:literal $d:tt $a:tt, 2 18) => { by!($op $d $a, "v26.d[0]") };
    ($op:literal $d:tt $a:tt, 0 6) => { by!($op $d $a, "v27.d[0]") };
    ($op:literal $d:tt $a:tt, 0 7) => { by!($op $d $a, "v27.d[1]") };
    ($op:literal $d:tt $a:tt, 1 6) => { by!($op $d $a, "v28.d[0]") };
    ($op:literal $d:tt $a:tt, 1 7) => { by!($op $d $a, "v28.d[1]") };
    ($op:literal $d:tt $a:tt, 2 6) => { by!($op $d $a, "v29.d[0]") };
    ($op:literal $d:tt $a:tt, 2 7) => { by!($op $d $a, "v29.d[1]") };
    ($op:literal $d:tt $a:tt, 0 4) => { by!($op $d $a, "v8.d[0]") };
    ($op:literal $d:tt $a:tt, 0 5) => { by!($op $d $a, "v8.d[1]") };
    ($op:literal $d:tt $a:tt, 1 4) => { by!($op $d $a, "v9.d[0]") };
    ($op:literal $d:tt $a:tt, 1 5) => { by!($op $d $a, "v9.d[1]") };
    ($op:literal $d:tt $a:tt, 2 4) => { by!($op $d $a, "v10.d[0]") };
    ($op:literal $d:tt $a:tt, 2 5) => { by!($op $d $a, "v10.d[1]") };
    ($op:literal $d:tt $a:tt, 0 8) => { by!($op $d $a, "v11.d[0]") };
    ($op:literal $d:tt $a:tt, 0 9) => { by!($op $d $a, "v11.d[1]") };
    ($op:literal $d:tt $a:tt, 1 8) => { by!($op $d $a, "v12.d[0]") };
    ($op:literal $d:tt $a:tt, 1 9) => { by!($op $d $a, "v12.d[1]") };
    ($op:literal $d:tt $a:tt, 2 8) => { by!($op $d $a, "v13.d[0]") };
    ($op:literal $d:tt $a:tt, 2 9) => { by!($op $d $a, "v13.d[1]") };
    ($op:literal $d:tt $a:tt, 0 2) => { by!($op $d $a, "v14.d[0]") };
    ($op:literal $d:tt $a:tt, 0 3) => { by!($op $d $a, "v14.d[1]") };
    ($op:literal $d:tt $a:tt, 1 2) => { by!($op $d $a, "v15.d[0]") };
    ($op:literal $d:tt $a:tt, 1 3) => { by!($op $d $a, "v15.d[1]") };
    ($($other:tt)+) => { from_memory!($($other)+) };
}
#[rustfmt::skip] // A number a line.
macro_rules! four_sections {
    (enter) => {
        concat!(
            "ldr q20, [x3, #8*18]\n",
            "ldr q21, [x3, #8*(20+18)]\n",
            "ldr q22, [x3, #8*(20*2+18)]\n",
            "ldr q23, [x3, #8*(20*3+18)]\n",
            "ldp q28, q24, [x3, #8*4]\n",
            "ldp q29, q25, [x3, #8*(20+4)]\n",
            "ldr q26, [x3, #8*(20*2+6)]\n",
            "ldr q27, [x3, #8*(20*3+6)]\n",
        )
    };
    ($op:literal $d:tt $a:tt, 0 18) => { by!($op $d $a, "v20.d[0]") };
    ($op:literal $d:tt $a:tt, 1 18) => { by!($op $d $a, "v21.d[0]") };
    ($op:literal $d:tt $a:tt, 2 18) => { by!($op $d $a, "v22.d[0]") };
    ($op:literal $d:tt $a:tt, 3 18) => { by!($op $d $a, "v23.d[0]") };
    ($op:literal $d:tt $a:tt, 0 6) => { by!($op $d $a, "v24.d[0]") };
    ($op:literal $d:tt $a:tt, 0 7) => { by!($op $d $a, "v24.d[1]") };
    ($op:literal $d:tt $a:tt, 1 6) => { by!($op $d $a, "v25.d[0]") };
    ($op:literal $d:tt $a:tt, 1 7) => { by!($op $d $a, "v25.d[1]") };
    ($op:literal $d:tt $a:tt, 2 6) => { by!($op $d $a, "v26.d[0]") };
    ($op:literal $d:tt $a:tt, 2 7) => { by!($op $d $a, "v26.d[1]") };
    ($op:literal $d:tt $a:tt, 3 6) => { by!($op $d $a, "v27.d[0]") };
    ($op:literal $d:tt $a:tt, 3 7) => { by!($op $d $a, "v27.d[1]") };
    ($op:literal $d:tt $a:tt, 0 4) => { by!($op $d $a, "v28.d[0]") };
    ($op:literal $d:tt $a:tt, 0 5) => { by!($op $d $a, "v28.d[1]") };
    ($op:literal $d:tt $a:tt, 1 4) => { by!($op $d $a, "v29.d[0]") };
    ($op:literal $d:tt $a:tt, 1 5) => { by!($op $d $a, "v29.d[1]") };
    ($($other:tt)+) => { from_memory!($($other)+) };
}
#[rustfmt::skip] // A number a line.
macro_rules! one_section_twice {
    (enter) => {
        concat!(
            "ldp q24, q25, [x3]\n",
            "ldp q26, q27, [x3, #8*4]\n",
            "ldr q28, [x3, #8*8]\n",
            "ldr q29, [x3, #8*18]\n",
        )
    };
    ($op:literal $d:tt $a:tt, 0 0) => { by!($op $d $a, "v24.d[0]") };
    ($op:literal $d:tt $a:tt, 0 1) => { by!($op $d $a, "v24.d[1]") };
    ($op:literal $d:tt $a:tt, 0 2) => { by!($op $d $a, "v25.d[0]") };
    ($op:literal $d:tt $a:tt, 0 3) => { by!($op $d $a, "v25.d[1]") };
    ($op:literal $d:tt $a:tt, 0 4) => { by!($op $d $a, "v26.d[0]") };
    ($op:literal $d:tt $a:tt, 0 5) => { by!($op $d $a, "v26.d[1]") };
    ($op:literal $d:tt $a:tt, 0 6) => { by!($op $d $a, "v27.d[0]") };
    ($op:literal $d:tt $a:tt, 0 7) => { by!($op $d $a, "v27.d[1]") };
    ($op:literal $d:tt $a:tt, 0 8) => { by!($op $d $a, "v28.d[0]") };
    ($op:literal $d:tt $a:tt, 0 9) => { by!($op $d $a, "v28.d[1]") };
    ($op:literal $d:tt $a:tt, 0 18) => { by!($op $d $a, "v29.d[0]") };
    ($($other:tt)+) => { from_memory!($($other)+) };
}
#[rustfmt::skip] // A number a line.
macro_rules! two_sections_twice {
    (enter) => {
        concat!(
            "ldr q24, [x3, #8*18]\n",
            "ldr q25, [x3, #8*(20+18)]\n",
            "ldp q28, q26, [x3, #8*4]\n",
            "ldp q29, q27, [x3, #8*(20+4)]\n",
        )
    };
    ($op:literal $d:tt $a:tt, 0 18) => { by!($op $d $a, "v24.d[0]") };
    ($op:literal $d:tt $a:tt, 1 18) => { by!($op $d $a, "v25.d[0]") };
    ($op:literal $d:tt $a:tt, 0 6) => { by!($op $d $a, "v26.d[0]") };
    ($op:literal $d:tt $a:tt, 0 7) => { by!($op $d $a, "v26.d[1]") };
    ($op:literal $d:tt $a:tt, 1 6) => { by!($op $d $a, "v27.d[0]") };
    ($op:literal $d:tt $a:tt, 1 7) => { by!($op $d $a, "v27.d[1]") };
    ($op:literal $d:tt $a:tt, 0 4) => { by!($op $d $a, "v28.d[0]") };
    ($op:literal $d:tt $a:tt, 0 5) => { by!($op $d $a, "v28.d[1]") };
    ($op:literal $d:tt $a:tt, 1 4) => { by!($op $d $a, "v29.d[0]") };
    ($op:literal $d:tt $a:tt, 1 5) => { by!($op $d $a, "v29.d[1]") };
    ($($other:tt)+) => { from_memory!($($other)+) };
}

/// What the rounding of the matrix leaves out of vector `$v`'s next states: `alone`, of a step by itself, by the states
/// before the last step, and `last`, of the four steps that it ends, by those that these began with. Either lies in the
/// call, where a step `alone` and the `first` of four leave their own.
#[rustfmt::skip] // An instruction a line.
macro_rules! left_out {
    (first $of:ident $k:tt $v:tt, $n1:tt $n2:tt, $z1:tt $z2:tt) => { left_out!(@keep $v, $z1 $z2) };
    (between $($rest:tt)+) => { "" };
    (last $of:ident $k:tt $v:tt, $n1:tt $n2:tt, $z1:tt $z2:tt) => {
        concat!(
            left_out!(@before $v "0"), $of!("fmla" $n1 "30", $k 14), $of!("fmla" $n2 "30", $k 15),
            left_out!(@before $v "16"), $of!("fmla" $n1 "30", $k 16), $of!("fmla" $n2 "30", $k 17),
        )
    };
    (alone $of:ident $k:tt $v:tt, $n1:tt $n2:tt, $z1:tt $z2:tt) => {
        concat!(
            left_out!(@before $v "0"), $of!("fmla" $n1 "30", $k 10), $of!("fmla" $n2 "30", $k 11),
            left_out!(@before $v "16"), $of!("fmla" $n1 "30", $k 12), $of!("fmla" $n2 "30", $k 13),
            left_out!(@keep $v, $z1 $z2),
        )
    };
    (@before $v:tt $half:literal) => { concat!("ldr q30, [x0, #192+32*", $v, "+", $half, "]\n") };
    (@keep $v:tt, $z1:tt $z2:tt) => { concat!("stp q", $z1, ", q", $z2, ", [x0, #192+32*", $v, "]\n") };
}

/// A step of vector `$v`, with the numbers of section or row `$k`: from the states `$z1` and `$z2` and the inputs `$x1`
/// and `$x2` to the next states in `$n1` and `$n2`, and to the outputs in the place of the states.
#[rustfmt::skip] // Two sums a line.
macro_rules! section {
    ($of:ident $kind:ident ($k:tt $v:tt), [$n1:tt $n2:tt] [$z1:tt $z2:tt] [$x1:tt $x2:tt]) => {
        concat!(
            $of!("fmul" $n1 $x1, $k 0), $of!("fmul" $n2 $x1, $k 1),
            $of!("fmla" $n1 $x2, $k 2), $of!("fmla" $n2 $x2, $k 3),
            left_out!($kind $of $k $v, $n1 $n2, $z1 $z2),
            $of!("fmla" $n1 $z2, $k 4), $of!("fmla" $n2 $z1, $k 5),
            $of!("fmla" $n1 $z1, $k 6), $of!("fmla" $n2 $z2, $k 7),
            $of!("fmla" $z2 $z1, $k 8), $of!("fmla" $z2 $x1, $k 9),
            $of!("fmla" $z1 $x1, $k 18), $of!("fmla" $z2 $x2, $k 18),
        )
    };
}

/// The vectors of a chain from the last to the first, whose next states go to the free pair `$n` and then each to that
/// of the outputs that the vector after it has taken; the first takes `$x`.
macro_rules! sections {
    ($of:ident $kind:ident [$k:tt] $n:tt $z:tt [] $x:tt) => { section!($of $kind $k, $n $z $x) };
    (
        $of:ident $kind:ident [$k:tt $($ks:tt)+] $n:tt $z:tt
        [[$z1:tt $z2:tt $p1:tt $p2:tt] $($others:tt)*] $x:tt
    ) => {
        concat!(
            section!($of $kind $k, $n $z [$p1 $p2]),
            sections!($of $kind [$($ks)+] [$p1 $p2] [$z1 $z2] [$($others)*] $x),
        )
    };
}

/// The inputs of a chain's first vector, two samples of each signal from `$at` bytes on, or zeros, in `$x1` and `$x2`,
/// which for one signal have the outputs of the sections before the others in it; `$t1` and `$t2` are free.
#[rustfmt::skip] // An instruction a line.
macro_rules! take {
    ((one $in:literal $out:literal) samples $at:literal, $t1:tt $t2:tt, $x1:tt $x2:tt) => {
        concat!(
            "ldp d", $t1, ", d", $t2, ", [", $in, ", #", $at, "]\n",
            "zip1 v", $x1, ".2d, v", $t1, ".2d, v", $x1, ".2d\n",
            "zip1 v", $x2, ".2d, v", $t2, ".2d, v", $x2, ".2d\n",
        )
    };
    ((one $in:literal $out:literal) zeros $at:literal, $t1:tt $t2:tt, $x1:tt $x2:tt) => {
        concat!(
            "movi v", $t1, ".2d, #0\n",
            "zip1 v", $x1, ".2d, v", $t1, ".2d, v", $x1, ".2d\n",
            "zip1 v", $x2, ".2d, v", $t1, ".2d, v", $x2, ".2d\n",
        )
    };
    ((two $a:literal $b:literal $to_a:literal $to_b:literal) samples $at:literal, $t1:tt $t2:tt, $x1:tt $x2:tt) => {
        concat!(
            "ldr q", $t1, ", [", $a, ", #", $at, "]\n",
            "ldr q", $t2, ", [", $b, ", #", $at, "]\n",
            "zip1 v", $x1, ".2d, v", $t1, ".2d, v", $t2, ".2d\n",
            "zip2 v", $x2, ".2d, v", $t1, ".2d, v", $t2, ".2d\n",
        )
    };
    ((two $($places:literal)+) zeros $at:literal, $t1:tt $t2:tt, $x1:tt $x2:tt) => {
        concat!("movi v", $x1, ".2d, #0\nmovi v", $x2, ".2d, #0\n")
    };
}

/// The outputs of a chain's last section to `$at` bytes from the signals' places on, two of each signal: they lie in
/// the last vector, or in the one before it, whose second lane has the last section where the last vector's has none.
#[rustfmt::skip] // An instruction a line.
macro_rules! give {
    ($io:tt none $($rest:tt)+) => { "" };
    ((one $in:literal $out:literal) last $at:literal, $t1:tt $t2:tt, $p1:tt $p2:tt, $($others:tt)*) => {
        concat!(
            "zip2 v", $t1, ".2d, v", $p1, ".2d, v", $p2, ".2d\n",
            "str q", $t1, ", [", $out, ", #", $at, "]\n",
        )
    };
    ($io:tt before $at:literal, $t1:tt $t2:tt, $p1:tt $p2:tt, [$a1:tt $a2:tt $b1:tt $b2:tt] $($others:tt)*) => {
        give!($io last $at, $t1 $t2, $a1 $a2,)
    };
    ((two $a:literal $b:literal $to_a:literal $to_b:literal) last $at:literal, $t1:tt $t2:tt, $p1:tt $p2:tt, $($others:tt)*) => {
        concat!(
            "zip1 v", $t1, ".2d, v", $p1, ".2d, v", $p2, ".2d\n",
            "zip2 v", $t2, ".2d, v", $p1, ".2d, v", $p2, ".2d\n",
            "str q", $t1, ", [", $to_a, ", #", $at, "]\n",
            "str q", $t2, ", [", $to_b, ", #", $at, "]\n",
        )
    };
}

/// A step of a chain: where its signals lie, the numbers and the places of its vectors from the last one down, the
/// pairs of the last vector in their roles, and those of the others.
macro_rules! chain {
    (
        $of:ident $kind:ident $samples:ident $which:ident $at:literal; $io:tt $ks:tt
        [$f1:tt $f2:tt $z1:tt $z2:tt $p1:tt $p2:tt $x1:tt $x2:tt] $($others:tt)*
    ) => {
        concat!(
            take!($io $samples $at, $f1 $f2, $x1 $x2),
            sections!($of $kind $ks [$f1 $f2] [$z1 $z2] [$($others)*] [$x1 $x2]),
            give!($io $which $at, $x1 $x2, $z1 $z2, $($others)*),
        )
    };
}

/// Steps of every chain, one after another, between which the registers take turns in their roles.
macro_rules! steps {
    ($of:ident $which:ident []; $($chain:tt)+) => { "" };
    (
        $of:ident $which:ident [($kind:ident $at:literal) $($left:tt)*];
        $({
            $io:tt $ks:tt [$f1:tt $f2:tt $z1:tt $z2:tt $p1:tt $p2:tt $x1:tt $x2:tt] $([$a1:tt $a2:tt $b1:tt $b2:tt])*
        })+
    ) => {
        concat!(
            $(
                chain!(
                    $of $kind samples $which $at; $io $ks
                    [$f1 $f2 $z1 $z2 $p1 $p2 $x1 $x2] $([$a1 $a2 $b1 $b2])*
                ),
            )+
            steps!(
                $of $which [$($left)*];
                $({$io $ks [$x1 $x2 $f1 $f2 $z1 $z2 $p1 $p2] $([$b1 $b2 $a1 $a2])*})+
            ),
        )
    };
}

/// A step of every chain by itself, after which the registers move back to their roles.
macro_rules! alone {
    (
        $of:ident $samples:ident $which:ident;
        $({
            $io:tt $ks:tt [$f1:tt $f2:tt $z1:tt $z2:tt $p1:tt $p2:tt $x1:tt $x2:tt] $([$a1:tt $a2:tt $b1:tt $b2:tt])*
        })+
    ) => {
        concat!(
            $(
                chain!(
                    $of alone $samples $which "0"; $io $ks
                    [$f1 $f2 $z1 $z2 $p1 $p2 $x1 $x2] $([$a1 $a2 $b1 $b2])*
                ),
                moves!($x1 $p1, $x2 $p2, $p1 $z1, $p2 $z2, $z1 $f1, $z2 $f2),
                $(moves!("30" $a1, $a1 $b1, $b1 "30", "30" $a2, $a2 $b2, $b2 "30"),)*
            )+
        )
    };
}
macro_rules! moves {
    ($($to:tt $from:tt),+) => {
        concat!($("mov v", $to, ".16b, v", $from, ".16b\n"),+)
    };
}

/// The first two numbers of the states of the section of each lane into two rows for each vector, from where `begin`
/// below takes them: in whole vectors, for which a read right after them need not wait. Of one signal a vector has
/// every `$count`th section, of which one that a kernel has no lane for lies behind the others and is read for nothing;
/// and of two a section. The first sections' states lie where the signals' inputs do later.
#[rustfmt::skip] // An instruction a line.
macro_rules! gather {
    ($count:literal; $({$io:tt $ks:tt $($registers:tt)+})+) => { concat!($(gather!(@ $count $io $ks)),+) };
    (@ $count:literal $io:tt [$(($k:tt $v:tt))+]) => { concat!($(gather!(@one $count $io $k $v)),+) };
    (@one $count:literal (one $in:literal $out:literal) $k:tt $v:tt) => {
        gather!(@rows $v, $in, concat!("64*", $k), $in, concat!("64*(", $k, "+", $count, ")"))
    };
    (@one $count:literal (two $a:literal $b:literal $to_a:literal $to_b:literal) $k:tt $v:tt) => {
        gather!(@rows $v, $a, concat!("64*", $k), $b, concat!("64*", $k))
    };
    (@rows $v:tt, $a:literal, $at:expr, $b:literal, $from:expr) => {
        concat!(
            "ldr q0, [", $a, ", #", $at, "]\nldr q1, [", $b, ", #", $from, "]\n",
            "zip1 v2.2d, v0.2d, v1.2d\nzip2 v3.2d, v0.2d, v1.2d\n",
            "stp q2, q3, [x4, #32*", $v, "]\n",
        )
    };
}

/// What is done with the states and the outputs of every vector of a chain, given by their registers from the last
/// vector down: `clear` sets them to 0, `begin` adds the states of the sections that begin at a step, by the masks of
/// these, as what the lanes held before is 0 of either sign, and `keep` leaves all of them, a row each.
#[rustfmt::skip] // An instruction a line.
macro_rules! vectors {
    (
        $what:ident;
        $({
            $io:tt $ks:tt [$f1:tt $f2:tt $z1:tt $z2:tt $p1:tt $p2:tt $x1:tt $x2:tt] $($others:tt)*
        })+
    ) => {
        concat!($(vectors!(@ $what $ks [$f1 $x1 $x2] [[$z1 $z2 $p1 $p2] $($others)*])),+)
    };
    (@ $what:ident [$(($k:tt $v:tt))+] $free:tt [$([$z1:tt $z2:tt $p1:tt $p2:tt])+]) => {
        concat!($(vectors!(@one $what $v $free $z1 $z2 $p1 $p2)),+)
    };
    (@one clear $v:tt [$t:tt $x1:tt $x2:tt] $z1:tt $z2:tt $p1:tt $p2:tt) => {
        concat!(
            "movi v", $z1, ".2d, #0\nmovi v", $z2, ".2d, #0\n",
            "movi v", $p1, ".2d, #0\nmovi v", $p2, ".2d, #0\n",
            "movi v", $x1, ".2d, #0\nmovi v", $x2, ".2d, #0\n",
            "stp q", $z1, ", q", $z2, ", [x0, #192+32*", $v, "]\n",
        )
    };
    (@one begin $v:tt [$t:tt $x1:tt $x2:tt] $z1:tt $z2:tt $p1:tt $p2:tt) => {
        concat!(
            "ldp q30, q31, [x4, #32*", $v, "]\n",
            "ldr q", $t, ", [x5, #16*", $v, "]\n",
            "and v30.16b, v30.16b, v", $t, ".16b\n",
            "and v31.16b, v31.16b, v", $t, ".16b\n",
            "fadd v", $z1, ".2d, v", $z1, ".2d, v30.2d\n",
            "fadd v", $z2, ".2d, v", $z2, ".2d, v31.2d\n",
        )
    };
    (@one keep $v:tt [$t:tt $x1:tt $x2:tt] $z1:tt $z2:tt $p1:tt $p2:tt) => {
        concat!(
            "stp q", $z1, ", q", $z2, ", [x6, #64*", $v, "]\n",
            "stp q", $p1, ", q", $p2, ", [x6, #64*", $v, "+32]\n",
        )
    };
}

/// A kernel: how its numbers are found, how many vectors it has, in which its last section lies, and its chains.
#[rustfmt::skip] // An instruction or a step a line.
macro_rules! kernel {
    ($name:ident, $of:ident $count:literal $which:ident; $($chain:tt)+) => {
        kernel_of!($name, Call, concat!(
            "stp d8, d9, [x0, #128]\nstp d10, d11, [x0, #144]\n",
            "stp d12, d13, [x0, #160]\nstp d14, d15, [x0, #176]\n",
            "add x4, x0, #320\nldp x1, x9, [x4, #256]\nldp x10, x11, [x4, #272]\n",
            gather!($count; $($chain)+),
            "ldp x1, x2, [x0]\nldp x3, x5, [x0, #16]\nldr x6, [x0, #32]\n",
            "ldp x9, x10, [x0, #64]\nldp x11, x12, [x0, #80]\nldp x13, x14, [x0, #96]\n",
            "add x9, x1, x9\nadd x10, x1, x10\nadd x11, x1, x11\n",
            "add x12, x2, x12\nadd x13, x2, x13\nadd x14, x2, x14\n",
            $of!(enter),
            vectors!(clear; $($chain)+),
            // The steps before all sections have begun give no outputs.
            vectors!(begin; $($chain)+),
            "ldr x7, [x0, #40]\ncbz x7, 3f\n2:\n",
            alone!($of samples none; $($chain)+),
            kernel!(@on "16" "x1" "x9" "x10" "x11"),
            "add x5, x5, #16*", $count, "\n",
            vectors!(begin; $($chain)+),
            "subs x7, x7, #1\nb.ne 2b\n3:\n",
            "ldr x7, [x0, #48]\ncbz x7, 5f\n4:\n",
            alone!($of samples $which; $($chain)+),
            kernel!(@on "16" "x1" "x9" "x10" "x11" "x2" "x12" "x13" "x14"),
            "subs x7, x7, #1\nb.ne 4b\n5:\n",
            "ldr x7, [x0, #56]\ncbz x7, 7f\n.p2align 4\n6:\n",
            steps!($of $which [(first "0") (between "16") (between "32") (last "48")]; $($chain)+),
            kernel!(@on "64" "x1" "x9" "x10" "x11" "x2" "x12" "x13" "x14"),
            "subs x7, x7, #1\nb.ne 6b\n7:\n",
            // Those after the first section has ended take no inputs. How far on the next states go lies behind the
            // masks.
            "add x5, x5, #16*", $count, "\n",
            vectors!(keep; $($chain)+),
            "ldr x4, [x5], #8\nadd x6, x6, x4\n",
            "ldr x7, [x0, #40]\ncbz x7, 9f\n8:\n",
            alone!($of zeros $which; $($chain)+),
            kernel!(@on "16" "x2" "x12" "x13" "x14"),
            vectors!(keep; $($chain)+),
            "ldr x4, [x5], #8\nadd x6, x6, x4\n",
            "subs x7, x7, #1\nb.ne 8b\n9:\n",
            "ldp d8, d9, [x0, #128]\nldp d10, d11, [x0, #144]\n",
            "ldp d12, d13, [x0, #160]\nldp d14, d15, [x0, #176]\n",
        ));
    };
    (@on $by:literal $($place:literal)+) => { concat!($("add ", $place, ", ", $place, ", #", $by, "\n"),+) };
}

kernel!(neon_5_of_1, three_vectors 3 before; {
    (one "x1" "x2") [(2 2) (1 1) (0 0)] ["16" "17" "18" "19" "20" "21" "22" "23"] ["4" "5" "6" "7"] ["0" "1" "2" "3"]
});
kernel!(neon_6_of_1, three_vectors 3 last; {
    (one "x1" "x2") [(2 2) (1 1) (0 0)] ["16" "17" "18" "19" "20" "21" "22" "23"] ["4" "5" "6" "7"] ["0" "1" "2" "3"]
});
kernel!(neon_7_of_1, four_vectors 4 before; {
    (one "x1" "x2") [(3 3) (2 2) (1 1) (0 0)] ["12" "13" "14" "15" "16" "17" "18" "19"]
    ["8" "9" "10" "11"] ["4" "5" "6" "7"] ["0" "1" "2" "3"]
});
kernel!(neon_8_of_1, four_vectors 4 last; {
    (one "x1" "x2") [(3 3) (2 2) (1 1) (0 0)] ["12" "13" "14" "15" "16" "17" "18" "19"]
    ["8" "9" "10" "11"] ["4" "5" "6" "7"] ["0" "1" "2" "3"]
});
kernel!(neon_2_of_2, two_sections 2 last; {
    (two "x1" "x9" "x2" "x12") [(1 1) (0 0)] ["16" "17" "18" "19" "20" "21" "22" "23"] ["0" "1" "2" "3"]
});
kernel!(neon_3_of_2, three_sections 3 last; {
    (two "x1" "x9" "x2" "x12") [(2 2) (1 1) (0 0)] ["16" "17" "18" "19" "20" "21" "22" "23"]
    ["4" "5" "6" "7"] ["0" "1" "2" "3"]
});
kernel!(neon_4_of_2, four_sections 4 last; {
    (two "x1" "x9" "x2" "x12") [(3 3) (2 2) (1 1) (0 0)] ["12" "13" "14" "15" "16" "17" "18" "19"]
    ["8" "9" "10" "11"] ["4" "5" "6" "7"] ["0" "1" "2" "3"]
});
kernel!(neon_1_of_4, one_section_twice 2 last; {
    (two "x1" "x9" "x2" "x12") [(0 0)] ["0" "1" "2" "3" "4" "5" "6" "7"]
} {
    (two "x10" "x11" "x13" "x14") [(0 1)] ["16" "17" "18" "19" "20" "21" "22" "23"]
});
kernel!(neon_2_of_4, two_sections_twice 4 last; {
    (two "x1" "x9" "x2" "x12") [(1 2) (0 0)] ["4" "5" "6" "7" "8" "9" "10" "11"] ["0" "1" "2" "3"]
} {
    (two "x10" "x11" "x13" "x14") [(1 3) (0 1)] ["16" "17" "18" "19" "20" "21" "22" "23"] ["12" "13" "14" "15"]
});

/// A kernel in so many vectors; the shape's masks and places are found when the crate is compiled.
macro_rules! shaped {
    ($run:ident, $vectors:literal, $signals:literal, $sections:literal, $lag:literal $(, $once:ident)?) => {{
        const SHAPE: Shape = Shape::new(2, $vectors, $signals, $sections, $lag)$(.$once())?;
        static MASKS: [usize; SHAPE.masks()] = SHAPE.mask();
        Some(Kernel {
            run: $run,
            shape: SHAPE,
            masks: &MASKS,
            numbers: SHAPE.numbers(),
            pass: Laid::<2, $vectors, $signals, $sections, $lag>::pass,
        })
    }};
}

/// The kernels for one signal, two and four.
pub static NEON: [Kernels; 3] = [
    [
        None,
        None,
        None,
        None,
        shaped!(neon_5_of_1, 3, 1, 5, 2),
        shaped!(neon_6_of_1, 3, 1, 6, 2),
        shaped!(neon_7_of_1, 4, 1, 7, 2),
        shaped!(neon_8_of_1, 4, 1, 8, 2),
    ],
    [
        None,
        shaped!(neon_2_of_2, 2, 2, 2, 1, once),
        shaped!(neon_3_of_2, 3, 2, 3, 1, once),
        shaped!(neon_4_of_2, 4, 2, 4, 1, once),
        None,
        None,
        None,
        None,
    ],
    [
        shaped!(neon_1_of_4, 2, 4, 1, 1, once),
        shaped!(neon_2_of_4, 4, 4, 2, 1, once),
        None,
        None,
        None,
        None,
        None,
        None,
    ],
];
