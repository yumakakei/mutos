// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the kernels for x86-64 are written with: instructions on vectors of 256 bits or of 512, and the steps that several
//! functions share. One text serves both widths, `ymm` with AVX2 and FMA and `zmm` with AVX-512.
//!
//! A kernel takes its values in batches of up to eight vectors, and a batch in several passes, each of which goes over all
//! its vectors and leaves in memory what the next one takes. In one pass, what waits for the numbers of a table would fill
//! the processor's schedulers, while units that could compute stand idle.
//!
//! rdi is the end of a batch's values, whose place the results take, and rsi how many bytes of values come after it; rdx
//! the numbers ([`Numbers`](crate::numbers::Numbers)); rcx the end of the first of six rows of memory of a batch's
//! length each; and r8 how far the vector at hand lies from these ends, below 0. rax, r9, r10 and r11 tell rows of a table.

/// An instruction on registers of the vectors `$v`, told by their numbers. The last may be a constant in brackets, told by
/// its place among those of the numbers.
macro_rules! on {
    ($v:ident $name:literal $d:literal, $a:literal, $b:literal) => {
        concat!(
            $name,
            " ",
            stringify!($v),
            $d,
            ", ",
            stringify!($v),
            $a,
            ", ",
            stringify!($v),
            $b,
            "\n"
        )
    };
    (ymm $name:literal $d:literal, $a:literal, [$k:literal]) => {
        concat!($name, " ymm", $d, ", ymm", $a, ", [rdx + 32*", $k, "]\n")
    };
    (zmm $name:literal $d:literal, $a:literal, [$k:literal]) => {
        concat!(
            $name,
            " zmm",
            $d,
            ", zmm",
            $a,
            ", qword ptr [rdx + 32*",
            $k,
            "]{{1to8}}\n"
        )
    };
}

/// A shift by `$n` places.
macro_rules! shift {
    ($v:ident $name:literal $d:literal, $a:literal, $n:literal) => {
        concat!($name, " ", stringify!($v), $d, ", ", stringify!($v), $a, ", ", $n, "\n")
    };
}

/// A register or a constant, copied.
macro_rules! copy {
    ($v:ident $d:literal, $a:literal) => {
        concat!("vmovapd ", stringify!($v), $d, ", ", stringify!($v), $a, "\n")
    };
    ($v:ident $d:literal, [$k:literal]) => {
        concat!("vbroadcastsd ", stringify!($v), $d, ", [rdx + 32*", $k, "]\n")
    };
}

/// Several constants, each into a register.
macro_rules! constants {
    ($v:ident $($d:literal: $k:literal),+ $(,)?) => { concat!($(copy!($v $d, [$k])),+) };
}

/// The values at hand into a register, and results into their place.
macro_rules! values {
    ($v:ident $d:literal) => {
        concat!("vmovupd ", stringify!($v), $d, ", [rdi + r8]\n")
    };
}
macro_rules! results {
    ($v:ident $d:literal) => {
        concat!("vmovupd [rdi + r8], ", stringify!($v), $d, "\n")
    };
}

/// A register into one of the rows of memory, and back.
macro_rules! keep {
    (ymm $row:literal, $a:literal) => {
        concat!("vmovapd [rcx + r8 + 256*", $row, "], ymm", $a, "\n")
    };
    (zmm $row:literal, $a:literal) => {
        concat!("vmovapd [rcx + r8 + 512*", $row, "], zmm", $a, "\n")
    };
}
macro_rules! take {
    (ymm $d:literal, $row:literal) => {
        concat!("vmovapd ymm", $d, ", [rcx + r8 + 256*", $row, "]\n")
    };
    (zmm $d:literal, $row:literal) => {
        concat!("vmovapd zmm", $d, ", [rcx + r8 + 512*", $row, "]\n")
    };
}

