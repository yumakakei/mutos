// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels that run the sections of one signal, of two or of four side by side, two samples a step
//! ([`super::super::lanes`]): in one vector or two, of 256 bits with AVX2 and of 512 with AVX-512.
//!
//! The sections lie in the vectors in turn, so that those of the second vector take their inputs from the first one's
//! outputs as they are, a step later, and only the first one's come from the vector of the sections before them, a
//! place on, and later by more steps: from a section's inputs through its states and its outputs to the next section's
//! inputs takes as long as several steps, which every lane of a vector waits for.
//!
//! A step takes the vectors from the last to the first, so that each finds the outputs of the step before in the place
//! of the vector before it, and ends with the states in the place where they were. No register changes its role.
//!
//! rdi the call; rsi the first signal's inputs, and r8, r9 and r10 how far the others' lie from them; r11 the first
//! one's outputs, and rax, rbx and rbp how far the others'; rdx the sections' numbers, by rows of a vector
//! ([`super::super::lanes::ROWS`]); rcx what is left of the steps; r12 the states that the sections begin with, r13 the
//! masks of those that begin at a step, and r14 where the states and the last outputs go after each step in which a
//! section may end.

use core::arch::naked_asm;

use super::super::lanes::{Call, Kernel, Kernels, Laid, Shape};

/// One instruction with three operands, the first two registers of the vectors `$v`.
macro_rules! on {
    ($name:literal, $v:literal $a:literal, $b:literal, $c:expr) => {
        concat!($name, " ", $v, $a, ", ", $v, $b, ", ", $c, "\n")
    };
}

/// A vector's step but for what the rounding of its matrix leaves out, which goes between its two parts. `$x0` and
/// `$x1` are its inputs, `$p0` and `$p1` become its outputs, and `$n1` and `$n2` gather its next states, which end
/// where `$z1` and `$z2` were. `$of!($k row)` is one of its rows of numbers.
#[rustfmt::skip] // An instruction a line.
macro_rules! advance {
    (
        inputs $v:literal, $of:ident $k:tt, $z1:literal $z2:literal, $p0:literal $p1:literal, $x0:literal $x1:literal,
        $n1:literal $n2:literal
    ) => {
        concat!(
            on!("vmulpd", $v $n1, $x0, $of!($k 0)),
            on!("vmulpd", $v $n2, $x0, $of!($k 1)),
            "vmovapd ", $v, $p1, ", ", $v, $z1, "\n",
            on!("vfmadd132pd", $v $p1, $z2, $of!($k 8)),
            "vmovapd ", $v, $p0, ", ", $v, $x0, "\n",
            on!("vfmadd132pd", $v $p0, $z1, $of!($k 18)),
            on!("vfmadd231pd", $v $n1, $x1, $of!($k 2)),
            on!("vfmadd231pd", $v $n2, $x1, $of!($k 3)),
            on!("vfmadd231pd", $v $p1, $x0, $of!($k 9)),
            on!("vfmadd231pd", $v $p1, $x1, $of!($k 18)),
        )
    };
    (states $v:literal, $of:ident $k:tt, $z1:literal $z2:literal, $n1:literal $n2:literal, $keep:expr) => {
        concat!(
            on!("vfmadd231pd", $v $n1, $z2, $of!($k 4)),
            on!("vfmadd231pd", $v $n2, $z1, $of!($k 5)),
            $keep,
            on!("vfmadd132pd", $v $z1, $n1, $of!($k 6)),
            on!("vfmadd132pd", $v $z2, $n2, $of!($k 7)),
        )
    };
}

/// What the rounding of the matrix leaves out, of the states `$w1` and `$w2`: a step's own, of those before the last
/// step (rows 10 to 13), or that of four steps, of those that they begin with (rows 14 to 17).
#[rustfmt::skip] // An instruction a line.
macro_rules! left_out {
    ($v:literal, $of:ident $k:tt, $n1:literal $n2:literal, $w1:literal $w2:literal, $a:tt $b:tt $c:tt $d:tt) => {
        concat!(
            on!("vfmadd231pd", $v $n1, $w1, $of!($k $a)),
            on!("vfmadd231pd", $v $n1, $w2, $of!($k $b)),
            on!("vfmadd231pd", $v $n2, $w1, $of!($k $c)),
            on!("vfmadd231pd", $v $n2, $w2, $of!($k $d)),
        )
    };
}

/// A step of one vector, whose states before the last step, or before the last four, stay in registers: `alone` with
/// what its rounding leaves out, and the four of a group, of which the last makes up for all.
macro_rules! step {
    (alone $($rest:tt)+) => { step!(@ [10 12 11 13] [kept] $($rest)+) };
    (first $($rest:tt)+) => { step!(@ [] [kept] $($rest)+) };
    (between $($rest:tt)+) => { step!(@ [] [] $($rest)+) };
    (last $($rest:tt)+) => { step!(@ [14 16 15 17] [kept] $($rest)+) };
    (
        @ [$($row:tt)*] [$($kept:tt)?] $v:literal, $of:ident $k:tt, [$z1:literal $z2:literal] [$w1:literal $w2:literal]
        [$p0:literal $p1:literal] [$x0:literal $x1:literal] [$n1:literal $n2:literal]
    ) => {
        concat!(
            advance!(inputs $v, $of $k, $z1 $z2, $p0 $p1, $x0 $x1, $n1 $n2),
            step!(@left [$($row)*] $v, $of $k, $n1 $n2, $w1 $w2),
            advance!(states $v, $of $k, $z1 $z2, $n1 $n2, step!(@keep [$($kept)?] $v, $z1 $z2, $w1 $w2)),
        )
    };
    (@left [] $($rest:tt)+) => { "" };
    (@left [$($row:tt)+] $($rest:tt)+) => { left_out!($($rest)+, $($row)+) };
    (@keep [] $($rest:tt)+) => { "" };
    (@keep [kept] $v:literal, $z1:literal $z2:literal, $w1:literal $w2:literal) => {
        concat!("vmovapd ", $v, $w1, ", ", $v, $z1, "\nvmovapd ", $v, $w2, ", ", $v, $z2, "\n")
    };
}

