// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The skeleton of the kernels of sections side by side, for vectors of any length.

/// The kernel of one structure from the code of its parts, each a string of instructions.
///
/// The registers of a kernel take turns in their roles, so that what a step made is where the next one looks
/// for it with no move: `$round` is as many steps as bring every register back to its first role,
/// `$period` of them; `$one` a single step, and `$head` and `$tail` as many as a section lags behind the one
/// before it, `$lag`, each with the moves that bring the registers back. `$head` takes inputs and stores no
/// output, `$tail` takes a 0 for an input, and the others do both. `$begin` takes a section's states into
/// its lanes, as its first sample comes, and `$end` keeps the rows as its last one has gone; a lane before
/// its section begins and after it ends holds what no section takes.
///
/// rsi the inputs, r11 the outputs, rdx the coefficients, r8 the states and r9 what is kept, r10 the masks,
/// or the mask, of the section that begins, rax the sections still to begin or to end, rcx the steps.
macro_rules! side_by_side {
    (
        $name:ident, lag: $lag:literal, period: $period:literal, clear: $clear:literal, head: $head:expr,
        one: $one:expr, round: $round:expr, tail: $tail:expr, begin: $begin:literal, end: $end:literal
    ) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const cascade::Call) {
            naked_asm!(
                "mov rsi, [rdi]",
                "mov r11, [rdi + 8]",
                "mov rdx, [rdi + 16]",
                "mov r8, [rdi + 24]",
                "mov r9, [rdi + 32]",
                "mov r10, [rdi + 40]",
                "mov rax, [rdi + 48]",
                $clear,
                $begin,
                "test rax, rax",
                "jz 3f",
                "2:",
                $head,
                concat!("add rsi, 8*", $lag),
                $begin,
                "dec rax",
                "jnz 2b",
                "3:",
                "mov rcx, [rdi + 56]",
                "test rcx, rcx",
                "jz 5f",
                "4:",
                $one,
                "add rsi, 8",
                "add r11, 8",
                "dec rcx",
                "jnz 4b",
                "5:",
                "mov rcx, [rdi + 64]",
                "test rcx, rcx",
                "jz 7f",
                ".p2align 5",
                "6:",
                $round,
                concat!("add rsi, 8*", $period),
                concat!("add r11, 8*", $period),
                "dec rcx",
                "jnz 6b",
                "7:",
                "mov rax, [rdi + 48]",
                $end,
                "test rax, rax",
                "jz 9f",
                "8:",
                $tail,
                concat!("add r11, 8*", $lag),
                $end,
                "dec rax",
                "jnz 8b",
                "9:",
                "vzeroupper",
                "ret",
            )
        }
    };
}
pub(super) use side_by_side;
