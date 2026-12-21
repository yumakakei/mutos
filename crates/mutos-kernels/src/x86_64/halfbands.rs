// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The macros of the windowed halfbands' kernels, on vectors of W numbers: 4 for x86-64-v3 and 8 for x86-64-v4.
//!
//! Each input goes to every lane of a vector of sums at once, times a row of taps, a lane's each the one with which
//! its output takes that input: no vector of inputs is read, which would lie across two cache lines more often than
//! not, and the sums stay in registers. The first W − 1 rows and the last W − 1 are not every lane's, and their
//! inputs change no sum of the other lanes. Every sum takes its inputs from the oldest on.
//!
//! So each multiplication reads an input, while most processors read no more vectors in a cycle than they multiply,
//! and Ice Lake reads fewer. But by row s + W a vector takes the very input that the next vector takes by row s.
//! Where the vectors run in G groups, vector v in group v mod G, and each group W rows ahead of the next one,
//! one vector of each group takes the same input at a time, by its group's row, and V vectors read V/G inputs and G
//! rows for V multiplications. The groups begin one after another, and end so.
//!
//! rsi the first group's row, rdx its first vector's input, rcx the middle inputs, r8 the outputs, r9 how many rows
//! every lane of one group alone takes, r10 the constants; the registers from 0 up the sums.

use super::{Kernel, windowed};

/// What the kernels do in vectors of 4 numbers. ymm12 and ymm13 are the groups' rows, ymm14 an input, and ymm15 the
/// lanes that take it, or the input in these lanes. The others get an input of 0, whose product with the row's −1
/// there, a zero of negative sign, changes no sum.
#[rustfmt::skip] // An instruction a line.
macro_rules! halfband_4 {
    (clear) => { "vxorpd ymm\\v, ymm\\v, ymm\\v\n" };
    // From one group's row to the next one's, W rows further back, and from a row and its inputs to the next ones.
    (row, 0) => { "vmovupd ymm12, [rsi]\n" };
    (row, 1) => { "vmovupd ymm13, [rsi - 128]\n" };
    (next, $inputs:expr) => { concat!("add rsi, 32\nadd rdx, ", $inputs, "/4\n") };
    (fewer, $groups:literal) => { concat!("sub r9, 4*(", $groups, " - 1)\n") };
    // The rows that some lanes take: lane 0 alone, then lanes 0 and 1, and so on; and all but these.
    (enter, $row:expr) => { concat!("mov r11, r10\nmov eax, 3\n2:\n", $row, "add r11, 32\ndec eax\njnz 2b\n") };
    (leave, $row:expr) => { concat!("lea r11, [r10 + 96]\nmov eax, 3\n4:\n", $row, "add r11, 32\ndec eax\njnz 4b\n") };
    (input, $g:tt $inputs:expr) => { concat!("vbroadcastsd ymm14, [rdx + ", $inputs, "*(\\v - ", $g, ")]\n") };
    (taken, 0) => { "vfmadd231pd ymm\\v, ymm12, ymm14\n" };
    (taken, 1) => { "vfmadd231pd ymm\\v, ymm13, ymm14\n" };
    // An input for one vector, whose lanes all take it, or some.
    (alone all) => { "" };
    (alone some) => { "vmovupd ymm15, [r11]\n" };
    (alone all, $g:tt $inputs:expr) => { concat!(halfband_4!(input, $g $inputs), halfband_4!(taken, $g)) };
    (alone some, $g:tt $inputs:expr) => {
        concat!(halfband_4!(input, $g $inputs), "vandpd ymm14, ymm14, ymm15\n", halfband_4!(taken, $g))
    };
    // The input for a vector of each group.
    (among all, $g:tt) => { halfband_4!(taken, $g) };
    (among some, 0) => { "vandpd ymm15, ymm14, [r11]\nvfmadd231pd ymm\\v, ymm12, ymm15\n" };
    (among some, 1) => { "vandpd ymm15, ymm14, [r11]\nvfmadd231pd ymm\\v, ymm13, ymm15\n" };
    // The outputs of a decimator: a vector of them takes every second input, the middle ones between the others, and at
    // last the middle ones, times the middle tap.
    (down inputs) => { "64" };
    (down begin) => { "vbroadcastsd ymm15, [rdi + 48]\n" };
    (down) => {
        "vmovupd ymm12, [rcx + 64*\\v]
         vunpcklpd ymm12, ymm12, [rcx + 64*\\v + 32]
         vpermpd ymm12, ymm12, 0xd8
         vfmadd231pd ymm\\v, ymm15, ymm12
         vmovupd [r8 + 32*\\v], ymm\\v\n"
    };
    // Those of an interpolator: the sums, doubled, and the middle inputs in turn.
    (up inputs) => { "32" };
    (up begin) => { "" };
    (up) => {
        "vaddpd ymm\\v, ymm\\v, ymm\\v
         vmovupd ymm12, [rcx + 32*\\v]
         vunpcklpd ymm13, ymm\\v, ymm12
         vunpckhpd ymm12, ymm\\v, ymm12
         vperm2f128 ymm14, ymm13, ymm12, 0x20
         vperm2f128 ymm13, ymm13, ymm12, 0x31
         vmovupd [r8 + 64*\\v], ymm14
         vmovupd [r8 + 64*\\v + 32], ymm13\n"
    };
}

