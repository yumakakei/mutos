// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels that run two signals side by side: a vector holds one section of both, and there are from one
//! to four such vectors, a section each, so that no shuffle is needed. Each section lags behind the one before
//! it, as the kernels for one signal do ([`super::neon`]), whose steps of a vector these take.
//!
//! The registers take turns in their roles. Each list of them is written so that after a step the register at
//! its front goes to its end: [`around`] makes as many steps of a list as bring every register back, and
//! [`single`] one step, after which the registers move back.
//!
//! x0 the call, x1 and x9 the signals' inputs, x2 and x10 their outputs, x4 and x5 their states, x3 the coefficients
//! and x8 the steps; v24, v25 and v20 to v23 what tells of small states, v26 the bias, and v27 to v31 of use
//! within a step.

use core::arch::naked_asm;

use super::Kernel;
use super::cascade::Rows;
use super::several::{self, Call, Kernels};
use crate::iir::Structure;

/// The kernels of a structure's sections for two signals side by side.
pub fn signals(structure: Structure, signals: usize) -> Option<Kernels> {
    if signals != 2 {
        return None;
    }
    let kernel = |run: Kernel<Call>, vectors, [lag, period]: [usize; 2]| {
        Some(several::Kernel {
            run,
            rows: Rows {
                vectors,
                lanes: 1,
                signals: 2,
            },
            lag,
            period,
            least: false,
            merged: false,
            from: 1,
        })
    };
    let [one, two, three, four] = match structure {
        Structure::DirectI => [
            kernel(direct_1, 1, [4, 6]),
            kernel(direct_2, 2, [2, 8]),
            kernel(direct_3, 3, [2, 12]),
            kernel(direct_4, 4, [2, 16]),
        ],
        Structure::TransposedII => [
            kernel(transposed_1, 1, [1, 3]),
            kernel(transposed_2, 2, [1, 3]),
            kernel(transposed_3, 3, [1, 3]),
            kernel(transposed_4, 4, [1, 3]),
        ],
        Structure::StateVariable => [
            kernel(variable_1, 1, [1, 1]),
            kernel(variable_2, 2, [1, 1]),
            kernel(variable_3, 3, [1, 1]),
            kernel(variable_4, 4, [1, 1]),
        ],
    };
    Some([one, two, three, four, None, None, None, None])
}

/// The next inputs of both signals into `$x`, or zeros; and the last section's outputs from `$y`, or none, as it has
/// not begun.
macro_rules! both {
    (load, $x:literal) => {
        concat!("ldr d", $x, ", [x1], #8\nld1 {{v", $x, ".d}}[1], [x9], #8\n")
    };
    (zero, $x:literal) => {
        concat!("movi v", $x, ".2d, #0\n")
    };
    (store, $y:literal) => {
        concat!("str d", $y, ", [x2], #8\nst1 {{v", $y, ".d}}[1], [x10], #8\n")
    };
    (none, $y:literal) => {
        ""
    };
}

/// Gathers in `$told` what tells of small numbers in `$a` and `$b`.
macro_rules! tell {
    ($told:literal, $a:literal, $b:literal) => {
        small!($told, $a, $b, "26", "27")
    };
}

// One step of all vectors: the inputs, the outputs and what tells of each vector; and the registers in their roles.

