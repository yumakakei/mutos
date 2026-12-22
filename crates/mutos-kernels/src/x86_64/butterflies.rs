// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The macros of the kernels of the complex transform's stages, whose numbers lie in blocks of 8 real parts and 8
//! imaginary parts: a block is two vectors of 512 bits, or four of 256. On every lane they take the operations of the
//! butterflies in `fft::stages`, which say what each one makes, and so give the same bits.
//!
//! What the compiler makes of those takes twice as many instructions for a block: it holds the numbers of a butterfly in
//! memory rather than in registers, and calls a function for the places of its blocks. Here the numbers of a butterfly
//! of radix 8 stay in 18 registers, and in 16 but for two of them, and each vector in memory is read once, as most
//! processors read no more vectors in a cycle than they add and multiply.
//!
//! In the kernel of a stage: rdi the call; rsi the block of input 0, and r11 that of input R/2, where the inputs may go on
//! elsewhere, rax from an input to the next and r10 three times that; r8 the real parts of the block of output 0 and r9
//! its imaginary parts, r12 and r13 those of output 4, rbx from an output to the next and rbp three times that; rdx the
//! twiddles; r14 from a block of the outputs to the next one of the same output, and r15 from the last one of a group to
//! the next group; rcx the blocks of the group that are left. In that of the first stage: rsi and r11 inputs 0 and 4, r8
//! and r9 their imaginary parts where these lie apart, rax and r10 as before; rdx the outputs; rcx the turns that are
//! left.

/// Instructions on vectors, one for each formula of the registers' numbers, `$v` the registers' name: a place in
/// memory stands in brackets, and a product with a sum is one fused step.
#[rustfmt::skip] // An instruction a line.
macro_rules! vectors {
    ($v:tt) => { "" };
    ($v:tt [$at:expr] = $s:tt; $($rest:tt)*) => { concat!("vmovupd [", $at, "], ", $v, $s, "\n", vectors!($v $($rest)*)) };
    ($v:tt $d:tt = [$at:expr]; $($rest:tt)*) => { concat!("vmovupd ", $v, $d, ", [", $at, "]\n", vectors!($v $($rest)*)) };
    // A sum in its first number's own register: by an addition, or by a fused step with a factor of 1, which stands in a
    // register or in memory: it rounds as the addition does, and other units take it.
    ($v:tt $d:tt = $a:tt + $b:tt by none; $($rest:tt)*) => { vectors!($v $d = $a + $b; $($rest)*) };
    ($v:tt $d:tt = $a:tt - $b:tt by none; $($rest:tt)*) => { vectors!($v $d = $a - $b; $($rest)*) };
    ($v:tt $d:tt = $a:tt + $b:tt by $one:tt; $($rest:tt)*) => { vectors!(@ "vfmadd132pd" $v $d $b $one $($rest)*) };
    ($v:tt $d:tt = $a:tt - $b:tt by $one:tt; $($rest:tt)*) => { vectors!(@ "vfmsub132pd" $v $d $b $one $($rest)*) };
    ($v:tt $d:tt = $a:tt; $($rest:tt)*) => { concat!("vmovapd ", $v, $d, ", ", $v, $a, "\n", vectors!($v $($rest)*)) };
    ($v:tt $d:tt = $a:tt + [$at:expr]; $($rest:tt)*) => { vectors!(@ "vaddpd" $v $d $a [$at] $($rest)*) };
    ($v:tt $d:tt = $a:tt - [$at:expr]; $($rest:tt)*) => { vectors!(@ "vsubpd" $v $d $a [$at] $($rest)*) };
    ($v:tt $d:tt = $a:tt * [$at:expr]; $($rest:tt)*) => { vectors!(@ "vmulpd" $v $d $a [$at] $($rest)*) };
    ($v:tt $d:tt += $a:tt * [$at:expr]; $($rest:tt)*) => { vectors!(@ "vfmadd231pd" $v $d $a [$at] $($rest)*) };
    ($v:tt $d:tt -= $a:tt * [$at:expr]; $($rest:tt)*) => { vectors!(@ "vfnmadd231pd" $v $d $a [$at] $($rest)*) };
    ($v:tt $d:tt = $a:tt + $b:tt; $($rest:tt)*) => { vectors!(@ "vaddpd" $v $d $a $b $($rest)*) };
    ($v:tt $d:tt = $a:tt - $b:tt; $($rest:tt)*) => { vectors!(@ "vsubpd" $v $d $a $b $($rest)*) };
    ($v:tt $d:tt = $a:tt * $b:tt; $($rest:tt)*) => { vectors!(@ "vmulpd" $v $d $a $b $($rest)*) };
    ($v:tt $d:tt += $a:tt * $b:tt; $($rest:tt)*) => { vectors!(@ "vfmadd231pd" $v $d $a $b $($rest)*) };
    ($v:tt $d:tt -= $a:tt * $b:tt; $($rest:tt)*) => { vectors!(@ "vfnmadd231pd" $v $d $a $b $($rest)*) };
    (@ $name:tt $v:tt $d:tt $a:tt [$at:expr] $($rest:tt)*) => {
        concat!($name, " ", $v, $d, ", ", $v, $a, ", [", $at, "]\n", vectors!($v $($rest)*))
    };
    (@ $name:tt $v:tt $d:tt $a:tt $b:tt $($rest:tt)*) => {
        concat!($name, " ", $v, $d, ", ", $v, $a, ", ", $v, $b, "\n", vectors!($v $($rest)*))
    };
}

