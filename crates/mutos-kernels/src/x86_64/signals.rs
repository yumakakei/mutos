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
//! keyword: `v` the registers' name, `row` a vector's bytes and `row_of` those of the numbers of one section;
//! `enter`, `begun`, `ending` and `leave` the registers of the signals' places, as the kernel begins, once all
//! sections have begun, before they end and in the end; `load` and `zero` the inputs of the sections of the
//! first vector, those of its first part from the signals or 0, and the others from the last vector's outputs;
//! `first` and `second` the same for two steps at once, whose samples come together; the parts of a vector,
//! whose outputs are the last section's, and `pair` those of two steps; `each_section` what [`begins`] and
//! [`ends`] do in each part; `begin` and `end` a section's states into its part of a vector and back
//! ([`beside_states`]); `take` and `bring` a row of the call; and by [`told_256`], [`told_vl`] and [`least`] what
//! tells of small states.
//!
//! The registers take turns in their roles. Each list of them is written so that after a step the register at
//! its front goes to its end: [`around`] makes as many steps of a list as bring every register back, and
//! [`single`] one step, after which the registers move back. The registers left hold coefficients, as many as
//! have room ([`held`]): several processors read vectors less often in a cycle than they multiply them.
//!
//! rdi the call, rsi the first signal's inputs and r11 its outputs, rdx the coefficients, rcx the steps, and the
//! others how far the samples of the other signals lie from the first's, and where the signals' states do
//! ([`two_places`], [`four_places`]). Of the registers of vectors, each kernel names four spare ones: the first
//! takes the inputs, the second what is of no more use at once, the third the inputs of the second of two
//! steps, and the fourth the outputs of the first, where they have to be kept. ymm15 is the bias of
//! [`super::super::Small`] for AVX2.

/// The samples of two signals or of four, in vectors of 256 bits, with the instructions that put a half into a vector
/// and take one out: AVX2's, or those that also know the registers beyond the sixteenth.
#[rustfmt::skip] // An instruction a line.
macro_rules! samples_256 {
    (
        $insert:literal $extract:literal two load,
        $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        concat!(
            "vmovsd xmm", $t, ", [rsi + 8*(", $at, ")]\n",
            "vmovhpd xmm", $t, ", xmm", $t, ", [rsi + r8 + 8*(", $at, ")]\n",
            $insert, " ymm", $x, ", ymm", $t, ", xmm", $y, ", 1\n"
        )
    };
    (
        $insert:literal $extract:literal two zero,
        $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        concat!(
            "vxorpd xmm", $t, ", xmm", $t, ", xmm", $t, "\n",
            $insert, " ymm", $x, ", ymm", $t, ", xmm", $y, ", 1\n"
        )
    };
    ($insert:literal $extract:literal two low, $y:expr, $at:expr, $spare:tt) => {
        concat!(
            "vmovsd [r11 + 8*(", $at, ")], xmm", $y, "\n",
            "vmovhpd [r11 + r9 + 8*(", $at, ")], xmm", $y, "\n"
        )
    };
    (
        $insert:literal $extract:literal two high,
        $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        concat!(
            $extract, " xmm", $u, ", ymm", $y, ", 1\n",
            "vmovsd [r11 + 8*(", $at, ")], xmm", $u, "\n",
            "vmovhpd [r11 + r9 + 8*(", $at, ")], xmm", $u, "\n"
        )
    };
    (
        $insert:literal $extract:literal four load,
        $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        concat!(
            "vmovsd xmm", $t, ", [rsi + 8*(", $at, ")]\n",
            "vmovhpd xmm", $t, ", xmm", $t, ", [rsi + r8 + 8*(", $at, ")]\n",
            "vmovsd xmm", $u, ", [rsi + r9 + 8*(", $at, ")]\n",
            "vmovhpd xmm", $u, ", xmm", $u, ", [rsi + r10 + 8*(", $at, ")]\n",
            $insert, " ymm", $x, ", ymm", $t, ", xmm", $u, ", 1\n"
        )
    };
    ($insert:literal $extract:literal four zero, $x:expr, $y:expr, $at:expr, $spare:tt) => {
        concat!("vxorpd xmm", $x, ", xmm", $x, ", xmm", $x, "\n")
    };
    // Two steps at once: each signal's two samples come together, and shuffles within the halves of a vector, for which
    // more ports serve than for others, turn them round.
    (
        $insert:literal $extract:literal four first,
        $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        concat!(
            "vmovupd xmm", $t, ", [rsi + 8*(", $at, ")]\n",
            $insert, " ymm", $t, ", ymm", $t, ", [rsi + r9 + 8*(", $at, ")], 1\n",
            "vmovupd xmm", $u, ", [rsi + r8 + 8*(", $at, ")]\n",
            $insert, " ymm", $u, ", ymm", $u, ", [rsi + r10 + 8*(", $at, ")], 1\n",
            "vshufps ymm", $h, ", ymm", $t, ", ymm", $u, ", 0xEE\n",
            "vshufps ymm", $x, ", ymm", $t, ", ymm", $u, ", 0x44\n"
        )
    };
    (
        $insert:literal $extract:literal four second,
        $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        concat!("vmovapd ymm", $x, ", ymm", $h, "\n")
    };
    (
        $insert:literal $extract:literal four all,
        $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        concat!(
            $extract, " xmm", $u, ", ymm", $y, ", 1\n",
            "vmovsd [r11 + 8*(", $at, ")], xmm", $y, "\n",
            "vmovhpd [r11 + rax + 8*(", $at, ")], xmm", $y, "\n",
            "vmovsd [r11 + rbx + 8*(", $at, ")], xmm", $u, "\n",
            "vmovhpd [r11 + rbp + 8*(", $at, ")], xmm", $u, "\n"
        )
    };
    (
        $insert:literal $extract:literal four pair,
        $before:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        concat!(
            "vshufps ymm", $t, ", ymm", $before, ", ymm", $y, ", 0x44\n",
            "vshufps ymm", $u, ", ymm", $before, ", ymm", $y, ", 0xEE\n",
            "vmovupd [r11 + 8*(", $at, ") - 8], xmm", $t, "\n",
            $extract, " [r11 + rbx + 8*(", $at, ") - 8], ymm", $t, ", 1\n",
            "vmovupd [r11 + rax + 8*(", $at, ") - 8], xmm", $u, "\n",
            $extract, " [r11 + rbp + 8*(", $at, ") - 8], ymm", $u, ", 1\n"
        )
    };
}

/// Where the samples of four signals and their states lie: rbx and rbp are the caller's. The states take the registers of the
/// outputs while the sections begin, and those of the inputs while they end.
macro_rules! four_places {
    (enter) => {
        "mov [rdi + 88], rbx
         mov [rdi + 96], rbp
         mov r8, [rdi + 40]
         mov r9, [rdi + 48]
         mov r10, [rdi + 56]
         mov r11, [rdi + 352]
         mov rax, [rdi + 360]
         mov rbx, [rdi + 368]
         mov rbp, [rdi + 376]\n"
    };
    (begun) => {
        "mov r11, [rdi + 8]
         mov rax, [rdi + 64]
         mov rbx, [rdi + 72]
         mov rbp, [rdi + 80]\n"
    };
    (ending) => {
        "mov rsi, [rdi + 352]
         mov r8, [rdi + 360]
         mov r9, [rdi + 368]
         mov r10, [rdi + 376]\n"
    };
    (leave) => {
        "mov rbx, [rdi + 88]\nmov rbp, [rdi + 96]\n"
    };
}

/// Where the samples of two signals and their states lie, which have registers of their own.
macro_rules! two_places {
    (enter) => {
        "mov r8, [rdi + 40]
         mov r9, [rdi + 64]
         mov r10, [rdi + 352]
         mov rax, [rdi + 360]\n"
    };
    (begun) => {
        "mov r11, [rdi + 8]\n"
    };
}