/// A kernel: its first pass over a batch, and those after it. Where the first is followed by a constant in brackets, it has
/// gathered in register 15 the largest numbers of 32 bits, and where one in the upper half of a lane is above the
/// constant's, the kernel ends before the batch. It gives back how many bytes of values are left.
///
/// The kernel of `both` the sine and the cosine takes r8 and r9 as where the results go, in rbx and rbp.
macro_rules! in_passes {
    ($v:ident $($both:ident)?; $first:expr $(, [$limit:literal])?; $($pass:expr),+ $(,)?) => {
        concat!(
            "add rcx, ", span!($v), "\n",
            in_passes!(@begin $v $($both)?),
            "4:\n",
            "mov eax, ", span!($v), "\ncmp rsi, rax\ncmovb rax, rsi\n",
            "add rdi, rax\nsub rsi, rax\n",
            in_passes!(@next $($both)?),
            "neg rax\nmov [rcx + 5*", span!($v), "], rax\nmov r8, rax\n",
            $first,
            "add r8, ", width!($v), "\njnz 2b\n",
            $(above!($v 15, $limit),)?
            $(
                "mov r8, [rcx + 5*", span!($v), "]\n",
                $pass,
                "add r8, ", width!($v), "\njnz 2b\n",
            )+
            "test rsi, rsi\njnz 4b\n",
            "xor eax, eax\n",
            in_passes!(@end $v $($both)?),
            $("5:\n", "sub rsi, [rcx + 5*", span!($v), "]\nmov rax, rsi\nvzeroupper\nret\n", "# ", $limit, "\n",)?
        )
    };
    (@begin $v:ident) => { "" };
    (@begin $v:ident both) => {
        concat!(
            "mov [rcx + 5*", span!($v), " + 8], rbx\nmov [rcx + 5*", span!($v), " + 16], rbp\n",
            "mov rbx, r8\nmov rbp, r9\n",
        )
    };
    (@next) => { "" };
    (@next both) => { "add rbx, rax\nadd rbp, rax\n" };
    (@end $v:ident) => { "vzeroupper\nret\n" };
    (@end $v:ident both) => {
        concat!(
            "mov rbx, [rcx + 5*", span!($v), " + 8]\nmov rbp, [rcx + 5*", span!($v), " + 16]\nvzeroupper\nret\n",
        )
    };
}

/// How many bytes a vector has, and how many a batch.
macro_rules! width {
    (ymm) => {
        "32"
    };
    (zmm) => {
        "64"
    };
}
macro_rules! span {
    (ymm) => {
        "256"
    };
    (zmm) => {
        "512"
    };
}

/// Where a pass's loop begins, after its constants.
macro_rules! pass {
    ($constants:expr; $($step:expr),+ $(,)?) => { concat!($constants, ".p2align 5\n2:\n", $($step),+) };
}

/// On to `5:` where a register has a number in the upper halves of its lanes above that of a constant.
macro_rules! above {
    (ymm $a:literal, $k:literal) => {
        concat!(
            "vpcmpgtd ymm",
            $a,
            ", ymm",
            $a,
            ", [rdx + 32*",
            $k,
            "]\nvmovmskpd eax, ymm",
            $a,
            "\ntest eax, eax\njnz 5f\n"
        )
    };
    (zmm $a:literal, $k:literal) => {
        concat!(
            "vpcmpgtq k1, zmm",
            $a,
            ", qword ptr [rdx + 32*",
            $k,
            "]{{1to8}}\nkortestb k1, k1\njnz 5f\n"
        )
    };
}

/// x less the nearest whole number, in place; `$t` takes that number.
macro_rules! within_a_turn {
    (ymm $x:literal, $t:literal) => {
        concat!("vroundpd ymm", $t, ", ymm", $x, ", 8\n", on!(ymm "vsubpd" $x, $x, $t))
    };
    (zmm $x:literal, $t:literal) => {
        concat!("vrndscalepd zmm", $t, ", zmm", $x, ", 8\n", on!(zmm "vsubpd" $x, $x, $t))
    };
}

/// c₀ + c₁x + c₂x² + ⋯, the coefficients given from the last to the first.
macro_rules! horner {
    ($v:ident $p:literal of $x:literal; $last:tt $($c:tt)+) => {
        concat!(copy!($v $p, $last), $(on!($v "vfmadd213pd" $p, $x, $c),)+)
    };
}

/// `$hi`, a + bc rounded, and `$lo`, what that leaves (`parts::fused_sum`).
macro_rules! fused_sum {
    ($v:ident $hi:literal $lo:literal = $a:literal + $b:literal * $c:tt) => {
        concat!(
            copy!($v $hi, $a),
            on!($v "vfmadd231pd" $hi, $b, $c),
            on!($v "vsubpd" $lo, $a, $hi),
            on!($v "vfmadd231pd" $lo, $b, $c),
        )
    };
}

