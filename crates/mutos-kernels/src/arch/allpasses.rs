// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The macros of the kernels of the two allpass paths of the elliptic halfbands, for any number of signals side by
//! side: which step takes what, whatever instructions do it. A pair of samples of each signal, one for each path, goes
//! through one to six levels, a level a section of each path: y = (x₁ + ax) − ay₁, x₁ the level's last input and y₁ its
//! last output.
//!
//! A pair takes the time of two fused operations in each level, for which the next pair does not wait, but which fills
//! the processor's window with operations that do. So each level is a pair behind the one before it, whose output
//! of the last step it takes: no operation of a step waits for another one of the same step. The levels begin one
//! after another, and end so.
//!
//! The registers take turns in their roles, each of which holds the pairs of all signals, in one register or in more.
//! In the list of them the roles are, for L levels: the last output of level L; then for each level from L − 1 down its
//! last output but one, which is the next level's x₁ and gives its register to that level's new output, and its last
//! one; then the last input but one and the last one, and the first of the list takes the next. After a step the
//! register at the front goes to the end.
//!
//! What an architecture and a kind of its vectors do is in a macro for each kind, by a keyword: `states`, for `$n`
//! levels, where each signal's rows of states lie, after the registers that a caller keeps are put away, `state` one of
//! the rows, a pair of each signal, `nexts` where those after the samples go, and `keep` one of them; `enter` what else
//! the kernel takes from its caller, with the rows of coefficients that have registers, and `leave` what it gives back;
//! `row` a pair of each signal from the call, taken one by one, as they were written; `pairs` the inputs as pairs, of
//! which the first lies in the call, and `singles` each input for both paths; `level` a level's two operations; `copy`
//! a role into another, `aside` one into the register of no role and `back` from there; `give` the outputs, and `lane`
//! these but for the lane that no section takes in the last level, where its input goes on as it is; `on` how far the
//! inputs and the outputs move; and `ones`, `ones_again`, `rounds` and `rounds_again` the two loops, by the counts in
//! the call.

/// The outputs of a step where the last level's lie in `$d` and its inputs in `$x`.
macro_rules! handed {
    ($c:ident $n:tt neither $d:tt $x:tt $at:expr) => {
        $c!(give $n, $d, $at)
    };
    ($c:ident $n:tt $lane:ident $d:tt $x:tt $at:expr) => {
        $c!(lane $lane $n, $d, $x, $at)
    };
}

/// Every role of a list takes what the one after it has, and the last one what lies aside.
#[rustfmt::skip] // A role a line.
macro_rules! back {
    ($c:ident $n:tt $to:tt $from:tt $($rest:tt)*) => {
        concat!($c!(copy $to, $from), back!($c $n $from $($rest)*))
    };
    ($c:ident $n:tt $to:tt) => { $c!(back $n, $to) };
}

/// The next inputs, or those that lie in the call, into the role at a list's end.
macro_rules! into_last {
    ($c:ident $way:ident $at:expr; $last:tt) => {
        $c!($way, $last, $at)
    };
    ($c:ident $way:ident $at:expr; $first:tt $($rest:tt)+) => {
        into_last!($c $way $at; $($rest)+)
    };
}

/// The levels of one step that run, of `$n`, listed from the last one down, each on its registers at the front of what
/// is left of the list: the new output from the input `$x`, in the place of the one before it, `$d`, and from the last
/// output, `$y`. The first level's operations come first, for which the next step waits longest.
#[rustfmt::skip] // An instruction a line.
macro_rules! levels {
    ($c:ident $n:tt [] $x:tt) => { "" };
    ($c:ident $n:tt [($l:tt on) $($levels:tt)*] $y:tt $d:tt $x:tt $($rest:tt)*) => {
        concat!(
            levels!($c $n [$($levels)*] $x $($rest)*),
            $c!(level $n $l, $y, $d, $x),
        )
    };
    ($c:ident $n:tt [($l:tt off) $($levels:tt)*] $y:tt $d:tt $x:tt $($rest:tt)*) => {
        levels!($c $n [$($levels)*] $x $($rest)*)
    };
}

