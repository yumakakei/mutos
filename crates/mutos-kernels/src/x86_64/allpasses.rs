// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The macros of the kernels of the two allpass paths of the elliptic halfbands, for one signal, two or four side by
//! side. A vector holds a pair of samples of each signal, one for each path, and goes through one to six levels, a
//! level a section of each path: y = (x₁ + ax) − ay₁, x₁ the level's last input and y₁ its last output.
//!
//! A pair takes the time of two fused operations in each level, for which the next pair does not wait, but which fills
//! the processor's window with operations that do. So each level is a pair behind the one before it, whose output
//! of the last step it takes: no operation of a step waits for another one of the same step. The levels begin one
//! after another, and end so.
//!
//! The registers take turns in their roles. In the list of them the roles are, for L levels: the last output of level
//! L; then for each level from L − 1 down its last output but one, which is the next level's x₁ and gives its
//! register to that level's new output, and its last one; then the last input but one and the last one, and the
//! first of the list takes the next. After a step the register at the front goes to the end.
//!
//! What differs between the kinds of vectors is in a macro for each, [`pair_128`] to [`pairs_512`], by a keyword: `v`
//! the registers' name; `states` where each signal's rows of states lie, `state` one of the rows, a pair of each signal,
//! `nexts` where those after the samples go, and `keep` one of them; `enter` what it takes from its caller, and
//! `leave`; `row` a pair of each signal from the call, taken one by one, as they were written; `pairs` the inputs as
//! pairs, of which the first lies in the call, and `singles` each input for both paths; `give` the outputs; `level` a level's two operations; `lane` the lane that no
//! section takes in the last level, whose input goes on as it is; `watch` what tells of small outputs, of some
//! levels, and `watched` what is kept of it; `spare` a register of no role.
//!
//! rdi the call, rsi the first signal's inputs, r11 its outputs, rdx the coefficients, rcx the steps, and the others how
//! far the samples of the other signals lie from the first's; before the first step and after the last one, these and rax
//! hold where the rows of the states lie.

/// One signal, for AVX2. xmm13 is spare, xmm14 the bias of [`super::super::Small`] and xmm15 what tells of small
/// outputs, of any level.
#[rustfmt::skip] // An instruction a line.
macro_rules! pair_128 {
    (v) => { "xmm" };
    (spare) => { "13" };
    (states) => { "mov rax, [rdi + 320]\n" };
    (state, $r:expr, $row:literal) => { concat!("vmovupd xmm", $r, ", [rax + 16*", $row, "]\n") };
    (nexts) => { "mov rax, [rdi + 352]\n" };
    (keep, $r:literal, $row:literal) => { concat!("vmovupd [rax + 16*", $row, "], xmm", $r, "\n") };
    (enter) => { "vmovdqa xmm14, [rdi + 128]\nvpxor xmm15, xmm15, xmm15\n" };
    (leave) => { "" };
    (watched $levels:tt) => { "vmovdqu [rdi + 192], xmm15\n" };
    (row, $r:expr, $at:expr) => { concat!("vmovupd xmm", $r, ", [rdi + ", $at, "]\n") };
    (pairs, $r:expr, $at:expr) => { concat!("vmovupd xmm", $r, ", [rsi + ", $at, "]\n") };
    (singles, $r:expr, $at:expr) => { concat!("vmovddup xmm", $r, ", [rsi + ", $at, "]\n") };
    (give, $r:literal, $at:expr) => { concat!("vmovupd [r11 + ", $at, "], xmm", $r, "\n") };
    (level, $l:tt, $y:literal, $d:literal, $x:literal) => { fused!("xmm" "xmmword" $l, $y, $d, $x) };
    (lane neither, $d:literal, $x:literal) => { "" };
    (lane first, $d:literal, $x:literal) => { concat!("vblendpd xmm", $d, ", xmm", $d, ", xmm", $x, ", 1\n") };
    (lane second, $d:literal, $x:literal) => { concat!("vblendpd xmm", $d, ", xmm", $d, ", xmm", $x, ", 2\n") };
    (watch, $($rest:tt)*) => { packed!("xmm" $($rest)*) };
}

