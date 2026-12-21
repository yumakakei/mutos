// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The code of the kernels that run two signals or four side by side, for vectors of 256 bits and of 512. A
//! vector holds one section of the signals in each part of it, of which it has one, two or four; and there are
//! from one to four such vectors, among which the sections lie in turn.
//!
//! What differs between the kinds of vectors is in a macro for each, [`halves_256`] to [`halves_512`], by a
//! keyword: `v` the registers' name, `row` a vector's bytes, `row_of` those of the numbers of one section and
//! `begun` those of all its rows in the call; `enter` and `leave` the registers of the signals' places; `load`
//! and `zero` the inputs of the sections of the first vector, those of its first part from the signals or 0,
//! and the others from the last vector's outputs; `none` no output yet, and else the part of a vector whose
//! outputs are the last section's; `each_section` what [`begins`] and [`ends`] do in each part; `take` and
//! `bring` a state into its part of a vector and back; and by [`told_256`] and [`told_512`] what tells of
//! small states.
//!
//! The registers take turns in their roles. Each list of them is written so that after a step the register at
//! its front goes to its end: [`around`] makes as many steps of a list as bring every register back, and
//! [`single`] one step, after which the registers move back.
//!
//! rdi the call, rsi the first signal's inputs and r11 its outputs, rdx the coefficients, rcx the steps, and the
//! others how far the samples of the other signals lie from the first's. ymm12 holds the inputs, ymm13,
//! `spare`, what is of no more use at once, and ymm15 the bias of [`super::super::Small`]; in 512 bits zmm24
//! and zmm25 are the spare ones, and zmm26 is +∞ in every lane.

/// Two signals, and two sections of each, in a vector of 256 bits.
macro_rules! halves_256 {
    (each_section, $macro:ident $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(halves_256 $steps; $vectors low [high] $vectors "0"; $($marks)+)
    };
    (begun) => { "64" };
    (enter) => { "mov r8, [rdi + 40]\nmov r9, [rdi + 64]\n" };
    (leave) => { "" };
    (load, $x:expr, $y:expr, $at:expr) => {
        concat!(
            "vmovsd xmm12, [rsi + 8*(", $at, ")]\n",
            "vmovhpd xmm12, xmm12, [rsi + r8 + 8*(", $at, ")]\n",
            "vinsertf128 ymm", $x, ", ymm12, xmm", $y, ", 1\n"
        )
    };
    (zero, $x:expr, $y:expr, $at:expr) => {
        concat!("vxorpd xmm12, xmm12, xmm12\n", "vinsertf128 ymm", $x, ", ymm12, xmm", $y, ", 1\n")
    };
    (none, $y:expr, $at:expr) => { "" };
    (low, $y:expr, $at:expr) => {
        concat!(
            "vmovsd [r11 + 8*(", $at, ")], xmm", $y, "\n",
            "vmovhpd [r11 + r9 + 8*(", $at, ")], xmm", $y, "\n"
        )
    };
    (high, $y:expr, $at:expr) => {
        concat!(
            "vextractf128 xmm13, ymm", $y, ", 1\n",
            "vmovsd [r11 + 8*(", $at, ")], xmm13\n",
            "vmovhpd [r11 + r9 + 8*(", $at, ")], xmm13\n"
        )
    };
    (take, low, $r:literal, $from:expr) => { concat!("vmovupd xmm", $r, ", [", $from, "]\n") };
    (take, high, $r:literal, $from:expr) => {
        concat!("vinsertf128 ymm", $r, ", ymm", $r, ", [", $from, "], 1\n")
    };
    (bring, low, $r:literal, $to:expr) => { concat!("vmovupd [", $to, "], xmm", $r, "\n") };
    (bring, high, $r:literal, $to:expr) => { concat!("vextractf128 [", $to, "], ymm", $r, ", 1\n") };
    (row_of) => { "16" };
    // The halves of what tells that a section's beginning clears: from its part's on, from the first or the second
    // of two vectors' in it.
    (from, low, both) => { "0xFF" };
    (from, low, first) => { "0xFF" };
    (from, low, second) => { "0xFC" };
    (from, high, both) => { "0xF0" };
    (from, high, first) => { "0xF0" };
    (from, high, second) => { "0xC0" };
    ($($rest:tt)*) => { told_256!(halves_256 $($rest)*) };
}

/// Four signals in a vector of 256 bits.
macro_rules! whole_256 {
    (each_section, $macro:ident $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(whole_256 $steps; $vectors all [] $vectors "0"; $($marks)+)
    };
    (begun) => { "128" };
    (enter) => {
        "mov [rdi + 88], rbx
         mov [rdi + 96], rbp
         mov r8, [rdi + 40]
         mov r9, [rdi + 48]
         mov r10, [rdi + 56]
         mov rax, [rdi + 64]
         mov rbx, [rdi + 72]
         mov rbp, [rdi + 80]\n"
    };
    (leave) => { "mov rbx, [rdi + 88]\nmov rbp, [rdi + 96]\n" };
    (load, $x:expr, $y:expr, $at:expr) => {
        concat!(
            "vmovsd xmm12, [rsi + 8*(", $at, ")]\n",
            "vmovhpd xmm12, xmm12, [rsi + r8 + 8*(", $at, ")]\n",
            "vmovsd xmm13, [rsi + r9 + 8*(", $at, ")]\n",
            "vmovhpd xmm13, xmm13, [rsi + r10 + 8*(", $at, ")]\n",
            "vinsertf128 ymm", $x, ", ymm12, xmm13, 1\n"
        )
    };
    (zero, $x:expr, $y:expr, $at:expr) => { concat!("vxorpd xmm", $x, ", xmm", $x, ", xmm", $x, "\n") };
    (none, $y:expr, $at:expr) => { "" };
    (all, $y:expr, $at:expr) => {
        concat!(
            "vextractf128 xmm13, ymm", $y, ", 1\n",
            "vmovsd [r11 + 8*(", $at, ")], xmm", $y, "\n",
            "vmovhpd [r11 + rax + 8*(", $at, ")], xmm", $y, "\n",
            "vmovsd [r11 + rbx + 8*(", $at, ")], xmm13\n",
            "vmovhpd [r11 + rbp + 8*(", $at, ")], xmm13\n"
        )
    };
    (take, all, $r:literal, $from:expr) => { concat!("vmovupd ymm", $r, ", [", $from, "]\n") };
    (bring, all, $r:literal, $to:expr) => { concat!("vmovupd [", $to, "], ymm", $r, "\n") };
    (row_of) => { "32" };
    (from, all, both) => { "0xFF" };
    (from, all, first) => { "0xFF" };
    (from, all, second) => { "0xCC" };
    ($($rest:tt)*) => { told_256!(whole_256 $($rest)*) };
}

