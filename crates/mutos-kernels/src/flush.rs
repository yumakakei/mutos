// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: GPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// General Public License, version 3 or any later version
// (LICENSES/GPL-3.0-or-later.txt).

//! The rules for recursive states (`engine.flush_below` and `engine.nonfinite_state`, NODES §1.4),
//! which every part with recursive states takes as an argument and applies to each such state after
//! each of its samples: states that only hold past inputs, as a FIR filter's delay line does, are
//! left as they are. Each rule is a function of the state alone, so that it does not make an output
//! depend on how the input is divided.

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
    /// A finite state of magnitude below this is set to 0 (`engine.flush_below`); 0 sets none.
    pub below: f64,
    /// What becomes of a state that is not finite.
    pub nonfinite: Nonfinite,
}

impl Flush {
    /// The rules applied to one state; a state set to 0 for not being finite counted in `resets`.
    pub(crate) fn apply(self, state: &mut f64, resets: &mut u64) {
        if !state.is_finite() {
            if self.nonfinite == Nonfinite::Zero {
                *state = 0.0;
                *resets += 1;
            }
        } else if state.abs() < self.below {
            *state = 0.0;
        }
    }
}
