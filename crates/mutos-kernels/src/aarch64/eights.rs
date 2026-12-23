// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernel of a section by itself, eight samples at a time ([`super::super::eights`]), in pairs of outputs.
//!
//! x0 the call; x3 the section's numbers, a column of two pairs each ([`crate::iir::Eight`]); x1 the inputs, x2 the
//! outputs, x7 what is left of the blocks, and x5 where the state goes. v0 is the two states and v1 those before; v2
//! and v3 the two sums of the next ones; v4 to v7 the inputs and v16 to v19 the outputs. v8 to v15 are what the outputs
//! take of either state; v20, v21, v24 and v25 what a pair of them takes of the first of a pair of inputs, as many
//! pairs before it, and v22, v26 and v27 of the second one, from a pair before it on; v23 what each takes of its own;
//! v28 and v29 what the rounding leaves out; and v30 and v31 take turns.

use super::super::eights::{Call, Eights};

#[rustfmt::skip] // An instruction a line, or a few of one kind.
macro_rules! code {
    () => {
        concat!(
            "stp d8, d9, [x0, #48]\nstp d10, d11, [x0, #64]\nstp d12, d13, [x0, #80]\nstp d14, d15, [x0, #96]\n",
            "ldp x3, x4, [x0]\nldp x5, x1, [x0, #16]\nldp x2, x7, [x0, #32]\n",
            "ldp q8, q9, [x3]\nldp q10, q11, [x3, #32]\nldp q12, q13, [x3, #64]\nldp q14, q15, [x3, #96]\n",
            "ldp q20, q21, [x3, #128]\nldr q22, [x3, #176]\nldr q23, [x3, #224]\n",
            "ldp q24, q25, [x3, #256]\nldp q26, q27, [x3, #288]\n",
            // Of the states themselves in the first block.
            "ldr q28, [x3, #592]\nldr q29, [x3, #624]\n",
            "ldr q0, [x4]\n",
            "mov v1.16b, v0.16b\n",
            ".p2align 4\n",
            "2:\n",
            "ldp q4, q5, [x1]\nldp q6, q7, [x1, #32]\n",
            // What the outputs take of the older inputs.
            "fmul v16.2d, v20.2d, v4.d[0]\n",
            "fmul v17.2d, v21.2d, v4.d[0]\n",
            "fmul v18.2d, v24.2d, v4.d[0]\n",
            "fmul v19.2d, v25.2d, v4.d[0]\n",
            "fmla v17.2d, v22.2d, v4.d[1]\n",
            "fmla v18.2d, v26.2d, v4.d[1]\n",
            "fmla v19.2d, v27.2d, v4.d[1]\n",
            "fmla v17.2d, v20.2d, v5.d[0]\n",
            "fmla v18.2d, v21.2d, v5.d[0]\n",
            "fmla v19.2d, v24.2d, v5.d[0]\n",
            "fmla v18.2d, v22.2d, v5.d[1]\n",
            "fmla v19.2d, v26.2d, v5.d[1]\n",
            "fmla v18.2d, v20.2d, v6.d[0]\n",
            "fmla v19.2d, v21.2d, v6.d[0]\n",
            "fmla v19.2d, v22.2d, v6.d[1]\n",
            "fmla v19.2d, v20.2d, v7.d[0]\n",
            // The states, and each output's own input.
            "fmla v16.2d, v10.2d, v0.d[1]\n",
            "fmla v17.2d, v11.2d, v0.d[1]\n",
            "fmla v18.2d, v14.2d, v0.d[1]\n",
            "fmla v19.2d, v15.2d, v0.d[1]\n",
            "fmla v16.2d, v8.2d, v0.d[0]\n",
            "fmla v17.2d, v9.2d, v0.d[0]\n",
            "fmla v18.2d, v12.2d, v0.d[0]\n",
            "fmla v19.2d, v13.2d, v0.d[0]\n",
            "fmla v16.2d, v23.2d, v4.2d\n",
            "fmla v17.2d, v23.2d, v5.2d\n",
            "fmla v18.2d, v23.2d, v6.2d\n",
            "fmla v19.2d, v23.2d, v7.2d\n",
            // The next states: a sum of the first input of each pair and one of the second.
            "ldp q30, q31, [x3, #384]\n",
            "fmul v2.2d, v30.2d, v4.d[0]\nfmla v2.2d, v31.2d, v5.d[0]\n",
            "ldp q30, q31, [x3, #416]\n",
            "fmul v3.2d, v30.2d, v4.d[1]\nfmla v3.2d, v31.2d, v5.d[1]\n",
            "ldp q30, q31, [x3, #448]\n",
            "fmla v2.2d, v30.2d, v6.d[0]\nfmla v2.2d, v31.2d, v7.d[0]\n",
            "ldp q30, q31, [x3, #480]\n",
            "fmla v3.2d, v30.2d, v6.d[1]\nfmla v3.2d, v31.2d, v7.d[1]\n",
            "fmla v2.2d, v28.2d, v1.d[0]\nfmla v3.2d, v29.2d, v1.d[1]\n",
            "ldr q30, [x3, #512]\nldr q31, [x3, #544]\n",
            "mov v1.16b, v0.16b\n",
            "fmla v2.2d, v30.2d, v0.d[0]\nfmla v3.2d, v31.2d, v0.d[1]\n",
            // And of those before in the others.
            "ldr q28, [x3, #528]\nldr q29, [x3, #560]\n",
            "fadd v0.2d, v2.2d, v3.2d\n",
            "stp q16, q17, [x2]\nstp q18, q19, [x2, #32]\n",
            "add x1, x1, #64\nadd x2, x2, #64\n",
            "subs x7, x7, #1\n",
            "b.ne 2b\n",
            // The state, with the last two outputs.
            "stp q0, q19, [x5]\n",
            "ldp d8, d9, [x0, #48]\nldp d10, d11, [x0, #64]\nldp d12, d13, [x0, #80]\nldp d14, d15, [x0, #96]\n",
        )
    };
}
kernel_of!(neon, Call, code!());

pub const NEON: Eights = Eights(neon);
