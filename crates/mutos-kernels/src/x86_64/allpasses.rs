// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the kernels of the elliptic halfbands' allpass paths ([`super::super::allpasses`]) do on x86-64: one signal in
//! a vector of 128 bits, two in one of 256 and four in one of 512.
//!
//! rdi the call, rsi the first signal's inputs, r11 its outputs, rdx the coefficients, rcx the steps, and the others
//! how far the samples of the other signals lie from the first's; before the first step and after the last one, these
//! and rax hold where the rows of the states lie. Register 13 has no role.

/// What the kinds of vectors do alike, `$v` the registers' name.
#[rustfmt::skip] // An instruction a line.
macro_rules! any_kind {
    ($v:literal enter) => { "mov rsi, [rdi]\nmov r11, [rdi + 8]\nmov rdx, [rdi + 16]\n" };
    ($v:literal level $row:expr, $y:tt, $d:tt, $x:tt) => {
        concat!(
            "vfmadd231pd ", $v, $d, ", ", $v, $x, ", ", $row, "\n",
            "vfnmadd231pd ", $v, $d, ", ", $v, $y, ", ", $row, "\n",
        )
    };
    ($v:literal copy $to:tt, $from:tt) => { concat!("vmovapd ", $v, $to, ", ", $v, $from, "\n") };
    ($v:literal aside $n:tt, $from:tt) => { concat!("vmovapd ", $v, "13, ", $v, $from, "\n") };
    ($v:literal back $n:tt, $to:tt) => { concat!("vmovapd ", $v, $to, ", ", $v, "13\n") };
    ($v:literal on $inputs:expr, $outputs:expr) => { concat!("add rsi, ", $inputs, "\nadd r11, ", $outputs, "\n") };
    ($v:literal ones) => { "mov rcx, [rdi + 24]\ntest rcx, rcx\njz 3f\n2:\n" };
    ($v:literal ones_again) => { "dec rcx\njnz 2b\n3:\n" };
    ($v:literal rounds) => { "mov rcx, [rdi + 32]\ntest rcx, rcx\njz 5f\n.p2align 5\n4:\n" };
    ($v:literal rounds_again) => { "dec rcx\njnz 4b\n5:\n" };
}

/// One signal, for AVX2. xmm15, xmm14, xmm12 and xmm11 have the first levels' coefficients where the levels leave them
/// ([`row_of_16`]).
#[rustfmt::skip] // An instruction a line.
macro_rules! pair_128 {
    (states $n:tt) => { "mov rax, [rdi + 192]\n" };
    (state, $r:expr, $row:tt) => { concat!("vmovupd xmm", $r, ", [rax + 16*", $row, "]\n") };
    (nexts) => { "mov rax, [rdi + 224]\n" };
    (keep, $r:tt, $row:tt) => { concat!("vmovupd [rax + 16*", $row, "], xmm", $r, "\n") };
    (enter $n:tt) => { concat!(any_kind!("xmm" enter), rows_in_16!("xmm" $n)) };
    (leave $n:tt) => { "" };
    (level $n:tt $l:tt, $($roles:tt)+) => { any_kind!("xmm" level row_of_16!("xmm" $n $l), $($roles)+) };
    (row, $r:expr, $at:expr) => { concat!("vmovupd xmm", $r, ", [rdi + ", $at, "]\n") };
    (pairs, $r:expr, $at:expr) => { concat!("vmovupd xmm", $r, ", [rsi + ", $at, "]\n") };
    (singles, $r:expr, $at:expr) => { concat!("vmovddup xmm", $r, ", [rsi + ", $at, "]\n") };
    (give $n:tt, $r:tt, $at:expr) => { concat!("vmovupd [r11 + ", $at, "], xmm", $r, "\n") };
    (lane first $n:tt, $d:tt, $x:tt, $at:expr) => {
        concat!("vblendpd xmm13, xmm", $d, ", xmm", $x, ", 1\n", pair_128!(give $n, "13", $at))
    };
    (lane second $n:tt, $d:tt, $x:tt, $at:expr) => {
        concat!("vblendpd xmm13, xmm", $d, ", xmm", $x, ", 2\n", pair_128!(give $n, "13", $at))
    };
    ($($rest:tt)+) => { any_kind!("xmm" $($rest)+) };
}