/// Where numbers lie: an input's block among those from input 0 on, or from input R/2 on; an output's parts; both `$h`
/// bytes on, as a twiddle's parts, each in its block; what a kernel keeps in the call for a while; and √½ and 1 there.
#[rustfmt::skip] // A place a line.
macro_rules! at {
    (near 0) => { "rsi" };
    (near 1) => { "rsi + rax" };
    (near 2) => { "rsi + 2*rax" };
    (near 3) => { "rsi + r10" };
    (near 4) => { "rsi + 4*rax" };
    (far 0) => { "r11" };
    (far 1) => { "r11 + rax" };
    (far 2) => { "r11 + 2*rax" };
    (far 3) => { "r11 + r10" };
    (im near 0) => { "r8" };
    (im near 1) => { "r8 + rax" };
    (im near 2) => { "r8 + 2*rax" };
    (im near 3) => { "r8 + r10" };
    (im far 0) => { "r9" };
    (im far 1) => { "r9 + rax" };
    (im far 2) => { "r9 + 2*rax" };
    (im far 3) => { "r9 + r10" };
    (output re 0) => { "r8" };
    (output re 1) => { "r8 + rbx" };
    (output re 2) => { "r8 + 2*rbx" };
    (output re 3) => { "r8 + rbp" };
    (output re 4) => { "r8 + 4*rbx" };
    (output re 5) => { "r12 + rbx" };
    (output re 6) => { "r8 + 2*rbp" };
    (output re 7) => { "r12 + rbp" };
    (output im 0) => { "r9" };
    (output im 1) => { "r9 + rbx" };
    (output im 2) => { "r9 + 2*rbx" };
    (output im 3) => { "r9 + rbp" };
    (output im 4) => { "r9 + 4*rbx" };
    (output im 5) => { "r13 + rbx" };
    (output im 6) => { "r9 + 2*rbp" };
    (output im 7) => { "r13 + rbp" };
    (output $part:ident $r:tt $h:literal) => { concat!(at!(output $part $r), " + ", $h) };
    (twiddle re $s:literal $h:literal) => { concat!("rdx + 128*(", $s, " - 1) + ", $h) };
    (twiddle im $s:literal $h:literal) => { concat!("rdx + 128*(", $s, " - 1) + 64 + ", $h) };
    (kept $k:literal) => { concat!("rdi + 128 + 32*", $k) };
    (half) => { "rdi + 384" };
    (one) => { "rdi + 416" };
    (exchanges) => { "rdi + 448" };
}

/// An input as it is, into two registers: `block`, `$h` bytes on in its block; of the first stage, `apart` from an array of
/// real parts and one of imaginary ones, or from pairs of the two, by shuffles (`pairs`) or by blends of reads 8 bytes
/// apart (`blends`), of which a processor with one unit for shuffles starts more in a cycle. The vectors of these hold
/// numbers 0, 2, 1 and 3, or 0, 4, 1, 5, 2, 6, 3 and 7, in their lanes.
#[rustfmt::skip] // A step a line.
macro_rules! taken {
    (block $v:tt $h:literal, $side:tt $k:tt: $re:tt $im:tt) => {
        vectors!($v $re = [concat!(at!($side $k), " + ", $h)]; $im = [concat!(at!($side $k), " + 64 + ", $h)];)
    };
    (apart $v:tt, $side:tt $k:tt: $re:tt $im:tt) => { vectors!($v $re = [at!($side $k)]; $im = [at!(im $side $k)];) };
    (pairs "zmm", $side:tt $k:tt: $re:tt $im:tt) => {
        concat!(
            "vmovupd zmm", $re, ", [", at!($side $k), "]\n",
            "vunpckhpd zmm", $im, ", zmm", $re, ", [", at!($side $k), " + 64]\n",
            "vunpcklpd zmm", $re, ", zmm", $re, ", [", at!($side $k), " + 64]\n"
        )
    };
    (blends "zmm", $side:tt $k:tt: $re:tt $im:tt) => {
        concat!(
            "vmovupd zmm", $re, ", [", at!($side $k), "]\n",
            "vmovddup zmm", $re, " {{k5}}, [", at!($side $k), " + 64]\n",
            "vmovupd zmm", $im, ", [", at!($side $k), " + 64]\n",
            "vmovupd zmm", $im, " {{k6}}, [", at!($side $k), " + 8]\n"
        )
    };
    (blends "ymm", $side:tt $k:tt: $re:tt $im:tt) => {
        concat!(
            "vmovddup ymm", $re, ", [", at!($side $k), " + 32]\n",
            "vblendpd ymm", $re, ", ymm", $re, ", [", at!($side $k), "], 5\n",
            "vmovupd ymm", $im, ", [", at!($side $k), " + 32]\n",
            "vblendpd ymm", $im, ", ymm", $im, ", [", at!($side $k), " + 8], 5\n"
        )
    };
}

/// An input times twiddle s, into two registers, by three more, of which the last may be `none`. Each vector in memory is read
/// once where the registers go as far, as the reads take as much of the time as the arithmetic does.
#[rustfmt::skip] // A step a line.
macro_rules! product {
    ($v:tt $h:literal, $s:tt $side:tt $k:tt: $re:tt $im:tt by $x:tt $y:tt none) => {
        concat!(
            product!($v $h, $s $side $k: $re $im by $x $y),
            vectors!($v $re -= $y * [at!(twiddle im $s $h)]; $im += $x * [at!(twiddle im $s $h)];)
        )
    };
    ($v:tt $h:literal, $s:tt $side:tt $k:tt: $re:tt $im:tt by $x:tt $y:tt $w:tt) => {
        concat!(
            product!($v $h, $s $side $k: $re $im by $x $y),
            vectors!($v $w = [at!(twiddle im $s $h)]; $re -= $y * $w; $im += $x * $w;)
        )
    };
    ($v:tt $h:literal, $s:tt $side:tt $k:tt: $re:tt $im:tt by $x:tt $y:tt) => {
        concat!(
            taken!(block $v $h, $side $k: $x $y),
            vectors!($v $re = [at!(twiddle re $s $h)]; $im = $y * $re; $re = $x * $re;)
        )
    };
}

/// Two registers to output r.
macro_rules! given {
    ($v:tt $h:literal, $r:tt: $re:tt $im:tt) => { vectors!($v [at!(output re $r $h)] = $re; [at!(output im $r $h)] = $im;) };
}

