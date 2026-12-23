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
//! inputs change no sum of the other lanes.
//!
//! Every output is two sums, one of its older inputs, from the oldest on, and one of its newer ones, from the newest back,
//! which meet near the middle. The taps grow towards it, so that each sum stays small until its last terms, and is rounded
//! in small units until then. One sum from the oldest input to the newest would take half of them once it is as large as
//! the output, and err some four times as much. The rows are taken from both ends so, and the first sums wait in the place
//! of the outputs.
//!
//! So each multiplication reads an input, while most processors read no more vectors in a cycle than they multiply,
//! and Ice Lake reads fewer. But by row s + W a vector takes the very input that the next vector takes by row s.
//! Where the vectors run in G groups, vector v in group v mod G, and each group W rows ahead of the next one,
//! one vector of each group takes the same input at a time, by its group's row, and V vectors read V/G inputs and G
//! rows for V multiplications. The groups begin one after another, and end so. The rows from the last one back are the mirror
//! of this: the vectors count from the last one, whose sum is in register 0.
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
    // From one group's row to the next one's, W rows further back, and from a row and its inputs to the next ones: on from the
    // first row, or back from the last.
    (row on, 0) => { "vmovupd ymm12, [rsi]\n" };
    (row on, 1) => { "vmovupd ymm13, [rsi - 128]\n" };
    (row back, 0) => { "vmovupd ymm12, [rsi]\n" };
    (row back, 1) => { "vmovupd ymm13, [rsi + 128]\n" };
    (next on, $inputs:expr) => { concat!("add rsi, 32\nadd rdx, ", $inputs, "/4\n") };
    (next back, $inputs:expr) => { concat!("sub rsi, 32\nsub rdx, ", $inputs, "/4\n") };
    (lag) => { "4" };
    // The rows that some lanes take: lane 0 alone, then lanes 0 and 1, and so on; or lane 3 alone, then lanes 2 and 3.
    (enter on, $row:expr) => { concat!("mov r11, r10\nmov eax, 3\n2:\n", $row, "add r11, 32\ndec eax\njnz 2b\n") };
    (enter back, $row:expr) => {
        concat!("lea r11, [r10 + 160]\nmov eax, 3\n2:\n", $row, "sub r11, 32\ndec eax\njnz 2b\n")
    };
    (input on, $g:tt $inputs:expr) => { concat!("vbroadcastsd ymm14, [rdx + ", $inputs, "*(\\v - ", $g, ")]\n") };
    (input back, $g:tt $inputs:expr) => { concat!("vbroadcastsd ymm14, [rdx - ", $inputs, "*(\\v - ", $g, ")]\n") };
    (taken, 0) => { "vfmadd231pd ymm\\v, ymm12, ymm14\n" };
    (taken, 1) => { "vfmadd231pd ymm\\v, ymm13, ymm14\n" };
    // An input for one vector, whose lanes all take it, or some.
    (alone all) => { "" };
    (alone some) => { "vmovupd ymm15, [r11]\n" };
    (alone $to:ident all, $g:tt $inputs:expr) => { concat!(halfband_4!(input $to, $g $inputs), halfband_4!(taken, $g)) };
    (alone $to:ident some, $g:tt $inputs:expr) => {
        concat!(halfband_4!(input $to, $g $inputs), "vandpd ymm14, ymm14, ymm15\n", halfband_4!(taken, $g))
    };
    // The input for a vector of each group.
    (among all, $g:tt) => { halfband_4!(taken, $g) };
    (among some, 0) => { "vandpd ymm15, ymm14, [r11]\nvfmadd231pd ymm\\v, ymm12, ymm15\n" };
    (among some, 1) => { "vandpd ymm15, ymm14, [r11]\nvfmadd231pd ymm\\v, ymm13, ymm15\n" };
    // The outputs of a decimator: a vector of them takes every second input, the middle ones between the others, and at
    // last the middle ones, times the middle tap. `$k` is the vector whose sum of newer inputs is in register v.
    (down inputs) => { "64" };
    (down keep) => { "vmovupd [r8 + 32*\\v], ymm\\v\n" };
    (down begin) => { "vbroadcastsd ymm15, [rdi + 48]\n" };
    (down, $k:expr) => {
        concat!(
            "vaddpd ymm\\v, ymm\\v, [r8 + 32*", $k, "]\n",
            "vmovupd ymm12, [rcx + 64*", $k, "]\n",
            "vunpcklpd ymm12, ymm12, [rcx + 64*", $k, " + 32]\n",
            "vpermpd ymm12, ymm12, 0xd8\n",
            "vfmadd231pd ymm\\v, ymm15, ymm12\n",
            "vmovupd [r8 + 32*", $k, "], ymm\\v\n"
        )
    };
    // Those of an interpolator: the sums, doubled, and the middle inputs in turn.
    (up inputs) => { "32" };
    (up keep) => { "vmovupd [r8 + 64*\\v], ymm\\v\n" };
    (up begin) => { "" };
    (up, $k:expr) => {
        concat!(
            "vaddpd ymm\\v, ymm\\v, [r8 + 64*", $k, "]\n",
            "vaddpd ymm\\v, ymm\\v, ymm\\v\n",
            "vmovupd ymm12, [rcx + 32*", $k, "]\n",
            "vunpcklpd ymm13, ymm\\v, ymm12\n",
            "vunpckhpd ymm12, ymm\\v, ymm12\n",
            "vperm2f128 ymm14, ymm13, ymm12, 0x20\n",
            "vperm2f128 ymm13, ymm13, ymm12, 0x31\n",
            "vmovupd [r8 + 64*", $k, "], ymm14\n",
            "vmovupd [r8 + 64*", $k, " + 32], ymm13\n"
        )
    };
}