// In direct form I the registers are the outputs of the last steps of each vector, of which the next vector takes
// one as its input and the two after it as those before; and last the first vector's inputs of the last two
// steps. The list has them from the last to the first. What tells of two vectors is in one place.
macro_rules! one_direct {
    ($in:ident $out:ident [$t0:literal]; ($x2:literal $x1:literal $y4:literal $y3:literal $y2:literal $y1:literal)) => {
        concat!(
            both!($in, $y4),
            direct_step!($y4, $x1, $x2, $y1, $y2, "0"),
            tell!($t0, $x2, $x2),
            both!($out, $x2),
        )
    };
}
macro_rules! two_direct {
    ($in:ident $out:ident [$t0:literal]; (
        $x2:literal $x1:literal $b2:literal $b1:literal $a4:literal $a3:literal $a2:literal $a1:literal
    )) => {
        concat!(
            direct_step!($a2, $a3, $a4, $b1, $b2, "112"),
            both!($in, $b2),
            direct_step!($b2, $x1, $x2, $a1, $a2, "0"),
            tell!($t0, $x2, $a4),
            both!($out, $a4),
        )
    };
}
macro_rules! three_direct {
    ($in:ident $out:ident [$t0:literal $t1:literal]; (
        $x2:literal $x1:literal $c2:literal $c1:literal $b4:literal $b3:literal $b2:literal $b1:literal
        $a4:literal $a3:literal $a2:literal $a1:literal
    )) => {
        concat!(
            direct_step!($b2, $b3, $b4, $c1, $c2, "224"),
            both!($in, $c2),
            direct_step!($c2, $x1, $x2, $a1, $a2, "0"),
            direct_step!($a2, $a3, $a4, $b1, $b2, "112"),
            tell!($t0, $x2, $a4),
            tell!($t1, $b4, $b4),
            both!($out, $b4),
        )
    };
}
macro_rules! four_direct {
    ($in:ident $out:ident [$t0:literal $t1:literal]; (
        $x2:literal $x1:literal $d2:literal $d1:literal $c4:literal $c3:literal $c2:literal $c1:literal
        $b4:literal $b3:literal $b2:literal $b1:literal $a4:literal $a3:literal $a2:literal $a1:literal
    )) => {
        concat!(
            direct_step!($c2, $c3, $c4, $d1, $d2, "336"),
            both!($in, $d2),
            direct_step!($d2, $x1, $x2, $a1, $a2, "0"),
            direct_step!($a2, $a3, $a4, $b1, $b2, "112"),
            direct_step!($b2, $b3, $b4, $c1, $c2, "224"),
            tell!($t0, $x2, $a4),
            tell!($t1, $b4, $c4),
            both!($out, $c4),
        )
    };
}

// In the transposed direct form II they are for each vector s₁, s₂ and its last outputs, which the next vector takes
// as its inputs and in whose place its next s₂ comes.
macro_rules! one_transposed {
    ($in:ident $out:ident [$t0:literal]; ($a1:literal $a2:literal $ay:literal)) => {
        concat!(
            both!($in, "25"),
            transposed_step!("25", $a1, $a2, $ay, "0"),
            tell!($t0, $a2, $ay),
            both!($out, $a1),
        )
    };
}
macro_rules! two_transposed {
    ($in:ident $out:ident [$t0:literal $t1:literal];
        ($a1:literal $a2:literal $ay:literal) ($b1:literal $b2:literal $by:literal)
    ) => {
        concat!(
            both!($in, "25"),
            transposed_step!($ay, $b1, $b2, $by, "112"),
            transposed_step!("25", $a1, $a2, $ay, "0"),
            tell!($t0, $a2, $ay),
            tell!($t1, $b2, $by),
            both!($out, $b1),
        )
    };
}
macro_rules! three_transposed {
    ($in:ident $out:ident [$t0:literal $t1:literal $t2:literal];
        ($a1:literal $a2:literal $ay:literal) ($b1:literal $b2:literal $by:literal)
        ($c1:literal $c2:literal $cy:literal)
    ) => {
        concat!(
            both!($in, "25"),
            transposed_step!($by, $c1, $c2, $cy, "224"),
            transposed_step!($ay, $b1, $b2, $by, "112"),
            transposed_step!("25", $a1, $a2, $ay, "0"),
            tell!($t0, $a2, $ay),
            tell!($t1, $b2, $by),
            tell!($t2, $c2, $cy),
            both!($out, $c1),
        )
    };
}
macro_rules! four_transposed {
    ($in:ident $out:ident [$t0:literal $t1:literal $t2:literal $t3:literal];
        ($a1:literal $a2:literal $ay:literal) ($b1:literal $b2:literal $by:literal)
        ($c1:literal $c2:literal $cy:literal) ($d1:literal $d2:literal $dy:literal)
    ) => {
        concat!(
            both!($in, "25"),
            transposed_step!($cy, $d1, $d2, $dy, "336"),
            transposed_step!($by, $c1, $c2, $cy, "224"),
            transposed_step!($ay, $b1, $b2, $by, "112"),
            transposed_step!("25", $a1, $a2, $ay, "0"),
            tell!($t0, $a2, $ay),
            tell!($t1, $b2, $by),
            tell!($t2, $c2, $cy),
            tell!($t3, $d2, $dy),
            both!($out, $d1),
        )
    };
}

