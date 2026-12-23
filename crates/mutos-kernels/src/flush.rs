// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The rules for recursive states (`engine.flush_below` and `engine.nonfinite_state`, NODES §1.4),
//! which every part with recursive states takes as an argument: states that only hold past inputs, as a FIR filter's
//! delay line does, are left as they are, and so is a state of 0, of either sign.
//!
//! The rule for small states keeps numbers out of the states whose arithmetic takes some processors a hundred times as
//! long: a part applies it after each stretch of samples that it takes together, and what it takes away is part of the
//! part's error. That for states that are not finite decides which outputs are numbers again, and when, so that it
//! applies after each sample.

/// What becomes of a recursive state that is not finite (`engine.nonfinite_state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nonfinite {
    /// It is set to 0, and counted, for the node's warning.
    Zero,
    /// It is kept.
    Keep,
}

/// The rules for recursive states.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flush {
    /// A state of magnitude below this is set to 0 (`engine.flush_below`); 0 sets none.
    pub below: f64,
    /// What becomes of a state that is not finite.
    pub nonfinite: Nonfinite,
}

impl Flush {
    /// Whether the rule for states that are not finite has work to do on states that ran without it and are now
    /// `states`: such a state stays so in every recursion here, as each state's next value takes a product with it, so
    /// that the last ones tell of all.
    pub(crate) fn takes_any(self, states: impl IntoIterator<Item = f64>) -> bool {
        self.nonfinite == Nonfinite::Zero && !states.into_iter().fold(true, |all, state| all & state.is_finite())
    }

    /// The rule for a state that is not finite, which counts one that it sets to 0 in `resets`.
    pub(crate) fn reset(self, state: &mut f64, resets: &mut u64) {
        if self.nonfinite == Nonfinite::Zero && !state.is_finite() {
            *resets += 1;
            *state = 0.0;
        }
    }

    /// The rule for a small state.
    pub(crate) fn settle(self, state: &mut f64) {
        if state.abs() < self.below {
            *state = 0.0;
        }
    }
}