/// What they do in vectors of 8 numbers. zmm24 and zmm25 are the groups' rows, zmm28 an input, and k1 the lanes that
/// take it.
#[rustfmt::skip] // An instruction a line.
macro_rules! halfband_8 {
    (clear) => { "vpxorq zmm\\v, zmm\\v, zmm\\v\n" };
    (row on, 0) => { "vmovupd zmm24, [rsi]\n" };
    (row on, 1) => { "vmovupd zmm25, [rsi - 512]\n" };
    (row back, 0) => { "vmovupd zmm24, [rsi]\n" };
    (row back, 1) => { "vmovupd zmm25, [rsi + 512]\n" };
    (next on, $inputs:expr) => { concat!("add rsi, 64\nadd rdx, ", $inputs, "/8\n") };
    (next back, $inputs:expr) => { concat!("sub rsi, 64\nsub rdx, ", $inputs, "/8\n") };
    (lag) => { "8" };
    (enter on, $row:expr) => {
        concat!("mov eax, 1\n2:\nkmovd k1, eax\n", $row, "lea eax, [rax + rax + 1]\ncmp eax, 255\njne 2b\n")
    };
    (enter back, $row:expr) => {
        concat!("mov eax, 128\n2:\nkmovd k1, eax\n", $row, "shr eax, 1\nor eax, 128\ncmp eax, 255\njne 2b\n")
    };
    (sign on) => { "+" };
    (sign back) => { "-" };
    (input $to:ident, $g:tt $inputs:expr) => {
        concat!("vbroadcastsd zmm28, [rdx ", halfband_8!(sign $to), " ", $inputs, "*(\\v - ", $g, ")]\n")
    };
    (mask all) => { "" };
    (mask some) => { "{{k1}}" };
    (row_of 0) => { "24" };
    (row_of 1) => { "25" };
    (alone $lanes:ident) => { "" };
    (alone $to:ident $lanes:ident, $g:tt $inputs:expr) => {
        concat!(
            "vfmadd231pd zmm\\v", halfband_8!(mask $lanes), ", zmm", halfband_8!(row_of $g),
            ", qword ptr [rdx ", halfband_8!(sign $to), " ", $inputs, "*(\\v - ", $g, ")]{{1to8}}\n"
        )
    };
    (among $lanes:ident, $g:tt) => {
        concat!("vfmadd231pd zmm\\v", halfband_8!(mask $lanes), ", zmm", halfband_8!(row_of $g), ", zmm28\n")
    };
    (down inputs) => { "128" };
    (down keep) => { "vmovupd [r8 + 64*\\v], zmm\\v\n" };
    (down begin) => { "vmovupd zmm25, [r10]\nvbroadcastsd zmm26, [rdi + 48]\n" };
    (down, $k:expr) => {
        concat!(
            "vaddpd zmm\\v, zmm\\v, [r8 + 64*", $k, "]\n",
            "vmovapd zmm27, zmm25\n",
            "vmovupd zmm28, [rcx + 128*", $k, "]\n",
            "vpermi2pd zmm27, zmm28, [rcx + 128*", $k, " + 64]\n",
            "vfmadd231pd zmm\\v, zmm26, zmm27\n",
            "vmovupd [r8 + 64*", $k, "], zmm\\v\n"
        )
    };
    (up inputs) => { "64" };
    (up keep) => { "vmovupd [r8 + 128*\\v], zmm\\v\n" };
    (up begin) => { "vmovupd zmm25, [r10 + 64]\nvmovupd zmm26, [r10 + 128]\n" };
    (up, $k:expr) => {
        concat!(
            "vaddpd zmm\\v, zmm\\v, [r8 + 128*", $k, "]\n",
            "vaddpd zmm\\v, zmm\\v, zmm\\v\n",
            "vmovupd zmm28, [rcx + 64*", $k, "]\n",
            "vmovapd zmm27, zmm25\n",
            "vpermi2pd zmm27, zmm\\v, zmm28\n",
            "vpermt2pd zmm\\v, zmm26, zmm28\n",
            "vmovupd [r8 + 128*", $k, "], zmm27\n",
            "vmovupd [r8 + 128*", $k, " + 64], zmm\\v\n"
        )
    };
}

