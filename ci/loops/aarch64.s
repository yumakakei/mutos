// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

// What stands around the loops for AArch64 that ci/loops/main.rs times: `loop` before the instructions of one and `end`
// after them.
//
//   loop "eight sums side by side", 8, neon
//       fmla v0.2d, v30.2d, v31.2d
//       ...
//   end
//
// `loop` takes the loop's name, how many steps one turn of it makes, by which its time is divided, and the level of
// the instruction set that it needs, which is neon. A pass makes as many turns as take 256 steps, and begins at the same
// places again, as a kernel does with its blocks. A loop finds in the registers:
//
//   x1         the inputs of the first of four signals, which it moves on itself, and x9, x10 and x11 how many bytes
//              those of the others lie from them
//   x2         the outputs of the first, which it moves on itself, and x12, x13 and x14 those of the others
//   x3         coefficients, 4 KB of them, of which every recursion is stable
//   x0         memory for its own use, 4 KB
//   v0 to v31  0.2 in both lanes
//
// x7 counts the turns and x8 the passes; x4 to x6, x15 to x17, x19 to x28 and x30 are free, and x18 is the system's.
.macro loop name:req, steps:req, needs:req
    names
Lname\@:
    .asciz "\name"
Lneeds\@:
    .asciz "\needs"
    table
    .p2align 3
    .quad Lname\@, Lneeds\@, Lcode\@, \steps
    code
    .p2align 6
Lcode\@:
    stp x29, x30, [sp, #-160]!
    stp x19, x20, [sp, #16]
    stp x21, x22, [sp, #32]
    stp x23, x24, [sp, #48]
    stp x25, x26, [sp, #64]
    stp x27, x28, [sp, #80]
    stp d8, d9, [sp, #96]
    stp d10, d11, [sp, #112]
    stp d12, d13, [sp, #128]
    stp d14, d15, [sp, #144]
    mov x8, x1
    add x3, x0, #1, lsl #12
    .irp register, v0.2d, v1.2d, v2.2d, v3.2d, v4.2d, v5.2d, v6.2d, v7.2d, v8.2d, v9.2d, v10.2d, v11.2d, v12.2d, v13.2d, v14.2d, v15.2d
    ld1r {\register}, [x3]
    .endr
    .irp register, v16.2d, v17.2d, v18.2d, v19.2d, v20.2d, v21.2d, v22.2d, v23.2d, v24.2d, v25.2d, v26.2d, v27.2d, v28.2d, v29.2d, v30.2d, v31.2d
    ld1r {\register}, [x3]
    .endr
    mov x9, #2560
    mov x10, #2*2560
    mov x11, #3*2560
    mov x12, #2560
    mov x13, #2*2560
    mov x14, #3*2560
1:
    add x1, x0, #2, lsl #12
    mov x2, #4*2560
    add x2, x1, x2
    mov x7, #256/\steps
    .p2align 6
2:
.endm

.macro end
    subs x7, x7, #1
    b.ne 2b
    subs x8, x8, #1
    b.ne 1b
    ldp x19, x20, [sp, #16]
    ldp x21, x22, [sp, #32]
    ldp x23, x24, [sp, #48]
    ldp x25, x26, [sp, #64]
    ldp x27, x28, [sp, #80]
    ldp d8, d9, [sp, #96]
    ldp d10, d11, [sp, #112]
    ldp d12, d13, [sp, #128]
    ldp d14, d15, [sp, #144]
    ldp x29, x30, [sp], #160
    ret
.endm

// The clock: a chain of operations that each take one cycle, on every processor so far.
loop "clock", 48, neon
    .rept 48
    eor x5, x5, x6
    .endr
end