/// The states of two signals or of four between the places where they lie, a signal's two numbers side by side, and the
/// registers, where the first numbers of all signals lie in `$a` and the second ones in `$b`: `begin` takes those that
/// lie `$from` bytes from the first, the second ones first, as the first ones may go where they were read, and leaves
/// them in two rows at `$to` too; and `end` brings the next ones back ([`next_states`]). The instructions that put
/// a half into a vector and take one out are named as in [`samples_256`].
#[rustfmt::skip] // An instruction a line.
macro_rules! beside_states {
    // Two signals, in the low half of a vector or by itself.
    (two begin, $a:literal $b:literal, $from:expr, $to:expr, [$t:literal $($spare:literal)+]) => {
        concat!(
            "vmovupd xmm", $t, ", [r10 + ", $from, "]\n",
            "vunpckhpd xmm", $b, ", xmm", $t, ", [rax + ", $from, "]\n",
            "vunpcklpd xmm", $a, ", xmm", $t, ", [rax + ", $from, "]\n",
            "vmovupd [", $to, "], xmm", $a, "\n",
            "vmovupd [", $to, " + 16], xmm", $b, "\n"
        )
    };
    (two end, $a:literal $b:literal, $to:tt, [$t:literal $($spare:literal)+]) => {
        concat!(
            "vunpcklpd xmm", $t, ", xmm", $a, ", xmm", $b, "\n",
            next_states!("r10", $t, $to),
            "vunpckhpd xmm", $t, ", xmm", $a, ", xmm", $b, "\n",
            next_states!("rax", $t, $to),
        )
    };
    // The same in another part `$part` of a vector `$v`.
    (
        two begin $insert:literal $v:literal $part:expr, $a:literal $b:literal, $from:expr, $to:expr,
        [$t:literal $u:literal $($spare:literal)+]
    ) => {
        concat!(
            beside_states!(two begin, $t $u, $from, $to, [$t $u]),
            $insert, " ", $v, $a, ", ", $v, $a, ", xmm", $t, ", ", $part, "\n",
            $insert, " ", $v, $b, ", ", $v, $b, ", xmm", $u, ", ", $part, "\n"
        )
    };
    (
        two end $extract:literal $v:literal $part:expr, $a:literal $b:literal, $to:tt, [$t:literal $($spare:literal)+]
    ) => {
        concat!(
            "vunpcklpd ", $v, $t, ", ", $v, $a, ", ", $v, $b, "\n",
            $extract, " xmm", $t, ", ", $v, $t, ", ", $part, "\n",
            next_states!("r10", $t, $to),
            "vunpckhpd ", $v, $t, ", ", $v, $a, ", ", $v, $b, "\n",
            $extract, " xmm", $t, ", ", $v, $t, ", ", $part, "\n",
            next_states!("rax", $t, $to),
        )
    };
    // Four signals.
    (
        four begin $insert:literal, $a:literal $b:literal, $from:expr, $to:expr,
        [$t:literal $u:literal $($spare:literal)+]
    ) => {
        concat!(
            "vmovupd xmm", $t, ", [r11 + ", $from, "]\n",
            "vmovupd xmm", $u, ", [rax + ", $from, "]\n",
            $insert, " ymm", $t, ", ymm", $t, ", [rbx + ", $from, "], 1\n",
            $insert, " ymm", $u, ", ymm", $u, ", [rbp + ", $from, "], 1\n",
            "vunpckhpd ymm", $b, ", ymm", $t, ", ymm", $u, "\n",
            "vunpcklpd ymm", $a, ", ymm", $t, ", ymm", $u, "\n",
            "vmovupd [", $to, "], ymm", $a, "\n",
            "vmovupd [", $to, " + 32], ymm", $b, "\n"
        )
    };
    (
        four end $extract:literal, $a:literal $b:literal, $to:tt, [$t:literal $u:literal $($spare:literal)+]
    ) => {
        concat!(
            "vunpcklpd ymm", $t, ", ymm", $a, ", ymm", $b, "\n",
            "vmovapd xmm", $u, ", xmm", $t, "\n",
            next_states!("rsi", $u, $to),
            $extract, " xmm", $u, ", ymm", $t, ", 1\n",
            next_states!("r9", $u, $to),
            "vunpckhpd ymm", $t, ", ymm", $a, ", ymm", $b, "\n",
            "vmovapd xmm", $u, ", xmm", $t, "\n",
            next_states!("r8", $u, $to),
            $extract, " xmm", $u, ", ymm", $t, ", 1\n",
            next_states!("r10", $u, $to),
        )
    };
    // The same in the high half of a vector of 512 bits.
    (four end high, $a:literal $b:literal, $to:tt, [$t:literal $u:literal $($spare:literal)+]) => {
        concat!(
            "vunpcklpd zmm", $t, ", zmm", $a, ", zmm", $b, "\n",
            "vextractf64x2 xmm", $u, ", zmm", $t, ", 2\n",
            next_states!("rsi", $u, $to),
            "vextractf64x2 xmm", $u, ", zmm", $t, ", 3\n",
            next_states!("r9", $u, $to),
            "vunpckhpd zmm", $t, ", zmm", $a, ", zmm", $b, "\n",
            "vextractf64x2 xmm", $u, ", zmm", $t, ", 2\n",
            next_states!("r8", $u, $to),
            "vextractf64x2 xmm", $u, ", zmm", $t, ", 3\n",
            next_states!("r10", $u, $to),
        )
    };
}

/// A signal's two next states of section `$k` from `$r`, the rest of which is 0, to their place from `$places` on: in direct
/// form I, whose states they are not all, its last outputs, which are also the last inputs of the section after it,
/// if there is one; and in the other structures all that a section has, with zeros after them.
#[rustfmt::skip] // An instruction a line.
macro_rules! next_states {
    ($places:literal, $r:literal, (outputs $k:expr; [])) => {
        concat!("vmovupd [", $places, " + 32*(", $k, ") + 16], xmm", $r, "\n")
    };
    ($places:literal, $r:literal, (outputs $k:expr; [$($after:tt)+])) => {
        concat!(
            "vmovupd [", $places, " + 32*(", $k, ") + 16], xmm", $r, "\n",
            "vmovupd [", $places, " + 32*(", $k, ") + 32], xmm", $r, "\n"
        )
    };
    ($places:literal, $r:literal, (both $k:expr; $after:tt)) => {
        concat!("vmovupd [", $places, " + 32*(", $k, ")], ymm", $r, "\n")
    };
}