/// [`step`] with the next states first, whose recursion is all that a single vector waits for, and the outputs then in
/// the registers of the states, from where they move.
#[rustfmt::skip] // An instruction a line.
macro_rules! step_ahead {
    (alone $($rest:tt)+) => { step_ahead!(@ [10 12 11 13] [kept] $($rest)+) };
    (first $($rest:tt)+) => { step_ahead!(@ [] [kept] $($rest)+) };
    (between $($rest:tt)+) => { step_ahead!(@ [] [] $($rest)+) };
    (last $($rest:tt)+) => { step_ahead!(@ [14 16 15 17] [kept] $($rest)+) };
    (
        @ [$($row:tt)*] [$($kept:tt)?] $v:literal, $of:ident $k:tt, [$z1:literal $z2:literal] [$w1:literal $w2:literal]
        [$p0:literal $p1:literal] [$x0:literal $x1:literal] [$n1:literal $n2:literal]
    ) => {
        concat!(
            on!("vmulpd", $v $n1, $x0, $of!($k 0)),
            on!("vmulpd", $v $n2, $x0, $of!($k 1)),
            on!("vfmadd231pd", $v $n1, $x1, $of!($k 2)),
            on!("vfmadd231pd", $v $n2, $x1, $of!($k 3)),
            step!(@left [$($row)*] $v, $of $k, $n1 $n2, $w1 $w2),
            step!(@keep [$($kept)?] $v, $z1 $z2, $w1 $w2),
            on!("vfmadd231pd", $v $n1, $z2, $of!($k 4)),
            on!("vfmadd231pd", $v $n2, $z1, $of!($k 5)),
            on!("vfmadd231pd", $v $n1, $z1, $of!($k 6)),
            on!("vfmadd231pd", $v $n2, $z2, $of!($k 7)),
            on!("vfmadd231pd", $v $z2, $z1, $of!($k 8)),
            on!("vfmadd231pd", $v $z2, $x0, $of!($k 9)),
            on!("vfmadd231pd", $v $z1, $x0, $of!($k 18)),
            on!("vfmadd231pd", $v $z2, $x1, $of!($k 18)),
            "vmovapd ", $v, $p0, ", ", $v, $z1, "\n",
            "vmovapd ", $v, $p1, ", ", $v, $z2, "\n",
            "vmovapd ", $v, $z1, ", ", $v, $n1, "\n",
            "vmovapd ", $v, $z2, ", ", $v, $n2, "\n",
        )
    };
}

/// [`step`] where those states find no registers, but lie in the call at `$at` from [`Call::low`] on, and `$w` takes
/// them.
#[rustfmt::skip] // An instruction a line.
macro_rules! step_kept {
    (alone $($rest:tt)+) => { step_kept!(@ [10 12 11 13] [kept] $($rest)+) };
    (first $($rest:tt)+) => { step_kept!(@ [] [kept] $($rest)+) };
    (between $($rest:tt)+) => { step_kept!(@ [] [] $($rest)+) };
    (last $($rest:tt)+) => { step_kept!(@ [14 16 15 17] [kept] $($rest)+) };
    (
        @ [$($row:tt)*] [$($kept:tt)?] $v:literal, $of:ident $k:tt, [$z1:literal $z2:literal] [$at:literal $w:literal]
        [$p0:literal $p1:literal] [$x0:literal $x1:literal] [$n1:literal $n2:literal]
    ) => {
        concat!(
            advance!(inputs $v, $of $k, $z1 $z2, $p0 $p1, $x0 $x1, $n1 $n2),
            step_kept!(@left [$($row)*] $v, $of $k, $n1 $n2, $at $w),
            advance!(states $v, $of $k, $z1 $z2, $n1 $n2, step_kept!(@keep [$($kept)?] $v, $z1 $z2, $at)),
        )
    };
    (@left [] $($rest:tt)+) => { "" };
    (@left [$a:tt $b:tt $c:tt $d:tt] $v:literal, $of:ident $k:tt, $n1:literal $n2:literal, $at:literal $w:literal) => {
        concat!(
            "vmovapd ", $v, $w, ", [rdi + 192 + ", $at, "]\n",
            on!("vfmadd231pd", $v $n1, $w, $of!($k $a)),
            on!("vfmadd231pd", $v $n2, $w, $of!($k $c)),
            "vmovapd ", $v, $w, ", [rdi + 224 + ", $at, "]\n",
            on!("vfmadd231pd", $v $n1, $w, $of!($k $b)),
            on!("vfmadd231pd", $v $n2, $w, $of!($k $d)),
        )
    };
    (@keep [] $($rest:tt)+) => { "" };
    (@keep [kept] $v:literal, $z1:literal $z2:literal, $at:literal) => {
        concat!(
            "vmovapd [rdi + 192 + ", $at, "], ", $v, $z1, "\n",
            "vmovapd [rdi + 224 + ", $at, "], ", $v, $z2, "\n",
        )
    };
}