/// Radix 4 of a, b, c and d, by two registers more: output 0 comes to stand in d, 1 in c, 2 in the two and 3 in a. Some of
/// its sums are fused steps with the factor `$one`, or none are.
#[rustfmt::skip] // A sum a line.
macro_rules! four {
    ($v:tt $ar:tt $ai:tt, $br:tt $bi:tt, $cr:tt $ci:tt, $dr:tt $di:tt by $tr:tt $ti:tt $one:tt) => {
        vectors!($v
            $tr = $ar + $cr;
            $ti = $ai + $ci;
            $ar = $ar - $cr by $one;
            $ai = $ai - $ci by $one;
            $cr = $br + $dr;
            $ci = $bi + $di;
            $br = $br - $dr by $one;
            $bi = $bi - $di by $one;
            $dr = $tr + $cr;
            $di = $ti + $ci;
            $tr = $tr - $cr by $one;
            $ti = $ti - $ci by $one;
            $cr = $ar + $bi;
            $ci = $ai - $br;
            $ar = $ar - $bi by $one;
            $ai = $ai + $br by $one;
        )
    };
}

/// The outputs of radix 8 from those of radix 4 of its even inputs, in registers 12 and 13, 8 and 9, 16 and 17, and 0 and 1,
/// and of its odd ones, in 14 and 15, 10 and 11, 4 and 5, and 2 and 3, with √½ in 18. They come to stand in 6 and 7, 2 and
/// 3, 14 and 15, 4 and 5, 12 and 13, 8 and 9, 16 and 17, and 0 and 1.
#[rustfmt::skip] // An output a line.
macro_rules! eighths {
    ($v:tt $one:tt) => {
        concat!(
            vectors!($v
                6 = 12 + 14; 7 = 13 + 15; 12 = 12 - 14 by $one; 13 = 13 - 15 by $one;
                14 = 16 + 5; 15 = 17 - 4; 16 = 16 - 5 by $one; 17 = 17 + 4 by $one;
                4 = 10 + 11; 5 = 11 - 10; 10 = 2 - 3; 11 = 2 + 3;
            ),
            vectors!($v
                2 = 8; 3 = 9; 2 += 4 * 18; 3 += 5 * 18; 8 -= 4 * 18; 9 -= 5 * 18;
                4 = 0; 5 = 1; 4 -= 10 * 18; 5 -= 11 * 18; 0 += 10 * 18; 1 += 11 * 18;
            )
        )
    };
}

