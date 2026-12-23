// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the kernels of the elliptic halfbands' allpass paths ([`super::super::allpasses`]) do with NEON: the pairs of
//! one signal, or of two in two registers.
//!
//! x0 the call, x1 the first signal's inputs, x2 its outputs, x3 the coefficients, x8 the steps, and x9 and x10 the
//! second signal's inputs and outputs; before the first step and after the last one, x4 and x5 hold where the rows of
//! the states lie.

/// The register of a role of the first signal, and that of the second one's.
macro_rules! first_of {
    ("0") => {
        "0"
    };
    ("1") => {
        "1"
    };
    ("2") => {
        "2"
    };
    ("3") => {
        "3"
    };
    ("4") => {
        "4"
    };
    ("5") => {
        "5"
    };
    ("6") => {
        "6"
    };
    ("7") => {
        "7"
    };
    ("8") => {
        "16"
    };
    ("9") => {
        "17"
    };
    ("10") => {
        "18"
    };
    ("11") => {
        "19"
    };
    ("12") => {
        "20"
    };
}
macro_rules! second_of {
    ("0") => {
        "21"
    };
    ("1") => {
        "22"
    };
    ("2") => {
        "23"
    };
    ("3") => {
        "24"
    };
    ("4") => {
        "25"
    };
    ("5") => {
        "26"
    };
    ("6") => {
        "27"
    };
    ("7") => {
        "28"
    };
    ("8") => {
        "29"
    };
    ("9") => {
        "30"
    };
    ("10") => {
        "31"
    };
    ("11") => {
        "8"
    };
    ("12") => {
        "9"
    };
}

/// What one signal and two do alike.
#[rustfmt::skip] // An instruction a line.
macro_rules! any_pairs {
    (ones) => { "ldr x8, [x0, #24]\ncbz x8, 3f\n2:\n" };
    (ones_again) => { "subs x8, x8, #1\nb.ne 2b\n3:\n" };
    (rounds) => { "ldr x8, [x0, #32]\ncbz x8, 5f\n.p2align 4\n4:\n" };
    (rounds_again) => { "subs x8, x8, #1\nb.ne 4b\n5:\n" };
    // A register from another one, and with one lane of a third.
    (move $to:expr, $from:expr) => { concat!("mov v", $to, ".16b, v", $from, ".16b\n") };
    (mixed $lane:literal, $to:expr, $from:expr, $other:expr) => {
        concat!(
            any_pairs!(move $to, $from),
            "mov v", $to, ".d[", $lane, "], v", $other, ".d[", $lane, "]\n",
        )
    };
    (both $r:expr, $from:literal, $at:expr) => {
        concat!("ldr d", $r, ", [", $from, ", #", $at, "]\ndup v", $r, ".2d, v", $r, ".d[0]\n")
    };
}

/// One signal: registers 21 to 26 have the levels' coefficients, and 27 no role.
#[rustfmt::skip] // An instruction a line.
macro_rules! pair_neon {
    (states $n:tt) => { "ldr x4, [x0, #192]\n" };
    (state, $r:tt, $row:tt) => { concat!("ldr q", first_of!($r), ", [x4, #16*", $row, "]\n") };
    (nexts) => { "ldr x4, [x0, #224]\n" };
    (keep, $r:tt, $row:tt) => { concat!("str q", first_of!($r), ", [x4, #16*", $row, "]\n") };
    (enter $n:tt) => { concat!("ldp x1, x2, [x0]\nldr x3, [x0, #16]\n", pair_neon!(rows $n)) };
    (rows 1) => { "ldr q21, [x3]\n" };
    (rows 2) => { concat!(pair_neon!(rows 1), "ldr q22, [x3, #64]\n") };
    (rows 3) => { concat!(pair_neon!(rows 2), "ldr q23, [x3, #64*2]\n") };
    (rows 4) => { concat!(pair_neon!(rows 3), "ldr q24, [x3, #64*3]\n") };
    (rows 5) => { concat!(pair_neon!(rows 4), "ldr q25, [x3, #64*4]\n") };
    (rows 6) => { concat!(pair_neon!(rows 5), "ldr q26, [x3, #64*5]\n") };
    (leave $n:tt) => { "" };
    (row, $r:tt, $at:expr) => { concat!("ldr q", first_of!($r), ", [x0, #", $at, "]\n") };
    (pairs, $r:tt, $at:expr) => { concat!("ldr q", first_of!($r), ", [x1, #", $at, "]\n") };
    (singles, $r:tt, $at:expr) => { any_pairs!(both first_of!($r), "x1", $at) };
    (level $n:tt $l:tt, $y:tt, $d:tt, $x:tt) => { pair_neon!(@level pair_neon!(@row $l), $y, $d, $x) };
    (@level $row:expr, $y:tt, $d:tt, $x:tt) => {
        concat!(
            "fmla v", first_of!($d), ".2d, v", first_of!($x), ".2d, v", $row, ".2d\n",
            "fmls v", first_of!($d), ".2d, v", first_of!($y), ".2d, v", $row, ".2d\n",
        )
    };
    (@row 0) => { "21" };
    (@row 1) => { "22" };
    (@row 2) => { "23" };
    (@row 3) => { "24" };
    (@row 4) => { "25" };
    (@row 5) => { "26" };
    (copy $to:tt, $from:tt) => { any_pairs!(move first_of!($to), first_of!($from)) };
    (aside $n:tt, $from:tt) => { any_pairs!(move "27", first_of!($from)) };
    (back $n:tt, $to:tt) => { any_pairs!(move first_of!($to), "27") };
    (give $n:tt, $r:tt, $at:expr) => { concat!("str q", first_of!($r), ", [x2, #", $at, "]\n") };
    (lane first $n:tt, $d:tt, $x:tt, $at:expr) => {
        concat!(any_pairs!(mixed 0, "27", first_of!($d), first_of!($x)), "str q27, [x2, #", $at, "]\n")
    };
    (lane second $n:tt, $d:tt, $x:tt, $at:expr) => {
        concat!(any_pairs!(mixed 1, "27", first_of!($d), first_of!($x)), "str q27, [x2, #", $at, "]\n")
    };
    (on $inputs:expr, $outputs:expr) => { concat!("add x1, x1, #", $inputs, "\nadd x2, x2, #", $outputs, "\n") };
    ($($rest:tt)+) => { any_pairs!($($rest)+) };
}