/// What tells of small numbers in vectors of 256 bits, as [`super::super::Small`] does, by the place that gathers it:
/// 0, 1 and 2 are the registers 14, 11 and 10; `a` to `d` lie in the call, for the steps in which not every
/// section runs, where the registers do not go round, and `all` is the register 14 for all vectors at once,
/// a place for each signal, in the steps in which all sections run.
macro_rules! told_256 {
    ($c:ident v) => { "ymm" };
    ($c:ident row) => { "32" };
    ($c:ident spare) => { "13" };
    ($c:ident constants) => { "vmovapd ymm15, [rdi + 128]\n" };
    ($c:ident merged) => { "vmovdqa [rdi + 320], ymm14\n" };
    ($c:ident $word:ident, 0 $($rest:tt)*) => { told_256!($c $word, (r "14") $($rest)*) };
    ($c:ident $word:ident, 1 $($rest:tt)*) => { told_256!($c $word, (r "11") $($rest)*) };
    ($c:ident $word:ident, 2 $($rest:tt)*) => { told_256!($c $word, (r "10") $($rest)*) };
    ($c:ident $word:ident, all $($rest:tt)*) => { told_256!($c $word, (r "14") $($rest)*) };
    ($c:ident $word:ident, a $($rest:tt)*) => { told_256!($c $word, (m "0") $($rest)*) };
    ($c:ident $word:ident, b $($rest:tt)*) => { told_256!($c $word, (m "1") $($rest)*) };
    ($c:ident $word:ident, c $($rest:tt)*) => { told_256!($c $word, (m "2") $($rest)*) };
    ($c:ident $word:ident, d $($rest:tt)*) => { told_256!($c $word, (m "3") $($rest)*) };
    ($c:ident two, (r $t:literal), $a:expr, $b:expr) => {
        concat!(
            "vshufps ymm13, ymm", $a, ", ymm", $b, ", 0xDD\n",
            "vpaddd ymm13, ymm13, ymm15\n",
            "vpor ymm", $t, ", ymm", $t, ", ymm13\n"
        )
    };
    ($c:ident two, (m $t:literal), $a:expr, $b:expr) => {
        concat!(
            "vshufps ymm13, ymm", $a, ", ymm", $b, ", 0xDD\n",
            "vpaddd ymm13, ymm13, ymm15\n",
            "vpor ymm13, ymm13, [rdi + 192 + 32*", $t, "]\n",
            "vmovdqa [rdi + 192 + 32*", $t, "], ymm13\n"
        )
    };
    // Of the first half of the last vector alone, in the other half of which no section lies.
    ($c:ident half_two, (r $t:literal), $a:expr, $b:expr) => {
        concat!(
            "vshufps xmm13, xmm", $a, ", xmm", $b, ", 0xDD\n",
            "vpaddd xmm13, xmm13, xmm15\n",
            "vpor ymm", $t, ", ymm", $t, ", ymm13\n"
        )
    };
    ($c:ident half_two, (m $t:literal), $a:expr, $b:expr) => {
        concat!(
            "vshufps xmm13, xmm", $a, ", xmm", $b, ", 0xDD\n",
            "vpaddd xmm13, xmm13, xmm15\n",
            "vpor ymm13, ymm13, [rdi + 192 + 32*", $t, "]\n",
            "vmovdqa [rdi + 192 + 32*", $t, "], ymm13\n"
        )
    };
    ($c:ident odd, ($($place:tt)+), $a:expr) => { told_256!($c two, ($($place)+), $a, $a) };
    ($c:ident half_odd, ($($place:tt)+), $a:expr) => { told_256!($c half_two, ($($place)+), $a, $a) };
    ($c:ident clear, (r $t:literal)) => { concat!("vpxor xmm", $t, ", xmm", $t, ", xmm", $t, "\n") };
    ($c:ident clear, (m $t:literal)) => {
        concat!("vpxor xmm13, xmm13, xmm13\n", "vmovdqa [rdi + 192 + 32*", $t, "], ymm13\n")
    };
    // What told of a section's part before it began.
    ($c:ident forget, (r $t:literal), $part:ident, $of:ident) => {
        concat!(
            "vpxor xmm13, xmm13, xmm13\n",
            "vpblendd ymm", $t, ", ymm", $t, ", ymm13, ", $c!(from, $part, $of), "\n"
        )
    };
    ($c:ident forget, (m $t:literal), $part:ident, $of:ident) => {
        concat!(
            "vpxor xmm13, xmm13, xmm13\n",
            "vpblendd ymm13, ymm13, [rdi + 192 + 32*", $t, "], 0xFF - ", $c!(from, $part, $of), "\n",
            "vmovdqa [rdi + 192 + 32*", $t, "], ymm13\n"
        )
    };
    ($c:ident tell, (r $t:literal), $part:ident, $of:ident, $to:expr) => { $c!(bring, $part, $t, $to) };
    ($c:ident tell, (m $t:literal), $part:ident, $of:ident, $to:expr) => {
        concat!("vmovdqa ymm13, [rdi + 192 + 32*", $t, "]\n", $c!(bring, $part, "13", $to))
    };
}