/// Two signals, for AVX2, with the same registers.
#[rustfmt::skip] // An instruction a line.
macro_rules! pairs_256 {
    (states $n:tt) => { "mov rax, [rdi + 192]\nmov r10, [rdi + 200]\n" };
    (state, $r:expr, $row:tt) => {
        concat!(
            "vmovupd xmm", $r, ", [rax + 16*", $row, "]\n",
            "vinsertf128 ymm", $r, ", ymm", $r, ", [r10 + 16*", $row, "], 1\n"
        )
    };
    (nexts) => { "mov rax, [rdi + 224]\nmov r10, [rdi + 232]\n" };
    (keep, $r:tt, $row:tt) => {
        concat!(
            "vmovupd [rax + 16*", $row, "], xmm", $r, "\n",
            "vextractf128 [r10 + 16*", $row, "], ymm", $r, ", 1\n"
        )
    };
    (enter) => { concat!(any_kind!("ymm" enter), "mov r8, [rdi + 40]\nmov r9, [rdi + 64]\n") };
    (enter $n:tt) => { concat!(pairs_256!(enter), rows_in_16!("ymm" $n)) };
    (leave $n:tt) => { "" };
    (level $n:tt $l:tt, $($roles:tt)+) => { any_kind!("ymm" level row_of_16!("ymm" $n $l), $($roles)+) };
    (row, $r:expr, $at:expr) => {
        concat!(
            "vmovupd xmm", $r, ", [rdi + ", $at, "]\n",
            "vinsertf128 ymm", $r, ", ymm", $r, ", [rdi + ", $at, " + 16], 1\n"
        )
    };
    (pairs, $r:expr, $at:expr) => {
        concat!(
            "vmovupd xmm", $r, ", [rsi + ", $at, "]\n",
            "vinsertf128 ymm", $r, ", ymm", $r, ", [rsi + r8 + ", $at, "], 1\n"
        )
    };
    (singles, $r:expr, $at:expr) => {
        concat!(
            "vbroadcastsd ymm", $r, ", [rsi + ", $at, "]\n",
            "vbroadcastsd ymm13, [rsi + r8 + ", $at, "]\n",
            "vblendpd ymm", $r, ", ymm", $r, ", ymm13, 12\n"
        )
    };
    (give $n:tt, $r:tt, $at:expr) => {
        concat!(
            "vmovupd [r11 + ", $at, "], xmm", $r, "\n",
            "vextractf128 [r11 + r9 + ", $at, "], ymm", $r, ", 1\n"
        )
    };
    (lane first $n:tt, $d:tt, $x:tt, $at:expr) => {
        concat!("vblendpd ymm13, ymm", $d, ", ymm", $x, ", 5\n", pairs_256!(give $n, "13", $at))
    };
    (lane second $n:tt, $d:tt, $x:tt, $at:expr) => {
        concat!("vblendpd ymm13, ymm", $d, ", ymm", $x, ", 10\n", pairs_256!(give $n, "13", $at))
    };
    ($($rest:tt)+) => { any_kind!("ymm" $($rest)+) };
}

/// Two signals, for AVX-512: k1 the second signal's lanes, and all coefficients in the registers from 16 on.
#[rustfmt::skip] // An instruction a line.
macro_rules! pairs_vl {
    (enter $n:tt) => { concat!(pairs_256!(enter), "mov ecx, 12\nkmovd k1, ecx\n", rows_in_32!("ymm" $n)) };
    (level $n:tt $l:tt, $($roles:tt)+) => { any_kind!("ymm" level row_of_32!("ymm" $l), $($roles)+) };
    (singles, $r:expr, $at:expr) => {
        concat!(
            "vbroadcastsd ymm", $r, ", [rsi + ", $at, "]\n",
            "vbroadcastsd ymm", $r, "{{k1}}, [rsi + r8 + ", $at, "]\n"
        )
    };
    ($($rest:tt)*) => { pairs_256!($($rest)*) };
}