/// One row of each of these groups for their vectors among `$v`, each group with the lanes that take it, all or some, on the
/// way on from the first row or back from the last.
#[rustfmt::skip] // An instruction a line.
macro_rules! halfband_row {
    ($w:ident $to:ident $v:literal $inputs:expr, $groups:literal: $g:tt $lanes:ident) => {
        concat!(
            $w!(row $to, $g), $w!(alone $lanes),
            ".irp v, ", $v, "\n.if \\v % ", $groups, " == ", $g, "\n",
            $w!(alone $to $lanes, $g $inputs),
            ".endif\n.endr\n",
            $w!(next $to, $inputs)
        )
    };
    ($w:ident $to:ident $v:literal $inputs:expr, $groups:literal: $g:tt $lanes:ident $(, $h:tt $others:ident)+) => {
        concat!(
            $w!(row $to, $g), $($w!(row $to, $h),)+
            ".irp v, ", $v, "\n.if \\v % ", $groups, " == ", $g, "\n",
            $w!(input $to, $g $inputs), $w!(among $lanes, $g),
            ".endif\n",
            $(".if \\v % ", $groups, " == ", $h, "\n", $w!(among $others, $h), ".endif\n",)+
            ".endr\n",
            $w!(next $to, $inputs)
        )
    };
}