/// Two signals, and four sections of each, in a vector of 512 bits.
macro_rules! quarters_512 {
    (each_section, $macro:ident $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(
            quarters_512 $steps; $vectors first_quarter [second_quarter third_quarter fourth_quarter] $vectors "0";
            $($marks)+
        )
    };
    (begun) => { "64" };
    (enter) => { "mov r8, [rdi + 40]\nmov r9, [rdi + 64]\nmov eax, 0xAA\nkmovb k2, eax\n" };
    (leave) => { "" };
    // The two inputs in every quarter, of which the last goes before the outputs' first three.
    (load, $x:expr, $y:expr, $at:expr) => {
        concat!(
            "vbroadcastsd zmm24, [rsi + 8*(", $at, ")]\n",
            "vbroadcastsd zmm24{{k2}}, [rsi + r8 + 8*(", $at, ")]\n",
            "valignq zmm", $x, ", zmm", $y, ", zmm24, 6\n"
        )
    };
    (zero, $x:expr, $y:expr, $at:expr) => {
        concat!("vpxord xmm24, xmm24, xmm24\n", "valignq zmm", $x, ", zmm", $y, ", zmm24, 6\n")
    };
    (none, $y:expr, $at:expr) => { "" };
    (third, $y:expr, $at:expr) => { quarters_512!(@ "2", $y, $at) };
    (fourth, $y:expr, $at:expr) => { quarters_512!(@ "3", $y, $at) };
    (@ $quarter:literal, $y:expr, $at:expr) => {
        concat!(
            "vextractf64x2 xmm25, zmm", $y, ", ", $quarter, "\n",
            "vmovsd [r11 + 8*(", $at, ")], xmm25\n",
            "vmovhpd [r11 + r9 + 8*(", $at, ")], xmm25\n"
        )
    };
    (take, first_quarter, $r:literal, $from:expr) => { concat!("vmovupd xmm", $r, ", [", $from, "]\n") };
    (take, $quarter:ident, $r:literal, $from:expr) => {
        concat!("vinsertf64x2 zmm", $r, ", zmm", $r, ", [", $from, "], ", quarter!($quarter), "\n")
    };
    (bring, $quarter:ident, $r:literal, $to:expr) => {
        concat!("vextractf64x2 [", $to, "], zmm", $r, ", ", quarter!($quarter), "\n")
    };
    (row_of) => { "16" };
    (forget_one, first_quarter, $t:literal) => { concat!("vmovapd xmm", $t, ", xmm26\n") };
    (forget_one, $quarter:ident, $t:literal) => {
        concat!("vinsertf64x2 zmm", $t, ", zmm", $t, ", xmm26, ", quarter!($quarter), "\n")
    };
    ($($rest:tt)*) => { told_512!(quarters_512 $($rest)*) };
}
macro_rules! quarter {
    (first_quarter) => {
        "0"
    };
    (second_quarter) => {
        "1"
    };
    (third_quarter) => {
        "2"
    };
    (fourth_quarter) => {
        "3"
    };
}

/// Four signals, and two sections of each, in a vector of 512 bits.
macro_rules! halves_512 {
    (each_section, $macro:ident $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(halves_512 $steps; $vectors low [high] $vectors "0"; $($marks)+)
    };
    (begun) => { "128" };
    (enter) => {
        concat!(
            "mov ecx, 2\nkmovb k2, ecx\nmov ecx, 4\nkmovb k3, ecx\nmov ecx, 8\nkmovb k4, ecx\n",
            whole_256!(enter)
        )
    };
    (leave) => { whole_256!(leave) };
    (load, $x:expr, $y:expr, $at:expr) => {
        concat!(
            "vmovsd xmm24, [rsi + 8*(", $at, ")]\n",
            "vbroadcastsd ymm24{{k2}}, [rsi + r8 + 8*(", $at, ")]\n",
            "vbroadcastsd ymm24{{k3}}, [rsi + r9 + 8*(", $at, ")]\n",
            "vbroadcastsd ymm24{{k4}}, [rsi + r10 + 8*(", $at, ")]\n",
            "vinsertf64x4 zmm", $x, ", zmm24, ymm", $y, ", 1\n"
        )
    };
    (zero, $x:expr, $y:expr, $at:expr) => {
        concat!("vpxord xmm24, xmm24, xmm24\n", "vinsertf64x4 zmm", $x, ", zmm24, ymm", $y, ", 1\n")
    };
    (none, $y:expr, $at:expr) => { "" };
    (high, $y:expr, $at:expr) => {
        concat!(
            "vextractf64x2 xmm24, zmm", $y, ", 2\n",
            "vextractf64x2 xmm25, zmm", $y, ", 3\n",
            "vmovsd [r11 + 8*(", $at, ")], xmm24\n",
            "vmovhpd [r11 + rax + 8*(", $at, ")], xmm24\n",
            "vmovsd [r11 + rbx + 8*(", $at, ")], xmm25\n",
            "vmovhpd [r11 + rbp + 8*(", $at, ")], xmm25\n"
        )
    };
    (take, low, $r:literal, $from:expr) => { concat!("vmovupd ymm", $r, ", [", $from, "]\n") };
    (take, high, $r:literal, $from:expr) => {
        concat!("vinsertf64x4 zmm", $r, ", zmm", $r, ", [", $from, "], 1\n")
    };
    (bring, low, $r:literal, $to:expr) => { concat!("vmovupd [", $to, "], ymm", $r, "\n") };
    (bring, high, $r:literal, $to:expr) => { concat!("vextractf64x4 [", $to, "], zmm", $r, ", 1\n") };
    (row_of) => { "32" };
    (forget_one, low, $t:literal) => { concat!("vmovapd ymm", $t, ", ymm26\n") };
    (forget_one, high, $t:literal) => { concat!("vinsertf64x4 zmm", $t, ", zmm", $t, ", ymm26, 1\n") };
    ($($rest:tt)*) => { told_512!(halves_512 $($rest)*) };
}