/// Four signals, for AVX-512, with the same registers; k1 to k3 the lanes of the signals after the first, and k4 and k5
/// the first lane of each pair and the second.
#[rustfmt::skip] // An instruction a line.
macro_rules! pairs_512 {
    (states $n:tt) => { "mov rax, [rdi + 192]\nmov r8, [rdi + 200]\nmov r9, [rdi + 208]\nmov r10, [rdi + 216]\n" };
    (state, $r:expr, $row:tt) => {
        concat!(
            "vmovupd xmm", $r, ", [rax + 16*", $row, "]\n",
            "vinsertf128 ymm", $r, ", ymm", $r, ", [r8 + 16*", $row, "], 1\n",
            "vmovupd xmm13, [r9 + 16*", $row, "]\n",
            "vinsertf128 ymm13, ymm13, [r10 + 16*", $row, "], 1\n",
            "vinsertf64x4 zmm", $r, ", zmm", $r, ", ymm13, 1\n"
        )
    };
    (nexts) => {
        "mov rax, [rdi + 224]
         mov r8, [rdi + 232]
         mov r9, [rdi + 240]
         mov r10, [rdi + 248]\n"
    };
    (keep, $r:tt, $row:tt) => {
        concat!(
            "vmovupd [rax + 16*", $row, "], xmm", $r, "\n",
            "vextractf128 [r8 + 16*", $row, "], ymm", $r, ", 1\n",
            "vextractf64x2 [r9 + 16*", $row, "], zmm", $r, ", 2\n",
            "vextractf64x2 [r10 + 16*", $row, "], zmm", $r, ", 3\n"
        )
    };
    (enter $n:tt) => {
        concat!(any_kind!("zmm" enter), "mov [rdi + 256], rbx
         mov [rdi + 264], rbp
         mov r8, [rdi + 40]
         mov r9, [rdi + 48]
         mov r10, [rdi + 56]
         mov rax, [rdi + 64]
         mov rbx, [rdi + 72]
         mov rbp, [rdi + 80]
         mov ecx, 0x0C
         kmovd k1, ecx
         mov ecx, 0x30
         kmovd k2, ecx
         mov ecx, 0xC0
         kmovd k3, ecx
         mov ecx, 0x55
         kmovd k4, ecx
         mov ecx, 0xAA
         kmovd k5, ecx\n", rows_in_32!("zmm" $n))
    };
    (leave $n:tt) => { "mov rbx, [rdi + 256]\nmov rbp, [rdi + 264]\n" };
    (row, $r:expr, $at:expr) => {
        concat!(
            "vmovupd xmm", $r, ", [rdi + ", $at, "]\n",
            "vinsertf128 ymm", $r, ", ymm", $r, ", [rdi + ", $at, " + 16], 1\n",
            "vmovupd xmm13, [rdi + ", $at, " + 32]\n",
            "vinsertf128 ymm13, ymm13, [rdi + ", $at, " + 48], 1\n",
            "vinsertf64x4 zmm", $r, ", zmm", $r, ", ymm13, 1\n"
        )
    };
    (pairs, $r:expr, $at:expr) => {
        concat!(
            "vmovupd xmm", $r, ", [rsi + ", $at, "]\n",
            "vinsertf128 ymm", $r, ", ymm", $r, ", [rsi + r8 + ", $at, "], 1\n",
            "vmovupd xmm13, [rsi + r9 + ", $at, "]\n",
            "vinsertf128 ymm13, ymm13, [rsi + r10 + ", $at, "], 1\n",
            "vinsertf64x4 zmm", $r, ", zmm", $r, ", ymm13, 1\n"
        )
    };
    (singles, $r:expr, $at:expr) => {
        concat!(
            "vbroadcastsd zmm", $r, ", [rsi + ", $at, "]\n",
            "vbroadcastsd zmm", $r, "{{k1}}, [rsi + r8 + ", $at, "]\n",
            "vbroadcastsd zmm", $r, "{{k2}}, [rsi + r9 + ", $at, "]\n",
            "vbroadcastsd zmm", $r, "{{k3}}, [rsi + r10 + ", $at, "]\n"
        )
    };
    (give $n:tt, $r:tt, $at:expr) => {
        concat!(
            "vmovupd [r11 + ", $at, "], xmm", $r, "\n",
            "vextractf128 [r11 + rax + ", $at, "], ymm", $r, ", 1\n",
            "vextractf64x2 [r11 + rbx + ", $at, "], zmm", $r, ", 2\n",
            "vextractf64x2 [r11 + rbp + ", $at, "], zmm", $r, ", 3\n"
        )
    };
    (level $n:tt $l:tt, $($roles:tt)+) => { any_kind!("zmm" level row_of_32!("zmm" $l), $($roles)+) };
    (lane first $n:tt, $d:tt, $x:tt, $at:expr) => {
        concat!("vblendmpd zmm13{{k4}}, zmm", $d, ", zmm", $x, "\n", pairs_512!(give $n, "13", $at))
    };
    (lane second $n:tt, $d:tt, $x:tt, $at:expr) => {
        concat!("vblendmpd zmm13{{k5}}, zmm", $d, ", zmm", $x, "\n", pairs_512!(give $n, "13", $at))
    };
    ($($rest:tt)+) => { any_kind!("zmm" $($rest)+) };
}

/// The row of 64 bytes of coefficients of a level, counted from 0, among so many levels: in a register that these leave
/// free among 16, or in memory.
macro_rules! row_of_16 {
    ($v:literal $levels:tt 0) => {
        concat!($v, "15")
    };
    ($v:literal $levels:tt 1) => {
        concat!($v, "14")
    };
    ($v:literal 3 2) => {
        concat!($v, "12")
    };
    ($v:literal 4 2) => {
        concat!($v, "12")
    };
    ($v:literal 5 2) => {
        concat!($v, "12")
    };
    ($v:literal 4 3) => {
        concat!($v, "11")
    };
    ($v:literal 5 3) => {
        concat!($v, "11")
    };
    ($v:literal $levels:tt $l:tt) => {
        concat!("[rdx + 64*", $l, "]")
    };
}

/// Those that lie in registers into them.
#[rustfmt::skip] // An instruction a line.
macro_rules! rows_in_16 {
    ($v:literal 1) => { concat!("vmovupd ", $v, "15, [rdx]\n") };
    ($v:literal 2) => { concat!(rows_in_16!($v 1), "vmovupd ", $v, "14, [rdx + 64]\n") };
    ($v:literal 3) => { concat!(rows_in_16!($v 2), "vmovupd ", $v, "12, [rdx + 64*2]\n") };
    ($v:literal 4) => { concat!(rows_in_16!($v 3), "vmovupd ", $v, "11, [rdx + 64*3]\n") };
    ($v:literal 5) => { rows_in_16!($v 4) };
    ($v:literal 6) => { rows_in_16!($v 2) };
}

/// The same where there are 32 registers.
macro_rules! row_of_32 {
    ($v:literal 0) => {
        concat!($v, "16")
    };
    ($v:literal 1) => {
        concat!($v, "17")
    };
    ($v:literal 2) => {
        concat!($v, "18")
    };
    ($v:literal 3) => {
        concat!($v, "19")
    };
    ($v:literal 4) => {
        concat!($v, "20")
    };
    ($v:literal 5) => {
        concat!($v, "21")
    };
}
#[rustfmt::skip] // An instruction a line.
macro_rules! rows_in_32 {
    ($v:literal 1) => { concat!("vmovupd ", $v, "16, [rdx]\n") };
    ($v:literal 2) => { concat!(rows_in_32!($v 1), "vmovupd ", $v, "17, [rdx + 64]\n") };
    ($v:literal 3) => { concat!(rows_in_32!($v 2), "vmovupd ", $v, "18, [rdx + 64*2]\n") };
    ($v:literal 4) => { concat!(rows_in_32!($v 3), "vmovupd ", $v, "19, [rdx + 64*3]\n") };
    ($v:literal 5) => { concat!(rows_in_32!($v 4), "vmovupd ", $v, "20, [rdx + 64*4]\n") };
    ($v:literal 6) => { concat!(rows_in_32!($v 5), "vmovupd ", $v, "21, [rdx + 64*5]\n") };
}
