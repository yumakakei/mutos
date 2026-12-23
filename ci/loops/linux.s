// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

// The sections in which the macro `loop` writes: `names` goes to that of the loops' names, `table` to that of the table,
// which is kept though nothing but its bounds refers to it, and `code` back to the loops themselves.
.macro names
    .section .rodata.loops, "a"
.endm
.macro table
    .section loops, "awR"
.endm
.macro code
    .text
.endm