/// Two signals, and two sections of each, in a vector of 256 bits.
macro_rules! halves_256 {
    (each_section, $macro:ident $spare:tt $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(halves_256 $spare $steps; $vectors low [high] $vectors "0"; $($marks)+)
    };
    (enter) => { two_places!(enter) };
    (begun) => { two_places!(begun) };
    (ending) => { "" };
    (leave) => { "" };
    (begin, low, $($rest:tt)+) => { beside_states!(two begin, $($rest)+) };
    (begin, high, $($rest:tt)+) => { beside_states!(two begin "vinsertf128" "ymm" "1", $($rest)+) };
    (end, low, $($rest:tt)+) => { beside_states!(two end, $($rest)+) };
    (end, high, $($rest:tt)+) => { beside_states!(two end "vextractf128" "ymm" "1", $($rest)+) };
    (load, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" two load, $($rest)+) };
    (zero, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" two zero, $($rest)+) };
    (low, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" two low, $($rest)+) };
    (high, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" two high, $($rest)+) };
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
    (each_section, $macro:ident $spare:tt $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(whole_256 $spare $steps; $vectors all [] $vectors "0"; $($marks)+)
    };
    (enter) => { four_places!(enter) };
    (begun) => { four_places!(begun) };
    (ending) => { four_places!(ending) };
    (leave) => { four_places!(leave) };
    (begin, all, $($rest:tt)+) => { beside_states!(four begin "vinsertf128", $($rest)+) };
    (end, all, $($rest:tt)+) => { beside_states!(four end "vextractf128", $($rest)+) };
    (load, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" four load, $($rest)+) };
    (zero, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" four zero, $($rest)+) };
    (first, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" four first, $($rest)+) };
    (second, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" four second, $($rest)+) };
    (all, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" four all, $($rest)+) };
    (pair, $($rest:tt)+) => { samples_256!("vinsertf128" "vextractf128" four pair, $($rest)+) };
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
/// a place for each signal, in the steps in which all sections run; and `lone` is the register 14 where
/// none has room for the bias, which is added from the call then.
macro_rules! told_256 {
    ($c:ident v) => { "ymm" };
    ($c:ident row) => { "32" };
    ($c:ident constants) => { "vmovapd ymm15, [rdi + 128]\n" };
    ($c:ident merged) => { "vmovdqa [rdi + 320], ymm14\n" };
    ($c:ident $word:ident, 0 $($rest:tt)*) => { told_256!($c $word, (r "14") $($rest)*) };
    ($c:ident $word:ident, 1 $($rest:tt)*) => { told_256!($c $word, (r "11") $($rest)*) };
    ($c:ident $word:ident, 2 $($rest:tt)*) => { told_256!($c $word, (r "10") $($rest)*) };
    ($c:ident $word:ident, all $($rest:tt)*) => { told_256!($c $word, (r "14") $($rest)*) };
    ($c:ident two, lone, $a:expr, $b:expr) => {
        concat!(
            "vshufps ymm13, ymm", $a, ", ymm", $b, ", 0xDD\n",
            "vpaddd ymm13, ymm13, [rdi + 128]\n",
            "vpor ymm14, ymm14, ymm13\n"
        )
    };
    ($c:ident $word:ident, lone $($rest:tt)*) => { told_256!($c $word, (r "14") $($rest)*) };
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
    ($c:ident tell, (r $t:literal), $part:ident, $of:ident, $states:tt, $to:expr, $spare:tt) => {
        $c!(bring, $part, $t, $to)
    };
    ($c:ident tell, (m $t:literal), $part:ident, $of:ident, $states:tt, $to:expr, $spare:tt) => {
        concat!("vmovdqa ymm13, [rdi + 192 + 32*", $t, "]\n", $c!(bring, $part, "13", $to))
    };
}

/// As [`halves_256`], with the 32 registers of AVX-512.
macro_rules! halves_vl {
    (each_section, $macro:ident $spare:tt $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(halves_vl $spare $steps; $vectors low [high] $vectors "0"; $($marks)+)
    };
    (v) => { "ymm" };
    (row) => { "32" };
    (enter) => { two_places!(enter) };
    (begun) => { two_places!(begun) };
    (ending) => { "" };
    (leave) => { "" };
    (begin, low, $($rest:tt)+) => { beside_states!(two begin, $($rest)+) };
    (begin, high, $($rest:tt)+) => { beside_states!(two begin "vinsertf64x2" "ymm" "1", $($rest)+) };
    (end, low, $($rest:tt)+) => { beside_states!(two end, $($rest)+) };
    (end, high, $($rest:tt)+) => { beside_states!(two end "vextractf64x2" "ymm" "1", $($rest)+) };
    (load, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" two load, $($rest)+) };
    (zero, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" two zero, $($rest)+) };
    (low, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" two low, $($rest)+) };
    (high, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" two high, $($rest)+) };
    (take, low, $r:literal, $from:expr) => { concat!("vmovupd xmm", $r, ", [", $from, "]\n") };
    (take, high, $r:literal, $from:expr) => {
        concat!("vinsertf64x2 ymm", $r, ", ymm", $r, ", [", $from, "], 1\n")
    };
    (bring, low, $r:literal, $to:expr) => { concat!("vmovupd [", $to, "], xmm", $r, "\n") };
    (bring, high, $r:literal, $to:expr) => { concat!("vextractf64x2 [", $to, "], ymm", $r, ", 1\n") };
    (row_of) => { "16" };
    ($($rest:tt)*) => { least!(halves_vl $($rest)*) };
}

/// As [`whole_256`], with the 32 registers of AVX-512.
macro_rules! whole_vl {
    (each_section, $macro:ident $spare:tt $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(whole_vl $spare $steps; $vectors all [] $vectors "0"; $($marks)+)
    };
    (v) => { "ymm" };
    (row) => { "32" };
    (enter) => { four_places!(enter) };
    (begun) => { four_places!(begun) };
    (ending) => { four_places!(ending) };
    (leave) => { four_places!(leave) };
    (begin, all, $($rest:tt)+) => { beside_states!(four begin "vinsertf64x2", $($rest)+) };
    (end, all, $($rest:tt)+) => { beside_states!(four end "vextractf64x2", $($rest)+) };
    (load, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" four load, $($rest)+) };
    (zero, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" four zero, $($rest)+) };
    (first, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" four first, $($rest)+) };
    (second, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" four second, $($rest)+) };
    (all, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" four all, $($rest)+) };
    (pair, $($rest:tt)+) => { samples_256!("vinsertf64x2" "vextractf64x2" four pair, $($rest)+) };
    (take, all, $r:literal, $from:expr) => { concat!("vmovupd ymm", $r, ", [", $from, "]\n") };
    (bring, all, $r:literal, $to:expr) => { concat!("vmovupd [", $to, "], ymm", $r, "\n") };
    (row_of) => { "32" };
    ($($rest:tt)*) => { least!(whole_vl $($rest)*) };
}

/// As [`halves_vl`] and [`whole_vl`], with what tells of small numbers by [`told_vl`].
macro_rules! halves_bits {
    (each_section, $macro:ident $spare:tt $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(halves_bits $spare $steps; $vectors low [high] $vectors "0"; $($marks)+)
    };
    (from, $($rest:tt)+) => { halves_256!(from, $($rest)+) };
    ($($rest:tt)+) => { bits_or!(halves_bits halves_vl $($rest)+) };
}
macro_rules! whole_bits {
    (each_section, $macro:ident $spare:tt $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(whole_bits $spare $steps; $vectors all [] $vectors "0"; $($marks)+)
    };
    (from, $($rest:tt)+) => { whole_256!(from, $($rest)+) };
    ($($rest:tt)+) => { bits_or!(whole_bits whole_vl $($rest)+) };
}

/// What tells of small numbers by [`told_vl`], and all else as `$other` has it.
macro_rules! bits_or {
    ($c:ident $other:ident constants) => { told_vl!($c constants) };
    ($c:ident $other:ident two, $($rest:tt)+) => { told_vl!($c two, $($rest)+) };
    ($c:ident $other:ident odd, $($rest:tt)+) => { told_vl!($c odd, $($rest)+) };
    ($c:ident $other:ident half_two, $($rest:tt)+) => { told_vl!($c two, $($rest)+) };
    ($c:ident $other:ident half_odd, $($rest:tt)+) => { told_vl!($c odd, $($rest)+) };
    ($c:ident $other:ident clear, $($rest:tt)+) => { "" };
    ($c:ident $other:ident forget, $($rest:tt)+) => { told_vl!($c forget, $($rest)+) };
    ($c:ident $other:ident tell, $($rest:tt)+) => { told_vl!($c tell, $($rest)+) };
    ($c:ident $other:ident $($rest:tt)+) => { $other!($($rest)+) };
}

/// What tells of small numbers as [`told_256`] does, with the 32 registers of AVX-512: a shuffle, a sum of integers and an OR,
/// for which Intel's processors have a unit that the products leave free, while vrangepd takes one of the two that
/// they need. Place 0 gathers in register 16, place 1 in 18 and so on; 17 is of no more use at once, and 19 is the bias.
macro_rules! told_vl {
    ($c:ident constants) => { "vmovdqu64 ymm19, [rdi + 128]\n" };
    ($c:ident $word:ident, 0 $($rest:tt)*) => { told_vl!(@ $c $word "16" $($rest)*) };
    ($c:ident $word:ident, 1 $($rest:tt)*) => { told_vl!(@ $c $word "18" $($rest)*) };
    ($c:ident $word:ident, 2 $($rest:tt)*) => { told_vl!(@ $c $word "20" $($rest)*) };
    ($c:ident $word:ident, 3 $($rest:tt)*) => { told_vl!(@ $c $word "22" $($rest)*) };
    (@ $c:ident two $t:literal, $a:expr, $b:expr) => {
        concat!(
            "vshufps ymm17, ymm", $a, ", ymm", $b, ", 0xDD\n",
            "vpaddd ymm17, ymm17, ymm19\n",
            "vporq ymm", $t, ", ymm", $t, ", ymm17\n"
        )
    };
    (@ $c:ident odd $t:literal, $a:expr) => { told_vl!(@ $c two $t, $a, $a) };
    // What told of a section's part before it began, by a mask of what stays.
    (@ $c:ident forget $t:literal, $part:ident, $of:ident) => {
        concat!(
            "mov ecx, 0xFF - ", $c!(from, $part, $of), "\nkmovb k1, ecx\n",
            "vmovdqa32 ymm", $t, "{{k1}}{{z}}, ymm", $t, "\n"
        )
    };
    (@ $c:ident tell $t:literal, $part:ident, $of:ident, $states:tt, $to:expr, $spare:tt) => {
        $c!(bring, $part, $t, $to)
    };
}

/// Two signals, and four sections of each, in a vector of 512 bits.
macro_rules! quarters_512 {
    (each_section, $macro:ident $spare:tt $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(
            quarters_512 $spare $steps; $vectors first_quarter [second_quarter third_quarter fourth_quarter] $vectors "0";
            $($marks)+
        )
    };
    (v) => { "zmm" };
    (row) => { "64" };
    (enter) => { concat!("mov eax, 0xAA\nkmovb k2, eax\n", two_places!(enter)) };
    (begun) => { two_places!(begun) };
    (ending) => { "" };
    (leave) => { "" };
    (begin, first_quarter, $($rest:tt)+) => { beside_states!(two begin, $($rest)+) };
    (begin, $quarter:ident, $($rest:tt)+) => {
        beside_states!(two begin "vinsertf64x2" "zmm" quarter!($quarter), $($rest)+)
    };
    (end, first_quarter, $($rest:tt)+) => { beside_states!(two end, $($rest)+) };
    (end, $quarter:ident, $($rest:tt)+) => {
        beside_states!(two end "vextractf64x2" "zmm" quarter!($quarter), $($rest)+)
    };
    // The two inputs in every quarter, of which the last goes before the outputs' first three.
    (load, $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!(
            "vbroadcastsd zmm", $t, ", [rsi + 8*(", $at, ")]\n",
            "vbroadcastsd zmm", $t, "{{k2}}, [rsi + r8 + 8*(", $at, ")]\n",
            "valignq zmm", $x, ", zmm", $y, ", zmm", $t, ", 6\n"
        )
    };
    (zero, $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!(
            "vpxord xmm", $t, ", xmm", $t, ", xmm", $t, "\n",
            "valignq zmm", $x, ", zmm", $y, ", zmm", $t, ", 6\n"
        )
    };
    (third, $y:expr, $at:expr, $spare:tt) => { quarters_512!(@ "2", $y, $at, $spare) };
    (fourth, $y:expr, $at:expr, $spare:tt) => { quarters_512!(@ "3", $y, $at, $spare) };
    (@ $quarter:literal, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!(
            "vextractf64x2 xmm", $u, ", zmm", $y, ", ", $quarter, "\n",
            "vmovsd [r11 + 8*(", $at, ")], xmm", $u, "\n",
            "vmovhpd [r11 + r9 + 8*(", $at, ")], xmm", $u, "\n"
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
    ($($rest:tt)*) => { least!(quarters_512 $($rest)*) };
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
    (each_section, $macro:ident $spare:tt $steps:expr; $vectors:tt; $($marks:tt)+) => {
        $macro!(halves_512 $spare $steps; $vectors low [high] $vectors "0"; $($marks)+)
    };
    (v) => { "zmm" };
    (row) => { "64" };
    (enter) => { four_places!(enter) };
    (begun) => { four_places!(begun) };
    (ending) => { four_places!(ending) };
    (leave) => { four_places!(leave) };
    (begin, low, $($rest:tt)+) => { beside_states!(four begin "vinsertf64x2", $($rest)+) };
    (begin, high, $a:literal $b:literal, $from:expr, $to:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!(
            beside_states!(four begin "vinsertf64x2", $t $h, $from, $to, [$t $u $h $p]),
            "vinsertf64x4 zmm", $a, ", zmm", $a, ", ymm", $t, ", 1\n",
            "vinsertf64x4 zmm", $b, ", zmm", $b, ", ymm", $h, ", 1\n"
        )
    };
    (end, low, $($rest:tt)+) => { beside_states!(four end "vextractf64x2", $($rest)+) };
    (end, high, $($rest:tt)+) => { beside_states!(four end high, $($rest)+) };
    // The first half's inputs as those of a vector of 256 bits, and the last vector's outputs above them.
    (load, $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!(
            whole_vl!(load, $t, $y, $at, [$t $u $h $p]),
            "vinsertf64x4 zmm", $x, ", zmm", $t, ", ymm", $y, ", 1\n"
        )
    };
    (zero, $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!(
            "vpxord xmm", $t, ", xmm", $t, ", xmm", $t, "\n",
            "vinsertf64x4 zmm", $x, ", zmm", $t, ", ymm", $y, ", 1\n"
        )
    };
    (first, $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!(
            whole_vl!(first, $t, $y, $at, [$t $u $h $p]),
            "vinsertf64x4 zmm", $x, ", zmm", $t, ", ymm", $y, ", 1\n"
        )
    };
    (second, $x:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!("vinsertf64x4 zmm", $x, ", zmm", $h, ", ymm", $y, ", 1\n")
    };
    (high, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!(
            "vextractf64x4 ymm", $t, ", zmm", $y, ", 1\n",
            whole_vl!(all, $t, $at, [$t $u $h $p])
        )
    };
    (pair, $before:expr, $y:expr, $at:expr, [$t:literal $u:literal $h:literal $p:literal]) => {
        concat!(
            "vunpcklpd zmm", $t, ", zmm", $before, ", zmm", $y, "\n",
            "vunpckhpd zmm", $u, ", zmm", $before, ", zmm", $y, "\n",
            "vextractf64x2 [r11 + 8*(", $at, ") - 8], zmm", $t, ", 2\n",
            "vextractf64x2 [r11 + rbx + 8*(", $at, ") - 8], zmm", $t, ", 3\n",
            "vextractf64x2 [r11 + rax + 8*(", $at, ") - 8], zmm", $u, ", 2\n",
            "vextractf64x2 [r11 + rbp + 8*(", $at, ") - 8], zmm", $u, ", 3\n"
        )
    };
    (take, low, $r:literal, $from:expr) => { concat!("vmovupd ymm", $r, ", [", $from, "]\n") };
    (take, high, $r:literal, $from:expr) => {
        concat!("vinsertf64x4 zmm", $r, ", zmm", $r, ", [", $from, "], 1\n")
    };
    (bring, low, $r:literal, $to:expr) => { concat!("vmovupd [", $to, "], ymm", $r, "\n") };
    (bring, high, $r:literal, $to:expr) => { concat!("vextractf64x4 [", $to, "], zmm", $r, ", 1\n") };
    (row_of) => { "32" };
    ($($rest:tt)*) => { least!(halves_512 $($rest)*) };
}

/// What tells of small numbers where there are 32 registers: their least magnitudes, from +∞ on, which the call has in
/// the place of the bias, those of two registers in two of each place's own, 16 and 17 for place 0 and so on.
macro_rules! least {
    ($c:ident constants) => { "" };
    ($c:ident $word:ident, 0 $($rest:tt)*) => { least!(@ $c $word ("16" "17") $($rest)*) };
    ($c:ident $word:ident, 1 $($rest:tt)*) => { least!(@ $c $word ("18" "19") $($rest)*) };
    ($c:ident $word:ident, 2 $($rest:tt)*) => { least!(@ $c $word ("20" "21") $($rest)*) };
    ($c:ident $word:ident, 3 $($rest:tt)*) => { least!(@ $c $word ("22" "23") $($rest)*) };
    (@ $c:ident two ($t:literal $u:literal), $a:expr, $b:expr) => {
        concat!(least!(@ $c odd ($t $u), $a), least!(@ $c odd ($u $t), $b))
    };
    (@ $c:ident odd ($t:literal $u:literal), $a:expr) => {
        concat!("vrangepd ", $c!(v), $t, ", ", $c!(v), $t, ", ", $c!(v), $a, ", 10\n")
    };
    (@ $c:ident half_two ($t:literal $u:literal), $a:expr, $b:expr) => { least!(@ $c two ($t $u), $a, $b) };
    (@ $c:ident half_odd ($t:literal $u:literal), $a:expr) => { least!(@ $c odd ($t $u), $a) };
    // They need no beginning of their own, as each section's part of them begins with it.
    (@ $c:ident clear ($t:literal $u:literal)) => { "" };
    // A section's part of them from +∞ on again, as a state is taken.
    (@ $c:ident forget ($t:literal $u:literal), $part:ident, both) => {
        concat!($c!(take, $part, $t, "rdi + 128"), $c!(take, $part, $u, "rdi + 128"))
    };
    (@ $c:ident forget ($t:literal $u:literal), $part:ident, first) => { $c!(take, $part, $t, "rdi + 128") };
    (@ $c:ident forget ($t:literal $u:literal), $part:ident, second) => { $c!(take, $part, $u, "rdi + 128") };
    // In the end 0 times the section's own states goes to them, which makes them no numbers where a state is not finite.
    (
        @ $c:ident tell ($t:literal $u:literal), $part:ident, $of:ident, ($a:literal $b:literal), $to:expr,
        [$z:literal $($spare:literal)+]
    ) => {
        concat!(
            "vxorpd xmm", $z, ", xmm", $z, ", xmm", $z, "\n",
            least!(@ $c finite $of ($t $u) ($a $b) $z),
            $c!(bring, $part, $t, $to), $c!(bring, $part, $u, concat!($to, " + ", $c!(row_of)))
        )
    };
    (@ $c:ident finite both ($t:literal $u:literal) ($a:literal $b:literal) $z:literal) => {
        concat!(least!(@ $c finite $t $a $z), least!(@ $c finite $u $b $z))
    };
    (@ $c:ident finite first ($t:literal $u:literal) ($a:literal $b:literal) $z:literal) => {
        least!(@ $c finite $t $a $z)
    };
    (@ $c:ident finite second ($t:literal $u:literal) ($a:literal $b:literal) $z:literal) => {
        least!(@ $c finite $u $a $z)
    };
    (@ $c:ident finite $t:literal $a:literal $z:literal) => {
        concat!("vfmadd231pd ", $c!(v), $t, ", ", $c!(v), $a, ", ", $c!(v), $z, "\n")
    };
}

/// Coefficient `$k` of vector `$i` as an operand: the register that holds it, of the vector's list, or its place in
/// memory where the list ends before it.
macro_rules! held {
    ($c:ident $k:tt $i:tt $list:tt) => { held!(@ $c $k $i $k $list) };
    (@ $c:ident $k:tt $i:tt $left:tt []) => {
        concat!("[rdx + ", $k, "*", $c!(row), " + ", $i, "*7*", $c!(row), "]")
    };
    (@ $c:ident $k:tt $i:tt "0" [$r:literal $($rest:literal)*]) => { concat!($c!(v), $r) };
    (@ $c:ident $k:tt $i:tt "1" [$r:literal $($rest:literal)*]) => { held!(@ $c $k $i "0" [$($rest)*]) };
    (@ $c:ident $k:tt $i:tt "2" [$r:literal $($rest:literal)*]) => { held!(@ $c $k $i "1" [$($rest)*]) };
    (@ $c:ident $k:tt $i:tt "3" [$r:literal $($rest:literal)*]) => { held!(@ $c $k $i "2" [$($rest)*]) };
    (@ $c:ident $k:tt $i:tt "4" [$r:literal $($rest:literal)*]) => { held!(@ $c $k $i "3" [$($rest)*]) };
    (@ $c:ident $k:tt $i:tt "5" [$r:literal $($rest:literal)*]) => { held!(@ $c $k $i "4" [$($rest)*]) };
    (@ $c:ident $k:tt $i:tt "6" [$r:literal $($rest:literal)*]) => { held!(@ $c $k $i "5" [$($rest)*]) };
}

/// The coefficients that registers hold, vector by vector, into them.
macro_rules! hold {
    ($c:ident $i:expr; ) => { "" };
    ($c:ident $i:expr; [$($r:literal)*] $($vectors:tt)*) => {
        concat!(hold!(@ $c $i; "0"; $($r)*), hold!($c concat!($i, "+1"); $($vectors)*))
    };
    (@ $c:ident $i:expr; $k:expr; ) => { "" };
    (@ $c:ident $i:expr; $k:expr; $r:literal $($rest:literal)*) => {
        concat!(
            "vmovupd ", $c!(v), $r, ", [rdx + (", $k, ")*", $c!(row), " + (", $i, ")*7*", $c!(row), "]\n",
            hold!(@ $c $i; concat!($k, "+1"); $($rest)*)
        )
    };
}

/// An operation on the registers `$x` and `$y` and coefficient `$k` of vector `$i`.
macro_rules! op {
    ($c:ident, $operation:literal, $x:expr, $y:expr, $k:tt, $i:tt, $held:tt) => {
        concat!(
            $operation, " ", $c!(v), $x, ", ", $c!(v), $y, ", ", held!($c $k $i $held), "\n"
        )
    };
}

/// One step of a vector of direct form I: the outputs in the place of the inputs x₂.
macro_rules! direct {
    ($c:ident, $i:tt $held:tt, $x:expr, $x1:literal, $x2:literal, $y1:literal, $y2:literal) => {
        concat!(
            op!($c, "vmulpd", $x2, $x2, "2", $i, $held),
            op!($c, "vfmadd231pd", $x2, $x1, "1", $i, $held),
            op!($c, "vfmadd231pd", $x2, $x, "0", $i, $held),
            op!($c, "vfnmadd231pd", $x2, $y2, "4", $i, $held),
            op!($c, "vfnmadd231pd", $x2, $y1, "3", $i, $held),
        )
    };
}

/// One step of a vector of the transposed direct form II: the outputs in the place of s₁, the next s₁ in that of s₂,
/// and the next s₂ in `$free`.
macro_rules! transposed {
    ($c:ident, $i:tt $held:tt, $x:expr, $s1:literal, $s2:literal, $free:literal) => {
        concat!(
            op!($c, "vfmadd231pd", $s2, $x, "1", $i, $held),
            op!($c, "vfnmadd231pd", $s2, $s1, "3", $i, $held),
            op!($c, "vmulpd", $free, $x, "2", $i, $held),
            op!($c, "vfnmadd231pd", $free, $s1, "4", $i, $held),
            op!($c, "vfmadd231pd", $s1, $x, "0", $i, $held),
        )
    };
}

/// One step of a vector of state-variable sections: the outputs in `$y`, the states in their own places, and what the
/// second integrator lacks of the inputs in `$u`.
macro_rules! variable {
    ($c:ident, $i:tt $held:tt, $x:expr, $y:literal, $s1:literal, $s2:literal, $u:literal) => {
        concat!(
            "vsubpd ",
            $c!(v),
            $u,
            ", ",
            $c!(v),
            $x,
            ", ",
            $c!(v),
            $s2,
            "\n",
            op!($c, "vmulpd", $y, $s2, "2", $i, $held),
            op!($c, "vfmadd231pd", $s2, $s1, "4", $i, $held),
            op!($c, "vfmadd231pd", $s2, $u, "5", $i, $held),
            op!($c, "vfmadd231pd", $y, $s1, "1", $i, $held),
            op!($c, "vfnmadd231pd", $s1, $s1, "6", $i, $held),
            op!($c, "vfmadd231pd", $s1, $u, "3", $i, $held),
            op!($c, "vfmadd231pd", $y, $x, "0", $i, $held),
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

/// The outputs of the last section at a step: none, as it has not begun; those of this step; or, of two steps at once,
/// nothing at the first, but to keep them where the next step takes their register, and both at the second. They
/// are in the register of `$now` that the last section's vector has, and those of the step before in that of
/// `$before`.
macro_rules! outputs {
    ($c:ident $in:ident none $n:tt, $now:tt, $before:tt, $at:expr, $spare:tt) => { "" };
    (
        $c:ident first $out:ident $n:tt, ($($now:literal)+), kept, $at:expr,
        [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        concat!("vmovapd ", $c!(v), $p, ", ", $c!(v), nth!($n, $($now)+), "\n")
    };
    ($c:ident first $out:ident $n:tt, $now:tt, $before:tt, $at:expr, $spare:tt) => { "" };
    (
        $c:ident second $out:ident $n:tt, ($($now:literal)+), kept, $at:expr,
        [$t:literal $u:literal $h:literal $p:literal]
    ) => {
        $c!(pair, $p, nth!($n, $($now)+), $at, [$t $u $h $p])
    };
    ($c:ident second $out:ident $n:tt, ($($now:literal)+), ($($before:literal)+), $at:expr, $spare:tt) => {
        $c!(pair, nth!($n, $($before)+), nth!($n, $($now)+), $at, $spare)
    };
    ($c:ident $in:ident $out:ident $n:tt, ($($now:literal)+), $before:tt, $at:expr, $spare:tt) => {
        $c!($out, nth!($n, $($now)+), $at, $spare)
    };
}

// One step of all vectors: the kind, the inputs, the outputs and the vector of the last section, the spare registers,
// those that hold coefficients and what tells of small states, for each vector; the step's place; and the
// registers in their roles.

// In direct form I the registers are the outputs of the last steps of each vector, of which the next vector takes
// one as its input and the two after it as those before; and last the first vector's inputs of the last two
// steps. The list has them from the last to the first.
macro_rules! direct_1 {
    (($c:ident $in:ident $out:ident $n:tt $spare:tt [$h0:tt] [$t0:tt]), $at:expr; (
        $x2:literal $x1:literal $y4:literal $y3:literal $y2:literal $y1:literal
    )) => {
        concat!(
            $c!($in, $y4, $y4, $at, $spare),
            direct!($c, "0" $h0, $y4, $x1, $x2, $y1, $y2),
            $c!(odd, $t0, $x2),
            outputs!($c $in $out $n, ($x2), ($y1), $at, $spare),
        )
    };
}
macro_rules! direct_2 {
    (($c:ident $in:ident $out:ident $n:tt $spare:tt [$h0:tt $h1:tt] [$t0:tt]), $at:expr; (
        $x2:literal $x1:literal $b4:literal $b3:literal $b2:literal $b1:literal
        $a6:literal $a5:literal $a4:literal $a3:literal $a2:literal $a1:literal
    )) => {
        concat!(
            $c!($in, $b4, $b4, $at, $spare),
            direct!($c, "0" $h0, $b4, $x1, $x2, $a1, $a2),
            direct!($c, "1" $h1, $a4, $a5, $a6, $b1, $b2),
            $c!(two, $t0, $x2, $a6),
            outputs!($c $in $out $n, ($x2 $a6), ($a1 $b1), $at, $spare),
        )
    };
}
macro_rules! direct_3 {
    (($c:ident $in:ident $out:ident $n:tt $spare:tt [$h0:tt $h1:tt $h2:tt] [$t0:tt $t1:tt]), $at:expr; (
        $x2:literal $x1:literal $c2:literal $c1:literal $b4:literal $b3:literal $b2:literal $b1:literal
        $a4:literal $a3:literal $a2:literal $a1:literal
    )) => {
        concat!(
            direct!($c, "2" $h2, $b2, $b3, $b4, $c1, $c2),
            $c!($in, $c2, $c2, $at, $spare),
            direct!($c, "0" $h0, $c2, $x1, $x2, $a1, $a2),
            direct!($c, "1" $h1, $a2, $a3, $a4, $b1, $b2),
            $c!(two, $t0, $x2, $a4),
            last!($c $n 2, odd, $t1, $b4),
            outputs!($c $in $out $n, ($x2 $a4 $b4), ($a1 $b1 $c1), $at, $spare),
        )
    };
}
macro_rules! direct_4 {
    (($c:ident $in:ident $out:ident $n:tt $spare:tt [$h0:tt $h1:tt $h2:tt $h3:tt] [$t0:tt $t1:tt]), $at:expr; (
        $x2:literal $x1:literal $d2:literal $d1:literal $c4:literal $c3:literal $c2:literal $c1:literal
        $b4:literal $b3:literal $b2:literal $b1:literal $a4:literal $a3:literal $a2:literal $a1:literal
    )) => {
        concat!(
            direct!($c, "3" $h3, $c2, $c3, $c4, $d1, $d2),
            $c!($in, $d2, $d2, $at, $spare),
            direct!($c, "0" $h0, $d2, $x1, $x2, $a1, $a2),
            direct!($c, "1" $h1, $a2, $a3, $a4, $b1, $b2),
            direct!($c, "2" $h2, $b2, $b3, $b4, $c1, $c2),
            $c!(two, $t0, $x2, $a4),
            $c!(two, $t1, $b4, $c4),
            outputs!($c $in $out $n, ($x2 $a4 $b4 $c4), ($a1 $b1 $c1 $d1), $at, $spare),
        )
    };
}

// In the transposed direct form II they are for each vector s₁, s₂ and its last outputs, the oldest first, which
// the next vector takes as its inputs and in whose place its next s₂ comes. Lists of three have none that still
// holds the outputs of the step before.
macro_rules! transposed_1 {
    (
        ($c:ident $in:ident $out:ident $n:tt [$t:literal $u:literal $h:literal $p:literal] [$h0:tt] [$t0:tt]),
        $at:expr; ($a1:literal $a2:literal $ay:literal $a4:literal)
    ) => {
        concat!(
            $c!($in, $t, $ay, $at, [$t $u $h $p]),
            transposed!($c, "0" $h0, $t, $a1, $a2, $ay),
            $c!(two, $t0, $a2, $ay),
            outputs!($c $in $out $n, ($a1), ($a4), $at, [$t $u $h $p]),
        )
    };
}
macro_rules! transposed_2 {
    (
        ($c:ident $in:ident $out:ident $n:tt [$t:literal $u:literal $h:literal $p:literal]
            [$h0:tt $h1:tt] [$t0:tt $t1:tt]),
        $at:expr;
        ($a1:literal $a2:literal $ay:literal $a4:literal) ($b1:literal $b2:literal $by:literal $b4:literal)
    ) => {
        concat!(
            $c!($in, $t, $by, $at, [$t $u $h $p]),
            transposed!($c, "1" $h1, $ay, $b1, $b2, $by),
            transposed!($c, "0" $h0, $t, $a1, $a2, $ay),
            $c!(two, $t0, $a2, $ay),
            $c!(two, $t1, $b2, $by),
            outputs!($c $in $out $n, ($a1 $b1), ($a4 $b4), $at, [$t $u $h $p]),
        )
    };
}
macro_rules! transposed_3 {
    (
        ($c:ident $in:ident $out:ident $n:tt [$t:literal $u:literal $h:literal $p:literal]
            [$h0:tt $h1:tt $h2:tt] [$t0:tt $t1:tt $t2:tt]),
        $at:expr;
        ($a1:literal $a2:literal $ay:literal) ($b1:literal $b2:literal $by:literal)
        ($c1:literal $c2:literal $cy:literal)
    ) => {
        concat!(
            $c!($in, $t, $cy, $at, [$t $u $h $p]),
            transposed!($c, "2" $h2, $by, $c1, $c2, $cy),
            transposed!($c, "1" $h1, $ay, $b1, $b2, $by),
            transposed!($c, "0" $h0, $t, $a1, $a2, $ay),
            $c!(two, $t0, $a2, $ay),
            $c!(two, $t1, $b2, $by),
            $c!(two, $t2, $c2, $cy),
            outputs!($c $in $out $n, ($a1 $b1 $c1), kept, $at, [$t $u $h $p]),
        )
    };
}
macro_rules! transposed_4 {
    (
        ($c:ident $in:ident $out:ident $n:tt [$t:literal $u:literal $h:literal $p:literal]
            [$h0:tt $h1:tt $h2:tt $h3:tt] [$t0:tt $t1:tt $t2:tt $t3:tt]),
        $at:expr;
        ($a1:literal $a2:literal $ay:literal) ($b1:literal $b2:literal $by:literal)
        ($c1:literal $c2:literal $cy:literal) ($d1:literal $d2:literal $dy:literal)
    ) => {
        concat!(
            $c!($in, $t, $dy, $at, [$t $u $h $p]),
            transposed!($c, "3" $h3, $cy, $d1, $d2, $dy),
            transposed!($c, "2" $h2, $by, $c1, $c2, $cy),
            transposed!($c, "1" $h1, $ay, $b1, $b2, $by),
            transposed!($c, "0" $h0, $t, $a1, $a2, $ay),
            $c!(two, $t0, $a2, $ay),
            $c!(two, $t1, $b2, $by),
            $c!(two, $t2, $c2, $cy),
            last!($c $n 3, two, $t3, $d2, $dy),
            outputs!($c $in $out $n, ($a1 $b1 $c1 $d1), kept, $at, [$t $u $h $p]),
        )
    };
}

// In the state-variable structure they are each vector's last outputs, the oldest first, which the next vector has
// taken as its inputs when those of the step come in their place; the states stay in registers 0 up.
macro_rules! variable_1 {
    (
        ($c:ident $in:ident $out:ident $n:tt [$t:literal $u:literal $h:literal $p:literal] [$h0:tt] [$t0:tt]),
        $at:expr; ($ay:literal $a2:literal)
    ) => {
        concat!(
            $c!($in, $t, $ay, $at, [$t $u $h $p]),
            variable!($c, "0" $h0, $t, $ay, "0", "1", $u),
            $c!(two, $t0, "0", "1"),
            outputs!($c $in $out $n, ($ay), ($a2), $at, [$t $u $h $p]),
        )
    };
}
macro_rules! variable_2 {
    (
        ($c:ident $in:ident $out:ident $n:tt [$t:literal $u:literal $h:literal $p:literal]
            [$h0:tt $h1:tt] [$t0:tt $t1:tt]),
        $at:expr; ($ay:literal $a2:literal) ($by:literal $b2:literal)
    ) => {
        concat!(
            $c!($in, $t, $by, $at, [$t $u $h $p]),
            variable!($c, "1" $h1, $ay, $by, "2", "3", $u),
            variable!($c, "0" $h0, $t, $ay, "0", "1", $u),
            $c!(two, $t0, "0", "1"),
            $c!(two, $t1, "2", "3"),
            outputs!($c $in $out $n, ($ay $by), ($a2 $b2), $at, [$t $u $h $p]),
        )
    };
}
macro_rules! variable_3 {
    (
        ($c:ident $in:ident $out:ident $n:tt [$t:literal $u:literal $h:literal $p:literal]
            [$h0:tt $h1:tt $h2:tt] [$t0:tt $t1:tt $t2:tt]),
        $at:expr; ($ay:literal) ($by:literal) ($cy:literal)
    ) => {
        concat!(
            $c!($in, $t, $cy, $at, [$t $u $h $p]),
            variable!($c, "2" $h2, $by, $cy, "4", "5", $u),
            variable!($c, "1" $h1, $ay, $by, "2", "3", $u),
            variable!($c, "0" $h0, $t, $ay, "0", "1", $u),
            $c!(two, $t0, "0", "1"),
            $c!(two, $t1, "2", "3"),
            $c!(two, $t2, "4", "5"),
            outputs!($c $in $out $n, ($ay $by $cy), kept, $at, [$t $u $h $p]),
        )
    };
}
macro_rules! variable_4 {
    (
        ($c:ident $in:ident $out:ident $n:tt [$t:literal $u:literal $h:literal $p:literal]
            [$h0:tt $h1:tt $h2:tt $h3:tt] [$t0:tt $t1:tt $t2:tt $t3:tt]),
        $at:expr; ($ay:literal) ($by:literal) ($cy:literal) ($dy:literal)
    ) => {
        concat!(
            $c!($in, $t, $dy, $at, [$t $u $h $p]),
            variable!($c, "3" $h3, $cy, $dy, "6", "7", $u),
            variable!($c, "2" $h2, $by, $cy, "4", "5", $u),
            variable!($c, "1" $h1, $ay, $by, "2", "3", $u),
            variable!($c, "0" $h0, $t, $ay, "0", "1", $u),
            $c!(two, $t0, "0", "1"),
            $c!(two, $t1, "2", "3"),
            $c!(two, $t2, "4", "5"),
            last!($c $n 3, two, $t3, "6", "7"),
            outputs!($c $in $out $n, ($ay $by $cy $dy), kept, $at, [$t $u $h $p]),
        )
    };
}

/// A step for each of the marks after the lists, which tell how its samples come, one after another, each with the
/// registers one role on.
macro_rules! around {
    ($step:ident $c:ident ($($args:tt)*) $at:expr; [$($list:tt)+]; ) => { "" };
    (
        $step:ident $c:ident ($($args:tt)*) $at:expr; [$(($first:literal $($rest:literal)*))+];
        $in:ident $($marks:ident)*
    ) => {
        concat!(
            $step!(($c $in $($args)*), $at; $(($first $($rest)*))+),
            around!($step $c ($($args)*) concat!($at, "+1"); [$(($($rest)* $first))+]; $($marks)*),
        )
    };
}

/// As many steps as there are marks, whose samples come by themselves as `$in` tells, after each of which the registers
/// move back to their first roles by way of a spare one.
macro_rules! single {
    ($c:ident $step:ident $in:ident $u:literal ($($args:tt)*) $at:expr; [$($list:tt)+]; ) => { "" };
    (
        $c:ident $step:ident $in:ident $u:literal ($($args:tt)*) $at:expr; [$($list:tt)+];
        $mark:tt $($marks:tt)*
    ) => {
        concat!(
            $step!(($c $in $($args)*), $at; $($list)+),
            $(back!($c $u $list),)+
            single!($c $step $in $u ($($args)*) concat!($at, "+1"); [$($list)+]; $($marks)*),
        )
    };
}

/// The registers of a list back to their roles after a step.
macro_rules! back {
    ($c:ident $u:literal ($only:literal)) => { "" };
    ($c:ident $u:literal ($first:literal $($rest:literal)+)) => {
        concat!(
            "vmovapd ", $c!(v), $u, ", ", $c!(v), $first, "\n",
            back!(@ $c $u $first $($rest)+),
        )
    };
    (@ $c:ident $u:literal $to:literal $from:literal $($rest:literal)*) => {
        concat!(
            "vmovapd ", $c!(v), $to, ", ", $c!(v), $from, "\n",
            back!(@ $c $u $from $($rest)*),
        )
    };
    (@ $c:ident $u:literal $to:literal) => { concat!("vmovapd ", $c!(v), $to, ", ", $c!(v), $u, "\n") };
}

/// Each section in turn begins: its states into its part of the registers of the vector where it lies, between which
/// all vectors take as many steps as a section lags behind the one before it. The vectors are gone through once
/// for each part, for as many sections as there are marks.
macro_rules! begins {
    ($c:ident $spare:tt $steps:expr; $all:tt $part:ident $parts:tt $vectors:tt $k:expr; ) => { "" };
    ($c:ident $spare:tt $steps:expr; $all:tt $part:ident [$next:ident $($parts:ident)*] [] $k:expr; $($marks:tt)+) => {
        begins!($c $spare $steps; $all $next [$($parts)*] $all $k; $($marks)+)
    };
    (
        $c:ident $spare:tt $steps:expr; $all:tt $part:ident $parts:tt
        [($states:tt $told:tt $of:ident) $($vectors:tt)*] $k:expr;
        $mark:tt $($marks:tt)*
    ) => {
        concat!(
            take_section!($c $part $k; $states $spare),
            $c!(forget, $told, $part, $of),
            between!($steps; $($marks)*),
            begins!($c $spare $steps; $all $part $parts [$($vectors)*] concat!($k, "+1"); $($marks)*),
        )
    };
}

/// The states of section `$k` into its part of their registers: the two that a section has, or four in direct form I.
macro_rules! take_section {
    ($c:ident $part:ident $k:expr; [($a:literal $b:literal)] $spare:tt) => {
        $c!(
            begin, $part, $a $b, concat!("32*(", $k, ")"),
            concat!("rdi + 384 + 4*", $c!(row_of), "*(", $k, ")"), $spare
        )
    };
    ($c:ident $part:ident $k:expr; [$inputs:tt ($a:literal $b:literal)] $spare:tt) => {
        concat!(
            take_section!($c $part $k; [$inputs] $spare),
            $c!(
                begin, $part, $a $b, concat!("32*(", $k, ") + 16"),
                concat!("rdi + 384 + 4*", $c!(row_of), "*(", $k, ") + 2*", $c!(row_of)), $spare
            ),
        )
    };
}

/// Each section in turn ends: its next states from its part of the registers to their place, and what tells of it.
macro_rules! ends {
    ($c:ident $spare:tt $steps:expr; $all:tt $part:ident $parts:tt $vectors:tt $k:expr; ) => { "" };
    ($c:ident $spare:tt $steps:expr; $all:tt $part:ident [$next:ident $($parts:ident)*] [] $k:expr; $($marks:tt)+) => {
        ends!($c $spare $steps; $all $next [$($parts)*] $all $k; $($marks)+)
    };
    (
        $c:ident $spare:tt $steps:expr; $all:tt $part:ident $parts:tt
        [($states:tt $told:tt $of:ident) $($vectors:tt)*] $k:expr;
        $mark:tt $($marks:tt)*
    ) => {
        concat!(
            leave_section!($c $part $told $of $k; $states $spare [$($marks)*]),
            between!($steps; $($marks)*),
            ends!($c $spare $steps; $all $part $parts [$($vectors)*] concat!($k, "+1"); $($marks)*),
        )
    };
}

/// The next states of section `$k` to their place, before that of the section after it, if there is a mark for one, and
/// what tells of them to its own.
macro_rules! leave_section {
    ($c:ident $part:ident $told:tt $of:ident $k:expr; [($a:literal $b:literal)] $spare:tt $after:tt) => {
        leave_section!(@ $c $part $told $of $k; $a $b, (both $k; $after), $spare)
    };
    ($c:ident $part:ident $told:tt $of:ident $k:expr; [$inputs:tt ($a:literal $b:literal)] $spare:tt $after:tt) => {
        leave_section!(@ $c $part $told $of $k; $a $b, (outputs $k; $after), $spare)
    };
    (@ $c:ident $part:ident $told:tt $of:ident $k:expr; $a:literal $b:literal, $to:tt, $spare:tt) => {
        concat!(
            $c!(end, $part, $a $b, $to, $spare),
            $c!(tell, $told, $part, $of, ($a $b), concat!("rdi + 1408 + 2*", $c!(row_of), "*(", $k, ")"), $spare),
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
/// one before it, with as many marks, and in how many steps the registers go round, with how the samples of each
/// come; the places that tell of small states where all sections run, with what is kept of them there, and where
/// not all do; the spare registers, and for each vector those that hold coefficients; the registers that start at
/// 0 and their lists; for each vector the registers that take a section's states as it begins and hold them as it
/// ends, a pair, or in direct form I one of the last inputs and one of the last outputs, and what tells of it, of
/// both its states or of the first or the second of two vectors; and a mark for each section.
macro_rules! signals {
    (
        $name:ident: $c:ident $step:ident $out:ident $n:tt,
        lag: $lag:literal ($($lags:tt)+), period: $period:literal ($($marks:ident)+),
        told: [$($told:tt)+] $merged:expr, [$($ramp:tt)+],
        spare: [$t:literal $u:literal $h:literal $p:literal], held: [$($held:tt)+],
        zeros: $zeros:literal,
        lists: [$($list:tt)+],
        vectors: $vectors:tt,
        sections: ($($section:tt)+)
    ) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const super::several::Call) {
            naked_asm!(
                "mov rsi, [rdi]",
                "mov rdx, [rdi + 16]",
                $c!(enter),
                $c!(constants),
                hold!($c "0"; $($held)+),
                concat!(".irp r, ", $zeros),
                "vxorpd xmm\\r, xmm\\r, xmm\\r",
                ".endr",
                $($c!(clear, $told),)+
                $($c!(clear, $ramp),)+
                $c!(
                    each_section, begins [$t $u $h $p] concat!(
                        single!(
                            $c $step load $u (none $n [$t $u $h $p] [$($held)+] [$($ramp)+]) "0";
                            [$($list)+]; $($lags)+
                        ),
                        "add rsi, 8*", $lag, "\n"
                    );
                    $vectors; $($section)+
                ),
                $c!(begun),
                "mov rcx, [rdi + 24]",
                "test rcx, rcx",
                "jz 5f",
                "4:",
                single!($c $step load $u ($out $n [$t $u $h $p] [$($held)+] [$($told)+]) "0"; [$($list)+]; 1),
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
                around!(
                    $step $c ($out $n [$t $u $h $p] [$($held)+] [$($told)+]) "0"; [$($list)+]; $($marks)+
                ),
                concat!("add rsi, 8*", $period),
                concat!("add r11, 8*", $period),
                "dec rcx",
                "jnz 6b",
                "7:",
                $merged,
                $c!(ending),
                $c!(
                    each_section, ends [$t $u $h $p] concat!(
                        single!(
                            $c $step zero $u ($out $n [$t $u $h $p] [$($held)+] [$($ramp)+]) "0";
                            [$($list)+]; $($lags)+
                        ),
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
/// section, and a mark for each section. `r16` has AVX2's registers and `r32` those of AVX-512; and the samples come
/// by themselves for each step, `ones`, or for two steps at once, `pairs`.
macro_rules! direct_in_1 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        direct_in_1!(
            ones $c [0] "", [0], (0), ["12" "13" "13" "13"], [[]];
            $($kernels)+
        );
    };
    ($c:ident r16 pairs: $($kernels:tt)+) => {
        direct_in_1!(
            pairs $c [0] "", [0], (0), ["12" "13" "11" "11"], [["6" "7" "8" "9" "10"]];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        direct_in_1!(
            $way $c [0] "", [0], (0), ["12" "13" "14" "15"], [["27" "28" "29" "30" "31"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        direct_in_1!(@ $c "6" (load load load load load load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        direct_in_1!(@ $c "6" (first second first second first second) $($rest)+);
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c direct_1 $out $n, lag: "4" (1 1 1 1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5",
        lists: [("5" "4" "3" "2" "1" "0")],
        vectors: [
            ([("4" "5") ("0" "1")] $p0 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! direct_in_2 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        direct_in_2!(
            ones $c [0] "", [0], (0 0), ["12" "13" "13" "13"], [[] []];
            $($kernels)+
        );
    };
    ($c:ident r16 pairs: $($kernels:tt)+) => {
        direct_in_2!(
            pairs $c [lone] "", [lone], (lone lone), ["12" "13" "15" "15"], [[] []];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        direct_in_2!(
            $way $c [0] "", [0], (0 0), ["12" "13" "14" "15"],
            [["22" "23" "24" "25" "26"] ["27" "28" "29" "30" "31"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        direct_in_2!(@ $c "12" (load load load load load load load load load load load load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        direct_in_2!(
            @ $c "12" (
                first second first second first second first second first second first second
            )
            $($rest)+
        );
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt $p1:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c direct_2 $out $n, lag: "4" (1 1 1 1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("11" "10" "9" "8" "7" "6" "5" "4" "3" "2" "1" "0")],
        vectors: [
            ([("10" "11") ("0" "1")] $p0 first)
            ([("4" "5") ("6" "7")] $p1 second)
        ],
        sections: $section
    );)+ };
}
macro_rules! direct_in_3 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        direct_in_3!(
            ones $c [all all] $c!(merged), [a b], (a a b), ["12" "13" "13" "13"], [[] [] []];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        direct_in_3!(
            $way $c [0 1] "", [0 1], (0 0 1), ["12" "13" "14" "14"],
            [["20" "21" "22" "23" "24"] ["25" "26" "27" "28" "29"] ["30" "31" "15"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        direct_in_3!(@ $c "12" (load load load load load load load load load load load load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        direct_in_3!(
            @ $c "12" (
                first second first second first second first second first second first second
            )
            $($rest)+
        );
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt $p1:tt $p2:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c direct_3 $out $n, lag: "2" (1 1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("11" "10" "9" "8" "7" "6" "5" "4" "3" "2" "1" "0")],
        vectors: [
            ([("10" "11") ("0" "1")] $p0 first)
            ([("2" "3") ("4" "5")] $p1 second)
            ([("6" "7") ("8" "9")] $p2 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! direct_in_4 {
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        direct_in_4!(
            $way $c [0 1] "", [0 1], (0 0 1 1), ["20" "21" "22" "22"],
            [["23" "24" "25"] ["26" "27"] ["28" "29"] ["30" "31"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        direct_in_4!(
            @ $c "16" (
                load load load load load load load load load load load load load load load load
            )
            $($rest)+
        );
    };
    (pairs $c:ident $($rest:tt)+) => {
        direct_in_4!(
            @ $c "16" (
                first second first second first second first second first second first second first second first
                second
            )
            $($rest)+
        );
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt $p1:tt $p2:tt $p3:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c direct_4 $out $n, lag: "2" (1 1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15",
        lists: [("15" "14" "13" "12" "11" "10" "9" "8" "7" "6" "5" "4" "3" "2" "1" "0")],
        vectors: [
            ([("14" "15") ("0" "1")] $p0 first)
            ([("2" "3") ("4" "5")] $p1 second)
            ([("6" "7") ("8" "9")] $p2 first)
            ([("10" "11") ("12" "13")] $p3 second)
        ],
        sections: $section
    );)+ };
}

/// The kernels of the transposed direct form II in one to four vectors.
macro_rules! transposed_in_1 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        transposed_in_1!(
            ones $c [0] "", [0], (0), ["12" "13" "13" "13"], [[]];
            $($kernels)+
        );
    };
    ($c:ident r16 pairs: $($kernels:tt)+) => {
        transposed_in_1!(
            pairs $c [0] "", [0], (0), ["12" "13" "11" "11"], [["4" "5" "6" "7" "8"]];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        transposed_in_1!(
            $way $c [0] "", [0], (0), ["12" "13" "14" "15"], [["27" "28" "29" "30" "31"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        transposed_in_1!(@ $c "4" (load load load load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        transposed_in_1!(@ $c "4" (first second first second) $($rest)+);
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c transposed_1 $out $n, lag: "2" (1 1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3",
        lists: [("0" "1" "2" "3")],
        vectors: [
            ([("0" "1")] $p0 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! transposed_in_2 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        transposed_in_2!(
            ones $c [0 1] "", [0 1], (0 1), ["12" "13" "13" "13"], [[] []];
            $($kernels)+
        );
    };
    ($c:ident r16 pairs: $($kernels:tt)+) => {
        transposed_in_2!(
            pairs $c [0 1] "", [0 1], (0 1), ["12" "13" "10" "10"], [["8" "9"] []];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        transposed_in_2!(
            $way $c [0 1] "", [0 1], (0 1), ["12" "13" "14" "15"],
            [["22" "23" "24" "25" "26"] ["27" "28" "29" "30" "31"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        transposed_in_2!(@ $c "4" (load load load load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        transposed_in_2!(@ $c "4" (first second first second) $($rest)+);
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt $p1:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c transposed_2 $out $n, lag: "2" (1 1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5, 6, 7",
        lists: [("0" "1" "2" "3") ("4" "5" "6" "7")],
        vectors: [
            ([("0" "1")] $p0 both)
            ([("4" "5")] $p1 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! transposed_in_3 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        transposed_in_3!(
            ones $c [0 1 2] "", [0 1 2], (0 1 2), ["12" "13" "13" "13"], [[] [] []];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        transposed_in_3!(
            $way $c [0 1 2] "", [0 1 2], (0 1 2), ["12" "13" "14" "15"],
            [["22" "23" "24" "25" "26"] ["27" "28" "29" "30" "31"] ["9" "10" "11"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        transposed_in_3!(@ $c "3" (load load load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        transposed_in_3!(@ $c "6" (first second first second first second) $($rest)+);
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt $p1:tt $p2:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c transposed_3 $out $n, lag: "1" (1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8",
        lists: [("0" "1" "2") ("3" "4" "5") ("6" "7" "8")],
        vectors: [
            ([("0" "1")] $p0 both)
            ([("3" "4")] $p1 both)
            ([("6" "7")] $p2 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! transposed_in_4 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        transposed_in_4!(
            ones $c [all all all all] $c!(merged), [a b c d], (a b c d), ["12" "13" "13" "13"], [[] [] [] []];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        transposed_in_4!(
            $way $c [0 1 2 3] "", [0 1 2 3], (0 1 2 3), ["12" "13" "14" "15"],
            [["24" "25"] ["26" "27"] ["28" "29"] ["30" "31"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        transposed_in_4!(@ $c "3" (load load load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        transposed_in_4!(@ $c "6" (first second first second first second) $($rest)+);
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt $p1:tt $p2:tt $p3:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c transposed_4 $out $n, lag: "1" (1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("0" "1" "2") ("3" "4" "5") ("6" "7" "8") ("9" "10" "11")],
        vectors: [
            ([("0" "1")] $p0 both)
            ([("3" "4")] $p1 both)
            ([("6" "7")] $p2 both)
            ([("9" "10")] $p3 both)
        ],
        sections: $section
    );)+ };
}

/// The kernels of the state-variable structure in one to four vectors.
macro_rules! variable_in_1 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        variable_in_1!(
            ones $c [0] "", [0], (0), ["12" "13" "13" "13"], [[]];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        variable_in_1!(
            $way $c [0] "", [0], (0), ["12" "13" "14" "15"], [["25" "26" "27" "28" "29" "30" "31"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        variable_in_1!(@ $c "2" (load load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        variable_in_1!(@ $c "2" (first second) $($rest)+);
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c variable_1 $out $n, lag: "2" (1 1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3",
        lists: [("2" "3")],
        vectors: [
            ([("0" "1")] $p0 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! variable_in_2 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        variable_in_2!(
            ones $c [0 1] "", [0 1], (0 1), ["12" "13" "13" "13"], [[] []];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        variable_in_2!(
            $way $c [0 1] "", [0 1], (0 1), ["12" "13" "14" "15"],
            [["20" "21" "22" "23" "24" "25" "26"] ["27" "28" "29" "30" "31" "10" "11"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        variable_in_2!(@ $c "2" (load load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        variable_in_2!(@ $c "2" (first second) $($rest)+);
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt $p1:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c variable_2 $out $n, lag: "2" (1 1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5, 6, 7",
        lists: [("4" "5") ("6" "7")],
        vectors: [
            ([("0" "1")] $p0 both)
            ([("2" "3")] $p1 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! variable_in_3 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        variable_in_3!(
            ones $c [0 1 2] "", [0 1 2], (0 1 2), ["12" "13" "13" "13"], [[] [] []];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        variable_in_3!(
            $way $c [0 1 2] "", [0 1 2], (0 1 2), ["12" "13" "14" "15"],
            [["22" "23" "24" "25" "26" "27" "28"] ["29" "30" "31" "9" "10" "11"] []];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        variable_in_3!(@ $c "1" (load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        variable_in_3!(@ $c "2" (first second) $($rest)+);
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt $p1:tt $p2:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c variable_3 $out $n, lag: "1" (1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8",
        lists: [("6") ("7") ("8")],
        vectors: [
            ([("0" "1")] $p0 both)
            ([("2" "3")] $p1 both)
            ([("4" "5")] $p2 both)
        ],
        sections: $section
    );)+ };
}
macro_rules! variable_in_4 {
    ($c:ident r16 ones: $($kernels:tt)+) => {
        variable_in_4!(
            ones $c [all all all all] $c!(merged), [a b c d], (a b c d), ["12" "13" "13" "13"], [[] [] [] []];
            $($kernels)+
        );
    };
    ($c:ident r32 $way:ident: $($kernels:tt)+) => {
        variable_in_4!(
            $way $c [0 1 2 3] "", [0 1 2 3], (0 1 2 3), ["12" "13" "14" "15"],
            [["24" "25"] ["26" "27"] ["28" "29"] ["30" "31"]];
            $($kernels)+
        );
    };
    (ones $c:ident $($rest:tt)+) => {
        variable_in_4!(@ $c "1" (load) $($rest)+);
    };
    (pairs $c:ident $($rest:tt)+) => {
        variable_in_4!(@ $c "2" (first second) $($rest)+);
    };
    (
        @ $c:ident $period:literal $marks:tt $told:tt $merged:expr, $ramp:tt, ($p0:tt $p1:tt $p2:tt $p3:tt),
        $spare:tt, $held:tt;
        $($name:ident $out:ident $n:tt $section:tt),+
    ) => { $(signals!(
        $name: $c variable_4 $out $n, lag: "1" (1), period: $period $marks,
        told: $told $merged, $ramp,
        spare: $spare, held: $held,
        zeros: "0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11",
        lists: [("8") ("9") ("10") ("11")],
        vectors: [
            ([("0" "1")] $p0 both)
            ([("2" "3")] $p1 both)
            ([("4" "5")] $p2 both)
            ([("6" "7")] $p3 both)
        ],
        sections: $section
    );)+ };
}