/// The butterflies of a later stage's radix on the lanes `$h` bytes on in their blocks, by the registers that a product takes
/// besides its own: those of radix 8 `of 32` registers, or of 16, for which two of its numbers stay in the call for a
/// while. Those of 3 and 5 take the operations of `fft::stages::Odd`. No sum is a fused step, as the products leave the
/// units for these no time.
#[rustfmt::skip] // A step a line.
macro_rules! butterfly {
    (8 of 32: $v:tt $h:literal) => {
        concat!(
            taken!(block $v $h, near 0: 0 1),
            product!($v $h, 1 near 1: 2 3 by 16 17 20),
            product!($v $h, 2 near 2: 4 5 by 16 17 20),
            product!($v $h, 3 near 3: 6 7 by 16 17 20),
            product!($v $h, 4 far 0: 8 9 by 16 17 20),
            product!($v $h, 5 far 1: 10 11 by 16 17 20),
            product!($v $h, 6 far 2: 12 13 by 16 17 20),
            product!($v $h, 7 far 3: 14 15 by 16 17 20),
            four!($v 0 1, 4 5, 8 9, 12 13 by 16 17 none),
            four!($v 2 3, 6 7, 10 11, 14 15 by 4 5 none),
            eighths!($v none),
            given!($v $h, 0: 6 7),
            given!($v $h, 1: 2 3),
            given!($v $h, 2: 14 15),
            given!($v $h, 3: 4 5),
            given!($v $h, 4: 12 13),
            given!($v $h, 5: 8 9),
            given!($v $h, 6: 16 17),
            given!($v $h, 7: 0 1)
        )
    };
    (8 of 16: $v:tt $h:literal) => {
        concat!(
            taken!(block $v $h, near 0: 0 1),
            product!($v $h, 2 near 2: 4 5 by 14 15 2),
            product!($v $h, 4 far 0: 8 9 by 14 15 2),
            product!($v $h, 6 far 2: 12 13 by 14 15 2),
            four!($v 0 1, 4 5, 8 9, 12 13 by 14 15 none),
            vectors!($v [at!(kept 0)] = 8; [at!(kept 1)] = 9; [at!(kept 2)] = 0; [at!(kept 3)] = 1;),
            product!($v $h, 1 near 1: 2 3 by 0 1 6),
            product!($v $h, 5 far 1: 10 11 by 0 1 6),
            product!($v $h, 3 near 3: 6 7 by 0 1 8),
            product!($v $h, 7 far 3: 8 9 by 0 1 none),
            four!($v 2 3, 6 7, 10 11, 8 9 by 0 1 none),
            vectors!($v 4 = 12 + 8; 5 = 13 + 9; 12 = 12 - 8; 13 = 13 - 9;),
            given!($v $h, 0: 4 5),
            given!($v $h, 4: 12 13),
            vectors!($v 4 = 14 + 1; 5 = 15 - 0; 14 = 14 - 1; 15 = 15 + 0;),
            given!($v $h, 2: 4 5),
            given!($v $h, 6: 14 15),
            "vbroadcastsd ", $v, "15, [", at!(half), "]\n",
            vectors!($v
                4 = 10 + 11; 5 = 11 - 10; 6 = 2 - 3; 7 = 2 + 3;
                8 = [at!(kept 0)]; 9 = [at!(kept 1)]; 0 = 8; 1 = 9;
                0 += 4 * 15; 1 += 5 * 15; 8 -= 4 * 15; 9 -= 5 * 15;
            ),
            given!($v $h, 1: 0 1),
            given!($v $h, 5: 8 9),
            vectors!($v
                8 = [at!(kept 2)]; 9 = [at!(kept 3)]; 2 = 8; 3 = 9;
                2 -= 6 * 15; 3 -= 7 * 15; 8 += 6 * 15; 9 += 7 * 15;
            ),
            given!($v $h, 3: 2 3),
            given!($v $h, 7: 8 9)
        )
    };
    (4: $v:tt $h:literal by $x:tt $y:tt $w:tt) => {
        concat!(
            taken!(block $v $h, near 0: 0 1),
            product!($v $h, 1 near 1: 2 3 by $x $y $w),
            product!($v $h, 2 far 0: 4 5 by $x $y $w),
            product!($v $h, 3 far 1: 6 7 by $x $y $w),
            four!($v 0 1, 2 3, 4 5, 6 7 by 8 9 none),
            given!($v $h, 0: 6 7),
            given!($v $h, 1: 4 5),
            given!($v $h, 2: 8 9),
            given!($v $h, 3: 0 1)
        )
    };
    (2: $v:tt $h:literal by $x:tt $y:tt $w:tt) => {
        concat!(
            taken!(block $v $h, near 0: 0 1),
            product!($v $h, 1 far 0: 2 3 by $x $y $w),
            vectors!($v 4 = 0 + 2; 5 = 1 + 3; 0 = 0 - 2; 1 = 1 - 3;),
            given!($v $h, 0: 4 5),
            given!($v $h, 1: 0 1)
        )
    };
    // The cosine and the sine in registers of their own.
    (3: $v:tt $h:literal by $x:tt $y:tt $w:tt, $cosine:tt $sine:tt) => {
        concat!(
            taken!(block $v $h, near 0: 0 1),
            product!($v $h, 1 near 1: 2 3 by $x $y $w),
            product!($v $h, 2 near 2: 4 5 by $x $y $w),
            vectors!($v
                6 = 2 + 4; 7 = 3 + 5; 2 = 2 - 4; 3 = 3 - 5;
                4 = 0 + 6; 5 = 1 + 7;
            ),
            given!($v $h, 0: 4 5),
            vectors!($v
                0 += 6 * $cosine; 1 += 7 * $cosine; 2 = 2 * $sine; 3 = 3 * $sine;
                6 = 0 + 3; 7 = 1 - 2; 0 = 0 - 3; 1 = 1 + 2;
            ),
            given!($v $h, 1: 6 7),
            given!($v $h, 2: 0 1)
        )
    };
    // The cosines of one fifth of a turn, of two and of four, and the sines, each a register or a place in memory.
    (5: $v:tt $h:literal by $x:tt $y:tt $w:tt, $c1:tt $c2:tt $c4:tt $s1:tt $s2:tt $s4:tt) => {
        concat!(
            taken!(block $v $h, near 0: 0 1),
            product!($v $h, 1 near 1: 2 3 by $x $y $w),
            product!($v $h, 2 near 2: 4 5 by $x $y $w),
            product!($v $h, 3 near 3: 6 7 by $x $y $w),
            product!($v $h, 4 near 4: 8 9 by $x $y $w),
            // The sums, a₁ in 10 and 11, and a₂ in 12 and 13; the differences, b₁ in 2 and 3, and b₂ in 4 and 5.
            vectors!($v
                10 = 2 + 8; 11 = 3 + 9; 2 = 2 - 8; 3 = 3 - 9;
                12 = 4 + 6; 13 = 5 + 7; 4 = 4 - 6; 5 = 5 - 7;
                6 = 0 + 10; 7 = 1 + 11; 6 = 6 + 12; 7 = 7 + 13;
            ),
            given!($v $h, 0: 6 7),
            vectors!($v
                6 = 0; 7 = 1; 8 = 2 * $s1; 9 = 3 * $s1;
                6 += 10 * $c1; 7 += 11 * $c1; 8 += 4 * $s2; 9 += 5 * $s2;
                6 += 12 * $c2; 7 += 13 * $c2;
                14 = 6 + 9; 15 = 7 - 8; 6 = 6 - 9; 7 = 7 + 8;
            ),
            given!($v $h, 1: 14 15),
            given!($v $h, 4: 6 7),
            vectors!($v
                2 = 2 * $s2; 3 = 3 * $s2; 0 += 10 * $c2; 1 += 11 * $c2;
                2 += 4 * $s4; 3 += 5 * $s4; 0 += 12 * $c4; 1 += 13 * $c4;
                14 = 0 + 3; 15 = 1 - 2; 0 = 0 - 3; 1 = 1 + 2;
            ),
            given!($v $h, 2: 14 15),
            given!($v $h, 3: 0 1)
        )
    };
}

/// Half of the outputs of eight butterflies in vectors of 8, a register each, into eight blocks, `$at` bytes on in them:
/// those of each lane into the block of its butterfly, which the lane's place in the list says.
#[rustfmt::skip] // A step a line.
macro_rules! turned_8 {
    ($at:literal, ($o:literal $p:literal $q:literal $r:literal $s:literal $t:literal $u:literal $w:literal):
        $a:tt $b:tt $c:tt $d:tt $e:tt $f:tt $g:tt $h:tt) => {
        concat!(
            "vunpcklpd zmm20, zmm", $a, ", zmm", $b, "\nvunpckhpd zmm21, zmm", $a, ", zmm", $b, "\n",
            "vunpcklpd zmm22, zmm", $c, ", zmm", $d, "\nvunpckhpd zmm23, zmm", $c, ", zmm", $d, "\n",
            "vunpcklpd zmm24, zmm", $e, ", zmm", $f, "\nvunpckhpd zmm25, zmm", $e, ", zmm", $f, "\n",
            "vunpcklpd zmm26, zmm", $g, ", zmm", $h, "\nvunpckhpd zmm27, zmm", $g, ", zmm", $h, "\n",
            // Two of a lane's four pairs of numbers, with those of another lane: 0 and 4, 2 and 6, and so on.
            "vshuff64x2 zmm", $a, ", zmm20, zmm22, 0x88\nvshuff64x2 zmm", $b, ", zmm20, zmm22, 0xdd\n",
            "vshuff64x2 zmm", $c, ", zmm24, zmm26, 0x88\nvshuff64x2 zmm", $d, ", zmm24, zmm26, 0xdd\n",
            "vshuff64x2 zmm", $e, ", zmm21, zmm23, 0x88\nvshuff64x2 zmm", $f, ", zmm21, zmm23, 0xdd\n",
            "vshuff64x2 zmm", $g, ", zmm25, zmm27, 0x88\nvshuff64x2 zmm", $h, ", zmm25, zmm27, 0xdd\n",
            "vshuff64x2 zmm20, zmm", $a, ", zmm", $c, ", 0x88\nvshuff64x2 zmm24, zmm", $a, ", zmm", $c, ", 0xdd\n",
            "vshuff64x2 zmm21, zmm", $e, ", zmm", $g, ", 0x88\nvshuff64x2 zmm25, zmm", $e, ", zmm", $g, ", 0xdd\n",
            "vshuff64x2 zmm22, zmm", $b, ", zmm", $d, ", 0x88\nvshuff64x2 zmm26, zmm", $b, ", zmm", $d, ", 0xdd\n",
            "vshuff64x2 zmm23, zmm", $f, ", zmm", $h, ", 0x88\nvshuff64x2 zmm27, zmm", $f, ", zmm", $h, ", 0xdd\n",
            "vmovupd [rdx + 128*", $o, " + ", $at, "], zmm20\nvmovupd [rdx + 128*", $p, " + ", $at, "], zmm21\n",
            "vmovupd [rdx + 128*", $q, " + ", $at, "], zmm22\nvmovupd [rdx + 128*", $r, " + ", $at, "], zmm23\n",
            "vmovupd [rdx + 128*", $s, " + ", $at, "], zmm24\nvmovupd [rdx + 128*", $t, " + ", $at, "], zmm25\n",
            "vmovupd [rdx + 128*", $u, " + ", $at, "], zmm26\nvmovupd [rdx + 128*", $w, " + ", $at, "], zmm27\n"
        )
    };
}