/// What they do in vectors of 8 numbers. zmm24 to zmm27 are the groups' rows, zmm28 an input, and k1 the lanes that
/// take it.
#[rustfmt::skip] // An instruction a line.
macro_rules! halfband_8 {
    (clear) => { "vpxorq zmm\\v, zmm\\v, zmm\\v\n" };
    (row, 0) => { "vmovupd zmm24, [rsi]\n" };
    (row, 1) => { "vmovupd zmm25, [rsi - 512]\n" };
    (row, 2) => { "vmovupd zmm26, [rsi - 2*512]\n" };
    (row, 3) => { "vmovupd zmm27, [rsi - 3*512]\n" };
    (next, $inputs:expr) => { concat!("add rsi, 64\nadd rdx, ", $inputs, "/8\n") };
    (fewer, $groups:literal) => { concat!("sub r9, 8*(", $groups, " - 1)\n") };
    (enter, $row:expr) => {
        concat!("mov eax, 1\n2:\nkmovd k1, eax\n", $row, "lea eax, [rax + rax + 1]\ncmp eax, 255\njne 2b\n")
    };
    (leave, $row:expr) => {
        concat!("mov eax, 254\n4:\nkmovd k1, eax\n", $row, "add eax, eax\nand eax, 255\njnz 4b\n")
    };
    (input, $g:tt $inputs:expr) => { concat!("vbroadcastsd zmm28, [rdx + ", $inputs, "*(\\v - ", $g, ")]\n") };
    (mask all) => { "" };
    (mask some) => { "{{k1}}" };
    (row_of 0) => { "24" };
    (row_of 1) => { "25" };
    (row_of 2) => { "26" };
    (row_of 3) => { "27" };
    (alone $lanes:ident) => { "" };
    (alone $lanes:ident, $g:tt $inputs:expr) => {
        concat!(
            "vfmadd231pd zmm\\v", halfband_8!(mask $lanes), ", zmm", halfband_8!(row_of $g),
            ", qword ptr [rdx + ", $inputs, "*(\\v - ", $g, ")]{{1to8}}\n"
        )
    };
    (among $lanes:ident, $g:tt) => {
        concat!("vfmadd231pd zmm\\v", halfband_8!(mask $lanes), ", zmm", halfband_8!(row_of $g), ", zmm28\n")
    };
    (down inputs) => { "128" };
    (down begin) => { "vmovupd zmm25, [r10]\nvbroadcastsd zmm26, [rdi + 48]\n" };
    (down) => {
        "vmovapd zmm27, zmm25
         vmovupd zmm28, [rcx + 128*\\v]
         vpermi2pd zmm27, zmm28, [rcx + 128*\\v + 64]
         vfmadd231pd zmm\\v, zmm26, zmm27
         vmovupd [r8 + 64*\\v], zmm\\v\n"
    };
    (up inputs) => { "64" };
    (up begin) => { "vmovupd zmm25, [r10 + 64]\nvmovupd zmm26, [r10 + 128]\n" };
    (up) => {
        "vaddpd zmm\\v, zmm\\v, zmm\\v
         vmovupd zmm28, [rcx + 64*\\v]
         vmovapd zmm27, zmm25
         vpermi2pd zmm27, zmm\\v, zmm28
         vpermt2pd zmm\\v, zmm26, zmm28
         vmovupd [r8 + 128*\\v], zmm27
         vmovupd [r8 + 128*\\v + 64], zmm\\v\n"
    };
}