/// What tells of small numbers in vectors of 512 bits: their least magnitudes, from +∞ on, those of two registers in
/// two of each place's own, 16 and 17 for place 0 and so on.
macro_rules! told_512 {
    ($c:ident v) => { "zmm" };
    ($c:ident row) => { "64" };
    ($c:ident spare) => { "25" };
    ($c:ident constants) => { "vbroadcastsd zmm26, [rdi + 128]\n" };
    ($c:ident $word:ident, 0 $($rest:tt)*) => { told_512!(@ $c $word ("16" "17") $($rest)*) };
    ($c:ident $word:ident, 1 $($rest:tt)*) => { told_512!(@ $c $word ("18" "19") $($rest)*) };
    ($c:ident $word:ident, 2 $($rest:tt)*) => { told_512!(@ $c $word ("20" "21") $($rest)*) };
    ($c:ident $word:ident, 3 $($rest:tt)*) => { told_512!(@ $c $word ("22" "23") $($rest)*) };
    (@ $c:ident two ($t:literal $u:literal), $a:expr, $b:expr) => {
        concat!(
            "vrangepd zmm", $t, ", zmm", $t, ", zmm", $a, ", 10\n",
            "vrangepd zmm", $u, ", zmm", $u, ", zmm", $b, ", 10\n"
        )
    };
    (@ $c:ident odd ($t:literal $u:literal), $a:expr) => {
        concat!("vrangepd zmm", $t, ", zmm", $t, ", zmm", $a, ", 10\n")
    };
    (@ $c:ident half_two ($t:literal $u:literal), $a:expr, $b:expr) => { told_512!(@ $c two ($t $u), $a, $b) };
    (@ $c:ident half_odd ($t:literal $u:literal), $a:expr) => { told_512!(@ $c odd ($t $u), $a) };
    (@ $c:ident clear ($t:literal $u:literal)) => {
        concat!("vmovapd zmm", $t, ", zmm26\n", "vmovapd zmm", $u, ", zmm26\n")
    };
    (@ $c:ident forget ($t:literal $u:literal), $part:ident, both) => {
        concat!($c!(forget_one, $part, $t), $c!(forget_one, $part, $u))
    };
    (@ $c:ident forget ($t:literal $u:literal), $part:ident, first) => { $c!(forget_one, $part, $t) };
    (@ $c:ident forget ($t:literal $u:literal), $part:ident, second) => { $c!(forget_one, $part, $u) };
    (@ $c:ident tell ($t:literal $u:literal), $part:ident, $of:ident, $to:expr) => {
        concat!($c!(bring, $part, $t, $to), $c!(bring, $part, $u, concat!($to, " + ", $c!(row_of))))
    };
}

/// An operation on the registers `$x` and `$y` and row `$k` of the coefficients of vector `$i`.
macro_rules! op {
    ($c:ident, $operation:literal, $x:expr, $y:expr, $k:literal, $i:literal) => {
        concat!(
            $operation,
            " ",
            $c!(v),
            $x,
            ", ",
            $c!(v),
            $y,
            ", [rdx + ",
            $k,
            "*",
            $c!(row),
            " + ",
            $i,
            "*7*",
            $c!(row),
            "]\n"
        )
    };
}

/// One step of a vector of direct form I: the outputs in the place of the inputs x₂.
macro_rules! direct {
    ($c:ident, $i:literal, $x:expr, $x1:literal, $x2:literal, $y1:literal, $y2:literal) => {
        concat!(
            op!($c, "vmulpd", $x2, $x2, "2", $i),
            op!($c, "vfmadd231pd", $x2, $x1, "1", $i),
            op!($c, "vfmadd231pd", $x2, $x, "0", $i),
            op!($c, "vfnmadd231pd", $x2, $y2, "4", $i),
            op!($c, "vfnmadd231pd", $x2, $y1, "3", $i),
        )
    };
}

/// One step of a vector of the transposed direct form II: the outputs in the place of s₁, the next s₁ in that of s₂,
/// and the next s₂ in `$free`.
macro_rules! transposed {
    ($c:ident, $i:literal, $x:expr, $s1:literal, $s2:literal, $free:literal) => {
        concat!(
            op!($c, "vfmadd231pd", $s2, $x, "1", $i),
            op!($c, "vfnmadd231pd", $s2, $s1, "3", $i),
            op!($c, "vmulpd", $free, $x, "2", $i),
            op!($c, "vfnmadd231pd", $free, $s1, "4", $i),
            op!($c, "vfmadd231pd", $s1, $x, "0", $i),
        )
    };
}

/// One step of a vector of state-variable sections: the outputs in `$y`, the states in their own places.
macro_rules! variable {
    ($c:ident, $i:literal, $x:expr, $y:literal, $s1:literal, $s2:literal) => {
        concat!(
            "vsubpd ",
            $c!(v),
            "13",
            ", ",
            $c!(v),
            $x,
            ", ",
            $c!(v),
            $s2,
            "\n",
            op!($c, "vmulpd", $y, $s2, "2", $i),
            op!($c, "vfmadd231pd", $s2, $s1, "4", $i),
            op!($c, "vfmadd231pd", $s2, "13", "5", $i),
            op!($c, "vfmadd231pd", $y, $s1, "1", $i),
            op!($c, "vfnmadd231pd", $s1, $s1, "6", $i),
            op!($c, "vfmadd231pd", $s1, "13", "3", $i),
            op!($c, "vfmadd231pd", $y, $x, "0", $i),
        )
    };
}

/// The register of the last section's vector among those of all.
macro_rules! nth {
    (0, $a:literal $($rest:literal)*) => {
        $a
    };
    (1, $a:literal $b:literal $($rest:literal)*) => {
        $b
    };
    (2, $a:literal $b:literal $c:literal $($rest:literal)*) => {
        $c
    };
    (3, $a:literal $b:literal $c:literal $d:literal) => {
        $d
    };
}

