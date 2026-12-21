// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! How a processor runs vectors of 512 bits, by which the kernels that take the least time differ.

use core::arch::asm;
use std::sync::LazyLock;

/// How a processor with AVX-512 runs vectors of 512 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wide {
    /// In units as wide, beside which it loses little: AMD's Zen 5 in desktops and servers, and Intel's
    /// processors from Sapphire Rapids on.
    Whole,
    /// In two halves of 256 bits, one after the other: AMD's Zen 4, and Zen 5 in laptops.
    Halves,
    /// In units as wide, but with so few of them that vectors of 256 bits take less time: Intel's processors before
    /// Sapphire Rapids.
    Few,
}

/// The leaf of CPUID that tells how wide AMD's processors are inside, "Performance Optimization Identifiers".
const IDENTIFIERS: u32 = 0x8000_001A;

impl Wide {
    /// How this processor does.
    pub fn here() -> Self {
        // In a virtual machine, CPUID takes as long as leaving it and coming back does.
        static HERE: LazyLock<Wide> = LazyLock::new(|| {
            let identifiers = if cpuid(0x8000_0000) >= IDENTIFIERS {
                cpuid(IDENTIFIERS)
            } else {
                0
            };
            Wide::of(identifiers, is_x86_feature_detected!("avxvnni"))
        });
        *HERE
    }

    /// By what [`IDENTIFIERS`] tells, 0 where a processor has no such leaf, as Intel's have none: its bit 3, FP512,
    /// stands for units of 512 bits, and its bit 2, FP256, for those of 256. And, where neither is set, by
    /// whether it has AVX-VNNI, which came to Intel's processors with the units of Sapphire Rapids.
    fn of(identifiers: u32, vnni: bool) -> Self {
        if identifiers & 1 << 3 != 0 {
            Self::Whole
        } else if identifiers & 1 << 2 != 0 {
            Self::Halves
        } else if vnni {
            Self::Whole
        } else {
            Self::Few
        }
    }
}

/// What a leaf of CPUID, or the first part of one that has several, tells in EAX.
fn cpuid(leaf: u32) -> u32 {
    let told: u32;
    // SAFETY: every processor for x86-64 has the instruction, which writes these four registers and nothing else, and
    // RBX, which the compiler does not give away, gets back what it held.
    unsafe {
        asm!(
            "mov {held}, rbx",
            "cpuid",
            "mov rbx, {held}",
            held = out(reg) _,
            inlateout("eax") leaf => told,
            inlateout("ecx") 0 => _,
            lateout("edx") _,
            options(nomem, nostack, preserves_flags),
        );
    }
    told
}

#[cfg(test)]
mod tests {
    use super::Wide;

    #[test]
    fn each_kind_of_processor_is_told_by_its_bits() {
        // The identifiers as public records of CPUID have them.
        for (processor, identifiers, vnni, wide) in [
            ("Zen 4", 0x6, false, Wide::Halves),
            ("Zen 5 in a laptop", 0x6, true, Wide::Halves),
            ("Zen 5 in a desktop or a server", 0xA, true, Wide::Whole),
            ("Zen 5 whose identifiers a virtual machine hides", 0, true, Wide::Whole),
            ("Sapphire Rapids", 0, true, Wide::Whole),
            ("Ice Lake", 0, false, Wide::Few),
        ] {
            assert_eq!(Wide::of(identifiers, vnni), wide, "{processor}");
        }
    }
}