// In the state-variable structure they are each vector's last outputs, which the next vector has taken as its inputs
// when those of the step come in their place; v0 to v7 hold the states.
macro_rules! one_variable {
    ($in:ident $out:ident [$t0:literal]; ($ay:literal)) => {
        concat!(
            both!($in, "25"),
            variable_step!($ay, "25", "0", "1", "0"),
            tell!($t0, "0", "1"),
            both!($out, $ay),
        )
    };
}
macro_rules! two_variable {
    ($in:ident $out:ident [$t0:literal $t1:literal]; ($ay:literal) ($by:literal)) => {
        concat!(
            both!($in, "25"),
            variable_step!($by, $ay, "2", "3", "112"),
            variable_step!($ay, "25", "0", "1", "0"),
            tell!($t0, "0", "1"),
            tell!($t1, "2", "3"),
            both!($out, $by),
        )
    };
}
macro_rules! three_variable {
    ($in:ident $out:ident [$t0:literal $t1:literal $t2:literal]; ($ay:literal) ($by:literal) ($cy:literal)) => {
        concat!(
            both!($in, "25"),
            variable_step!($cy, $by, "4", "5", "224"),
            variable_step!($by, $ay, "2", "3", "112"),
            variable_step!($ay, "25", "0", "1", "0"),
            tell!($t0, "0", "1"),
            tell!($t1, "2", "3"),
            tell!($t2, "4", "5"),
            both!($out, $cy),
        )
    };
}
macro_rules! four_variable {
    ($in:ident $out:ident [$t0:literal $t1:literal $t2:literal $t3:literal];
        ($ay:literal) ($by:literal) ($cy:literal) ($dy:literal)
    ) => {
        concat!(
            both!($in, "25"),
            variable_step!($dy, $cy, "6", "7", "336"),
            variable_step!($cy, $by, "4", "5", "224"),
            variable_step!($by, $ay, "2", "3", "112"),
            variable_step!($ay, "25", "0", "1", "0"),
            tell!($t0, "0", "1"),
            tell!($t1, "2", "3"),
            tell!($t2, "4", "5"),
            tell!($t3, "6", "7"),
            both!($out, $dy),
        )
    };
}

/// As many steps as there are marks after the lists, each with the registers one role on.
macro_rules! around {
    ($step:ident ($($args:tt)*); [$($list:tt)+]; ) => { "" };
    ($step:ident ($($args:tt)*); [$(($first:literal $($rest:literal)*))+]; $mark:tt $($marks:tt)*) => {
        concat!(
            $step!($($args)*; $(($first $($rest)*))+),
            around!($step ($($args)*); [$(($($rest)* $first))+]; $($marks)*),
        )
    };
}

/// As many steps as there are marks, after each of which the registers move back to their first roles.
macro_rules! single {
    ($step:ident ($($args:tt)*); [$($list:tt)+]; ) => { "" };
    ($step:ident ($($args:tt)*); [$($list:tt)+]; $mark:tt $($marks:tt)*) => {
        concat!(
            $step!($($args)*; $($list)+),
            $(back!($list),)+
            single!($step ($($args)*); [$($list)+]; $($marks)*),
        )
    };
}