/// What tells of the last vector, by its place and that of the vector where the last section lies: where this is the
/// one before, no section lies in the last one's second half, whose zeros are not to tell of anything.
macro_rules! last {
    ($c:ident 2 2, $word:ident, $($rest:tt)*) => { $c!($word, $($rest)*) };
    ($c:ident 3 3, $word:ident, $($rest:tt)*) => { $c!($word, $($rest)*) };
    ($c:ident $n:tt $last:tt, two, $($rest:tt)*) => { $c!(half_two, $($rest)*) };
    ($c:ident $n:tt $last:tt, odd, $($rest:tt)*) => { $c!(half_odd, $($rest)*) };
}

// One step of all vectors: the kind, the inputs, the outputs and the vector of the last section, and what tells of
// each; the step's place; and the registers in their roles.

// In direct form I the registers are the outputs of the last steps of each vector, of which the next vector takes
// one as its input and the two after it as those before; and last the first vector's inputs of the last two
// steps. The list has them from the last to the first.
macro_rules! direct_1 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt], $at:expr; (
        $x2:literal $x1:literal $y4:literal $y3:literal $y2:literal $y1:literal
    )) => {
        concat!(
            $c!($in, $y4, $y4, $at),
            direct!($c, "0", $y4, $x1, $x2, $y1, $y2),
            $c!(two, $t0, $x2, $x2),
            $c!($out, $x2, $at),
        )
    };
}
macro_rules! direct_2 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt], $at:expr; (
        $x2:literal $x1:literal $b4:literal $b3:literal $b2:literal $b1:literal
        $a6:literal $a5:literal $a4:literal $a3:literal $a2:literal $a1:literal
    )) => {
        concat!(
            $c!($in, $b4, $b4, $at),
            direct!($c, "0", $b4, $x1, $x2, $a1, $a2),
            direct!($c, "1", $a4, $a5, $a6, $b1, $b2),
            $c!(two, $t0, $x2, $a6),
            $c!($out, nth!($n, $x2 $a6), $at),
        )
    };
}
macro_rules! direct_3 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt $t1:tt], $at:expr; (
        $x2:literal $x1:literal $c2:literal $c1:literal $b4:literal $b3:literal $b2:literal $b1:literal
        $a4:literal $a3:literal $a2:literal $a1:literal
    )) => {
        concat!(
            direct!($c, "2", $b2, $b3, $b4, $c1, $c2),
            $c!($in, $c2, $c2, $at),
            direct!($c, "0", $c2, $x1, $x2, $a1, $a2),
            direct!($c, "1", $a2, $a3, $a4, $b1, $b2),
            $c!(two, $t0, $x2, $a4),
            last!($c $n 2, odd, $t1, $b4),
            $c!($out, nth!($n, $x2 $a4 $b4), $at),
        )
    };
}
macro_rules! direct_4 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt $t1:tt], $at:expr; (
        $x2:literal $x1:literal $d2:literal $d1:literal $c4:literal $c3:literal $c2:literal $c1:literal
        $b4:literal $b3:literal $b2:literal $b1:literal $a4:literal $a3:literal $a2:literal $a1:literal
    )) => {
        concat!(
            direct!($c, "3", $c2, $c3, $c4, $d1, $d2),
            $c!($in, $d2, $d2, $at),
            direct!($c, "0", $d2, $x1, $x2, $a1, $a2),
            direct!($c, "1", $a2, $a3, $a4, $b1, $b2),
            direct!($c, "2", $b2, $b3, $b4, $c1, $c2),
            $c!(two, $t0, $x2, $a4),
            $c!(two, $t1, $b4, $c4),
            $c!($out, nth!($n, $x2 $a4 $b4 $c4), $at),
        )
    };
}

// In the transposed direct form II they are for each vector s₁, s₂ and its last outputs, the oldest first, which
// the next vector takes as its inputs and in whose place its next s₂ comes.
macro_rules! transposed_1 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt], $at:expr; ($a1:literal $a2:literal $ay:literal $($a:literal)*)) => {
        concat!(
            $c!($in, "12", $ay, $at),
            transposed!($c, "0", "12", $a1, $a2, $ay),
            $c!(two, $t0, $a2, $ay),
            $c!($out, $a1, $at),
        )
    };
}
macro_rules! transposed_2 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt $t1:tt], $at:expr;
        ($a1:literal $a2:literal $ay:literal $($a:literal)*) ($b1:literal $b2:literal $by:literal $($b:literal)*)
    ) => {
        concat!(
            $c!($in, "12", $by, $at),
            transposed!($c, "1", $ay, $b1, $b2, $by),
            transposed!($c, "0", "12", $a1, $a2, $ay),
            $c!(two, $t0, $a2, $ay),
            $c!(two, $t1, $b2, $by),
            $c!($out, nth!($n, $a1 $b1), $at),
        )
    };
}
macro_rules! transposed_3 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt $t1:tt $t2:tt], $at:expr;
        ($a1:literal $a2:literal $ay:literal $($a:literal)*) ($b1:literal $b2:literal $by:literal $($b:literal)*)
        ($c1:literal $c2:literal $cy:literal $($r:literal)*)
    ) => {
        concat!(
            $c!($in, "12", $cy, $at),
            transposed!($c, "2", $by, $c1, $c2, $cy),
            transposed!($c, "1", $ay, $b1, $b2, $by),
            transposed!($c, "0", "12", $a1, $a2, $ay),
            $c!(two, $t0, $a2, $ay),
            $c!(two, $t1, $b2, $by),
            $c!(two, $t2, $c2, $cy),
            $c!($out, nth!($n, $a1 $b1 $c1), $at),
        )
    };
}
macro_rules! transposed_4 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt $t1:tt $t2:tt $t3:tt], $at:expr;
        ($a1:literal $a2:literal $ay:literal $($a:literal)*) ($b1:literal $b2:literal $by:literal $($b:literal)*)
        ($c1:literal $c2:literal $cy:literal $($r:literal)*) ($d1:literal $d2:literal $dy:literal $($d:literal)*)
    ) => {
        concat!(
            $c!($in, "12", $dy, $at),
            transposed!($c, "3", $cy, $d1, $d2, $dy),
            transposed!($c, "2", $by, $c1, $c2, $cy),
            transposed!($c, "1", $ay, $b1, $b2, $by),
            transposed!($c, "0", "12", $a1, $a2, $ay),
            $c!(two, $t0, $a2, $ay),
            $c!(two, $t1, $b2, $by),
            $c!(two, $t2, $c2, $cy),
            last!($c $n 3, two, $t3, $d2, $dy),
            $c!($out, nth!($n, $a1 $b1 $c1 $d1), $at),
        )
    };
}

