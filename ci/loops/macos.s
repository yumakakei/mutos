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
    .section __TEXT,__const
.endm
.macro table
    .section __DATA,__loops,regular,no_dead_strip
.endm
.macro code
    .text
.endm

