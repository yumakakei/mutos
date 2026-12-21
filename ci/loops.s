# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
#
# What stands around the loops that ci/loops.rs times: `loop` before the
# instructions of one and `end` after them, in Intel's syntax.
#
#   loop "eight sums side by side", 8, avx512
#       vfmadd231pd zmm0, zmm30, zmm31
#       ...
#   end
#
# `loop` takes the loop's name, how many steps one turn of it makes, by which its
# time is divided, and the level of the instruction set that it needs, avx2 or
# avx512, the levels of docs/DESIGN.md §7.3. A pass makes as many turns as take
# 256 steps, and begins at the same places again, as a kernel does with its
# blocks. A loop finds in the registers:
#
#   rsi        the inputs of the first of four signals, which it moves on itself,
#              and r8, r9 and r10 how many bytes those of the others lie from them
#   r11        the outputs of the first, which it moves on itself, and rax, rbx
#              and rbp those of the others
#   rdx        coefficients, 4 KB of them, of which every recursion is stable
#   rdi        memory for its own use, 4 KB
#   vectors    0.2 in every lane, in the registers that its level has
#
# rcx counts the turns and r15 the passes; r12, r13 and r14 are free.
.macro loop name:req, steps:req, needs:req
    .pushsection .rodata.loops, "a"
.Lname\@:
    .asciz "\name"
.Lneeds\@:
    .asciz "\needs"
    .popsection
    # Kept though nothing but the section's bounds refers to it.
    .pushsection loops, "awR"
    .quad .Lname\@, .Lneeds\@, .Lcode\@, \steps
    .popsection
    .p2align 6
.Lcode\@:
    push rbx
    push rbp
    push r12
    push r13
    push r14
    push r15
    mov r15, rsi
    .ifc \needs, avx512
    .irp r, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    vbroadcastsd zmm\r, [rdi + 4096]
    .endr
    mov eax, 0xAA
    kmovb k1, eax
    mov eax, 2
    kmovb k2, eax
    mov eax, 4
    kmovb k3, eax
    mov eax, 8
    kmovb k4, eax
    .else
    .irp r, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15
    vbroadcastsd ymm\r, [rdi + 4096]
    .endr
    .endif
    lea rdx, [rdi + 4096]
    mov r8d, 2560
    mov r9d, 2*2560
    mov r10d, 3*2560
    mov eax, 2560
    mov ebx, 2*2560
    mov ebp, 3*2560
1:
    lea rsi, [rdi + 8192]
    lea r11, [rdi + 8192 + 4*2560]
    mov ecx, 256/\steps
    .p2align 6
2:
.endm

.macro end
    dec rcx
    jnz 2b
    dec r15
    jnz 1b
    vzeroupper
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbp
    pop rbx
    ret
.endm

# The clock: a chain of multiplications that each take three cycles, on every
# processor with AVX2 or AVX-512 so far.
loop "clock", 48, avx2
    .rept 16
    imul r14, r14
    .endr
end