/// The registers of a list back to their roles after a step.
macro_rules! back {
    (($only:literal)) => { "" };
    (($first:literal $($rest:literal)+)) => {
        concat!("mov v27.16b, v", $first, ".16b\n", back!(@ $first $($rest)+))
    };
    (@ $to:literal $from:literal $($rest:literal)*) => {
        concat!("mov v", $to, ".16b, v", $from, ".16b\n", back!(@ $from $($rest)*))
    };
    (@ $to:literal) => { concat!("mov v", $to, ".16b, v27.16b\n") };
}

/// Each section in turn begins: its states into the registers of its vector, between which all vectors take as many
/// steps as a section lags behind the one before it; for as many sections as there are marks.
macro_rules! begins {
    ($steps:expr; [$($vectors:tt)*] $k:expr; ) => { "" };
    ($steps:expr; [($states:tt $told:literal $of:ident) $($vectors:tt)*] $k:expr; $mark:tt $($marks:tt)*) => {
        concat!(
            take_section!($k; $states),
            forget!($told, $of),
            between!($steps; $($marks)*),
            begins!($steps; [$($vectors)*] concat!($k, "+1"); $($marks)*),
        )
    };
}

/// The states of section `$k`, two or in direct form I four, a signal's two numbers of each pair side by side, into
/// registers, the first numbers of both signals into one and the second ones into the other; and into its rows
/// in the call, where they stay.
macro_rules! take_section {
    ($k:expr; [$pair:tt]) => { take_section!(@ $k; $pair "0") };
    ($k:expr; [$inputs:tt $outputs:tt]) => {
        concat!(take_section!(@ $k; $inputs "0"), take_section!(@ $k; $outputs "16"))
    };
    (@ $k:expr; ($a:literal $b:literal) $from:literal) => {
        concat!(
            "ldr q", $a, ", [x4, #(32*(", $k, ") + ", $from, ")]\n",
            "ldr q27, [x5, #(32*(", $k, ") + ", $from, ")]\n",
            "zip2 v", $b, ".2d, v", $a, ".2d, v27.2d\n",
            "zip1 v", $a, ".2d, v", $a, ".2d, v27.2d\n",
            "stp q", $a, ", q", $b, ", [x0, #(384 + 64*(", $k, ") + 2*", $from, ")]\n",
        )
    };
}

/// Each section in turn ends: its next states to their place, before that of the section after it, if there is a mark for
/// one, and what tells of them to its own.
macro_rules! ends {
    ($steps:expr; [$($vectors:tt)*] $k:expr; ) => { "" };
    ($steps:expr; [($states:tt $told:literal $of:ident) $($vectors:tt)*] $k:expr; $mark:tt $($marks:tt)*) => {
        concat!(
            leave_section!($k; $states [$($marks)*]),
            "str q", $told, ", [x0, #(1408 + 32*(", $k, "))]\n",
            between!($steps; $($marks)*),
            ends!($steps; [$($vectors)*] concat!($k, "+1"); $($marks)*),
        )
    };
}