// In the state-variable structure they are each vector's last outputs, the oldest first, which the next vector has
// taken as its inputs when those of the step come in their place; the states stay in registers 0 up.
macro_rules! variable_1 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt], $at:expr; ($ay:literal $($a:literal)*)) => {
        concat!(
            $c!($in, "12", $ay, $at),
            variable!($c, "0", "12", $ay, "0", "1"),
            $c!(two, $t0, "0", "1"),
            $c!($out, $ay, $at),
        )
    };
}
macro_rules! variable_2 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt $t1:tt], $at:expr;
        ($ay:literal $($a:literal)*) ($by:literal $($b:literal)*)
    ) => {
        concat!(
            $c!($in, "12", $by, $at),
            variable!($c, "1", $ay, $by, "2", "3"),
            variable!($c, "0", "12", $ay, "0", "1"),
            $c!(two, $t0, "0", "1"),
            $c!(two, $t1, "2", "3"),
            $c!($out, nth!($n, $ay $by), $at),
        )
    };
}
macro_rules! variable_3 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt $t1:tt $t2:tt], $at:expr;
        ($ay:literal $($a:literal)*) ($by:literal $($b:literal)*) ($cy:literal $($r:literal)*)
    ) => {
        concat!(
            $c!($in, "12", $cy, $at),
            variable!($c, "2", $by, $cy, "4", "5"),
            variable!($c, "1", $ay, $by, "2", "3"),
            variable!($c, "0", "12", $ay, "0", "1"),
            $c!(two, $t0, "0", "1"),
            $c!(two, $t1, "2", "3"),
            $c!(two, $t2, "4", "5"),
            $c!($out, nth!($n, $ay $by $cy), $at),
        )
    };
}
macro_rules! variable_4 {
    ($c:ident $in:ident $out:ident $n:tt [$t0:tt $t1:tt $t2:tt $t3:tt], $at:expr;
        ($ay:literal $($a:literal)*) ($by:literal $($b:literal)*) ($cy:literal $($r:literal)*)
        ($dy:literal $($d:literal)*)
    ) => {
        concat!(
            $c!($in, "12", $dy, $at),
            variable!($c, "3", $cy, $dy, "6", "7"),
            variable!($c, "2", $by, $cy, "4", "5"),
            variable!($c, "1", $ay, $by, "2", "3"),
            variable!($c, "0", "12", $ay, "0", "1"),
            $c!(two, $t0, "0", "1"),
            $c!(two, $t1, "2", "3"),
            $c!(two, $t2, "4", "5"),
            last!($c $n 3, two, $t3, "6", "7"),
            $c!($out, nth!($n, $ay $by $cy $dy), $at),
        )
    };
}

/// As many steps as there are marks after the lists, one after another, each with the registers one role on.
macro_rules! around {
    ($step:ident ($($args:tt)*) $at:expr; [$($list:tt)+]; ) => { "" };
    ($step:ident ($($args:tt)*) $at:expr; [$(($first:literal $($rest:literal)*))+]; $mark:tt $($marks:tt)*) => {
        concat!(
            $step!($($args)*, $at; $(($first $($rest)*))+),
            around!($step ($($args)*) concat!($at, "+1"); [$(($($rest)* $first))+]; $($marks)*),
        )
    };
}

/// As many steps as there are marks, after each of which the registers move back to their first roles.
macro_rules! single {
    ($c:ident $step:ident ($($args:tt)*) $at:expr; [$($list:tt)+]; ) => { "" };
    ($c:ident $step:ident ($($args:tt)*) $at:expr; [$($list:tt)+]; $mark:tt $($marks:tt)*) => {
        concat!(
            $step!($($args)*, $at; $($list)+),
            $(back!($c $list),)+
            single!($c $step ($($args)*) concat!($at, "+1"); [$($list)+]; $($marks)*),
        )
    };
}

/// The registers of a list back to their roles after a step.
macro_rules! back {
    ($c:ident ($only:literal)) => { "" };
    ($c:ident ($first:literal $($rest:literal)+)) => {
        concat!(
            "vmovapd ", $c!(v), $c!(spare), ", ", $c!(v), $first, "\n",
            back!(@ $c $first $($rest)+),
        )
    };
    (@ $c:ident $to:literal $from:literal $($rest:literal)*) => {
        concat!(
            "vmovapd ", $c!(v), $to, ", ", $c!(v), $from, "\n",
            back!(@ $c $from $($rest)*),
        )
    };
    (@ $c:ident $to:literal) => { concat!("vmovapd ", $c!(v), $to, ", ", $c!(v), $c!(spare), "\n") };
}

/// Each section in turn begins: the states of the vector where it lies into its part of the registers, between which
/// all vectors take as many steps as a section lags behind the one before it. The vectors are gone through once
/// for each part, for as many sections as there are marks.
macro_rules! begins {
    ($c:ident $steps:expr; $all:tt $part:ident $parts:tt $vectors:tt $k:expr; ) => { "" };
    ($c:ident $steps:expr; $all:tt $part:ident [$next:ident $($parts:ident)*] [] $k:expr; $($marks:tt)+) => {
        begins!($c $steps; $all $next [$($parts)*] $all $k; $($marks)+)
    };
    (
        $c:ident $steps:expr; $all:tt $part:ident $parts:tt
        [(($($r:literal $row:literal),+) ($($kept:literal)+) $told:tt $of:ident) $($vectors:tt)*] $k:expr;
        $mark:tt $($marks:tt)*
    ) => {
        concat!(
            $($c!(take, $part, $r, concat!("rdi + 384 + ", $c!(begun), "*(", $k, ") + ", $c!(row_of), "*", $row)),)+
            $c!(forget, $told, $part, $of),
            between!($steps; $($marks)*),
            begins!($c $steps; $all $part $parts [$($vectors)*] concat!($k, "+1"); $($marks)*),
        )
    };
}