/// The places of the rows of a table for four lanes from the `$at`th on, from the row of memory `$row`, where the vector
/// lies that has them: units that read memory have time to spare, and those that take a vector apart are those that compute.
macro_rules! places {
    // In the lowest byte, as a multiple of 2, for rows of two numbers.
    ($v:ident byte $row:literal, $at:literal) => { places!(@ $v "byte", $row, $at, "0", "") };
    // In the lowest 16 bits, for rows of four.
    ($v:ident word $row:literal, $at:literal) => { places!(@ $v "word", $row, $at, "0", "") };
    // From bit 45 on, for rows of four, as the first bits of a mantissa.
    ($v:ident mantissa $row:literal, $at:literal) => {
        places!(@ $v "word", $row, $at, "5", "and eax, 0xFE0\nand r9d, 0xFE0\nand r10d, 0xFE0\nand r11d, 0xFE0\n")
    };
    (@ $v:ident $size:literal, $row:literal, $at:literal, $byte:literal, $mask:literal) => {
        concat!(
            "movzx eax, ", $size, " ptr [rcx + r8 + ", $row, "*", span!($v), " + 8*", $at, " + ", $byte, "]\n",
            "movzx r9d, ", $size, " ptr [rcx + r8 + ", $row, "*", span!($v), " + 8*", $at, " + 8 + ", $byte, "]\n",
            "movzx r10d, ", $size, " ptr [rcx + r8 + ", $row, "*", span!($v), " + 8*", $at, " + 16 + ", $byte, "]\n",
            "movzx r11d, ", $size, " ptr [rcx + r8 + ", $row, "*", span!($v), " + 8*", $at, " + 24 + ", $byte, "]\n",
            $mask,
        )
    };
}

/// Two numbers of each of four rows, in the lower lanes and the upper ones of two vectors of 256 bits.
macro_rules! halves {
    ($a:literal $b:literal, $scale:literal, $table:literal, $more:literal) => {
        concat!(
            "vmovupd xmm",
            $a,
            ", [rdx + rax*",
            $scale,
            " + ",
            $table,
            " + ",
            $more,
            "]\n",
            "vmovupd xmm",
            $b,
            ", [rdx + r9*",
            $scale,
            " + ",
            $table,
            " + ",
            $more,
            "]\n",
            "vinsertf128 ymm",
            $a,
            ", ymm",
            $a,
            ", [rdx + r10*",
            $scale,
            " + ",
            $table,
            " + ",
            $more,
            "], 1\n",
            "vinsertf128 ymm",
            $b,
            ", ymm",
            $b,
            ", [rdx + r11*",
            $scale,
            " + ",
            $table,
            " + ",
            $more,
            "], 1\n",
        )
    };
}

/// The two columns of the table of powers at the rows whose places are the lowest bytes of a row of memory.
macro_rules! rows_of_two {
    (ymm $first:literal $second:literal, $row:literal; $t:literal) => {
        concat!(
            places!(ymm byte $row, 0),
            halves!($first $t, 8, "2304", 0),
            on!(ymm "vunpckhpd" $second, $first, $t),
            on!(ymm "vunpcklpd" $first, $first, $t),
        )
    };
    (zmm $first:literal $second:literal, $row:literal; $t:literal) => {
        concat!(
            places!(zmm byte $row, 0),
            halves!($first $t, 8, "2304", 0),
            places!(zmm byte $row, 4),
            "vinsertf64x2 zmm", $first, ", zmm", $first, ", [rdx + rax*8 + 2304], 2\n",
            "vinsertf64x2 zmm", $t, ", zmm", $t, ", [rdx + r9*8 + 2304], 2\n",
            "vinsertf64x2 zmm", $first, ", zmm", $first, ", [rdx + r10*8 + 2304], 3\n",
            "vinsertf64x2 zmm", $t, ", zmm", $t, ", [rdx + r11*8 + 2304], 3\n",
            on!(zmm "vunpckhpd" $second, $first, $t),
            on!(zmm "vunpcklpd" $first, $first, $t),
        )
    };
}