/// The inputs of the first vector for a step, two samples of each signal from `$at` bytes on, or zeros, before the
/// outputs `$a` and `$b` of the sections before the others in it; `$t` and `$u` are free.
#[rustfmt::skip] // An instruction a line.
macro_rules! take {
    (ymm one samples, $at:expr, $i:literal $j:literal, $a:literal $b:literal, $t:literal $u:literal) => {
        concat!(
            "vpermpd ymm", $i, ", ymm", $a, ", 0x93\n",
            "vmovsd xmm", $t, ", [rsi + ", $at, "]\n",
            "vblendpd ymm", $i, ", ymm", $i, ", ymm", $t, ", 1\n",
            "vpermpd ymm", $j, ", ymm", $b, ", 0x93\n",
            "vmovsd xmm", $u, ", [rsi + ", $at, " + 8]\n",
            "vblendpd ymm", $j, ", ymm", $j, ", ymm", $u, ", 1\n",
        )
    };
    (ymm one zeros, $at:expr, $i:literal $j:literal, $a:literal $b:literal, $t:literal $u:literal) => {
        concat!(
            "vxorpd xmm", $t, ", xmm", $t, ", xmm", $t, "\n",
            "vpermpd ymm", $i, ", ymm", $a, ", 0x93\n",
            "vblendpd ymm", $i, ", ymm", $i, ", ymm", $t, ", 1\n",
            "vpermpd ymm", $j, ", ymm", $b, ", 0x93\n",
            "vblendpd ymm", $j, ", ymm", $j, ", ymm", $t, ", 1\n",
        )
    };
    (ymm two $kind:ident, $at:expr, $i:literal $j:literal, $a:literal $b:literal, $t:literal $u:literal) => {
        concat!(
            take!(pairs $kind, $at, $i $j, $t),
            "vinsertf128 ymm", $i, ", ymm", $i, ", xmm", $a, ", 1\n",
            "vinsertf128 ymm", $j, ", ymm", $j, ", xmm", $b, ", 1\n",
        )
    };
    // A vector of one section.
    (ymm four $kind:ident, $at:expr, $i:literal $j:literal, $a:literal $b:literal, $t:literal $u:literal) => {
        take!(fours $kind, $at, $i $j, $t $u)
    };
    (zmm one samples, $at:expr, $i:literal $j:literal, $a:literal $b:literal, $t:literal $u:literal) => {
        concat!(
            "vbroadcastsd zmm", $t, ", [rsi + ", $at, "]\n",
            "vbroadcastsd zmm", $u, ", [rsi + ", $at, " + 8]\n",
            "valignq zmm", $i, ", zmm", $a, ", zmm", $t, ", 7\n",
            "valignq zmm", $j, ", zmm", $b, ", zmm", $u, ", 7\n",
        )
    };
    (zmm one zeros, $at:expr, $i:literal $j:literal, $a:literal $b:literal, $t:literal $u:literal) => {
        concat!(
            "vxorpd xmm", $t, ", xmm", $t, ", xmm", $t, "\n",
            "valignq zmm", $i, ", zmm", $a, ", zmm", $t, ", 7\n",
            "valignq zmm", $j, ", zmm", $b, ", zmm", $t, ", 7\n",
        )
    };
    (zmm two $kind:ident, $at:expr, $i:literal $j:literal, $a:literal $b:literal, $t:literal $u:literal) => {
        concat!(
            take!(pairs $kind, $at, $t $u, $i),
            "valignq zmm", $i, ", zmm", $a, ", zmm", $a, ", 6\n",
            "valignq zmm", $j, ", zmm", $b, ", zmm", $b, ", 6\n",
            "vinsertf64x2 zmm", $i, ", zmm", $i, ", xmm", $t, ", 0\n",
            "vinsertf64x2 zmm", $j, ", zmm", $j, ", xmm", $u, ", 0\n",
        )
    };
    (zmm four $kind:ident, $at:expr, $i:literal $j:literal, $a:literal $b:literal, $t:literal $u:literal) => {
        concat!(
            take!(fours $kind, $at, $i $j, $t $u),
            "vinsertf64x4 zmm", $i, ", zmm", $i, ", ymm", $a, ", 1\n",
            "vinsertf64x4 zmm", $j, ", zmm", $j, ", ymm", $b, ", 1\n",
        )
    };
    // The samples of two signals, a pair of numbers a sample, and those of four.
    (pairs samples, $at:expr, $i:literal $j:literal, $t:literal) => {
        concat!(
            "vmovupd xmm", $t, ", [rsi + ", $at, "]\n",
            "vunpcklpd xmm", $i, ", xmm", $t, ", [rsi + r8 + ", $at, "]\n",
            "vunpckhpd xmm", $j, ", xmm", $t, ", [rsi + r8 + ", $at, "]\n",
        )
    };
    (fours samples, $at:expr, $i:literal $j:literal, $t:literal $u:literal) => {
        concat!(
            "vmovupd xmm", $t, ", [rsi + ", $at, "]\n",
            "vinsertf128 ymm", $t, ", ymm", $t, ", [rsi + r9 + ", $at, "], 1\n",
            "vmovupd xmm", $u, ", [rsi + r8 + ", $at, "]\n",
            "vinsertf128 ymm", $u, ", ymm", $u, ", [rsi + r10 + ", $at, "], 1\n",
            "vunpcklpd ymm", $i, ", ymm", $t, ", ymm", $u, "\n",
            "vunpckhpd ymm", $j, ", ymm", $t, ", ymm", $u, "\n",
        )
    };
    ($some:ident zeros, $at:expr, $i:literal $j:literal, $($free:literal)+) => {
        concat!(
            "vxorpd xmm", $i, ", xmm", $i, ", xmm", $i, "\n",
            "vxorpd xmm", $j, ", xmm", $j, ", xmm", $j, "\n",
        )
    };
}

/// The outputs of the last section to `$at` bytes from the signals' places on: its two rows of them are `$p0` and
/// `$p1`, in which its signals' numbers are those of the `$place`th part of a vector, of as many numbers as there are
/// signals; `$t` is free.
#[rustfmt::skip] // An instruction a line.
macro_rules! give {
    ($v:ident one $place:tt, $at:expr, $p0:literal $p1:literal, $t:literal) => {
        concat!(give!(@pairs $v $place, $p0 $p1, $t), give!(@part $v $place, "", $at, $t))
    };
    ($v:ident two $place:tt, $at:expr, $p0:literal $p1:literal, $t:literal) => {
        concat!(
            "vunpcklpd ", stringify!($v), $t, ", ", stringify!($v), $p0, ", ", stringify!($v), $p1, "\n",
            give!(@quarter $v $place, "", $at, $t),
            "vunpckhpd ", stringify!($v), $t, ", ", stringify!($v), $p0, ", ", stringify!($v), $p1, "\n",
            give!(@quarter $v $place, " + rax", $at, $t),
        )
    };
    ($v:ident four $place:tt, $at:expr, $p0:literal $p1:literal, $t:literal) => {
        concat!(
            "vunpcklpd ", stringify!($v), $t, ", ", stringify!($v), $p0, ", ", stringify!($v), $p1, "\n",
            give!(@half $v $place, "", " + rbx", $at, $t),
            "vunpckhpd ", stringify!($v), $t, ", ", stringify!($v), $p0, ", ", stringify!($v), $p1, "\n",
            give!(@half $v $place, " + rax", " + rbp", $at, $t),
        )
    };
    // One signal's two outputs side by side, in the part of 128 bits where they were.
    (@pairs $v:ident $place:tt, $p0:literal $p1:literal, $t:literal) => {
        concat!(
            give!(@unpack $place), " ", stringify!($v), $t, ", ", stringify!($v), $p0, ", ", stringify!($v), $p1, "\n"
        )
    };
    (@unpack 0) => { "vunpcklpd" };
    (@unpack 1) => { "vunpckhpd" };
    (@unpack 2) => { "vunpcklpd" };
    (@unpack 3) => { "vunpckhpd" };
    (@unpack 4) => { "vunpcklpd" };
    (@unpack 5) => { "vunpckhpd" };
    (@unpack 6) => { "vunpcklpd" };
    (@unpack 7) => { "vunpckhpd" };
    (@part $v:ident 0, $($rest:tt)+) => { give!(@quarter $v 0, $($rest)+) };
    (@part $v:ident 1, $($rest:tt)+) => { give!(@quarter $v 0, $($rest)+) };
    (@part $v:ident 2, $($rest:tt)+) => { give!(@quarter $v 1, $($rest)+) };
    (@part $v:ident 3, $($rest:tt)+) => { give!(@quarter $v 1, $($rest)+) };
    (@part $v:ident 4, $($rest:tt)+) => { give!(@quarter $v 2, $($rest)+) };
    (@part $v:ident 5, $($rest:tt)+) => { give!(@quarter $v 2, $($rest)+) };
    (@part $v:ident 6, $($rest:tt)+) => { give!(@quarter $v 3, $($rest)+) };
    (@part $v:ident 7, $($rest:tt)+) => { give!(@quarter $v 3, $($rest)+) };
    (@quarter $v:ident 0, $beside:literal, $at:expr, $t:literal) => {
        concat!("vmovupd [r11", $beside, " + ", $at, "], xmm", $t, "\n")
    };
    (@quarter ymm 1, $beside:literal, $at:expr, $t:literal) => {
        concat!("vextractf128 [r11", $beside, " + ", $at, "], ymm", $t, ", 1\n")
    };
    (@quarter zmm $part:tt, $beside:literal, $at:expr, $t:literal) => {
        concat!("vextractf64x2 [r11", $beside, " + ", $at, "], zmm", $t, ", ", $part, "\n")
    };
    (@half $v:ident 0, $one:literal, $other:literal, $at:expr, $t:literal) => {
        concat!(give!(@quarter $v 0, $one, $at, $t), give!(@quarter $v 1, $other, $at, $t))
    };
    (@half zmm 1, $one:literal, $other:literal, $at:expr, $t:literal) => {
        concat!(give!(@quarter zmm 2, $one, $at, $t), give!(@quarter zmm 3, $other, $at, $t))
    };
}