/// Each section in turn ends: its two states and what tells of it from its part of the registers to its place.
macro_rules! ends {
    ($c:ident $steps:expr; $all:tt $part:ident $parts:tt $vectors:tt $k:expr; ) => { "" };
    ($c:ident $steps:expr; $all:tt $part:ident [$next:ident $($parts:ident)*] [] $k:expr; $($marks:tt)+) => {
        ends!($c $steps; $all $next [$($parts)*] $all $k; $($marks)+)
    };
    (
        $c:ident $steps:expr; $all:tt $part:ident $parts:tt
        [(($($r:literal $row:literal),+) ($a:literal $b:literal) $told:tt $of:ident) $($vectors:tt)*] $k:expr;
        $mark:tt $($marks:tt)*
    ) => {
        concat!(
            $c!(bring, $part, $a, concat!("rdi + 384 + ", $c!(begun), "*(", $k, ")")),
            $c!(bring, $part, $b, concat!("rdi + 384 + ", $c!(begun), "*(", $k, ") + ", $c!(row_of))),
            $c!(tell, $told, $part, $of, concat!("rdi + 384 + ", $c!(begun), "*(", $k, ") + 2*", $c!(row_of))),
            between!($steps; $($marks)*),
            ends!($c $steps; $all $part $parts [$($vectors)*] concat!($k, "+1"); $($marks)*),
        )
    };
}

/// The steps between two sections, none after the last.
macro_rules! between {
    ($steps:expr; ) => {
        ""
    };
    ($steps:expr; $($marks:tt)+) => {
        $steps
    };
}

/// One kernel: its kind, step, outputs and the vector where the last section lies; how far a section lags behind the
/// one before it, and in how many steps the registers go round, with as many marks; the places that tell of small
/// states where all sections run, with what is kept of them there, and where not all do; the registers that
/// start at 0 and their lists; for each vector the registers that take a section's states as it begins, with
/// the states' places, those of the two states that are kept as it ends, and what tells of it, of both its
/// states or of the first or the second of two vectors; and a mark for each section.
macro_rules! signals {
    (
        $name:ident: $c:ident $step:ident $out:ident $n:tt,
        lag: $lag:literal ($($lags:tt)+), period: $period:literal ($($marks:tt)+),
        told: [$($told:tt)+] $merged:expr, [$($ramp:tt)+],
        zeros: $zeros:literal,
        lists: [$($list:tt)+],
        vectors: $vectors:tt,
        sections: ($($section:tt)+)
    ) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const super::several::Call) {
            naked_asm!(
                "mov rsi, [rdi]",
                "mov r11, [rdi + 8]",
                "mov rdx, [rdi + 16]",
                $c!(enter),
                $c!(constants),
                concat!(".irp r, ", $zeros),
                "vxorpd xmm\\r, xmm\\r, xmm\\r",
                ".endr",
                $($c!(clear, $told),)+
                $($c!(clear, $ramp),)+
                $c!(
                    each_section, begins concat!(
                        single!($c $step ($c load none $n [$($ramp)+]) "0"; [$($list)+]; $($lags)+),
                        "add rsi, 8*", $lag, "\n"
                    );
                    $vectors; $($section)+
                ),
                "mov rcx, [rdi + 24]",
                "test rcx, rcx",
                "jz 5f",
                "4:",
                single!($c $step ($c load $out $n [$($told)+]) "0"; [$($list)+]; 1),
                "add rsi, 8",
                "add r11, 8",
                "dec rcx",
                "jnz 4b",
                "5:",
                "mov rcx, [rdi + 32]",
                "test rcx, rcx",
                "jz 7f",
                ".p2align 5",
                "6:",
                around!($step ($c load $out $n [$($told)+]) "0"; [$($list)+]; $($marks)+),
                concat!("add rsi, 8*", $period),
                concat!("add r11, 8*", $period),
                "dec rcx",
                "jnz 6b",
                "7:",
                $merged,
                $c!(
                    each_section, ends concat!(
                        single!($c $step ($c zero $out $n [$($ramp)+]) "0"; [$($list)+]; $($lags)+),
                        "add r11, 8*", $lag, "\n"
                    );
                    $vectors; $($section)+
                ),
                $c!(leave),
                "vzeroupper",
                "ret",
            )
        }
    };
}

