// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The rules for recursive states (`engine.flush_below` and `engine.nonfinite_state`, NODES §1.4),
//! which every part with recursive states takes as an argument and applies to each such state after
//! each of its samples: states that only hold past inputs, as a FIR filter's delay line does, are
//! left as they are, and so is a state of 0, of either sign. Each rule is a function of the state
//! alone, so that it does not make an output depend on how the input is divided.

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
    /// A state that is not 0 and of magnitude below this is set to 0 (`engine.flush_below`); 0 sets
    /// none.
    pub below: f64,
    /// What becomes of a state that is not finite.
    pub nonfinite: Nonfinite,
}

impl Flush {
    /// Whether a rule has work to do on this state.
    pub(crate) fn takes(self, state: f64) -> bool {
        if state.is_finite() {
            state.abs() < self.below && state != 0.0
        } else {
            self.nonfinite == Nonfinite::Zero
        }
    }

    /// Whether a rule has work to do on any of these states: [`Flush::takes`] of all of them, with no branch on the way, so
    /// that vectors take them together. The bits of magnitudes are in the order of the magnitudes themselves, those of
    /// what is not finite last.
    pub(crate) fn takes_some(self, states: &[f64]) -> bool {
        let below = if self.below > 0.0 { self.below.to_bits() } else { 0 };
        let large = match self.nonfinite {
            Nonfinite::Zero => f64::INFINITY.to_bits(),
            Nonfinite::Keep => u64::MAX,
        };
        let taken = states.iter().fold(0, |taken, state| {
            let size = state.abs().to_bits();
            // Where the size is 0, one less is the greatest number of all.
            taken | u64::from(size.wrapping_sub(1) < below.saturating_sub(1)) | u64::from(size >= large)
        });
        taken != 0
    }

    /// Whether the rule for states that are not finite has work to do on states that ran without the
    /// rules and are now `states`: such a state stays so in every recursion here, as each state's next
    /// value takes a product with it, so that the last ones tell of all.
    pub(crate) fn takes_any(self, states: impl IntoIterator<Item = f64>) -> bool {
        self.nonfinite == Nonfinite::Zero && states.into_iter().any(|state| !state.is_finite())
    }

    /// The rules applied to one state; a state set to 0 for not being finite counted in `resets`.
    pub(crate) fn apply(self, state: &mut f64, resets: &mut u64) {
        if self.takes(*state) {
            *resets += u64::from(!state.is_finite());
            *state = 0.0;
        }
    }
}