/// The same by a shuffle less for each register, for processors that take shuffles of 512 bits at one port alone: the second
/// exchange brings four numbers of one lane together in each half of a vector, by vpermt2pd with the places in zmm28 and zmm29,
/// and the halves go to their blocks apart, the upper ones by vextractf64x4, which takes the units for stores alone there. The
/// two halves of a cache line are written one after the other.
#[rustfmt::skip] // A step a line.
macro_rules! turned_8h {
    ($at:literal, ($o:literal $p:literal $q:literal $r:literal $s:literal $t:literal $u:literal $w:literal):
        $a:tt $b:tt $c:tt $d:tt $e:tt $f:tt $g:tt $h:tt) => {
        concat!(
            "vunpcklpd zmm20, zmm", $a, ", zmm", $b, "\nvunpckhpd zmm21, zmm", $a, ", zmm", $b, "\n",
            "vunpcklpd zmm22, zmm", $c, ", zmm", $d, "\nvunpckhpd zmm23, zmm", $c, ", zmm", $d, "\n",
            "vunpcklpd zmm24, zmm", $e, ", zmm", $f, "\nvunpckhpd zmm25, zmm", $e, ", zmm", $f, "\n",
            "vunpcklpd zmm26, zmm", $g, ", zmm", $h, "\nvunpckhpd zmm27, zmm", $g, ", zmm", $h, "\n",
            // Lanes 0 and 4, and 2 and 6, of the first four outputs and of the last four; then lanes 1 and 5, and 3 and 7.
            "vmovapd zmm", $a, ", zmm20\nvpermt2pd zmm", $a, ", zmm28, zmm22\nvpermt2pd zmm20, zmm29, zmm22\n",
            "vmovapd zmm", $b, ", zmm24\nvpermt2pd zmm", $b, ", zmm28, zmm26\nvpermt2pd zmm24, zmm29, zmm26\n",
            "vmovapd zmm", $c, ", zmm21\nvpermt2pd zmm", $c, ", zmm28, zmm23\nvpermt2pd zmm21, zmm29, zmm23\n",
            "vmovapd zmm", $d, ", zmm25\nvpermt2pd zmm", $d, ", zmm28, zmm27\nvpermt2pd zmm25, zmm29, zmm27\n",
            "vmovupd [rdx + 128*", $o, " + ", $at, "], ymm", $a, "\nvmovupd [rdx + 128*", $o, " + ", $at, " + 32], ymm", $b, "\n",
            "vextractf64x4 [rdx + 128*", $s, " + ", $at, "], zmm", $a, ", 1\nvextractf64x4 [rdx + 128*", $s, " + ", $at, " + 32], zmm", $b, ", 1\n",
            "vmovupd [rdx + 128*", $q, " + ", $at, "], ymm20\nvmovupd [rdx + 128*", $q, " + ", $at, " + 32], ymm24\n",
            "vextractf64x4 [rdx + 128*", $u, " + ", $at, "], zmm20, 1\nvextractf64x4 [rdx + 128*", $u, " + ", $at, " + 32], zmm24, 1\n",
            "vmovupd [rdx + 128*", $p, " + ", $at, "], ymm", $c, "\nvmovupd [rdx + 128*", $p, " + ", $at, " + 32], ymm", $d, "\n",
            "vextractf64x4 [rdx + 128*", $t, " + ", $at, "], zmm", $c, ", 1\nvextractf64x4 [rdx + 128*", $t, " + ", $at, " + 32], zmm", $d, ", 1\n",
            "vmovupd [rdx + 128*", $r, " + ", $at, "], ymm21\nvmovupd [rdx + 128*", $r, " + ", $at, " + 32], ymm25\n",
            "vextractf64x4 [rdx + 128*", $w, " + ", $at, "], zmm21, 1\nvextractf64x4 [rdx + 128*", $w, " + ", $at, " + 32], zmm25, 1\n"
        )
    };
}