/// The four columns of a table of four, or the first three of them, at the rows whose places are in a row of memory, as
/// `places!` says; with vectors of 256 bits, `again` takes the places that were found last.
macro_rules! rows_of_four {
    (ymm $a:literal $b:literal $c:literal $d:literal, $how:ident $row:literal $table:literal; $t:literal) => {
        concat!(
            rows_of_four!(@ $a $b, $how $row $table; $t),
            halves!($c $t, 1, $table, 16),
            on!(ymm "vunpckhpd" $d, $c, $t),
            on!(ymm "vunpcklpd" $c, $c, $t),
        )
    };
    (ymm $a:literal $b:literal $c:literal, $how:ident $row:literal $table:literal; $t:literal $u:literal) => {
        concat!(
            rows_of_four!(@ $a $b, $how $row $table; $t),
            halves!($c $t, 1, $table, 16),
            on!(ymm "vunpcklpd" $c, $c, $t),
        )
    };
    (@ $a:literal $b:literal, $how:ident $row:literal $table:literal; $t:literal) => {
        concat!(
            rows_of_four!(@places $how $row),
            halves!($a $t, 1, $table, 0),
            on!(ymm "vunpckhpd" $b, $a, $t),
            on!(ymm "vunpcklpd" $a, $a, $t),
        )
    };
    (@places again $row:literal) => { "" };
    (@places $how:ident $row:literal) => { places!(ymm $how $row, 0) };
    (zmm $a:literal $b:literal $c:literal $d:literal, $how:ident $row:literal $table:literal; $t:literal) => {
        concat!(
            rows_of_four!(@@ $a $b $c $d, $how $row $table; $t),
            "vshuff64x2 zmm", $d, ", zmm", $b, ", zmm", $c, ", 0xDD\n",
            "vshuff64x2 zmm", $b, ", zmm", $b, ", zmm", $c, ", 0x88\n",
            "vshuff64x2 zmm", $c, ", zmm", $t, ", zmm", $a, ", 0xDD\n",
            "vshuff64x2 zmm", $a, ", zmm", $t, ", zmm", $a, ", 0x88\n",
        )
    };
    (zmm $a:literal $b:literal $c:literal, $how:ident $row:literal $table:literal; $t:literal $u:literal) => {
        concat!(
            rows_of_four!(@@ $a $b $c $u, $how $row $table; $t),
            "vshuff64x2 zmm", $b, ", zmm", $b, ", zmm", $c, ", 0x88\n",
            "vshuff64x2 zmm", $c, ", zmm", $t, ", zmm", $a, ", 0xDD\n",
            "vshuff64x2 zmm", $a, ", zmm", $t, ", zmm", $a, ", 0x88\n",
        )
    };
    (@@ $a:literal $b:literal $c:literal $d:literal, again $row:literal $table:literal; $t:literal) => {
        rows_of_four!(@@ $a $b $c $d, word $row $table; $t)
    };
    // The odd columns of rows 0 to 3 end in `$b`, those of 4 to 7 in `$c`, and the even ones in `$t` and `$a`.
    (@@ $a:literal $b:literal $c:literal $d:literal, $how:ident $row:literal $table:literal; $t:literal) => {
        concat!(
            places!(zmm $how $row, 0),
            "vmovupd ymm", $b, ", [rdx + rax + ", $table, "]\n",
            "vmovupd ymm", $a, ", [rdx + r9 + ", $table, "]\n",
            "vinsertf64x4 zmm", $b, ", zmm", $b, ", [rdx + r10 + ", $table, "], 1\n",
            "vinsertf64x4 zmm", $a, ", zmm", $a, ", [rdx + r11 + ", $table, "], 1\n",
            places!(zmm $how $row, 4),
            "vmovupd ymm", $c, ", [rdx + rax + ", $table, "]\n",
            "vmovupd ymm", $d, ", [rdx + r9 + ", $table, "]\n",
            "vinsertf64x4 zmm", $c, ", zmm", $c, ", [rdx + r10 + ", $table, "], 1\n",
            "vinsertf64x4 zmm", $d, ", zmm", $d, ", [rdx + r11 + ", $table, "], 1\n",
            on!(zmm "vunpcklpd" $t, $b, $a),
            on!(zmm "vunpckhpd" $b, $b, $a),
            on!(zmm "vunpcklpd" $a, $c, $d),
            on!(zmm "vunpckhpd" $c, $c, $d),
        )
    };
}

/// `$a` where a vector is above a constant, and `$b` elsewhere, into `$d`; or, `zero`, where it is 0.
macro_rules! where_ {
    (ymm $d:literal = $x:literal above [$k:literal]; $a:literal, $b:literal; $t:literal) => {
        concat!(
            "vcmppd ymm", $t, ", ymm", $x, ", [rdx + 32*", $k, "], 14\n",
            "vblendvpd ymm", $d, ", ymm", $b, ", ymm", $a, ", ymm", $t, "\n",
        )
    };
    (zmm $d:literal = $x:literal above [$k:literal]; $a:literal, $b:literal; $t:literal) => {
        concat!(
            "vcmppd k1, zmm", $x, ", qword ptr [rdx + 32*", $k, "]{{1to8}}, 14\n",
            "vblendmpd zmm", $d, "{{k1}}, zmm", $b, ", zmm", $a, "\n",
        )
    };
    (ymm $d:literal = $x:literal zero; $a:literal, $b:literal; $t:literal) => {
        concat!(
            on!(ymm "vxorpd" $t, $t, $t),
            "vcmppd ymm", $t, ", ymm", $x, ", ymm", $t, ", 0\n",
            "vblendvpd ymm", $d, ", ymm", $b, ", ymm", $a, ", ymm", $t, "\n",
        )
    };
    (zmm $d:literal = $x:literal zero; $a:literal, $b:literal; $t:literal) => {
        concat!(
            on!(zmm "vxorpd" $t, $t, $t),
            "vcmppd k1, zmm", $x, ", zmm", $t, ", 0\n",
            "vblendmpd zmm", $d, "{{k1}}, zmm", $b, ", zmm", $a, "\n",
        )
    };
}