/// Two signals: the levels' coefficients, and a register of no role, lie in those that the roles leave, some of which
/// the caller keeps where there are five levels or more; the last of six takes its coefficients from memory at each
/// step.
#[rustfmt::skip] // An instruction a line.
macro_rules! pairs_neon {
    (states 5) => { concat!("stp d8, d9, [x0, #256]\nstp d10, d11, [x0, #272]\n", pairs_neon!(states)) };
    (states 6) => {
        concat!(
            "stp d8, d9, [x0, #256]\nstp d10, d11, [x0, #272]\n",
            "stp d12, d13, [x0, #288]\nstp d14, d15, [x0, #304]\n",
            pairs_neon!(states),
        )
    };
    (states $n:tt) => { pairs_neon!(states) };
    (states) => { "ldp x4, x5, [x0, #192]\n" };
    (state, $r:tt, $row:tt) => {
        concat!(
            "ldr q", first_of!($r), ", [x4, #16*", $row, "]\n",
            "ldr q", second_of!($r), ", [x5, #16*", $row, "]\n",
        )
    };
    (nexts) => { "ldp x4, x5, [x0, #224]\n" };
    (keep, $r:tt, $row:tt) => {
        concat!(
            "str q", first_of!($r), ", [x4, #16*", $row, "]\n",
            "str q", second_of!($r), ", [x5, #16*", $row, "]\n",
        )
    };
    (enter $n:tt) => {
        concat!(
            "ldp x1, x2, [x0]\n",
            "ldp x9, x10, [x0, #40]\n",
            "ldr x10, [x0, #64]\n",
            "add x9, x1, x9\n",
            "add x10, x2, x10\n",
            "ldr x3, [x0, #16]\n",
            pairs_neon!(rows $n),
        )
    };
    (rows 1) => { "ldr q16, [x3]\n" };
    (rows 2) => { "ldr q16, [x3]\nldr q17, [x3, #64]\n" };
    (rows 3) => { "ldr q16, [x3]\nldr q17, [x3, #64]\nldr q18, [x3, #64*2]\n" };
    (rows 4) => { "ldr q17, [x3]\nldr q18, [x3, #64]\nldr q19, [x3, #64*2]\nldr q20, [x3, #64*3]\n" };
    (rows 5) => {
        "ldr q19, [x3]\nldr q20, [x3, #64]\nldr q8, [x3, #64*2]\nldr q9, [x3, #64*3]\nldr q10, [x3, #64*4]\n"
    };
    (rows 6) => {
        "ldr q10, [x3]\nldr q11, [x3, #64]\nldr q12, [x3, #64*2]\nldr q13, [x3, #64*3]\nldr q14, [x3, #64*4]\n"
    };
    (leave 5) => { "ldp d8, d9, [x0, #256]\nldp d10, d11, [x0, #272]\n" };
    (leave 6) => {
        concat!(pairs_neon!(leave 5), "ldp d12, d13, [x0, #288]\nldp d14, d15, [x0, #304]\n")
    };
    (leave $n:tt) => { "" };
    (row, $r:tt, $at:expr) => {
        concat!("ldr q", first_of!($r), ", [x0, #", $at, "]\nldr q", second_of!($r), ", [x0, #", $at, "+16]\n")
    };
    (pairs, $r:tt, $at:expr) => {
        concat!("ldr q", first_of!($r), ", [x1, #", $at, "]\nldr q", second_of!($r), ", [x9, #", $at, "]\n")
    };
    (singles, $r:tt, $at:expr) => {
        concat!(any_pairs!(both first_of!($r), "x1", $at), any_pairs!(both second_of!($r), "x9", $at))
    };
    (level 6 5, $($roles:tt)+) => { concat!("ldr q15, [x3, #64*5]\n", pairs_neon!(@level "15", $($roles)+)) };
    (level $n:tt $l:tt, $($roles:tt)+) => { pairs_neon!(@level pairs_neon!(@row $n $l), $($roles)+) };
    (@level $row:expr, $y:tt, $d:tt, $x:tt) => {
        concat!(
            "fmla v", first_of!($d), ".2d, v", first_of!($x), ".2d, v", $row, ".2d\n",
            "fmla v", second_of!($d), ".2d, v", second_of!($x), ".2d, v", $row, ".2d\n",
            "fmls v", first_of!($d), ".2d, v", first_of!($y), ".2d, v", $row, ".2d\n",
            "fmls v", second_of!($d), ".2d, v", second_of!($y), ".2d, v", $row, ".2d\n",
        )
    };
    (@row 4 0) => { "17" };
    (@row 4 1) => { "18" };
    (@row 4 2) => { "19" };
    (@row 4 3) => { "20" };
    (@row 5 0) => { "19" };
    (@row 5 1) => { "20" };
    (@row 5 2) => { "8" };
    (@row 5 3) => { "9" };
    (@row 5 4) => { "10" };
    (@row 6 0) => { "10" };
    (@row 6 1) => { "11" };
    (@row 6 2) => { "12" };
    (@row 6 3) => { "13" };
    (@row 6 4) => { "14" };
    (@row $n:tt 0) => { "16" };
    (@row $n:tt 1) => { "17" };
    (@row $n:tt 2) => { "18" };
    // The register of no role.
    (@free 5) => { "11" };
    (@free 6) => { "15" };
    (@free $n:tt) => { "30" };
    (copy $to:tt, $from:tt) => {
        concat!(
            any_pairs!(move first_of!($to), first_of!($from)),
            any_pairs!(move second_of!($to), second_of!($from)),
        )
    };
    // The second signal's lies aside in the call.
    (aside $n:tt, $from:tt) => {
        concat!(
            any_pairs!(move pairs_neon!(@free $n), first_of!($from)),
            "str q", second_of!($from), ", [x0, #320]\n",
        )
    };
    (back $n:tt, $to:tt) => {
        concat!(
            any_pairs!(move first_of!($to), pairs_neon!(@free $n)),
            "ldr q", second_of!($to), ", [x0, #320]\n",
        )
    };
    (give $n:tt, $r:tt, $at:expr) => {
        concat!("str q", first_of!($r), ", [x2, #", $at, "]\nstr q", second_of!($r), ", [x10, #", $at, "]\n")
    };
    (lane first $n:tt, $d:tt, $x:tt, $at:expr) => { pairs_neon!(@lane 0 pairs_neon!(@free $n), $d, $x, $at) };
    (lane second $n:tt, $d:tt, $x:tt, $at:expr) => { pairs_neon!(@lane 1 pairs_neon!(@free $n), $d, $x, $at) };
    (@lane $lane:literal $free:expr, $d:tt, $x:tt, $at:expr) => {
        concat!(
            any_pairs!(mixed $lane, $free, first_of!($d), first_of!($x)),
            "str q", $free, ", [x2, #", $at, "]\n",
            any_pairs!(mixed $lane, $free, second_of!($d), second_of!($x)),
            "str q", $free, ", [x10, #", $at, "]\n",
        )
    };
    (on $inputs:expr, $outputs:expr) => {
        concat!(
            "add x1, x1, #", $inputs, "\nadd x9, x9, #", $inputs, "\n",
            "add x2, x2, #", $outputs, "\nadd x10, x10, #", $outputs, "\n",
        )
    };
    ($($rest:tt)+) => { any_pairs!($($rest)+) };
}