/// The next states of section `$k` to their place: in direct form I its last outputs, which are also the last inputs of the
/// section after it, if there is one; and in the other structures all that a section has, with zeros after them.
macro_rules! leave_section {
    ($k:expr; [($a:literal $b:literal)] $after:tt) => {
        concat!(
            leave_section!(@ $a $b),
            "str q27, [x4, #(32*(", $k, "))]\nstp xzr, xzr, [x4, #(32*(", $k, ") + 16)]\n",
            "str q28, [x5, #(32*(", $k, "))]\nstp xzr, xzr, [x5, #(32*(", $k, ") + 16)]\n",
        )
    };
    ($k:expr; [$inputs:tt ($a:literal $b:literal)] []) => {
        concat!(
            leave_section!(@ $a $b),
            "str q27, [x4, #(32*(", $k, ") + 16)]\nstr q28, [x5, #(32*(", $k, ") + 16)]\n",
        )
    };
    ($k:expr; [$inputs:tt ($a:literal $b:literal)] [$($after:tt)+]) => {
        concat!(
            leave_section!(@ $a $b),
            "stp q27, q27, [x4, #(32*(", $k, ") + 16)]\nstp q28, q28, [x5, #(32*(", $k, ") + 16)]\n",
        )
    };
    // The two numbers of each signal side by side.
    (@ $a:literal $b:literal) => {
        concat!(
            "zip1 v27.2d, v", $a, ".2d, v", $b, ".2d\n",
            "zip2 v28.2d, v", $a, ".2d, v", $b, ".2d\n",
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

/// What told of a section before it began: in both halves of a register, or in the first or the second alone.
macro_rules! forget {
    ($t:literal, second) => {
        concat!("mov v", $t, ".d[1], xzr\n")
    };
    ($t:literal, $of:ident) => {
        concat!("movi v", $t, ".2d, #0\n")
    };
}

/// One kernel: its step; as many marks as a section lags behind the one before it, and as there are steps in which the
/// registers go round; the registers that tell of small states, those that start at 0, and their lists; for
/// each vector the registers that take its section's states as it begins and hold them as it ends, a pair, or in
/// direct form I one of the last inputs and one of the last outputs, and what tells of it, of both its states
/// or of the first or the second of two vectors; and a mark for each section.
macro_rules! signals {
    (
        $name:ident: $step:ident, lag: ($($lags:tt)+), period: ($($marks:tt)+), told: [$($told:literal)+],
        zeros: $zeros:literal,
        lists: [$($list:tt)+],
        vectors: $vectors:tt,
        sections: ($($section:tt)+)
    ) => {
        #[unsafe(naked)]
        unsafe extern "C" fn $name(call: *const Call) {
            naked_asm!(
                "ldp x1, x2, [x0]",
                "ldr x3, [x0, #16]",
                "ldr x9, [x0, #40]",
                "ldr x10, [x0, #64]",
                "ldp x4, x5, [x0, #352]",
                "add x9, x1, x9",
                "add x10, x2, x10",
                "ldr q26, [x0, #128]",
                concat!(".irp r, ", $zeros),
                "movi v\\r\\().2d, #0",
                ".endr",
                $(concat!("movi v", $told, ".2d, #0"),)+
                begins!(
                    concat!(single!($step (load none [$($told)+]); [$($list)+]; $($lags)+));
                    $vectors "0"; $($section)+
                ),
                "ldr x8, [x0, #24]",
                "cbz x8, 5f",
                "4:",
                single!($step (load store [$($told)+]); [$($list)+]; 1),
                "subs x8, x8, #1",
                "b.ne 4b",
                "5:",
                "ldr x8, [x0, #32]",
                "cbz x8, 7f",
                ".p2align 4",
                "6:",
                around!($step (load store [$($told)+]); [$($list)+]; $($marks)+),
                "subs x8, x8, #1",
                "b.ne 6b",
                "7:",
                ends!(
                    concat!(single!($step (zero store [$($told)+]); [$($list)+]; $($lags)+));
                    $vectors "0"; $($section)+
                ),
                "ret",
            )
        }
    };
}

signals!(
    direct_1: one_direct, lag: (1 1 1 1), period: (1 1 1 1 1 1), told: ["24"],
    zeros: "0, 1, 2, 3, 4, 5",
    lists: [("5" "4" "3" "2" "1" "0")],
    vectors: [
        ([("4" "5") ("0" "1")] "24" both)
    ],
    sections: (1)
);
signals!(
    direct_2: two_direct, lag: (1 1), period: (1 1 1 1 1 1 1 1), told: ["24"],
    zeros: "0, 1, 2, 3, 4, 5, 6, 7",
    lists: [("7" "6" "5" "4" "3" "2" "1" "0")],
    vectors: [
        ([("6" "7") ("0" "1")] "24" first)
        ([("2" "3") ("4" "5")] "24" second)
    ],
    sections: (1 1)
);
signals!(
    direct_3: three_direct, lag: (1 1), period: (1 1 1 1 1 1 1 1 1 1 1 1), told: ["24" "25"],
    zeros: "0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19",
    lists: [("19" "18" "17" "16" "7" "6" "5" "4" "3" "2" "1" "0")],
    vectors: [
        ([("18" "19") ("0" "1")] "24" first)
        ([("2" "3") ("4" "5")] "24" second)
        ([("6" "7") ("16" "17")] "25" both)
    ],
    sections: (1 1 1)
);
signals!(
    direct_4: four_direct, lag: (1 1), period: (1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1), told: ["24" "25"],
    zeros: "0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 22, 23",
    lists: [("23" "22" "21" "20" "19" "18" "17" "16" "7" "6" "5" "4" "3" "2" "1" "0")],
    vectors: [
        ([("22" "23") ("0" "1")] "24" first)
        ([("2" "3") ("4" "5")] "24" second)
        ([("6" "7") ("16" "17")] "25" first)
        ([("18" "19") ("20" "21")] "25" second)
    ],
    sections: (1 1 1 1)
);
signals!(
    transposed_1: one_transposed, lag: (1), period: (1 1 1), told: ["20"],
    zeros: "0, 1, 2",
    lists: [("0" "1" "2")],
    vectors: [
        ([("0" "1")] "20" both)
    ],
    sections: (1)
);
signals!(
    transposed_2: two_transposed, lag: (1), period: (1 1 1), told: ["20" "21"],
    zeros: "0, 1, 2, 3, 4, 5",
    lists: [("0" "1" "2") ("3" "4" "5")],
    vectors: [
        ([("0" "1")] "20" both)
        ([("3" "4")] "21" both)
    ],
    sections: (1 1)
);
signals!(
    transposed_3: three_transposed, lag: (1), period: (1 1 1), told: ["20" "21" "22"],
    zeros: "0, 1, 2, 3, 4, 5, 6, 7, 16",
    lists: [("0" "1" "2") ("3" "4" "5") ("6" "7" "16")],
    vectors: [
        ([("0" "1")] "20" both)
        ([("3" "4")] "21" both)
        ([("6" "7")] "22" both)
    ],
    sections: (1 1 1)
);
signals!(
    transposed_4: four_transposed, lag: (1), period: (1 1 1), told: ["20" "21" "22" "23"],
    zeros: "0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19",
    lists: [("0" "1" "2") ("3" "4" "5") ("6" "7" "16") ("17" "18" "19")],
    vectors: [
        ([("0" "1")] "20" both)
        ([("3" "4")] "21" both)
        ([("6" "7")] "22" both)
        ([("17" "18")] "23" both)
    ],
    sections: (1 1 1 1)
);
signals!(
    variable_1: one_variable, lag: (1), period: (1), told: ["20"],
    zeros: "0, 1, 16",
    lists: [("16")],
    vectors: [
        ([("0" "1")] "20" both)
    ],
    sections: (1)
);
signals!(
    variable_2: two_variable, lag: (1), period: (1), told: ["20" "21"],
    zeros: "0, 1, 2, 3, 16, 17",
    lists: [("16") ("17")],
    vectors: [
        ([("0" "1")] "20" both)
        ([("2" "3")] "21" both)
    ],
    sections: (1 1)
);
signals!(
    variable_3: three_variable, lag: (1), period: (1), told: ["20" "21" "22"],
    zeros: "0, 1, 2, 3, 4, 5, 16, 17, 18",
    lists: [("16") ("17") ("18")],
    vectors: [
        ([("0" "1")] "20" both)
        ([("2" "3")] "21" both)
        ([("4" "5")] "22" both)
    ],
    sections: (1 1 1)
);
signals!(
    variable_4: four_variable, lag: (1), period: (1), told: ["20" "21" "22" "23"],
    zeros: "0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19",
    lists: [("16") ("17") ("18") ("19")],
    vectors: [
        ([("0" "1")] "20" both)
        ([("2" "3")] "21" both)
        ([("4" "5")] "22" both)
        ([("6" "7")] "23" both)
    ],
    sections: (1 1 1 1)
);