/// The same of four butterflies in vectors of 4, for half of the outputs of each part, by two registers more: `$insert` puts
/// two low halves side by side, and `$high` by `$both` two high ones.
#[rustfmt::skip] // A step a line.
macro_rules! turned_4 {
    ($insert:literal $high:literal $both:literal $at:literal, ($o:literal $p:literal $q:literal $r:literal):
        $a:tt $b:tt $c:tt $d:tt by $t:tt $u:tt) => {
        concat!(
            "vunpcklpd ymm", $t, ", ymm", $a, ", ymm", $b, "\nvunpckhpd ymm", $a, ", ymm", $a, ", ymm", $b, "\n",
            "vunpcklpd ymm", $u, ", ymm", $c, ", ymm", $d, "\nvunpckhpd ymm", $c, ", ymm", $c, ", ymm", $d, "\n",
            $insert, " ymm", $b, ", ymm", $t, ", xmm", $u, ", 1\n",
            $insert, " ymm", $d, ", ymm", $a, ", xmm", $c, ", 1\n",
            $high, " ymm", $t, ", ymm", $t, ", ymm", $u, ", ", $both, "\n",
            $high, " ymm", $a, ", ymm", $a, ", ymm", $c, ", ", $both, "\n",
            "vmovupd [rdx + 128*", $o, " + ", $at, "], ymm", $b, "\n",
            "vmovupd [rdx + 128*", $p, " + ", $at, "], ymm", $d, "\n",
            "vmovupd [rdx + 128*", $q, " + ", $at, "], ymm", $t, "\n",
            "vmovupd [rdx + 128*", $r, " + ", $at, "], ymm", $a, "\n"
        )
    };
}

/// The ones that the first stage on vectors of 256 bits takes from a register, where its sums are fused steps.
macro_rules! ones {
    (none) => {
        ""
    };
    ($r:tt) => {
        concat!("vmovapd ymm", $r, ", [", at!(one), "]\n")
    };
}

/// The first stage's butterflies of radix 8, as many as a vector has lanes, whose inputs take no twiddles: `$inputs` how
/// they lie, and in the list which butterfly's numbers each lane then holds. There are few products, so that the units for
/// these take a part of the sums, and the shuffles find room in the others.
#[rustfmt::skip] // A step a line.
macro_rules! first_butterflies {
    (zmm $inputs:ident $to:tt $one:tt) => {
        concat!(
            first_butterflies!(held "zmm" $inputs $one),
            turned_8!(0, $to: 6 2 14 4 12 8 16 0),
            turned_8!(64, $to: 7 3 15 5 13 9 17 1)
        )
    };
    (zmm halves $inputs:ident $to:tt $one:tt) => {
        concat!(
            first_butterflies!(held "zmm" $inputs $one),
            turned_8h!(0, $to: 6 2 14 4 12 8 16 0),
            turned_8h!(64, $to: 7 3 15 5 13 9 17 1)
        )
    };
    (ymm of 32, $inputs:ident $to:tt) => {
        concat!(
            first_butterflies!(held "ymm" $inputs 19),
            turned_4!("vinsertf32x4" "vshuff64x2" 3 0, $to: 6 2 14 4 by 20 21),
            turned_4!("vinsertf32x4" "vshuff64x2" 3 32, $to: 12 8 16 0 by 20 21),
            turned_4!("vinsertf32x4" "vshuff64x2" 3 64, $to: 7 3 15 5 by 20 21),
            turned_4!("vinsertf32x4" "vshuff64x2" 3 96, $to: 13 9 17 1 by 20 21)
        )
    };
    (held $v:tt $inputs:ident $one:tt) => {
        concat!(
            taken!($inputs $v, near 0: 0 1),
            taken!($inputs $v, near 1: 2 3),
            taken!($inputs $v, near 2: 4 5),
            taken!($inputs $v, near 3: 6 7),
            taken!($inputs $v, far 0: 8 9),
            taken!($inputs $v, far 1: 10 11),
            taken!($inputs $v, far 2: 12 13),
            taken!($inputs $v, far 3: 14 15),
            four!($v 0 1, 4 5, 8 9, 12 13 by 16 17 $one),
            four!($v 2 3, 6 7, 10 11, 14 15 by 4 5 $one),
            eighths!($v $one)
        )
    };
    // Of the numbers of a butterfly, eight stay in the call for a while.
    // The sums of the first half as fused steps by 1 in register 7, or by `none` additions, and those of the second half by 1
    // in the call.
    (ymm of 16, $inputs:ident $to:tt, $one:tt $memory:tt) => {
        concat!(
            ones!($one),
            taken!($inputs "ymm", near 0: 0 1),
            taken!($inputs "ymm", near 2: 4 5),
            taken!($inputs "ymm", far 0: 8 9),
            taken!($inputs "ymm", far 2: 12 13),
            four!("ymm" 0 1, 4 5, 8 9, 12 13 by 14 15 $one),
            vectors!("ymm" [at!(kept 0)] = 8; [at!(kept 1)] = 9; [at!(kept 2)] = 0; [at!(kept 3)] = 1;),
            taken!($inputs "ymm", near 1: 2 3),
            taken!($inputs "ymm", near 3: 6 7),
            taken!($inputs "ymm", far 1: 10 11),
            taken!($inputs "ymm", far 3: 8 9),
            four!("ymm" 2 3, 6 7, 10 11, 8 9 by 0 1 $memory),
            vectors!("ymm"
                4 = 12 + 8; 5 = 13 + 9; 12 = 12 - 8 by $memory; 13 = 13 - 9 by $memory;
                6 = 14 + 1; 7 = 15 - 0; 14 = 14 - 1 by $memory; 15 = 15 + 0 by $memory;
                [at!(kept 4)] = 12; [at!(kept 5)] = 13; [at!(kept 6)] = 14; [at!(kept 7)] = 15;
            ),
            "vbroadcastsd ymm15, [", at!(half), "]\n",
            vectors!("ymm"
                0 = 10 + 11; 1 = 11 - 10; 8 = 2 - 3; 9 = 2 + 3;
                12 = [at!(kept 0)]; 13 = [at!(kept 1)]; 10 = 12; 11 = 13;
                10 += 0 * 15; 11 += 1 * 15; 12 -= 0 * 15; 13 -= 1 * 15; 0 = 12; 1 = 13;
            ),
            vectors!("ymm"
                12 = [at!(kept 2)]; 13 = [at!(kept 3)]; 2 = 12; 3 = 13;
                2 -= 8 * 15; 3 -= 9 * 15; 12 += 8 * 15; 13 += 9 * 15; 8 = 12; 9 = 13;
            ),
            turned_4!("vinsertf128" "vperm2f128" 0x31 0, $to: 4 10 6 2 by 12 13),
            turned_4!("vinsertf128" "vperm2f128" 0x31 64, $to: 5 11 7 3 by 12 13),
            vectors!("ymm" 4 = [at!(kept 4)]; 5 = [at!(kept 5)]; 6 = [at!(kept 6)]; 7 = [at!(kept 7)];),
            turned_4!("vinsertf128" "vperm2f128" 0x31 32, $to: 4 0 6 8 by 12 13),
            turned_4!("vinsertf128" "vperm2f128" 0x31 96, $to: 5 1 7 9 by 12 13)
        )
    };
}