/// The rows of one half of a stage for the vectors in `$v`, which run in so many groups: these begin one after another, each
/// by the rows that some lanes take and one that all take, go on side by side, and end in the order in which they began.
#[rustfmt::skip] // A step a line.
macro_rules! halfband_rows {
    ($w:ident $to:ident $v:literal $inputs:expr, 1) => {
        concat!(
            $w!(enter $to, halfband_row!($w $to $v $inputs, 1: 0 some)),
            halfband_rows!(whole halfband_row!($w $to $v $inputs, 1: 0 all))
        )
    };
    ($w:ident $to:ident $v:literal $inputs:expr, 2) => {
        concat!(
            "sub r9, ", $w!(lag), "\n",
            $w!(enter $to, halfband_row!($w $to $v $inputs, 2: 0 some)),
            halfband_row!($w $to $v $inputs, 2: 0 all),
            $w!(enter $to, halfband_row!($w $to $v $inputs, 2: 0 all, 1 some)),
            halfband_rows!(whole halfband_row!($w $to $v $inputs, 2: 0 all, 1 all)),
            "mov eax, ", $w!(lag), "\n4:\n",
            halfband_row!($w $to $v $inputs, 2: 1 all),
            "dec eax\njnz 4b\n"
        )
    };
    (whole $row:expr) => { concat!(".p2align 6\n3:\n", $row, "dec r9\njnz 3b\n") };
}

/// One kernel, for the vectors in `$v`, of which `$last` is the last: the rows of the older inputs, those of the newer ones,
/// and then what `$way`, down or up, makes of the sums.
macro_rules! halfband {
    ($name:ident: $w:ident $groups:tt $way:ident $v:literal $last:literal) => {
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
                halfband_rows!($w on $v $w!($way inputs), $groups),
                concat!(".irp v, ", $v, "\n", $w!($way keep), $w!(clear), ".endr"),
                "mov rsi, [rdi + 56]",
                "mov rdx, [rdi + 64]",
                "mov r9, [rdi + 72]",
                halfband_rows!($w back $v $w!($way inputs), $groups),
                $w!($way begin),
                concat!(".irp v, ", $v, "\n", $w!($way, concat!("(", $last, " - \\v)")), ".endr"),
                "vzeroupper",
                "ret",
            )
        }
    };
}

/// The kernels of so many groups, a decimator's and an interpolator's, for one vector, two and so on.
macro_rules! halfbands {
    ($module:ident: $w:ident $groups:tt, $count:literal: $($down:ident $up:ident $v:literal $last:literal),+) => {
        mod $module {
            use core::arch::naked_asm;

            use super::super::{Kernel, windowed};

            $(
                halfband!($down: $w $groups down $v $last);
                halfband!($up: $w $groups up $v $last);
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
            down_1 up_1 "0" "0",
            down_2 up_2 "0, 1" "1",
            down_3 up_3 "0, 1, 2" "2",
            down_4 up_4 "0, 1, 2, 3" "3",
            down_5 up_5 "0, 1, 2, 3, 4" "4",
            down_6 up_6 "0, 1, 2, 3, 4, 5" "5",
            down_7 up_7 "0, 1, 2, 3, 4, 5, 6" "6",
            down_8 up_8 "0, 1, 2, 3, 4, 5, 6, 7" "7",
            down_9 up_9 "0, 1, 2, 3, 4, 5, 6, 7, 8" "8",
            down_10 up_10 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9" "9",
            down_11 up_11 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10" "10",
            down_12 up_12 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11" "11"
        }
    };
    ($module:ident: halfband_8 $groups:tt) => {
        halfbands! {
            $module: halfband_8 $groups, 16:
            down_1 up_1 "0" "0",
            down_2 up_2 "0, 1" "1",
            down_3 up_3 "0, 1, 2" "2",
            down_4 up_4 "0, 1, 2, 3" "3",
            down_5 up_5 "0, 1, 2, 3, 4" "4",
            down_6 up_6 "0, 1, 2, 3, 4, 5" "5",
            down_7 up_7 "0, 1, 2, 3, 4, 5, 6" "6",
            down_8 up_8 "0, 1, 2, 3, 4, 5, 6, 7" "7",
            down_9 up_9 "0, 1, 2, 3, 4, 5, 6, 7, 8" "8",
            down_10 up_10 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9" "9",
            down_11 up_11 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10" "10",
            down_12 up_12 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11" "11",
            down_13 up_13 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12" "12",
            down_14 up_14 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13" "13",
            down_15 up_15 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14" "14",
            down_16 up_16 "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15" "15"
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
