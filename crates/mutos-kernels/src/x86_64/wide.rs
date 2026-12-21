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
    /// In units enough that are as wide, at a clock that hardly falls for them: most of AMD's Zen 5, in desktops, in
    /// servers and in Strix Halo, and Intel's processors from Sapphire Rapids on.
    Whole,
    /// So that they do no more arithmetic in a cycle than vectors of 256 bits: in two halves, one after the other, as
    /// AMD's Zen 4 does, and Zen 5 in Strix Point, Krackan Point and Gorgon Point; or in one unit where there
    /// are two for 256 bits, as Intel's processors for clients before Sapphire Rapids do.
    Halves,
    /// In two units as wide, at a clock that falls for them, by a fifth on Ice Lake, which also reads hardly more than
    /// one of them in a cycle: Intel's processors for servers before Sapphire Rapids.
    Slowed,
}

/// The leaf of CPUID that tells how wide AMD's processors are inside, "Performance Optimization Identifiers".
const IDENTIFIERS: u32 = 0x8000_001A;

/// Intel's processors with AVX-512 from before Sapphire Rapids, by their models in family 6. None is to come. What a
/// processor can do does not tell them so well from those after them, as virtual machines hide some of it: some
/// of those on Emerald Rapids have no AVX-VNNI.
///
/// Those for servers, and the workstations of their kind, multiply two vectors of 512 bits in a cycle: Skylake-X with
/// Cascade Lake and Cooper Lake, and Ice Lake twice.
const SERVERS: [u32; 3] = [0x55, 0x6A, 0x6C];

/// Those for clients multiply one: Cannon Lake, Ice Lake twice and once more for inference, Tiger Lake twice, and
/// Rocket Lake.
const CLIENTS: [u32; 7] = [0x66, 0x7D, 0x7E, 0x9D, 0x8C, 0x8D, 0xA7];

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
            Wide::of(identifiers, cpuid(1))
        });
        *HERE
    }

    /// By what [`IDENTIFIERS`] tells, 0 where a processor has no such leaf, as Intel's have none: its bit 3, FP512,
    /// stands for units of 512 bits, and its bit 2, FP256, for those of 256. And, where neither is set, by the
    /// family and the model in the processor's signature, which leaf 1 tells.
    fn of(identifiers: u32, signature: u32) -> Self {
        let family = signature >> 8 & 0xF;
        let model = signature >> 12 & 0xF0 | signature >> 4 & 0xF;
        if identifiers & 1 << 3 != 0 {
            Self::Whole
        } else if identifiers & 1 << 2 != 0 || family == 6 && CLIENTS.contains(&model) {
            Self::Halves
        } else if family == 6 && SERVERS.contains(&model) {
            Self::Slowed
        } else {
            Self::Whole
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
    fn each_kind_of_processor_is_told_by_its_numbers() {
        // The identifiers and the signatures as public records of CPUID have them.
        for (processor, identifiers, signature, wide) in [
            ("Zen 4", 0x6, 0x00A6_0F12, Wide::Halves),
            ("Zen 5, Strix Point", 0x6, 0x00B2_0F40, Wide::Halves),
            ("Zen 5, Strix Halo", 0xA, 0x00B7_0F00, Wide::Whole),
            ("Zen 5, Granite Ridge", 0xA, 0x00B4_0F40, Wide::Whole),
            ("Zen 5, Turin", 0xA, 0x00B0_0F21, Wide::Whole),
            ("Cascade Lake", 0, 0x0005_0657, Wide::Slowed),
            ("Ice Lake in a server", 0, 0x0006_06A6, Wide::Slowed),
            ("Tiger Lake", 0, 0x0008_06C1, Wide::Halves),
            ("Rocket Lake", 0, 0x000A_0671, Wide::Halves),
            ("Sapphire Rapids", 0, 0x0008_06F8, Wide::Whole),
            ("Emerald Rapids", 0, 0x000C_06F2, Wide::Whole),
            ("Granite Rapids", 0, 0x000A_06D1, Wide::Whole),
        ] {
            assert_eq!(Wide::of(identifiers, signature), wide, "{processor}");
        }
    }
}