/// The kernel of the first stage: `$enter` before all else, as it may take any register that the turns are to take, and
/// the turns, each of as many butterflies as the vectors have lanes, whose numbers of each input take so many bytes.
macro_rules! first_stage {
    ($name:ident: $enter:expr, $lanes:literal $bytes:literal, $body:expr) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const stages::Call) {
            naked_asm!(
                $enter,
                "mov rsi, [rdi]",
                "mov r8, [rdi + 8]",
                "mov rdx, [rdi + 16]",
                "mov rax, [rdi + 40]",
                "mov rcx, [rdi + 64]",
                "lea r10, [rax + 2*rax]",
                "lea r11, [rsi + 4*rax]",
                "lea r9, [r8 + 4*rax]",
                ".p2align 5",
                "2:",
                $body,
                concat!("add rsi, ", $bytes),
                concat!("add r11, ", $bytes),
                concat!("add r8, ", $bytes),
                concat!("add r9, ", $bytes),
                concat!("add rdx, 128*", $lanes),
                "dec rcx",
                "jnz 2b",
                "vzeroupper",
                "ret",
            )
        }
    };
}

/// The kernel of a later stage of radix R: `$enter` before its groups, and `$body` for each block.
macro_rules! later_stage {
    ($name:ident: $enter:expr, $radix:literal, $body:expr) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const stages::Call) {
            naked_asm!(
                "mov [rdi + 80], rbx",
                "mov [rdi + 88], rbp",
                "mov [rdi + 96], r12",
                "mov [rdi + 104], r13",
                "mov [rdi + 112], r14",
                "mov [rdi + 120], r15",
                "mov rsi, [rdi]",
                "mov r8, [rdi + 16]",
                "mov r9, [rdi + 24]",
                "mov rax, [rdi + 40]",
                "mov rbx, [rdi + 48]",
                "mov r14, [rdi + 56]",
                "lea r10, [rax + 2*rax]",
                "mov r11, [rdi + 8]",
                "lea rbp, [rbx + 2*rbx]",
                "lea r12, [r8 + 4*rbx]",
                "lea r13, [r9 + 4*rbx]",
                concat!("imul r15, rbx, ", $radix, " - 1"),
                $enter,
                "2:",
                "mov rdx, [rdi + 32]",
                "mov rcx, [rdi + 64]",
                ".p2align 5",
                "3:",
                $body,
                "add rsi, 128",
                "add r11, 128",
                concat!("add rdx, 128*(", $radix, " - 1)"),
                "add r8, r14",
                "add r9, r14",
                "add r12, r14",
                "add r13, r14",
                "dec rcx",
                "jnz 3b",
                "add r8, r15",
                "add r9, r15",
                "add r12, r15",
                "add r13, r15",
                "dec qword ptr [rdi + 72]",
                "jnz 2b",
                "mov rbx, [rdi + 80]",
                "mov rbp, [rdi + 88]",
                "mov r12, [rdi + 96]",
                "mov r13, [rdi + 104]",
                "mov r14, [rdi + 112]",
                "mov r15, [rdi + 120]",
                "vzeroupper",
                "ret",
            )
        }
    };
}

/// Constants, each into all lanes of a register: √½ and 1 for the first stage, or the masks that its blends take; and those
/// of an odd radix, the cosines of its
/// fractions of a turn and then their sines, from where the call says, for radix 5 in 16 registers into the call.
#[rustfmt::skip] // A constant a line.
macro_rules! constants {
    ($v:tt first) => {
        concat!("vbroadcastsd ", $v, "18, [", at!(half), "]\nvbroadcastsd ", $v, "19, [", at!(one), "]\n")
    };
    // √½, the places that the second exchange of the outputs takes where their halves are written apart, and the masks of
    // the lanes that blends take: the odd ones and the even ones.
    ("zmm" blends halves) => {
        concat!(
            "vbroadcastsd zmm18, [", at!(half), "]\nvmovdqu64 zmm28, [", at!(exchanges), "]\nvmovdqu64 zmm29, [", at!(exchanges), " + 64]\n",
            "mov eax, 0xaa\nkmovw k5, eax\nmov eax, 0x55\nkmovw k6, eax\n"
        )
    };
    (kept: $($r:literal = $k:literal)+) => {
        concat!("mov rcx, [rdi + 392]\n", $("vbroadcastsd ymm0, [rcx + 8*", $k, "]\nvmovupd [", at!(kept $r), "], ymm0\n",)+)
    };
    ($v:tt: $($r:literal = $k:literal)+) => {
        concat!("mov rcx, [rdi + 392]\n", $("vbroadcastsd ", $v, $r, ", [rcx + 8*", $k, "]\n",)+)
    };
}

