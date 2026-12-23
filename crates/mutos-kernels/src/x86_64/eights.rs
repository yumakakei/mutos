// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernel of a section by itself, eight samples at a time ([`super::super::eights`]), in vectors of 256 bits.
//!
//! rdi the call; rdx the section's numbers, a column of four each ([`crate::iir::Eight`]); rsi the inputs, r11 the
//! outputs, and rcx what is left of the blocks. Register 0 is the two states, and behind them what the rounding leaves
//! out of the next ones; 1 and 2 either state in every lane; 3 and 4 the first four outputs and the last four; 5 what
//! the next states take of the second one, and 7 of the inputs; 6 and 8 inputs; 9 to 15 columns, those that a block
//! takes twice among them.

use super::super::eights::{Call, Eights};

#[rustfmt::skip] // An instruction a line.
macro_rules! code {
    () => {
        concat!(
            "mov rdx, [rdi]\n",
            "mov rax, [rdi + 8]\n",
            "mov rsi, [rdi + 24]\n",
            "mov r11, [rdi + 32]\n",
            "mov rcx, [rdi + 40]\n",
            "vmovapd ymm9, [rdx + 224]\n",
            "vmovapd ymm10, [rdx + 128]\n",
            "vmovapd ymm11, [rdx + 160]\n",
            "vmovapd ymm12, [rdx + 192]\n",
            "vmovapd ymm13, [rdx + 512]\n",
            "vmovapd ymm14, [rdx + 544]\n",
            "vmovapd ymm15, [rdx + 256]\n",
            // The columns have 0 for the states themselves.
            "vmovupd xmm0, [rax]\n",
            "vbroadcastsd ymm1, xmm0\n",
            "vpermpd ymm2, ymm0, 0x55\n",
            "vfmadd231pd ymm0, ymm1, [rdx + 576]\n",
            "vfmadd231pd ymm0, ymm2, [rdx + 608]\n",
            ".p2align 5\n",
            "2:\n",
            "vbroadcastsd ymm1, xmm0\n",
            "vpermpd ymm2, ymm0, 0x55\n",
            "vextractf128 xmm5, ymm0, 1\n",
            "vfmadd231pd ymm5, ymm2, ymm14\n",
            // What the outputs take of the older inputs.
            "vbroadcastsd ymm6, [rsi]\n",
            "vmulpd ymm3, ymm6, ymm10\n",
            "vmulpd ymm4, ymm6, ymm15\n",
            "vbroadcastsd ymm6, [rsi + 8]\n",
            "vfmadd231pd ymm3, ymm6, ymm11\n",
            "vfmadd231pd ymm4, ymm6, [rdx + 288]\n",
            "vbroadcastsd ymm6, [rsi + 16]\n",
            "vfmadd231pd ymm3, ymm6, ymm12\n",
            "vfmadd231pd ymm4, ymm6, [rdx + 320]\n",
            "vbroadcastsd ymm6, [rsi + 24]\n",
            "vfmadd231pd ymm4, ymm6, [rdx + 352]\n",
            // And the next states of all, in pairs.
            "vmovddup ymm8, [rsi]\n",
            "vmulpd ymm7, ymm8, [rdx + 384]\n",
            "vpermilpd ymm8, [rsi], 15\n",
            "vfmadd231pd ymm7, ymm8, [rdx + 416]\n",
            "vmovddup ymm8, [rsi + 32]\n",
            "vfmadd231pd ymm7, ymm8, [rdx + 448]\n",
            "vpermilpd ymm8, [rsi + 32], 15\n",
            "vfmadd231pd ymm7, ymm8, [rdx + 480]\n",
            "vbroadcastsd ymm6, [rsi + 32]\n",
            "vfmadd231pd ymm4, ymm6, ymm10\n",
            "vbroadcastsd ymm6, [rsi + 40]\n",
            "vfmadd231pd ymm4, ymm6, ymm11\n",
            "vbroadcastsd ymm6, [rsi + 48]\n",
            "vfmadd231pd ymm4, ymm6, ymm12\n",
            // The states, and each output's own input.
            "vfmadd231pd ymm3, ymm2, [rdx + 32]\n",
            "vfmadd231pd ymm4, ymm2, [rdx + 96]\n",
            "vfmadd231pd ymm3, ymm1, [rdx]\n",
            "vfmadd231pd ymm4, ymm1, [rdx + 64]\n",
            "vfmadd231pd ymm3, ymm9, [rsi]\n",
            "vfmadd231pd ymm4, ymm9, [rsi + 32]\n",
            "vextractf128 xmm8, ymm7, 1\n",
            "vaddpd xmm7, xmm7, xmm8\n",
            "vfmadd231pd ymm7, ymm1, ymm13\n",
            "vaddpd ymm0, ymm7, ymm5\n",
            "vmovupd [r11], ymm3\n",
            "vmovupd [r11 + 32], ymm4\n",
            "add rsi, 64\n",
            "add r11, 64\n",
            "dec rcx\n",
            "jnz 2b\n",
            // The state, with the last two outputs.
            "mov rax, [rdi + 16]\n",
            "vmovupd [rax], xmm0\n",
            "vextractf128 [rax + 16], ymm4, 1\n",
        )
    };
}
kernel_of!(ymm, Call, code!());

pub const YMM: Eights = Eights(ymm);