/// Two signals, for AVX2, with the same registers.
#[rustfmt::skip] // An instruction a line.
macro_rules! pairs_256 {
    (v) => { "ymm" };
    (spare) => { "13" };
    (states) => { "mov rax, [rdi + 320]\nmov r10, [rdi + 328]\n" };
    (state, $r:expr, $row:literal) => {
        concat!(
            "vmovupd xmm", $r, ", [rax + 16*", $row, "]\n",
            "vinsertf128 ymm", $r, ", ymm", $r, ", [r10 + 16*", $row, "], 1\n"
        )
    };
    (nexts) => { "mov rax, [rdi + 352]\nmov r10, [rdi + 360]\n" };
    (keep, $r:literal, $row:literal) => {
        concat!(
            "vmovupd [rax + 16*", $row, "], xmm", $r, "\n",
            "vextractf128 [r10 + 16*", $row, "], ymm", $r, ", 1\n"
        )
    };
    (enter) => {
        "mov r8, [rdi + 40]\nmov r9, [rdi + 64]\nvmovdqa ymm14, [rdi + 128]\nvpxor xmm15, xmm15, xmm15\n"
    };
    (leave) => { "" };
    (watched $levels:tt) => { "vmovdqu [rdi + 192], ymm15\n" };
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
    (give, $r:literal, $at:expr) => {
        concat!(
            "vmovupd [r11 + ", $at, "], xmm", $r, "\n",
            "vextractf128 [r11 + r9 + ", $at, "], ymm", $r, ", 1\n"
        )
    };
    (level, $l:tt, $y:literal, $d:literal, $x:literal) => { fused!("ymm" "ymmword" $l, $y, $d, $x) };
    (lane neither, $d:literal, $x:literal) => { "" };
    (lane first, $d:literal, $x:literal) => { concat!("vblendpd ymm", $d, ", ymm", $d, ", ymm", $x, ", 5\n") };
    (lane second, $d:literal, $x:literal) => { concat!("vblendpd ymm", $d, ", ymm", $d, ", ymm", $x, ", 10\n") };
    (watch, $($rest:tt)*) => { packed!("ymm" $($rest)*) };
}

/// Two signals, for AVX-512: the least magnitude of each level's outputs in the registers 16 up, in turn over them, +∞
/// at first, and k1 the second signal's lanes. As that says nothing of a state that is not finite, each of those after
/// the samples is taken times 0, in ymm15, and added to ymm14: 0 where all are finite, and else no number, which the
/// least magnitude then is as well.
#[rustfmt::skip] // An instruction a line.
macro_rules! pairs_vl {
    (v) => { "ymm" };
    (spare) => { "13" };
    (enter) => {
        "mov r8, [rdi + 40]
         mov r9, [rdi + 64]
         mov ecx, 12
         kmovd k1, ecx
         .irp r, 16, 17, 18, 19, 20, 21
         vbroadcastsd ymm\\r, [rdi + 128]
         .endr\n"
    };
    (leave) => { "" };
    (nexts) => { concat!(pairs_256!(nexts), "vxorpd xmm14, xmm14, xmm14\nvxorpd xmm15, xmm15, xmm15\n") };
    (keep, $r:literal, $row:literal) => {
        concat!(pairs_256!(keep, $r, $row), "vfmadd231pd ymm14, ymm15, ymm", $r, "\n")
    };
    (watched $levels:tt) => {
        concat!(least_of!("ymm" $levels), "vaddpd ymm16, ymm16, ymm14\nvmovupd [rdi + 192], ymm16\n")
    };
    (singles, $r:expr, $at:expr) => {
        concat!(
            "vbroadcastsd ymm", $r, ", [rsi + ", $at, "]\n",
            "vbroadcastsd ymm", $r, "{{k1}}, [rsi + r8 + ", $at, "]\n"
        )
    };
    (watch, $($rest:tt)*) => { ranges!("ymm" $($rest)*) };
    ($($rest:tt)*) => { pairs_256!($($rest)*) };
}