/// The kernels of the stages for one kind of vectors, in a module of their own.
#[rustfmt::skip] // A kernel a line.
macro_rules! butterflies {
    ($module:ident: zmm) => {
        butterflies! {
            $module 8:
            first_stage!(apart: constants!("zmm" first), 8 64, first_butterflies!(zmm apart (0 1 2 3 4 5 6 7) 19));
            first_stage!(pairs: constants!("zmm" first), 8 128, first_butterflies!(zmm pairs (0 4 1 5 2 6 3 7) 19));
            later_stage!(eight: concat!("vbroadcastsd zmm18, [", at!(half), "]"), 8, butterfly!(8 of 32: "zmm" 0));
            later_stage!(four: "", 4, butterfly!(4: "zmm" 0 by 16 17 20));
            later_stage!(two: "", 2, butterfly!(2: "zmm" 0 by 16 17 20));
            later_stage!(three: constants!("zmm": 22 = 1 23 = 4), 3, butterfly!(3: "zmm" 0 by 16 17 20, 22 23));
            later_stage!(five: constants!("zmm": 22 = 1 23 = 2 24 = 4 25 = 6 26 = 7 27 = 9), 5, butterfly!(5: "zmm" 0 by 16 17 20, 22 23 24 25 26 27));
        }
    };
    ($module:ident: ymm of 32) => {
        butterflies! {
            $module 4:
            first_stage!(apart: constants!("ymm" first), 4 32, first_butterflies!(ymm of 32, apart (0 1 2 3)));
            first_stage!(pairs: constants!("ymm" first), 4 64, first_butterflies!(ymm of 32, blends (0 2 1 3)));
            later_stage!(eight: concat!("vbroadcastsd ymm18, [", at!(half), "]"), 8, concat!(butterfly!(8 of 32: "ymm" 0), butterfly!(8 of 32: "ymm" 32)));
            later_stage!(four: "", 4, concat!(butterfly!(4: "ymm" 0 by 16 17 20), butterfly!(4: "ymm" 32 by 16 17 20)));
            later_stage!(two: "", 2, concat!(butterfly!(2: "ymm" 0 by 16 17 20), butterfly!(2: "ymm" 32 by 16 17 20)));
            later_stage!(three: constants!("ymm": 22 = 1 23 = 4), 3, concat!(butterfly!(3: "ymm" 0 by 16 17 20, 22 23), butterfly!(3: "ymm" 32 by 16 17 20, 22 23)));
            later_stage!(five: constants!("ymm": 22 = 1 23 = 2 24 = 4 25 = 6 26 = 7 27 = 9), 5, concat!(
                butterfly!(5: "ymm" 0 by 16 17 20, 22 23 24 25 26 27),
                butterfly!(5: "ymm" 32 by 16 17 20, 22 23 24 25 26 27)
            ));
        }
    };
    // The first stage alone, its sums by additions.
    ($module:ident: ymm of 16 by additions) => {
        butterflies! {
            first $module 4:
            first_stage!(apart: "", 4 32, first_butterflies!(ymm of 16, apart (0 1 2 3), none none));
            first_stage!(pairs: "", 4 64, first_butterflies!(ymm of 16, blends (0 2 1 3), none none));
        }
    };
    ($module:ident: ymm of 16) => {
        butterflies! {
            $module 4:
            first_stage!(apart: "", 4 32, first_butterflies!(ymm of 16, apart (0 1 2 3), 7 [at!(one)]));
            first_stage!(pairs: "", 4 64, first_butterflies!(ymm of 16, blends (0 2 1 3), 7 [at!(one)]));
            later_stage!(eight: "", 8, concat!(butterfly!(8 of 16: "ymm" 0), butterfly!(8 of 16: "ymm" 32)));
            later_stage!(four: "", 4, concat!(butterfly!(4: "ymm" 0 by 14 15 13), butterfly!(4: "ymm" 32 by 14 15 13)));
            later_stage!(two: "", 2, concat!(butterfly!(2: "ymm" 0 by 14 15 13), butterfly!(2: "ymm" 32 by 14 15 13)));
            later_stage!(three: constants!("ymm": 12 = 1 13 = 4), 3, concat!(butterfly!(3: "ymm" 0 by 14 15 11, 12 13), butterfly!(3: "ymm" 32 by 14 15 11, 12 13)));
            later_stage!(five: constants!(kept: 0 = 1 1 = 2 2 = 4 3 = 6 4 = 7 5 = 9), 5, concat!(
                butterfly!(5: "ymm" 0 by 14 15 13, [at!(kept 0)] [at!(kept 1)] [at!(kept 2)] [at!(kept 3)] [at!(kept 4)] [at!(kept 5)]),
                butterfly!(5: "ymm" 32 by 14 15 13, [at!(kept 0)] [at!(kept 1)] [at!(kept 2)] [at!(kept 3)] [at!(kept 4)] [at!(kept 5)])
            ));
        }
    };
    // The first stage alone, for Intel's processors from Sapphire Rapids on, which take shuffles of 512 bits in one unit: the
    // pairs by blends, and the sums by additions alone, which the units for shuffles are busy with fewer of.
    // The first stage of pairs alone, for processors that take shuffles of 512 bits at one port alone: it takes them apart by
    // blends, its sums by additions, and writes the halves of its vectors apart. Of two arrays, such a stage made complex
    // transforms of 64 and 1024 numbers take from 1.02 to 1.07 times as long on Emerald Rapids and Granite Rapids, where the
    // next stage reads back blocks soon after they are written, which a read of 512 bits cannot take from two writes of 256
    // bits on their way to the cache; that of `zmm` serves there.
    ($module:ident: zmm pairs for one shuffle) => {
        mod $module {
            use core::arch::naked_asm;

            use super::super::stages;

            first_stage!(pairs: constants!("zmm" blends halves), 8 128, first_butterflies!(zmm halves blends (0 4 1 5 2 6 3 7) none));

            /// The kernel.
            pub const PAIRS: unsafe extern "sysv64" fn(*const stages::Call) = pairs;
        }
    };
    (first $module:ident $lanes:literal: $($kernel:item)+) => {
        mod $module {
            use core::arch::naked_asm;

            use super::super::stages;

            $($kernel)+

            pub const FIRST: stages::First = stages::First { apart, pairs, together: $lanes, least: $lanes };
        }
    };
    ($module:ident $lanes:literal: $($kernel:item)+) => {
        mod $module {
            use core::arch::naked_asm;

            use super::super::stages;

            $($kernel)+

            pub const FIRST: stages::First = stages::First { apart, pairs, together: $lanes, least: $lanes };
            pub const LATER: stages::Later =
                [None, None, Some(two), Some(three), Some(four), Some(five), None, None, Some(eight)];
        }
    };
}
