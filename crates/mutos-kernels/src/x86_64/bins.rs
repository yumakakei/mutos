// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The macros of the kernels of the real transform's own steps (`fft::real`), in vectors of 512 bits. In vectors of 256 bits
//! the compiler makes loops of the portable forms that take no longer than such kernels would.
//!
//! The bins go from both ends towards the middle, eight pairs at a time, those from the end turned round, and the last ones,
//! fewer than eight, by masks. rdi the call; rsi and r8 the real and the imaginary parts of the bins ahead, r9 and r10 those
//! of the bins behind, rdx and r11 the twiddles'; rbx and r12 where the results ahead go, r13 and r14 those behind; rax how
//! far ahead, rcx how far behind, in bytes; k1 the first lanes, as many as there are bins at the end, and k2 the last;
//! zmm30 the order that turns a vector round, zmm31 the factor of the sums.

/// The kernel of the bins: `$factor` the bits of the sums' factor, `$body` what it makes of a, in zmm0 and zmm1, b, in zmm2 and
/// zmm3, and w, in zmm12 and zmm13: the results ahead in zmm10 and zmm11, and those behind in zmm4 and zmm5.
macro_rules! bins {
    ($name:ident: $factor:literal, $body:expr) => {
        #[unsafe(naked)]
        unsafe extern "sysv64" fn $name(call: *const bins::Call) {
            naked_asm!(
                "mov [rdi + 96], rbx",
                "mov [rdi + 104], r12",
                "mov [rdi + 112], r13",
                "mov [rdi + 120], r14",
                "mov rsi, [rdi]",
                "mov r8, [rdi + 8]",
                "mov r9, [rdi + 16]",
                "mov r10, [rdi + 24]",
                "mov rbx, [rdi + 32]",
                "mov r12, [rdi + 40]",
                "mov r13, [rdi + 48]",
                "mov r14, [rdi + 56]",
                "mov rdx, [rdi + 64]",
                "mov r11, [rdi + 72]",
                "vmovdqa64 zmm30, [rdi + 128]",
                "mov ecx, [rdi + 88]",
                "mov eax, 1",
                "shl eax, cl",
                "dec eax",
                "kmovw k1, eax",
                "mov eax, 0xff00",
                "shr eax, cl",
                "movzx eax, al",
                "kmovw k2, eax",
                concat!("mov rax, ", $factor),
                "vpbroadcastq zmm31, rax",
                "xor eax, eax",
                "xor ecx, ecx",
                "cmp qword ptr [rdi + 80], 0",
                "je 3f",
                ".p2align 5",
                "2:",
                "vmovupd zmm0, [rsi + rax]",
                "vmovupd zmm1, [r8 + rax]",
                "vpermpd zmm2, zmm30, [r9 + rcx]",
                "vpermpd zmm3, zmm30, [r10 + rcx]",
                "vmovupd zmm12, [rdx + rax]",
                "vmovupd zmm13, [r11 + rax]",
                $body,
                "vpermpd zmm4, zmm30, zmm4",
                "vpermpd zmm5, zmm30, zmm5",
                "vmovupd [rbx + rax], zmm10",
                "vmovupd [r12 + rax], zmm11",
                "vmovupd [r13 + rcx], zmm4",
                "vmovupd [r14 + rcx], zmm5",
                "add rax, 64",
                "sub rcx, 64",
                "dec qword ptr [rdi + 80]",
                "jnz 2b",
                "3:",
                // The first lanes of the bins ahead and the last of those behind, as many as there are left: none of the others is
                // read or written.
                "cmp qword ptr [rdi + 88], 0",
                "je 4f",
                "vmovupd zmm0 {{k1}} {{z}}, [rsi + rax]",
                "vmovupd zmm1 {{k1}} {{z}}, [r8 + rax]",
                "vmovupd zmm2 {{k2}} {{z}}, [r9 + rcx]",
                "vmovupd zmm3 {{k2}} {{z}}, [r10 + rcx]",
                "vmovupd zmm12 {{k1}} {{z}}, [rdx + rax]",
                "vmovupd zmm13 {{k1}} {{z}}, [r11 + rax]",
                "vpermpd zmm2, zmm30, zmm2",
                "vpermpd zmm3, zmm30, zmm3",
                $body,
                "vpermpd zmm4, zmm30, zmm4",
                "vpermpd zmm5, zmm30, zmm5",
                "vmovupd [rbx + rax] {{k1}}, zmm10",
                "vmovupd [r12 + rax] {{k1}}, zmm11",
                "vmovupd [r13 + rcx] {{k2}}, zmm4",
                "vmovupd [r14 + rcx] {{k2}}, zmm5",
                "4:",
                "mov rbx, [rdi + 96]",
                "mov r12, [rdi + 104]",
                "mov r13, [rdi + 112]",
                "mov r14, [rdi + 120]",
                "vzeroupper",
                "ret",
            )
        }
    };
}

/// What `separate` makes of the bins, with a factor of ½: the sum a + b̄, times ½, and the difference −i(a − b̄), times w.
#[rustfmt::skip] // A step a line.
macro_rules! separated {
    () => {
        concat!(
            vectors!("zmm"
                4 = 0 + 2; 5 = 1 - 3; 6 = 1 + 3; 7 = 2 - 0;
                8 = 6 * 12; 9 = 7 * 12; 8 -= 7 * 13; 9 += 6 * 13;
                10 = 8; 11 = 9; 10 += 4 * 31; 11 += 5 * 31;
            ),
            "vfmsub213pd zmm4, zmm31, zmm8\n",
            "vfnmadd213pd zmm5, zmm31, zmm9\n"
        )
    };
}

/// What `join` makes of the bins, with a factor of 2: the sum a + b̄, and the difference a − b̄ times w̄, twice.
#[rustfmt::skip] // A step a line.
macro_rules! joined_bins {
    () => {
        concat!(
            vectors!("zmm"
                4 = 0 + 2; 5 = 1 - 3; 6 = 0 - 2; 7 = 1 + 3;
                8 = 6 * 12; 9 = 7 * 12; 8 += 7 * 13; 9 -= 6 * 13;
                10 = 4; 11 = 5; 10 -= 9 * 31; 11 += 8 * 31; 4 += 9 * 31;
            ),
            "vfmsub231pd zmm5, zmm8, zmm31\n"
        )
    };
}