/// Four signals, for AVX-512, with the same registers; k1 to k3 the lanes of the signals after the first, and k4 and k5
/// the first lane of each pair and the second.
#[rustfmt::skip] // An instruction a line.
macro_rules! pairs_512 {
    (v) => { "zmm" };
    (spare) => { "13" };
    (states) => { "mov rax, [rdi + 320]\nmov r8, [rdi + 328]\nmov r9, [rdi + 336]\nmov r10, [rdi + 344]\n" };
    (state, $r:expr, $row:literal) => {
        concat!(
            "vmovupd xmm", $r, ", [rax + 16*", $row, "]\n",
            "vinsertf128 ymm", $r, ", ymm", $r, ", [r8 + 16*", $row, "], 1\n",
            "vmovupd xmm13, [r9 + 16*", $row, "]\n",
            "vinsertf128 ymm13, ymm13, [r10 + 16*", $row, "], 1\n",
            "vinsertf64x4 zmm", $r, ", zmm", $r, ", ymm13, 1\n"
        )
    };
    (nexts) => {
        "mov rax, [rdi + 352]
         mov r8, [rdi + 360]
         mov r9, [rdi + 368]
         mov r10, [rdi + 376]
         vxorpd xmm14, xmm14, xmm14
         vxorpd xmm15, xmm15, xmm15\n"
    };
    (keep, $r:literal, $row:literal) => {
        concat!(
            "vmovupd [rax + 16*", $row, "], xmm", $r, "\n",
            "vextractf128 [r8 + 16*", $row, "], ymm", $r, ", 1\n",
            "vextractf64x2 [r9 + 16*", $row, "], zmm", $r, ", 2\n",
            "vextractf64x2 [r10 + 16*", $row, "], zmm", $r, ", 3\n",
            "vfmadd231pd zmm14, zmm15, zmm", $r, "\n"
        )
    };
    (enter) => {
        "mov [rdi + 88], rbx
         mov [rdi + 96], rbp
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
         kmovd k5, ecx
         .irp r, 16, 17, 18, 19, 20, 21
         vbroadcastsd zmm\\r, [rdi + 128]
         .endr\n"
    };
    (leave) => { "mov rbx, [rdi + 88]\nmov rbp, [rdi + 96]\n" };
    (watched $levels:tt) => {
        concat!(least_of!("zmm" $levels), "vaddpd zmm16, zmm16, zmm14\nvmovupd [rdi + 192], zmm16\n")
    };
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
    (give, $r:literal, $at:expr) => {
        concat!(
            "vmovupd [r11 + ", $at, "], xmm", $r, "\n",
            "vextractf128 [r11 + rax + ", $at, "], ymm", $r, ", 1\n",
            "vextractf64x2 [r11 + rbx + ", $at, "], zmm", $r, ", 2\n",
            "vextractf64x2 [r11 + rbp + ", $at, "], zmm", $r, ", 3\n"
        )
    };
    (level, $l:tt, $y:literal, $d:literal, $x:literal) => { fused!("zmm" "zmmword" $l, $y, $d, $x) };
    (lane neither, $d:literal, $x:literal) => { "" };
    (lane first, $d:literal, $x:literal) => { concat!("vmovapd zmm", $d, "{{k4}}, zmm", $x, "\n") };
    (lane second, $d:literal, $x:literal) => { concat!("vmovapd zmm", $d, "{{k5}}, zmm", $x, "\n") };
    (watch, $($rest:tt)*) => { ranges!("zmm" $($rest)*) };
}

/// The two operations of level `$l`, counted from 0, whose coefficients are a row of 64 bytes each: the new output from
/// the input `$x`, in the place of the one before it, `$d`, and from the last output, `$y`.
#[rustfmt::skip] // An instruction a line.
macro_rules! fused {
    ($v:literal $size:literal $l:tt, $y:literal, $d:literal, $x:literal) => {
        concat!(
            "vfmadd231pd ", $v, $d, ", ", $v, $x, ", ", $size, " ptr [rdx + 64*", $l, "]\n",
            "vfnmadd231pd ", $v, $d, ", ", $v, $y, ", ", $size, " ptr [rdx + 64*", $l, "]\n"
        )
    };
}