/// One row of each of these groups for their vectors among `$v`, each group with the lanes that take it, all or some.
#[rustfmt::skip] // An instruction a line.
macro_rules! halfband_row {
    ($w:ident $v:literal $inputs:expr, $groups:literal: $g:tt $lanes:ident) => {
        concat!(
            $w!(row, $g), $w!(alone $lanes),
            ".irp v, ", $v, "\n.if \\v % ", $groups, " == ", $g, "\n",
            $w!(alone $lanes, $g $inputs),
            ".endif\n.endr\n",
            $w!(next, $inputs)
        )
    };
    ($w:ident $v:literal $inputs:expr, $groups:literal: $g:tt $lanes:ident $(, $h:tt $others:ident)+) => {
        concat!(
            $w!(row, $g), $($w!(row, $h),)+
            ".irp v, ", $v, "\n.if \\v % ", $groups, " == ", $g, "\n",
            $w!(input, $g $inputs), $w!(among $lanes, $g),
            ".endif\n",
            $(".if \\v % ", $groups, " == ", $h, "\n", $w!(among $others, $h), ".endif\n",)+
            ".endr\n",
            $w!(next, $inputs)
        )
    };
}

/// The rows of a stage for the vectors in `$v`, which run in so many groups: these begin one after another, each by the
/// rows that some lanes take and one that all take, go on side by side, and end in the order in which they began.
#[rustfmt::skip] // A step a line.
macro_rules! halfband_rows {
    ($w:ident $v:literal $inputs:expr, 1) => {
        concat!(
            $w!(enter, halfband_row!($w $v $inputs, 1: 0 some)),
            halfband_rows!(whole halfband_row!($w $v $inputs, 1: 0 all)),
            $w!(leave, halfband_row!($w $v $inputs, 1: 0 some))
        )
    };
    ($w:ident $v:literal $inputs:expr, 2) => {
        concat!(
            $w!(fewer, 2),
            $w!(enter, halfband_row!($w $v $inputs, 2: 0 some)),
            halfband_row!($w $v $inputs, 2: 0 all),
            $w!(enter, halfband_row!($w $v $inputs, 2: 0 all, 1 some)),
            halfband_rows!(whole halfband_row!($w $v $inputs, 2: 0 all, 1 all)),
            $w!(leave, halfband_row!($w $v $inputs, 2: 0 some, 1 all)),
            halfband_row!($w $v $inputs, 2: 1 all),
            $w!(leave, halfband_row!($w $v $inputs, 2: 1 some))
        )
    };
    ($w:ident $v:literal $inputs:expr, 3) => {
        concat!(
            $w!(fewer, 3),
            $w!(enter, halfband_row!($w $v $inputs, 3: 0 some)),
            halfband_row!($w $v $inputs, 3: 0 all),
            $w!(enter, halfband_row!($w $v $inputs, 3: 0 all, 1 some)),
            halfband_row!($w $v $inputs, 3: 0 all, 1 all),
            $w!(enter, halfband_row!($w $v $inputs, 3: 0 all, 1 all, 2 some)),
            halfband_rows!(whole halfband_row!($w $v $inputs, 3: 0 all, 1 all, 2 all)),
            $w!(leave, halfband_row!($w $v $inputs, 3: 0 some, 1 all, 2 all)),
            halfband_row!($w $v $inputs, 3: 1 all, 2 all),
            $w!(leave, halfband_row!($w $v $inputs, 3: 1 some, 2 all)),
            halfband_row!($w $v $inputs, 3: 2 all),
            $w!(leave, halfband_row!($w $v $inputs, 3: 2 some))
        )
    };
    ($w:ident $v:literal $inputs:expr, 4) => {
        concat!(
            $w!(fewer, 4),
            $w!(enter, halfband_row!($w $v $inputs, 4: 0 some)),
            halfband_row!($w $v $inputs, 4: 0 all),
            $w!(enter, halfband_row!($w $v $inputs, 4: 0 all, 1 some)),
            halfband_row!($w $v $inputs, 4: 0 all, 1 all),
            $w!(enter, halfband_row!($w $v $inputs, 4: 0 all, 1 all, 2 some)),
            halfband_row!($w $v $inputs, 4: 0 all, 1 all, 2 all),
            $w!(enter, halfband_row!($w $v $inputs, 4: 0 all, 1 all, 2 all, 3 some)),
            halfband_rows!(whole halfband_row!($w $v $inputs, 4: 0 all, 1 all, 2 all, 3 all)),
            $w!(leave, halfband_row!($w $v $inputs, 4: 0 some, 1 all, 2 all, 3 all)),
            halfband_row!($w $v $inputs, 4: 1 all, 2 all, 3 all),
            $w!(leave, halfband_row!($w $v $inputs, 4: 1 some, 2 all, 3 all)),
            halfband_row!($w $v $inputs, 4: 2 all, 3 all),
            $w!(leave, halfband_row!($w $v $inputs, 4: 2 some, 3 all)),
            halfband_row!($w $v $inputs, 4: 3 all),
            $w!(leave, halfband_row!($w $v $inputs, 4: 3 some))
        )
    };
    (whole $row:expr) => { concat!(".p2align 6\n3:\n", $row, "dec r9\njnz 3b\n") };
}

