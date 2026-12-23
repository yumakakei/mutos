// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The kernels in assembly (docs/DESIGN.md §7): what lays the parts out for them and calls them, which is
//! the same on every processor, and a module for each architecture, whose naked functions are the
//! kernels, a file for each level. Where a part has no kernel, or one has it but a rule for the states
//! concerns the samples, the portable form serves.
//!
//! Every kernel is a leaf that calls nothing, moves no stack pointer and changes no register that its
//! calling convention keeps, and takes its constants from memory that its caller gives it.

#[cfg_attr(
    not(any(all(target_arch = "aarch64", target_endian = "little"), target_arch = "x86_64")),
    allow(dead_code, reason = "what only the kernels take, where there are none")
)]
mod bins;
mod cascade;
mod paths;
mod signals;
mod stages;
#[cfg(test)]
mod tests;
mod windowed;

#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
#[path = "../aarch64/mod.rs"]
mod set;
#[cfg(not(any(all(target_arch = "aarch64", target_endian = "little"), target_arch = "x86_64")))]
#[path = "../other.rs"]
mod set;
#[cfg(target_arch = "x86_64")]
#[path = "../x86_64/mod.rs"]
mod set;

pub use bins::Bins;
pub use cascade::Cascade;
pub use paths::{Down, Paths, Rows, Up, halves};
pub use set::Set;
pub use signals::{Signal, Signals};
pub use stages::{FirstStage, Inputs, LaterStage, least};
pub use windowed::Windowed;

/// By what the kernels tell of the states that a threshold makes small: they add [`Small::bias`] to the
/// high halves of the states' bits, as to integers, and gather the sums by OR, a place for each state,
/// whose bit 30 then tells ([`Small::tells`]).
///
/// The bias is the high half of the threshold's bits, T, rounded up and negated. The high half of a
/// state's magnitude, m, is below T where the state is small, and the sum is m − T but for the sign's
/// bit: from −2³⁰ to −1 where m < T ≤ 2³⁰, a threshold of at most 2, so that bit 30 is set; and else from
/// 0 on, where it is not set below 2³⁰, a magnitude of 2⁵¹² where the threshold is 2⁻⁵¹² or more. A lesser
/// one is taken as 2⁻⁵¹². So they may tell of a state that is not small, below 2⁻⁵¹², from 2⁵¹² on or
/// just above a threshold whose low half is not 0, whose samples then run a second time for nothing, but
/// they never miss one.
#[derive(Clone, Copy)]
pub struct Small {
    threshold: f64,
}

impl Small {
    /// The bit of each half that tells.
    pub const TOLD: u64 = 1 << 62 | 1 << 30;

    /// Of a rule's threshold; none where the kernels take none as great.
    pub fn of(threshold: f64) -> Option<Self> {
        // A threshold that is not above 0 makes no state small.
        let threshold = if threshold > 0.0 { threshold } else { 0.0 };
        (threshold <= 2.0).then_some(Self { threshold })
    }

    /// The bias, in both halves.
    pub fn bias(self) -> u64 {
        let least = f64::from_bits((1023 - 512) << 52);
        let high = self.threshold.max(least).to_bits().div_ceil(1 << 32);
        let negated = (1 << 32) - high;
        negated << 32 | negated
    }

    /// Whether what is gathered tells for certain that no state was small and that each was finite: neither half tells of
    /// any. One that is not finite has a high half of at least 0x7FF00000, from which a threshold of at most 1, whose own
    /// is at most 0x3FF00000, leaves 2³⁰ or more, so that bit 30 is set.
    pub fn clears(self, gathered: u64) -> bool {
        self.threshold <= 1.0 && gathered & Self::TOLD == 0
    }

    /// Whether either half of what is gathered tells of a small state.
    pub fn tells(self, gathered: u64) -> bool {
        self.threshold > 0.0 && gathered & Self::TOLD != 0
    }

    /// Whether the least magnitude of a state over some samples tells of a small one, or is no number, which the kernels that
    /// keep such magnitudes make of it where the state is not finite in the end.
    #[expect(
        clippy::neg_cmp_op_on_partial_ord,
        reason = "what is no number is not above the threshold either"
    )]
    pub fn least_tells(self, least: f64) -> bool {
        !(least >= self.threshold)
    }
}