/// What tells of small outputs as [`super::super::Small`] does: the high halves of the new outputs of two levels in one
/// vector.
#[rustfmt::skip] // An instruction a line.
macro_rules! packed {
    ($v:literal) => { "" };
    ($v:literal ($l:tt $a:literal)) => { packed!($v ($l $a) ($l $a)) };
    ($v:literal ($l:tt $a:literal) ($m:tt $b:literal) $($rest:tt)*) => {
        concat!(
            "vshufps ", $v, "13, ", $v, $a, ", ", $v, $b, ", 0xDD\n",
            "vpaddd ", $v, "13, ", $v, "13, ", $v, "14\n",
            "vpor ", $v, "15, ", $v, "15, ", $v, "13\n",
            packed!($v $($rest)*)
        )
    };
}

/// What tells of them as their least magnitude, for each level in a register of its own.
#[rustfmt::skip] // An instruction a line.
macro_rules! ranges {
    ($v:literal $(($l:tt $a:literal))*) => {
        concat!($("vrangepd ", $v, least_in!($l), ", ", $v, least_in!($l), ", ", $v, $a, ", 10\n",)*)
    };
}

/// The register of the least magnitude of a level's outputs.
macro_rules! least_in {
    (0) => {
        "16"
    };
    (1) => {
        "17"
    };
    (2) => {
        "18"
    };
    (3) => {
        "19"
    };
    (4) => {
        "20"
    };
    (5) => {
        "21"
    };
}

/// The least magnitude of all levels, in the first level's register.
#[rustfmt::skip] // An instruction a line.
macro_rules! least_of {
    ($v:literal [0 $($l:tt)*]) => {
        concat!($("vrangepd ", $v, "16, ", $v, "16, ", $v, least_in!($l), ", 10\n",)*)
    };
}

/// The register of a list at its end.
macro_rules! at_end {
    ($only:literal) => { $only };
    ($first:literal $($rest:literal)+) => { at_end!($($rest)+) };
}

/// The levels of one step that run, listed from the last one down, each on its registers at the front of what is left of
/// the list. The first one's operations come first, for which the next step waits longest. Only the last level may
/// have a lane that no section takes.
#[rustfmt::skip] // An instruction a line.
macro_rules! levels {
    ($c:ident $lane:ident [] $x:literal) => { "" };
    ($c:ident $lane:ident [($l:tt on) $($levels:tt)*] $y:literal $d:literal $x:literal $($rest:literal)*) => {
        concat!(
            levels!($c neither [$($levels)*] $x $($rest)*),
            $c!(level, $l, $y, $d, $x),
            $c!(lane $lane, $d, $x)
        )
    };
    ($c:ident $lane:ident [($l:tt off) $($levels:tt)*] $y:literal $d:literal $x:literal $($rest:literal)*) => {
        levels!($c neither [$($levels)*] $x $($rest)*)
    };
}

/// What tells of small outputs, of the levels that ran, each with the register of its new output.
macro_rules! watch {
    ($c:ident [$($ran:tt)*] [] $x:literal) => { $c!(watch, $($ran)*) };
    ($c:ident [$($ran:tt)*] [($l:tt on) $($levels:tt)*] $y:literal $d:literal $x:literal $($rest:literal)*) => {
        watch!($c [$($ran)* ($l $d)] [$($levels)*] $x $($rest)*)
    };
    ($c:ident $ran:tt [($l:tt off) $($levels:tt)*] $y:literal $d:literal $x:literal $($rest:literal)*) => {
        watch!($c $ran [$($levels)*] $x $($rest)*)
    };
}