/// The code of a kernel from its parts in turn, after each of which the registers have the roles for the next one:
/// `begin` takes the rows of the states, `open` is the first step of a single level, `enter` a step with an input and
/// no output, the first pair of which lies in the call, `alone` one with both after which the registers move back to
/// their roles, `both` one of a round, `leave` one with an output and no input, `end` keeps the states, and `text` is
/// code of no step.
#[rustfmt::skip] // An instruction a line.
macro_rules! parts {
    ($of:tt $list:tt; ) => { "" };
    ($of:tt $list:tt; {text $text:expr} $($parts:tt)*) => { concat!($text, parts!($of $list; $($parts)*)) };
    ($of:tt [$free:tt $($list:tt)+]; {begin [$skip:tt $($skips:tt)*] $rows:tt $($all:tt)+} $($parts:tt)*) => {
        parts!($of [$($list)+]; {begin [$($skips)*] $rows $($all)+} $($parts)*)
    };
    (
        ($c:ident $($of:tt)+) [$r:tt $($list:tt)+];
        {begin [] [$row:tt $($rows:tt)*] $($all:tt)+} $($parts:tt)*
    ) => {
        concat!(
            $c!(state, $r, $row),
            parts!(($c $($of)+) [$($list)+]; {begin [] [$($rows)*] $($all)+} $($parts)*)
        )
    };
    ($of:tt $list:tt; {begin [] [] $($all:tt)+} $($parts:tt)*) => { parts!($of [$($all)+]; $($parts)*) };
    (
        ($c:ident pairs $size:tt $lane:ident $n:tt) [$first:tt $second:tt $($list:tt)+];
        {enter "0" $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            into_last!($c row "128"; $($list)+),
            levels!($c $n $levels $first $second $($list)+),
            parts!(($c pairs $size $lane $n) [$second $($list)+ $first]; $($parts)*)
        )
    };
    // The first step of a single level already has an output.
    (
        ($c:ident pairs $size:tt $lane:ident $n:tt) [$first:tt $second:tt $third:tt $($list:tt)*];
        {open $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            into_last!($c row "128"; $third $($list)*),
            levels!($c $n $levels $first $second $third $($list)*),
            handed!($c $n $lane $second $third "0"),
            $c!(on "16", "16"),
            parts!(($c pairs $size $lane $n) [$second $third $($list)* $first]; $($parts)*)
        )
    };
    (($c:ident singles $($of:tt)+) $list:tt; {open $levels:tt} $($parts:tt)*) => {
        parts!(($c singles $($of)+) $list; $($parts)*)
    };
    (
        ($c:ident $way:ident $size:tt $lane:ident $n:tt) [$first:tt $second:tt $($list:tt)+];
        {enter $at:tt $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            into_last!($c $way concat!($size, "*", $at); $($list)+),
            levels!($c $n $levels $first $second $($list)+),
            parts!(($c $way $size $lane $n) [$second $($list)+ $first]; $($parts)*)
        )
    };
    (
        ($c:ident $way:ident $size:tt $lane:ident $n:tt) [$first:tt $second:tt $third:tt $($list:tt)*];
        {both $at:tt $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            into_last!($c $way concat!($size, "*", $at); $third $($list)*),
            levels!($c $n $levels $first $second $third $($list)*),
            handed!($c $n $lane $second $third concat!("16*", $at)),
            parts!(($c $way $size $lane $n) [$second $third $($list)* $first]; $($parts)*)
        )
    };
    (
        ($c:ident $way:ident $size:tt $lane:ident $n:tt) [$first:tt $second:tt $third:tt $($list:tt)*];
        {alone $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            into_last!($c $way "0"; $third $($list)*),
            levels!($c $n $levels $first $second $third $($list)*),
            handed!($c $n $lane $second $third "0"),
            $c!(aside $n, $first),
            back!($c $n $first $second $third $($list)*),
            parts!(($c $way $size $lane $n) [$first $second $third $($list)*]; $($parts)*)
        )
    };
    (
        ($c:ident $way:ident $size:tt $lane:ident $n:tt) [$first:tt $second:tt $third:tt $($list:tt)*];
        {leave $at:tt $levels:tt} $($parts:tt)*
    ) => {
        concat!(
            levels!($c $n $levels $first $second $third $($list)*),
            handed!($c $n $lane $second $third concat!("16*", $at)),
            parts!(($c $way $size $lane $n) [$second $third $($list)* $first]; $($parts)*)
        )
    };
    ($of:tt $list:tt; {end []}) => { "" };
    (($c:ident $($of:tt)+) [$r:tt $($list:tt)+]; {end [$row:tt $($rows:tt)*]}) => {
        concat!(
            $c!(keep, $r, $row),
            parts!(($c $($of)+) [$($list)+]; {end [$($rows)*]})
        )
    };
}