/// One kernel, for the vectors in `$v`: the rows, and then what `$way`, down or up, makes of the sums.
macro_rules! halfband {
    ($name:ident: $w:ident $groups:tt $way:ident $v:literal) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const windowed::Call) {
            naked_asm!(
                "mov rsi, [rdi]",
                "mov rdx, [rdi + 8]",
                "mov rcx, [rdi + 16]",
                "mov r8, [rdi + 24]",
                "mov r9, [rdi + 32]",
                "mov r10, [rdi + 40]",
                concat!(".irp v, ", $v, "\n", $w!(clear), ".endr"),
                halfband_rows!($w $v $w!($way inputs), $groups),
                $w!($way begin),
                concat!(".irp v, ", $v, "\n", $w!($way), ".endr"),
                "vzeroupper",
                "ret",
            )
        }
    };
}

/// The kernels of so many groups, a decimator's and an interpolator's, for one vector, two and so on.
macro_rules! halfbands {
    ($module:ident: $w:ident $groups:tt, $count:literal: $($down:ident $up:ident $v:literal),+) => {
        mod $module {
            use core::arch::naked_asm;

            use super::super::{Kernel, windowed};

            $(
                halfband!($down: $w $groups down $v);
                halfband!($up: $w $groups up $v);
            )+
            pub const DOWN: [Kernel<windowed::Call>; $count] = [$($down),+];
            pub const UP: [Kernel<windowed::Call>; $count] = [$($up),+];
        }
    };
    // Twelve sums take the two fused operations that a processor starts in a cycle for longer than one of them takes,
    // and leave the registers for the rows and the input.
    ($module:ident: halfband_4 $groups:tt) => {
        halfbands! {
            $module: halfband_4 $groups, 12:
            down_1 up_1 "0",
            down_2 up_2 "0, 1",
            down_3 up_3 "0, 1, 2",
            down_4 up_4 "0, 1, 2, 3",
            down_5 up_5 "0, 1, 2, 3, 4",
            down_6 up_6 "0, 1, 2, 3, 4, 5",
            down_7 up_7 "0, 1, 2, 3, 4, 5, 6",
            down_8 up_8 "0, 1, 2, 3, 4, 5, 6, 7",
            down_9 up_9 "0, 1, 2, 3, 4, 5, 6, 7, 8",
            down_10 up_10 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9",
            down_11 up_11 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10",
            down_12 up_12 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11"
        }
    };
    ($module:ident: halfband_8 $groups:tt) => {
        halfbands! {
            $module: halfband_8 $groups, 16:
            down_1 up_1 "0",
            down_2 up_2 "0, 1",
            down_3 up_3 "0, 1, 2",
            down_4 up_4 "0, 1, 2, 3",
            down_5 up_5 "0, 1, 2, 3, 4",
            down_6 up_6 "0, 1, 2, 3, 4, 5",
            down_7 up_7 "0, 1, 2, 3, 4, 5, 6",
            down_8 up_8 "0, 1, 2, 3, 4, 5, 6, 7",
            down_9 up_9 "0, 1, 2, 3, 4, 5, 6, 7, 8",
            down_10 up_10 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9",
            down_11 up_11 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10",
            down_12 up_12 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
            down_13 up_13 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12",
            down_14 up_14 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13",
            down_15 up_15 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14",
            down_16 up_16 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15"
        }
    };
}

/// The kernels of one number of groups for fewer than `from` vectors, and of another one from there on.
pub const fn joined<const N: usize>(
    mut kernels: [Kernel<windowed::Call>; N],
    others: [Kernel<windowed::Call>; N],
    from: usize,
) -> [Kernel<windowed::Call>; N] {
    let mut index = from - 1;
    while index < N {
        kernels[index] = others[index];
        index += 1;
    }
    kernels
}