/// The code of a kernel from its parts in turn, after each of which the registers have the roles for the next one:
/// `begin` takes the rows of the states, `open` is the first step of a single level, `enter` a step with an input and no
/// output, the first pair of which lies in the call, `alone` one with both after
/// which the registers move back to their roles, `both` one of a round, `leave` one with an output and no input,
/// `end` keeps the states, and `text` is code of no step.
#[rustfmt::skip] // An instruction a line.
macro_rules! parts {
    ($of:tt $list:tt; ) => { "" };
    ($of:tt $list:tt; {text $text:expr} $($parts:tt)*) => { concat!($text, parts!($of $list; $($parts)*)) };
    ($of:tt [$free:literal $($list:literal)+]; {begin [$skip:tt $($skips:tt)*] $rows:tt $($all:literal)+} $($parts:tt)*) => {
        parts!($of [$($list)+]; {begin [$($skips)*] $rows $($all)+} $($parts)*)
    };
    (
        ($c:ident $($of:tt)+) [$r:literal $($list:literal)+];
        {begin [] [$row:literal $($rows:literal)*] $($all:literal)+} $($parts:tt)*
    ) => {
        concat!(
            $c!(state, $r, $row),
            parts!(($c $($of)+) [$($list)+]; {begin [] [$($rows)*] $($all)+} $($parts)*)
        )
    };
    ($of:tt $list:tt; {begin [] [] $($all:literal)+} $($parts:tt)*) => { parts!($of [$($all)+]; $($parts)*) };
    (
        ($c:ident pairs $size:literal $lane:ident) [$first:literal $second:literal $($list:literal)+];
        {enter "0" $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            $c!(row, at_end!($($list)+), "256"),
            levels!($c $lane $levels $first $second $($list)+),
            watch!($c [] $levels $first $second $($list)+),
            parts!(($c pairs $size $lane) [$second $($list)+ $first]; $($parts)*)
        )
    };
    // The first step of a single level already has an output.
    (
        ($c:ident pairs $size:literal $lane:ident) [$first:literal $second:literal $($list:literal)+];
        {open $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            $c!(row, at_end!($($list)+), "256"),
            levels!($c $lane $levels $first $second $($list)+),
            watch!($c [] $levels $first $second $($list)+),
            $c!(give, $second, "0"),
            "add rsi, 16\nadd r11, 16\n",
            parts!(($c pairs $size $lane) [$second $($list)+ $first]; $($parts)*)
        )
    };
    (($c:ident singles $($of:tt)+) $list:tt; {open $levels:tt} $($parts:tt)*) => {
        parts!(($c singles $($of)+) $list; $($parts)*)
    };
    (
        ($c:ident $way:ident $size:literal $lane:ident) [$first:literal $second:literal $($list:literal)+];
        {enter $at:literal $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            $c!($way, at_end!($($list)+), concat!($size, "*", $at)),
            levels!($c $lane $levels $first $second $($list)+),
            watch!($c [] $levels $first $second $($list)+),
            parts!(($c $way $size $lane) [$second $($list)+ $first]; $($parts)*)
        )
    };
    (
        ($c:ident $way:ident $size:literal $lane:ident) [$first:literal $second:literal $($list:literal)+];
        {both $at:literal $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            $c!($way, at_end!($($list)+), concat!($size, "*", $at)),
            levels!($c $lane $levels $first $second $($list)+),
            watch!($c [] $levels $first $second $($list)+),
            $c!(give, $second, concat!("16*", $at)),
            parts!(($c $way $size $lane) [$second $($list)+ $first]; $($parts)*)
        )
    };
    (
        ($c:ident $way:ident $size:literal $lane:ident) [$first:literal $second:literal $($list:literal)+];
        {alone $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            $c!($way, at_end!($($list)+), "0"),
            levels!($c $lane $levels $first $second $($list)+),
            watch!($c [] $levels $first $second $($list)+),
            $c!(give, $second, "0"),
            "vmovapd ", $c!(v), $c!(spare), ", ", $c!(v), $first, "\n",
            back!(@ $c "13" $first $second $($list)+),
            parts!(($c $way $size $lane) [$first $second $($list)+]; $($parts)*)
        )
    };
    (
        ($c:ident $way:ident $size:literal $lane:ident) [$first:literal $second:literal $($list:literal)+];
        {leave $at:literal $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            levels!($c $lane $levels $first $second $($list)+),
            watch!($c [] $levels $first $second $($list)+),
            $c!(give, $second, concat!("16*", $at)),
            parts!(($c $way $size $lane) [$second $($list)+ $first]; $($parts)*)
        )
    };
    ($of:tt $list:tt; {end []}) => { "" };
    (($c:ident $($of:tt)+) [$r:literal $($list:literal)+]; {end [$row:literal $($rows:literal)*]}) => {
        concat!(
            $c!(keep, $r, $row),
            parts!(($c $($of)+) [$($list)+]; {end [$($rows)*]})
        )
    };
}