/// The kernels of direct form I in one to four vectors: for each its name, its outputs and the vector of the last
/// section, and a mark for each section.
macro_rules! direct_in_1 {
    ($c:ident: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c direct_1 $out $n, lag: "4" (1 1 1 1), period: "6" (1 1 1 1 1 1),
        told: [0] "", [0],
        zeros: "0, 1, 2, 3, 4, 5",
        lists: [("5" "4" "3" "2" "1" "0")],
        vectors: [
            (("4" "0", "5" "1", "0" "2", "1" "3") ("0" "1") 0 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! direct_in_2 {
    ($c:ident: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c direct_2 $out $n, lag: "4" (1 1 1 1), period: "12" (1 1 1 1 1 1 1 1 1 1 1 1),
        told: [0] "", [0],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("11" "10" "9" "8" "7" "6" "5" "4" "3" "2" "1" "0")],
        vectors: [
            (("10" "0", "11" "1", "0" "2", "1" "3") ("0" "1") 0 first)
            (("4" "0", "5" "1", "6" "2", "7" "3") ("6" "7") 0 second)
        ],
        sections: $section
    );)+ };
}
macro_rules! direct_in_3 {
    ($c:ident merged: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c direct_3 $out $n, lag: "2" (1 1), period: "12" (1 1 1 1 1 1 1 1 1 1 1 1),
        told: [all all] $c!(merged), [a b],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("11" "10" "9" "8" "7" "6" "5" "4" "3" "2" "1" "0")],
        vectors: [
            (("10" "0", "11" "1", "0" "2", "1" "3") ("0" "1") a first)
            (("2" "0", "3" "1", "4" "2", "5" "3") ("4" "5") a second)
            (("6" "0", "7" "1", "8" "2", "9" "3") ("8" "9") b both)
        ],
        sections: $section
    );)+ };
    ($c:ident apart: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c direct_3 $out $n, lag: "2" (1 1), period: "12" (1 1 1 1 1 1 1 1 1 1 1 1),
        told: [0 1] "", [0 1],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("11" "10" "9" "8" "7" "6" "5" "4" "3" "2" "1" "0")],
        vectors: [
            (("10" "0", "11" "1", "0" "2", "1" "3") ("0" "1") 0 first)
            (("2" "0", "3" "1", "4" "2", "5" "3") ("4" "5") 0 second)
            (("6" "0", "7" "1", "8" "2", "9" "3") ("8" "9") 1 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! direct_in_4 {
    ($c:ident: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c direct_4 $out $n, lag: "2" (1 1), period: "16" (1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1),
        told: [0 1] "", [0 1],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15",
        lists: [("15" "14" "13" "12" "11" "10" "9" "8" "7" "6" "5" "4" "3" "2" "1" "0")],
        vectors: [
            (("14" "0", "15" "1", "0" "2", "1" "3") ("0" "1") 0 first)
            (("2" "0", "3" "1", "4" "2", "5" "3") ("4" "5") 0 second)
            (("6" "0", "7" "1", "8" "2", "9" "3") ("8" "9") 1 first)
            (("10" "0", "11" "1", "12" "2", "13" "3") ("12" "13") 1 second)
        ],
        sections: $section
    );)+ };
}

/// The kernels of the transposed direct form II in one to four vectors.
macro_rules! transposed_in_1 {
    ($c:ident: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c transposed_1 $out $n, lag: "2" (1 1), period: "4" (1 1 1 1),
        told: [0] "", [0],
        zeros: "0, 1, 2, 3",
        lists: [("0" "1" "2" "3")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") 0 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! transposed_in_2 {
    ($c:ident: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c transposed_2 $out $n, lag: "2" (1 1), period: "4" (1 1 1 1),
        told: [0 1] "", [0 1],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7",
        lists: [("0" "1" "2" "3") ("4" "5" "6" "7")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") 0 both)
            (("4" "0", "5" "1") ("4" "5") 1 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! transposed_in_3 {
    ($c:ident: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c transposed_3 $out $n, lag: "1" (1), period: "3" (1 1 1),
        told: [0 1 2] "", [0 1 2],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8",
        lists: [("0" "1" "2") ("3" "4" "5") ("6" "7" "8")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") 0 both)
            (("3" "0", "4" "1") ("3" "4") 1 both)
            (("6" "0", "7" "1") ("6" "7") 2 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! transposed_in_4 {
    ($c:ident merged: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c transposed_4 $out $n, lag: "1" (1), period: "3" (1 1 1),
        told: [all all all all] $c!(merged), [a b c d],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("0" "1" "2") ("3" "4" "5") ("6" "7" "8") ("9" "10" "11")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") a both)
            (("3" "0", "4" "1") ("3" "4") b both)
            (("6" "0", "7" "1") ("6" "7") c both)
            (("9" "0", "10" "1") ("9" "10") d both)
        ],
        sections: $section
    );)+ };
    ($c:ident apart: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c transposed_4 $out $n, lag: "1" (1), period: "3" (1 1 1),
        told: [0 1 2 3] "", [0 1 2 3],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("0" "1" "2") ("3" "4" "5") ("6" "7" "8") ("9" "10" "11")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") 0 both)
            (("3" "0", "4" "1") ("3" "4") 1 both)
            (("6" "0", "7" "1") ("6" "7") 2 both)
            (("9" "0", "10" "1") ("9" "10") 3 both)
        ],
        sections: $section
    );)+ };
}

/// The kernels of the state-variable structure in one to four vectors.
macro_rules! variable_in_1 {
    ($c:ident: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c variable_1 $out $n, lag: "2" (1 1), period: "2" (1 1),
        told: [0] "", [0],
        zeros: "0, 1, 2, 3",
        lists: [("2" "3")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") 0 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! variable_in_2 {
    ($c:ident: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c variable_2 $out $n, lag: "2" (1 1), period: "2" (1 1),
        told: [0 1] "", [0 1],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7",
        lists: [("4" "5") ("6" "7")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") 0 both)
            (("2" "0", "3" "1") ("2" "3") 1 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! variable_in_3 {
    ($c:ident: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c variable_3 $out $n, lag: "1" (1), period: "1" (1),
        told: [0 1 2] "", [0 1 2],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8",
        lists: [("6") ("7") ("8")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") 0 both)
            (("2" "0", "3" "1") ("2" "3") 1 both)
            (("4" "0", "5" "1") ("4" "5") 2 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! variable_in_4 {
    ($c:ident merged: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c variable_4 $out $n, lag: "1" (1), period: "1" (1),
        told: [all all all all] $c!(merged), [a b c d],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("8") ("9") ("10") ("11")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") a both)
            (("2" "0", "3" "1") ("2" "3") b both)
            (("4" "0", "5" "1") ("4" "5") c both)
            (("6" "0", "7" "1") ("6" "7") d both)
        ],
        sections: $section
    );)+ };
    ($c:ident apart: $($name:ident $out:ident $n:tt $section:tt),+) => { $(signals!(
        $name: $c variable_4 $out $n, lag: "1" (1), period: "1" (1),
        told: [0 1 2 3] "", [0 1 2 3],
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("8") ("9") ("10") ("11")],
        vectors: [
            (("0" "0", "1" "1") ("0" "1") 0 both)
            (("2" "0", "3" "1") ("2" "3") 1 both)
            (("4" "0", "5" "1") ("4" "5") 2 both)
            (("6" "0", "7" "1") ("6" "7") 3 both)
        ],
        sections: $section
    );)+ };
}