/// The first two numbers of the state of a section of a signal in each lane of a vector, `$place section`, into its two
/// rows of states from `$at` bytes on, from where [`begin`] takes them: in whole vectors, for which a read right after
/// them need not wait. A section that a kernel has no lane for lies behind the others, and is read for nothing.
#[rustfmt::skip] // An instruction a line.
macro_rules! gather {
    (ymm $at:literal: $p0:literal $s0:literal, $p1:literal $s1:literal, $p2:literal $s2:literal, $p3:literal $s3:literal) => {
        concat!(
            gather!(@half "0", $p0 $s0, $p2 $s2),
            gather!(@half "1", $p1 $s1, $p3 $s3),
            "vunpcklpd ymm2, ymm0, ymm1\nvunpckhpd ymm3, ymm0, ymm1\n",
            "vmovapd [r12 + ", $at, "], ymm2\nvmovapd [r12 + ", $at, " + 32], ymm3\n",
        )
    };
    (
        zmm $at:literal: $p0:literal $s0:literal, $p1:literal $s1:literal, $p2:literal $s2:literal, $p3:literal $s3:literal,
        $p4:literal $s4:literal, $p5:literal $s5:literal, $p6:literal $s6:literal, $p7:literal $s7:literal
    ) => {
        concat!(
            gather!(@half "0", $p0 $s0, $p2 $s2),
            gather!(@half "1", $p1 $s1, $p3 $s3),
            gather!(@half "2", $p4 $s4, $p6 $s6),
            gather!(@half "3", $p5 $s5, $p7 $s7),
            "vinsertf64x4 zmm0, zmm0, ymm2, 1\nvinsertf64x4 zmm1, zmm1, ymm3, 1\n",
            "vunpcklpd zmm2, zmm0, zmm1\nvunpckhpd zmm3, zmm0, zmm1\n",
            "vmovapd [r12 + ", $at, "], zmm2\nvmovapd [r12 + ", $at, " + 64], zmm3\n",
        )
    };
    (@half $t:literal, $p:literal $s:literal, $q:literal $r:literal) => {
        concat!(
            "vmovupd xmm", $t, ", [", $p, " + 64*", $s, "]\n",
            "vinsertf128 ymm", $t, ", ymm", $t, ", [", $q, " + 64*", $r, "], 1\n",
        )
    };
}

/// Every vector's states for one signal, two or four, whose first sections' lie at rsi, r8, r9 and r10: in one vector
/// of 256 bits or of 512, or in two.
#[rustfmt::skip] // A vector a line.
macro_rules! gathered {
    (ymm_one one) => { gather!(ymm "0": "rsi" "0", "rsi" "1", "rsi" "2", "rsi" "3") };
    (ymm_one two) => { gather!(ymm "0": "rsi" "0", "r8" "0", "rsi" "1", "r8" "1") };
    (ymm_whole four) => { gather!(ymm "0": "rsi" "0", "r8" "0", "r9" "0", "r10" "0") };
    (ymm_two one) => {
        concat!(
            gather!(ymm "0": "rsi" "0", "rsi" "2", "rsi" "4", "rsi" "6"),
            gather!(ymm "64": "rsi" "1", "rsi" "3", "rsi" "5", "rsi" "7"),
        )
    };
    (ymm_two two) => {
        concat!(
            gather!(ymm "0": "rsi" "0", "r8" "0", "rsi" "2", "r8" "2"),
            gather!(ymm "64": "rsi" "1", "r8" "1", "rsi" "3", "r8" "3"),
        )
    };
    (ymm_two four) => {
        concat!(
            gather!(ymm "0": "rsi" "0", "r8" "0", "r9" "0", "r10" "0"),
            gather!(ymm "64": "rsi" "1", "r8" "1", "r9" "1", "r10" "1"),
        )
    };
    (ymm_two_of_32 $signals:ident) => { gathered!(ymm_two $signals) };
    (zmm_one one) => {
        gather!(zmm "0": "rsi" "0", "rsi" "1", "rsi" "2", "rsi" "3", "rsi" "4", "rsi" "5", "rsi" "6", "rsi" "7")
    };
    (zmm_one two) => { gather!(zmm "0": "rsi" "0", "r8" "0", "rsi" "1", "r8" "1", "rsi" "2", "r8" "2", "rsi" "3", "r8" "3") };
    (zmm_one four) => {
        gather!(zmm "0": "rsi" "0", "r8" "0", "r9" "0", "r10" "0", "rsi" "1", "r8" "1", "r9" "1", "r10" "1")
    };
    (zmm_two two) => {
        concat!(
            gather!(zmm "0": "rsi" "0", "r8" "0", "rsi" "2", "r8" "2", "rsi" "4", "r8" "4", "rsi" "6", "r8" "6"),
            gather!(zmm "128": "rsi" "1", "r8" "1", "rsi" "3", "r8" "3", "rsi" "5", "r8" "5", "rsi" "7", "r8" "7"),
        )
    };
    (zmm_two four) => {
        concat!(
            gather!(zmm "0": "rsi" "0", "r8" "0", "r9" "0", "r10" "0", "rsi" "2", "r8" "2", "r9" "2", "r10" "2"),
            gather!(zmm "128": "rsi" "1", "r8" "1", "r9" "1", "r10" "1", "rsi" "3", "r8" "3", "r9" "3", "r10" "3"),
        )
    };
}

/// The states of the sections that begin at a step into their lanes, by the masks of these, vector by vector. They are
/// added, as what the lanes held before is 0 of either sign.
#[rustfmt::skip] // An instruction a line.
macro_rules! begin {
    ($v:literal $bytes:literal, $t:literal, $($at:literal: $z1:literal $z2:literal),+) => {
        concat!(
            $(
                "vmovapd ", $v, $t, ", [r12 + 2*", $bytes, "*", $at, "]\n",
                "vandpd ", $v, $t, ", ", $v, $t, ", [r13]\n",
                "vaddpd ", $v, $z1, ", ", $v, $z1, ", ", $v, $t, "\n",
                "vmovapd ", $v, $t, ", [r12 + 2*", $bytes, "*", $at, " + ", $bytes, "]\n",
                "vandpd ", $v, $t, ", ", $v, $t, ", [r13]\n",
                "vaddpd ", $v, $z2, ", ", $v, $z2, ", ", $v, $t, "\n",
                "add r13, ", $bytes, "\n",
            )+
        )
    };
}