/// One kernel: its kind, how its inputs come and how many bytes each of them takes, and the lane that the last level
/// leaves; the registers in their roles before the first step, a mark for each but the levels' first; the rows of
/// the states from the last level's down, and the levels; the first step of a single level; the steps in which
/// not all levels have begun, with those that have, and how many they are; the steps that bring every register
/// back, and how many; and the steps in which not all levels still run.
macro_rules! allpass {
    (
        $name:ident: $c:ident $way:ident $size:literal $lane:ident,
        [$($list:literal)+] $skips:tt $rows:tt $all:tt [$($number:tt)+],
        [$($open:tt)?] [$($e:tt $entering:tt),*] $lag:literal, [$($k:literal)+] $period:literal,
        [$($j:literal $leaving:tt),*]
    ) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const paths::Call) {
            naked_asm!(
                "mov rsi, [rdi]",
                "mov r11, [rdi + 8]",
                "mov rdx, [rdi + 16]",
                $c!(states),
                parts!(
                    ($c $way $size $lane) [$($list)+];
                    {begin $skips $rows $($list)+}
                    {text $c!(enter)}
                    $({open $open})?
                    $({enter $e $entering})*
                    {text concat!(
                        "add rsi, ", $size, "*", $lag, "\n",
                        "mov rcx, [rdi + 24]\ntest rcx, rcx\njz 3f\n2:\n"
                    )}
                    {alone $all}
                    {text concat!(
                        "add rsi, ", $size, "\nadd r11, 16\ndec rcx\njnz 2b\n3:\n",
                        "mov rcx, [rdi + 32]\ntest rcx, rcx\njz 5f\n.p2align 5\n4:\n"
                    )}
                    $({both $k $all})+
                    {text concat!(
                        "add rsi, ", $size, "*", $period, "\nadd r11, 16*", $period, "\ndec rcx\njnz 4b\n5:\n"
                    )}
                    $({leave $j $leaving})*
                    {text $c!(nexts)}
                    {end $rows}
                ),
                $c!(watched [$($number)+]),
                $c!(leave),
                "vzeroupper",
                "ret",
            )
        }
    };
}

