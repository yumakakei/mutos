// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Numbers of binary64 that can be told apart.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};

/// A binary64 that is a number, an infinity among them, and whose 0 has no sign: equal ones are the same, and all of them
/// have an order, as the types of a graph and what is computed from them need it.
#[derive(Clone, Copy)]
pub struct Real(f64);

impl Real {
    /// 0.
    pub const ZERO: Self = Self(0.0);

    /// The number of a binary64; none for NaN.
    #[must_use]
    pub fn new(x: f64) -> Option<Self> {
        // −0 + 0 is 0.
        (!x.is_nan()).then_some(Self(x + 0.0))
    }

    /// The number of a finite binary64.
    #[must_use]
    pub fn finite(x: f64) -> Option<Self> {
        x.is_finite().then_some(Self(x + 0.0))
    }

    /// The number as a binary64.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl PartialEq for Real {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Real {}

impl PartialOrd for Real {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Real {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl Hash for Real {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

impl fmt::Debug for Real {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Real;

    #[test]
    fn zeros_are_one_and_nothing_is_no_number() {
        assert_eq!(Real::new(-0.0), Real::new(0.0));
        assert_eq!(Real::finite(-0.0).map(|zero| zero.get().is_sign_positive()), Some(true));
        assert_eq!((Real::new(f64::NAN), Real::finite(f64::NAN)), (None, None));
        assert_eq!(Real::finite(f64::NEG_INFINITY), None);
        assert!(Real::new(f64::NEG_INFINITY) < Real::new(-1e300) && Real::new(-1e300) < Real::new(1e-300));
    }
}