/// The states and the last outputs of every vector, a row each, vector by vector; the next ones go behind them where a
/// section has ended, and over them else.
#[rustfmt::skip] // An instruction a line.
macro_rules! keep {
    ($v:literal $bytes:literal, $($at:literal: $z1:literal $z2:literal $p0:literal $p1:literal),+) => {
        concat!(
            $(
                "vmovapd [r14 + 4*", $bytes, "*", $at, "], ", $v, $z1, "\n",
                "vmovapd [r14 + 4*", $bytes, "*", $at, " + ", $bytes, "], ", $v, $z2, "\n",
                "vmovapd [r14 + 4*", $bytes, "*", $at, " + 2*", $bytes, "], ", $v, $p0, "\n",
                "vmovapd [r14 + 4*", $bytes, "*", $at, " + 3*", $bytes, "], ", $v, $p1, "\n",
            )+
            "add r14, [r13]\n",
            "add r13, 8\n",
        )
    };
}

/// These registers set to 0.
macro_rules! clear {
    ($($register:literal)+) => {
        concat!($("vxorpd xmm", $register, ", xmm", $register, ", xmm", $register, "\n"),+)
    };
}

/// One vector of 256 bits. Registers 0 and 1 are the states, 2 and 3 those before, 4 and 5 the outputs, 6 to 9, 14 and
/// 15 those of the three steps before the last one, 10 and 11 the inputs, and 12 and 13 what the next states gather in.
macro_rules! ymm_one {
    (enter) => { clear!("0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "14" "15") };
    (begin) => { begin!("ymm" "32", "12", 0: "0" "1") };
    (keep) => { keep!("ymm" "32", 0: "0" "1" "4" "5") };
    (step $kind:ident $signals:ident $samples:ident $at:expr) => {
        concat!(
            take!(ymm $signals $samples, $at, "10" "11", "14" "15", "12" "13"),
            "vmovapd ymm14, ymm8\nvmovapd ymm15, ymm9\n",
            "vmovapd ymm8, ymm6\nvmovapd ymm9, ymm7\nvmovapd ymm6, ymm4\nvmovapd ymm7, ymm5\n",
            step_ahead!($kind "ymm", ymm_one_row 0, ["0" "1"] ["2" "3"] ["4" "5"] ["10" "11"] ["12" "13"]),
        )
    };
    (give $signals:ident (0 $place:tt) $at:expr) => { give!(ymm $signals $place, $at, "4" "5", "12") };
}
macro_rules! ymm_one_row {
    (0 $row:tt) => {
        concat!("[rdx + 32*", $row, "]")
    };
}

/// The same of one section of four signals, whose vector takes the samples alone: rows of numbers lie where the outputs
/// of the steps before would.
#[rustfmt::skip] // A row a line.
macro_rules! ymm_whole {
    (enter) => {
        concat!(
            "vmovapd ymm6, [rdx + 32*18]\n",
            "vmovapd ymm7, [rdx + 32*4]\n",
            "vmovapd ymm8, [rdx + 32*5]\n",
            "vmovapd ymm9, [rdx + 32*8]\n",
            "vmovapd ymm14, [rdx + 32*6]\n",
            "vmovapd ymm15, [rdx + 32*7]\n",
            clear!("0" "1" "2" "3" "4" "5"),
        )
    };
    (begin) => { begin!("ymm" "32", "12", 0: "0" "1") };
    (keep) => { keep!("ymm" "32", 0: "0" "1" "4" "5") };
    (step $kind:ident $signals:ident $samples:ident $at:expr) => {
        concat!(
            take!(ymm $signals $samples, $at, "10" "11", "4" "5", "12" "13"),
            step_ahead!($kind "ymm", ymm_whole_row 0, ["0" "1"] ["2" "3"] ["4" "5"] ["10" "11"] ["12" "13"]),
        )
    };
    (give $signals:ident (0 $place:tt) $at:expr) => { give!(ymm $signals $place, $at, "4" "5", "12") };
}
#[rustfmt::skip] // A row a line.
macro_rules! ymm_whole_row {
    (0 18) => { "ymm6" };
    (0 4) => { "ymm7" };
    (0 5) => { "ymm8" };
    (0 8) => { "ymm9" };
    (0 6) => { "ymm14" };
    (0 7) => { "ymm15" };
    (0 $row:tt) => { concat!("[rdx + 32*", $row, "]") };
}

/// Two vectors of 256 bits. Registers 0 to 3 are the states, 4 to 7 the outputs, 8 and 9 the second one's a step
/// before, 10 and 11 the inputs, 12 and 13 what the next states gather in, 14 takes the states before from the call,
/// and 15 is a row of the first one's numbers.
macro_rules! ymm_two {
    (enter) => {
        concat!(
            "vmovapd ymm15, [rdx + 32*18]\n",
            clear!("0" "1" "2" "3" "4" "5" "6" "7" "8" "9"),
            "vmovapd [rdi + 192], ymm0\nvmovapd [rdi + 224], ymm0\nvmovapd [rdi + 256], ymm0\nvmovapd [rdi + 288], ymm0\n",
        )
    };
    (begin) => { begin!("ymm" "32", "12", 0: "0" "1", 1: "2" "3") };
    (keep) => { keep!("ymm" "32", 0: "0" "1" "4" "5", 1: "2" "3" "6" "7") };
    (step $kind:ident $signals:ident $samples:ident $at:expr) => {
        concat!(
            ymm_two!(take $signals $samples $at),
            step_kept!($kind "ymm", ymm_two_row 1, ["2" "3"] ["64" "14"] ["6" "7"] ["4" "5"] ["12" "13"]),
            step_kept!($kind "ymm", ymm_two_row 0, ["0" "1"] ["0" "14"] ["4" "5"] ["10" "11"] ["12" "13"]),
        )
    };
    (take four $samples:ident $at:expr) => { take!(ymm four $samples, $at, "10" "11", "6" "7", "12" "13") };
    (take $signals:ident $samples:ident $at:expr) => {
        concat!(
            take!(ymm $signals $samples, $at, "10" "11", "8" "9", "12" "13"),
            "vmovapd ymm8, ymm6\nvmovapd ymm9, ymm7\n",
        )
    };
    (give $signals:ident (0 $place:tt) $at:expr) => { give!(ymm $signals $place, $at, "4" "5", "12") };
    (give $signals:ident (1 $place:tt) $at:expr) => { give!(ymm $signals $place, $at, "6" "7", "12") };
}
macro_rules! ymm_two_row {
    (0 18) => {
        "ymm15"
    };
    ($k:tt $row:tt) => {
        concat!("[rdx + 32*(19*", $k, " + ", $row, ")]")
    };
}

/// One vector of 512 bits, as [`ymm_one`] with the numbers in registers, but for those that a step by itself alone
/// takes; 24 and 25 are the outputs of the oldest step.
macro_rules! zmm_one {
    (enter) => {
        concat!(
            "vmovapd zmm14, [rdx + 64*0]\n",
            "vmovapd zmm15, [rdx + 64*1]\n",
            "vmovapd zmm16, [rdx + 64*2]\n",
            "vmovapd zmm17, [rdx + 64*3]\n",
            "vmovapd zmm18, [rdx + 64*4]\n",
            "vmovapd zmm19, [rdx + 64*5]\n",
            "vmovapd zmm20, [rdx + 64*6]\n",
            "vmovapd zmm21, [rdx + 64*7]\n",
            "vmovapd zmm22, [rdx + 64*8]\n",
            "vmovapd zmm23, [rdx + 64*9]\n",
            "vmovapd zmm27, [rdx + 64*14]\n",
            "vmovapd zmm28, [rdx + 64*15]\n",
            "vmovapd zmm29, [rdx + 64*16]\n",
            "vmovapd zmm30, [rdx + 64*17]\n",
            "vmovapd zmm31, [rdx + 64*18]\n",
            clear!("0" "1" "2" "3" "4" "5" "6" "7" "8" "9"),
            "vmovapd zmm24, zmm0\nvmovapd zmm25, zmm0\n",
        )
    };
    (begin) => { begin!("zmm" "64", "12", 0: "0" "1") };
    (keep) => { keep!("zmm" "64", 0: "0" "1" "4" "5") };
    (step $kind:ident $signals:ident $samples:ident $at:expr) => {
        concat!(
            take!(zmm $signals $samples, $at, "10" "11", "24" "25", "12" "13"),
            "vmovapd zmm24, zmm8\nvmovapd zmm25, zmm9\n",
            "vmovapd zmm8, zmm6\nvmovapd zmm9, zmm7\nvmovapd zmm6, zmm4\nvmovapd zmm7, zmm5\n",
            step!($kind "zmm", zmm_one_row 0, ["0" "1"] ["2" "3"] ["4" "5"] ["10" "11"] ["12" "13"]),
        )
    };
    (give $signals:ident (0 $place:tt) $at:expr) => { give!(zmm $signals $place, $at, "4" "5", "12") };
}
macro_rules! zmm_one_row {
    (0 0) => {
        "zmm14"
    };
    (0 1) => {
        "zmm15"
    };
    (0 2) => {
        "zmm16"
    };
    (0 3) => {
        "zmm17"
    };
    (0 4) => {
        "zmm18"
    };
    (0 5) => {
        "zmm19"
    };
    (0 6) => {
        "zmm20"
    };
    (0 7) => {
        "zmm21"
    };
    (0 8) => {
        "zmm22"
    };
    (0 9) => {
        "zmm23"
    };
    (0 14) => {
        "zmm27"
    };
    (0 15) => {
        "zmm28"
    };
    (0 16) => {
        "zmm29"
    };
    (0 17) => {
        "zmm30"
    };
    (0 18) => {
        "zmm31"
    };
    (0 $row:tt) => {
        concat!("[rdx + 64*", $row, "]")
    };
}

/// The rows of numbers of two vectors where there are 32 registers: those that every step takes most often lie in
/// registers 18 to 31, which `enter` loads.
#[rustfmt::skip] // A row a line.
macro_rules! rows_of_two {
    ($v:literal $bytes:literal, enter) => {
        concat!(
            "vmovapd ", $v, "18, [rdx + ", $bytes, "*18]\n",
            "vmovapd ", $v, "19, [rdx + ", $bytes, "*4]\n",
            "vmovapd ", $v, "20, [rdx + ", $bytes, "*6]\n",
            "vmovapd ", $v, "21, [rdx + ", $bytes, "*5]\n",
            "vmovapd ", $v, "22, [rdx + ", $bytes, "*7]\n",
            "vmovapd ", $v, "23, [rdx + ", $bytes, "*8]\n",
            "vmovapd ", $v, "24, [rdx + ", $bytes, "*9]\n",
            "vmovapd ", $v, "25, [rdx + ", $bytes, "*37]\n",
            "vmovapd ", $v, "26, [rdx + ", $bytes, "*23]\n",
            "vmovapd ", $v, "27, [rdx + ", $bytes, "*25]\n",
            "vmovapd ", $v, "28, [rdx + ", $bytes, "*24]\n",
            "vmovapd ", $v, "29, [rdx + ", $bytes, "*26]\n",
            "vmovapd ", $v, "30, [rdx + ", $bytes, "*27]\n",
            "vmovapd ", $v, "31, [rdx + ", $bytes, "*28]\n",
        )
    };
    ($v:literal $bytes:literal, 0 18) => { concat!($v, "18") };
    ($v:literal $bytes:literal, 0 4) => { concat!($v, "19") };
    ($v:literal $bytes:literal, 0 6) => { concat!($v, "20") };
    ($v:literal $bytes:literal, 0 5) => { concat!($v, "21") };
    ($v:literal $bytes:literal, 0 7) => { concat!($v, "22") };
    ($v:literal $bytes:literal, 0 8) => { concat!($v, "23") };
    ($v:literal $bytes:literal, 0 9) => { concat!($v, "24") };
    ($v:literal $bytes:literal, 1 18) => { concat!($v, "25") };
    ($v:literal $bytes:literal, 1 4) => { concat!($v, "26") };
    ($v:literal $bytes:literal, 1 6) => { concat!($v, "27") };
    ($v:literal $bytes:literal, 1 5) => { concat!($v, "28") };
    ($v:literal $bytes:literal, 1 7) => { concat!($v, "29") };
    ($v:literal $bytes:literal, 1 8) => { concat!($v, "30") };
    ($v:literal $bytes:literal, 1 9) => { concat!($v, "31") };
    ($v:literal $bytes:literal, $k:tt $row:tt) => { concat!("[rdx + ", $bytes, "*(19*", $k, " + ", $row, ")]") };
}
macro_rules! zmm_two_row {
    ($k:tt $row:tt) => {
        rows_of_two!("zmm" "64", $k $row)
    };
}
macro_rules! ymm_two_of_32_row {
    ($k:tt $row:tt) => {
        rows_of_two!("ymm" "32", $k $row)
    };
}

/// Two vectors of 512 bits. Registers 0 to 3 are the states, 4 to 7 those before, 8 to 11 the outputs, 12 and 13 the
/// second one's a step before, 14 and 15 what the next states gather in, 16 and 17 the inputs, and the others rows of
/// numbers.
macro_rules! zmm_two {
    (enter) => {
        concat!(
            rows_of_two!("zmm" "64", enter),
            clear!("0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "10" "11" "12" "13"),
        )
    };
    (begin) => { begin!("zmm" "64", "14", 0: "0" "1", 1: "2" "3") };
    (keep) => { keep!("zmm" "64", 0: "0" "1" "8" "9", 1: "2" "3" "10" "11") };
    (step $kind:ident $signals:ident $samples:ident $at:expr) => {
        concat!(
            take!(zmm $signals $samples, $at, "16" "17", "12" "13", "14" "15"),
            "vmovapd zmm12, zmm10\nvmovapd zmm13, zmm11\n",
            step!($kind "zmm", zmm_two_row 1, ["2" "3"] ["6" "7"] ["10" "11"] ["8" "9"] ["14" "15"]),
            step!($kind "zmm", zmm_two_row 0, ["0" "1"] ["4" "5"] ["8" "9"] ["16" "17"] ["14" "15"]),
        )
    };
    (give $signals:ident (0 $place:tt) $at:expr) => { give!(zmm $signals $place, $at, "8" "9", "14") };
    (give $signals:ident (1 $place:tt) $at:expr) => { give!(zmm $signals $place, $at, "10" "11", "14") };
}

/// Two vectors of 256 bits with the 32 registers of AVX-512, which hold the states before too: as [`zmm_two`], but that
/// the inputs are in registers 4 and 5, which the instructions of AVX reach, and the states before in 6, 7, 16 and 17.
macro_rules! ymm_two_of_32 {
    (enter) => {
        concat!(
            rows_of_two!("ymm" "32", enter),
            clear!("0" "1" "2" "3" "6" "7" "8" "9" "10" "11" "12" "13"),
            "vmovapd ymm16, ymm0\nvmovapd ymm17, ymm0\n",
        )
    };
    (begin) => { begin!("ymm" "32", "14", 0: "0" "1", 1: "2" "3") };
    (keep) => { keep!("ymm" "32", 0: "0" "1" "8" "9", 1: "2" "3" "10" "11") };
    (step $kind:ident $signals:ident $samples:ident $at:expr) => {
        concat!(
            ymm_two_of_32!(take $signals $samples $at),
            step!($kind "ymm", ymm_two_of_32_row 1, ["2" "3"] ["6" "7"] ["10" "11"] ["8" "9"] ["14" "15"]),
            step!($kind "ymm", ymm_two_of_32_row 0, ["0" "1"] ["16" "17"] ["8" "9"] ["4" "5"] ["14" "15"]),
        )
    };
    (take four $samples:ident $at:expr) => { take!(ymm four $samples, $at, "4" "5", "10" "11", "14" "15") };
    (take $signals:ident $samples:ident $at:expr) => {
        concat!(
            take!(ymm $signals $samples, $at, "4" "5", "12" "13", "14" "15"),
            "vmovapd ymm12, ymm10\nvmovapd ymm13, ymm11\n",
        )
    };
    (give $signals:ident (0 $place:tt) $at:expr) => { give!(ymm $signals $place, $at, "8" "9", "14") };
    (give $signals:ident (1 $place:tt) $at:expr) => { give!(ymm $signals $place, $at, "10" "11", "14") };
}

/// A kernel in vectors `$vectors` ([`ymm_one`] and so on) for signals `$signals`, whose last section lies in a vector
/// and a part of it, `$last`.
macro_rules! kernel {
    ($name:ident, $vectors:ident $signals:ident $last:tt) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const Call) {
            naked_asm!(
                "mov [rdi + 128], rbx",
                "mov [rdi + 136], rbp",
                "mov [rdi + 144], r12",
                "mov [rdi + 152], r13",
                "mov [rdi + 160], r14",
                "lea r12, [rdi + 320]",
                "mov rsi, [rdi + 576]",
                "mov r8, [rdi + 584]",
                "mov r9, [rdi + 592]",
                "mov r10, [rdi + 600]",
                gathered!($vectors $signals),
                "mov rsi, [rdi]",
                "mov r11, [rdi + 8]",
                "mov rdx, [rdi + 16]",
                "mov r13, [rdi + 24]",
                "mov r14, [rdi + 32]",
                "mov r8, [rdi + 64]",
                "mov r9, [rdi + 72]",
                "mov r10, [rdi + 80]",
                "mov rax, [rdi + 88]",
                "mov rbx, [rdi + 96]",
                "mov rbp, [rdi + 104]",
                $vectors!(enter),
                // The steps before all sections have begun give no outputs.
                $vectors!(begin),
                "mov rcx, [rdi + 40]",
                "test rcx, rcx",
                "jz 3f",
                "2:",
                $vectors!(step alone $signals samples "0"),
                "add rsi, 16",
                $vectors!(begin),
                "dec rcx",
                "jnz 2b",
                "3:",
                "mov rcx, [rdi + 48]",
                "test rcx, rcx",
                "jz 5f",
                "4:",
                $vectors!(step alone $signals samples "0"),
                $vectors!(give $signals $last "0"),
                "add rsi, 16",
                "add r11, 16",
                "dec rcx",
                "jnz 4b",
                "5:",
                "mov rcx, [rdi + 56]",
                "test rcx, rcx",
                "jz 7f",
                ".p2align 5",
                "6:",
                $vectors!(step first $signals samples "0"),
                $vectors!(give $signals $last "0"),
                $vectors!(step between $signals samples "16"),
                $vectors!(give $signals $last "16"),
                $vectors!(step between $signals samples "32"),
                $vectors!(give $signals $last "32"),
                $vectors!(step last $signals samples "48"),
                $vectors!(give $signals $last "48"),
                "add rsi, 64",
                "add r11, 64",
                "dec rcx",
                "jnz 6b",
                "7:",
                // Those after the first section has ended take no inputs.
                $vectors!(keep),
                "mov rcx, [rdi + 40]",
                "test rcx, rcx",
                "jz 9f",
                "8:",
                $vectors!(step alone $signals zeros "0"),
                $vectors!(give $signals $last "0"),
                "add r11, 16",
                $vectors!(keep),
                "dec rcx",
                "jnz 8b",
                "9:",
                "mov rbx, [rdi + 128]",
                "mov rbp, [rdi + 136]",
                "mov r12, [rdi + 144]",
                "mov r13, [rdi + 152]",
                "mov r14, [rdi + 160]",
                "vzeroupper",
                "ret",
            )
        }
    };
}

kernel!(ymm_3_of_1, ymm_one one (0 2));
kernel!(ymm_4_of_1, ymm_one one (0 3));
kernel!(ymm_5_of_1, ymm_two one (0 2));
kernel!(ymm_6_of_1, ymm_two one (1 2));
kernel!(ymm_7_of_1, ymm_two one (0 3));
kernel!(ymm_8_of_1, ymm_two one (1 3));
kernel!(ymm_2_of_2, ymm_one two (0 1));
kernel!(ymm_3_of_2, ymm_two two (0 1));
kernel!(ymm_4_of_2, ymm_two two (1 1));
kernel!(ymm_1_of_4, ymm_whole four (0 0));
kernel!(ymm_2_of_4, ymm_two four (1 0));
kernel!(ymm_5_of_1_by_32, ymm_two_of_32 one (0 2));
kernel!(ymm_6_of_1_by_32, ymm_two_of_32 one (1 2));
kernel!(ymm_7_of_1_by_32, ymm_two_of_32 one (0 3));
kernel!(ymm_8_of_1_by_32, ymm_two_of_32 one (1 3));
kernel!(ymm_3_of_2_by_32, ymm_two_of_32 two (0 1));
kernel!(ymm_4_of_2_by_32, ymm_two_of_32 two (1 1));
kernel!(ymm_2_of_4_by_32, ymm_two_of_32 four (1 0));
kernel!(zmm_5_of_1, zmm_one one (0 4));
kernel!(zmm_6_of_1, zmm_one one (0 5));
kernel!(zmm_7_of_1, zmm_one one (0 6));
kernel!(zmm_8_of_1, zmm_one one (0 7));
kernel!(zmm_3_of_2, zmm_one two (0 2));
kernel!(zmm_4_of_2, zmm_one two (0 3));
kernel!(zmm_5_of_2, zmm_two two (0 2));
kernel!(zmm_6_of_2, zmm_two two (1 2));
kernel!(zmm_7_of_2, zmm_two two (0 3));
kernel!(zmm_8_of_2, zmm_two two (1 3));
kernel!(zmm_2_of_4, zmm_one four (0 1));
kernel!(zmm_3_of_4, zmm_two four (0 1));
kernel!(zmm_4_of_4, zmm_two four (1 1));

/// A kernel whose vectors have so many numbers; the shape's masks and places are found when the crate is compiled.
macro_rules! shaped {
    ($run:ident, $lanes:literal, $vectors:literal, $signals:literal, $sections:literal, $lag:literal) => {{
        const SHAPE: Shape = Shape::new($lanes, $vectors, $signals, $sections, $lag);
        static MASKS: [usize; SHAPE.masks()] = SHAPE.mask();
        Some(Kernel {
            run: $run,
            shape: SHAPE,
            masks: &MASKS,
            numbers: SHAPE.numbers(),
            pass: Laid::<$lanes, $vectors, $signals, $sections, $lag>::pass,
        })
    }};
}

/// The kernels in vectors of 256 bits, for one signal, two and four.
pub static YMM: [Kernels; 3] = [
    [
        None,
        None,
        shaped!(ymm_3_of_1, 4, 1, 1, 3, 4),
        shaped!(ymm_4_of_1, 4, 1, 1, 4, 4),
        shaped!(ymm_5_of_1, 4, 2, 1, 5, 2),
        shaped!(ymm_6_of_1, 4, 2, 1, 6, 2),
        shaped!(ymm_7_of_1, 4, 2, 1, 7, 2),
        shaped!(ymm_8_of_1, 4, 2, 1, 8, 2),
    ],
    [
        None,
        shaped!(ymm_2_of_2, 4, 1, 2, 2, 4),
        shaped!(ymm_3_of_2, 4, 2, 2, 3, 2),
        shaped!(ymm_4_of_2, 4, 2, 2, 4, 2),
        None,
        None,
        None,
        None,
    ],
    [
        shaped!(ymm_1_of_4, 4, 1, 4, 1, 1),
        shaped!(ymm_2_of_4, 4, 2, 4, 2, 1),
        None,
        None,
        None,
        None,
        None,
        None,
    ],
];

/// The same with the 32 registers of AVX-512, which make a difference where there are two vectors.
pub static YMM_OF_32: [Kernels; 3] = [
    [
        None,
        None,
        YMM[0][2],
        YMM[0][3],
        shaped!(ymm_5_of_1_by_32, 4, 2, 1, 5, 2),
        shaped!(ymm_6_of_1_by_32, 4, 2, 1, 6, 2),
        shaped!(ymm_7_of_1_by_32, 4, 2, 1, 7, 2),
        shaped!(ymm_8_of_1_by_32, 4, 2, 1, 8, 2),
    ],
    [
        None,
        YMM[1][1],
        shaped!(ymm_3_of_2_by_32, 4, 2, 2, 3, 2),
        shaped!(ymm_4_of_2_by_32, 4, 2, 2, 4, 2),
        None,
        None,
        None,
        None,
    ],
    [
        YMM[2][0],
        shaped!(ymm_2_of_4_by_32, 4, 2, 4, 2, 1),
        None,
        None,
        None,
        None,
        None,
        None,
    ],
];

/// Those of [`ZMM`] for processors that run vectors of 512 bits in halves: two of 256 bits take less time than one of
/// 512 where they hold sections of two signals or four, whose samples and outputs then take fewer shuffles or none; and
/// so they do for the sections of one signal in calls of up to some hundred samples, as the last ones begin sooner.
pub static HALVES: [Kernels; 3] = [
    YMM_OF_32[0],
    [
        None,
        YMM[1][1],
        YMM_OF_32[1][2],
        YMM_OF_32[1][3],
        ZMM[1][4],
        ZMM[1][5],
        ZMM[1][6],
        ZMM[1][7],
    ],
    [YMM[2][0], YMM_OF_32[2][1], ZMM[2][2], ZMM[2][3], None, None, None, None],
];

/// Those in vectors of 512 bits, where one of 256 does not hold all sections, and [`YMM`]'s for the others.
pub static ZMM: [Kernels; 3] = [
    [
        None,
        None,
        YMM[0][2],
        YMM[0][3],
        shaped!(zmm_5_of_1, 8, 1, 1, 5, 4),
        shaped!(zmm_6_of_1, 8, 1, 1, 6, 4),
        shaped!(zmm_7_of_1, 8, 1, 1, 7, 4),
        shaped!(zmm_8_of_1, 8, 1, 1, 8, 4),
    ],
    [
        None,
        YMM[1][1],
        shaped!(zmm_3_of_2, 8, 1, 2, 3, 4),
        shaped!(zmm_4_of_2, 8, 1, 2, 4, 4),
        shaped!(zmm_5_of_2, 8, 2, 2, 5, 2),
        shaped!(zmm_6_of_2, 8, 2, 2, 6, 2),
        shaped!(zmm_7_of_2, 8, 2, 2, 7, 2),
        shaped!(zmm_8_of_2, 8, 2, 2, 8, 2),
    ],
    [
        YMM[2][0],
        shaped!(zmm_2_of_4, 8, 1, 4, 2, 4),
        shaped!(zmm_3_of_4, 8, 2, 4, 3, 2),
        shaped!(zmm_4_of_4, 8, 2, 4, 4, 2),
        None,
        None,
        None,
        None,
    ],
];