/// The kernels of one to six levels whose inputs come in one way and whose last level leaves one lane.
#[rustfmt::skip] // A list a line.
macro_rules! allpasses {
    ($module:ident: $c:ident $way:ident $size:literal $lane:ident) => {
        pub mod $module {
            use core::arch::naked_asm;

            use super::super::super::{Kernel, paths};

            allpass!(
                one: $c $way $size $lane,
                ["0" "1" "2"] [] ["1" "0"] [(0 on)] [0],
                [[(0 on)]] [] "0", ["0" "1" "2"] "3", []
            );
            allpass!(
                two: $c $way $size $lane,
                ["0" "1" "2" "3" "4"] [1] ["2" "1" "0"] [(1 on) (0 on)] [0 1],
                [] ["0" [(1 off) (0 on)]] "1",
                ["0" "1" "2" "3" "4"] "5",
                ["0" [(1 on) (0 off)]]
            );
            allpass!(
                three: $c $way $size $lane,
                ["0" "1" "2" "3" "4" "5" "6"] [1 1] ["3" "2" "1" "0"] [(2 on) (1 on) (0 on)] [0 1 2],
                [] ["0" [(2 off) (1 off) (0 on)], "1" [(2 off) (1 on) (0 on)]] "2",
                ["0" "1" "2" "3" "4" "5" "6"] "7",
                ["0" [(2 on) (1 on) (0 off)], "1" [(2 on) (1 off) (0 off)]]
            );
            allpass!(
                four: $c $way $size $lane,
                ["0" "1" "2" "3" "4" "5" "6" "7" "8"] [1 1 1] ["4" "3" "2" "1" "0"]
                [(3 on) (2 on) (1 on) (0 on)] [0 1 2 3],
                [] [
                    "0" [(3 off) (2 off) (1 off) (0 on)],
                    "1" [(3 off) (2 off) (1 on) (0 on)],
                    "2" [(3 off) (2 on) (1 on) (0 on)]
                ] "3",
                ["0" "1" "2" "3" "4" "5" "6" "7" "8"] "9",
                [
                    "0" [(3 on) (2 on) (1 on) (0 off)],
                    "1" [(3 on) (2 on) (1 off) (0 off)],
                    "2" [(3 on) (2 off) (1 off) (0 off)]
                ]
            );
            allpass!(
                five: $c $way $size $lane,
                ["0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "10"] [1 1 1 1] ["5" "4" "3" "2" "1" "0"]
                [(4 on) (3 on) (2 on) (1 on) (0 on)] [0 1 2 3 4],
                [] [
                    "0" [(4 off) (3 off) (2 off) (1 off) (0 on)],
                    "1" [(4 off) (3 off) (2 off) (1 on) (0 on)],
                    "2" [(4 off) (3 off) (2 on) (1 on) (0 on)],
                    "3" [(4 off) (3 on) (2 on) (1 on) (0 on)]
                ] "4",
                ["0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "10"] "11",
                [
                    "0" [(4 on) (3 on) (2 on) (1 on) (0 off)],
                    "1" [(4 on) (3 on) (2 on) (1 off) (0 off)],
                    "2" [(4 on) (3 on) (2 off) (1 off) (0 off)],
                    "3" [(4 on) (3 off) (2 off) (1 off) (0 off)]
                ]
            );
            allpass!(
                six: $c $way $size $lane,
                ["0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "10" "11" "12"] [1 1 1 1 1] ["6" "5" "4" "3" "2" "1" "0"]
                [(5 on) (4 on) (3 on) (2 on) (1 on) (0 on)] [0 1 2 3 4 5],
                [] [
                    "0" [(5 off) (4 off) (3 off) (2 off) (1 off) (0 on)],
                    "1" [(5 off) (4 off) (3 off) (2 off) (1 on) (0 on)],
                    "2" [(5 off) (4 off) (3 off) (2 on) (1 on) (0 on)],
                    "3" [(5 off) (4 off) (3 on) (2 on) (1 on) (0 on)],
                    "4" [(5 off) (4 on) (3 on) (2 on) (1 on) (0 on)]
                ] "5",
                ["0" "1" "2" "3" "4" "5" "6" "7" "8" "9" "10" "11" "12"] "13",
                [
                    "0" [(5 on) (4 on) (3 on) (2 on) (1 on) (0 off)],
                    "1" [(5 on) (4 on) (3 on) (2 on) (1 off) (0 off)],
                    "2" [(5 on) (4 on) (3 on) (2 off) (1 off) (0 off)],
                    "3" [(5 on) (4 on) (3 off) (2 off) (1 off) (0 off)],
                    "4" [(5 on) (4 off) (3 off) (2 off) (1 off) (0 off)]
                ]
            );

            pub const EACH: [Kernel<paths::Call>; paths::LEVELS] = [one, two, three, four, five, six];
        }
    };
    // Those of one kind, by the ways of its inputs and the lanes that a last level leaves.
    ($module:ident: $c:ident $least:literal) => {
        pub mod $module {
            use super::super::paths;

            allpasses!(pairs: $c pairs "16" neither);
            allpasses!(pairs_but_first: $c pairs "16" first);
            allpasses!(pairs_but_second: $c pairs "16" second);
            allpasses!(singles: $c singles "8" neither);
            allpasses!(singles_but_second: $c singles "8" second);

            pub const KERNELS: paths::Kernels = paths::Kernels {
                pairs: [pairs::EACH, pairs_but_first::EACH, pairs_but_second::EACH],
                singles: Some([singles::EACH, singles_but_second::EACH]),
                lags: true,
                least: $least,
            };
        }
    };
}