/// One kernel: its kind, how its inputs come and how many bytes each of them takes, and the lane that the last level
/// leaves; the registers in their roles before the first step, a mark for each but the levels' first; the rows of the
/// states from the last level's down, the levels, and how many these are; the first step of a single level; the steps
/// in which not all levels have begun, with those that have, and how many they are; the steps that bring every register
/// back, and how many; and the steps in which not all levels still run.
macro_rules! allpass {
    (
        $name:ident: $c:ident $way:ident $size:tt $lane:ident,
        [$($list:tt)+] $skips:tt $rows:tt $all:tt $n:tt,
        [$($open:tt)?] [$($e:tt $entering:tt),*] $lag:tt, [$($k:tt)+] $period:tt,
        [$($j:tt $leaving:tt),*]
    ) => {
        kernel_of!($name, paths::Call, concat!(
            $c!(states $n),
            parts!(
                ($c $way $size $lane $n) [$($list)+];
                {begin $skips $rows $($list)+}
                {text $c!(enter $n)}
                $({open $open})?
                $({enter $e $entering})*
                {text concat!($c!(on concat!($size, "*", $lag), "0"), $c!(ones))}
                {alone $all}
                {text concat!($c!(on $size, "16"), $c!(ones_again), $c!(rounds))}
                $({both $k $all})+
                {text concat!($c!(on concat!($size, "*", $period), concat!("16*", $period)), $c!(rounds_again))}
                $({leave $j $leaving})*
                {text $c!(nexts)}
                {end $rows}
            ),
            $c!(leave $n),
        ));
    };
}

/// The kernels of one to six levels whose inputs come in one way and whose last level leaves one lane.
#[rustfmt::skip] // A list a line.
macro_rules! allpasses {
    ($module:ident: $c:ident $way:ident $size:tt $lane:ident) => {
        pub mod $module {
            use super::super::super::{Kernel, paths};

            allpass!(
                one: $c $way $size $lane,
                ["0" "1" "2"] [] ["1" "0"] [(0 on)] 1,
                [[(0 on)]] [] "0", ["0" "1" "2"] "3", []
            );
            allpass!(
                two: $c $way $size $lane,
                ["0" "1" "2" "3" "4"] [1] ["2" "1" "0"] [(1 on) (0 on)] 2,
                [] ["0" [(1 off) (0 on)]] "1",
                ["0" "1" "2" "3" "4"] "5",
                ["0" [(1 on) (0 off)]]
            );
            allpass!(
                three: $c $way $size $lane,
                ["0" "1" "2" "3" "4" "5" "6"] [1 1] ["3" "2" "1" "0"] [(2 on) (1 on) (0 on)] 3,
                [] ["0" [(2 off) (1 off) (0 on)], "1" [(2 off) (1 on) (0 on)]] "2",
                ["0" "1" "2" "3" "4" "5" "6"] "7",
                ["0" [(2 on) (1 on) (0 off)], "1" [(2 on) (1 off) (0 off)]]
            );
            allpass!(
                four: $c $way $size $lane,
                ["0" "1" "2" "3" "4" "5" "6" "7" "8"] [1 1 1] ["4" "3" "2" "1" "0"]
                [(3 on) (2 on) (1 on) (0 on)] 4,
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
                [(4 on) (3 on) (2 on) (1 on) (0 on)] 5,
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
                [(5 on) (4 on) (3 on) (2 on) (1 on) (0 on)] 6,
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
    ($module:ident: $c:ident) => {
        pub mod $module {
            use super::super::paths;

            allpasses!(pairs: $c pairs "16" neither);
            allpasses!(pairs_but_first: $c pairs "16" first);
            allpasses!(pairs_but_second: $c pairs "16" second);
            allpasses!(singles: $c singles "8" neither);
            allpasses!(singles_but_second: $c singles "8" second);

            pub const KERNELS: paths::Kernels = paths::Kernels {
                pairs: [pairs::EACH, pairs_but_first::EACH, pairs_but_second::EACH],
                singles: [singles::EACH, singles_but_second::EACH],
            };
        }
    };
}
