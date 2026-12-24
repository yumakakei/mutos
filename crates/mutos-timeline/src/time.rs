// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The two bases of time (docs/DESIGN.md §4.1), each a type of its own, so that no beat is ever added to a second: only a
//! tempo map leads from the one to the other.
//!
//! What a project holds is a fraction, [`Beats`] and [`Seconds`]. What a tempo map computes is none, as logarithms and the
//! like come into it: it is a double-double, `Beats<DoubleDouble>` and `Seconds<DoubleDouble>`, from which `nearest` leads
//! back to a fraction, and `sample` to a place in a stream of samples.

use mutos_math::dd::DoubleDouble;

use crate::Rational;
use crate::rational::{quotient, units};

/// A base of time: positions on the timeline, from its origin on or before it, and lengths of it.
macro_rules! base {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name<T = Rational>(pub T);

        impl $name {
            /// The origin, or no length.
            pub const ZERO: Self = Self(Rational::ZERO);

            /// The sum, exact or the nearest that there is; none beyond the range.
            #[must_use]
            pub fn checked_add(self, other: Self) -> Option<Self> {
                self.0.checked_add(other.0).map(Self)
            }

            /// The difference, likewise.
            #[must_use]
            pub fn checked_sub(self, other: Self) -> Option<Self> {
                self.0.checked_sub(other.0).map(Self)
            }

            /// So many times as much, likewise.
            #[must_use]
            pub fn checked_mul(self, times: Rational) -> Option<Self> {
                self.0.checked_mul(times).map(Self)
            }
        }

        impl $name<DoubleDouble> {
            /// The fraction nearest to it, or none beyond the range of fractions: the simple fraction from which it was
            /// computed, where the rounding of the computation alone lies between them ([`Rational::nearest`]).
            #[must_use]
            pub fn nearest(self) -> Option<$name> {
                Rational::nearest(self.0).map($name)
            }
        }

        impl From<$name> for $name<DoubleDouble> {
            /// Within 2⁻¹⁰² of itself.
            fn from(exact: $name) -> Self {
                Self(exact.0.to_double_double())
            }
        }
    };
}

base! {
    /// Beats, each a quarter note, whatever the metre: what follows the structure of the music stands in beats.
    Beats
}

base! {
    /// Seconds: the contents of audio clips flow in seconds, whatever the tempo.
    Seconds
}

/// A place in a stream of samples, which begins at 0 seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SamplePosition {
    /// The sample nearest to it, the later one of two as near.
    pub index: i64,
    /// How far behind that sample it lies, in samples: from −1/2 to 1/2.
    pub offset: f64,
}

impl Seconds {
    /// The place at a rate, in samples a second: the sample exactly, how far behind it within a unit in its last place. None
    /// where the rate is not above 0, or the sample has no number of 64 bits.
    #[must_use]
    pub fn sample(self, rate: Rational) -> Option<SamplePosition> {
        if rate <= Rational::ZERO {
            return None;
        }
        let (index, offset) = self.0.rounded_product(rate)?;
        Some(SamplePosition { index, offset })
    }
}

impl Seconds<DoubleDouble> {
    /// The place at a rate, in samples a second, within 2⁻⁵⁴ of a sample and 2⁻¹⁰⁰ of the whole way from 0, besides what the
    /// seconds err by. None where the rate is not above 0, or the sample has no number of 64 bits.
    #[must_use]
    pub fn sample(self, rate: Rational) -> Option<SamplePosition> {
        /// The digits behind the binary point with which a place is taken apart.
        const DIGITS: i32 = 62;
        if rate <= Rational::ZERO {
            return None;
        }
        let place = units(self.0 * rate.to_double_double(), DIGITS)?;
        let index = (place + (1 << (DIGITS - 1))) >> DIGITS;
        Some(SamplePosition {
            index: i64::try_from(index).ok()?,
            offset: quotient(place - (index << DIGITS), 1 << DIGITS).to_f64(),
        })
    }
}

#[cfg(test)]
mod tests {
    use mutos_math::dd::DoubleDouble;

    use super::{SamplePosition, Seconds};
    use crate::Rational;

    fn r(numerator: i64, denominator: i64) -> Rational {
        Rational::new(numerator, denominator).expect("a rational number")
    }

    #[test]
    fn a_place_is_the_nearest_sample_and_what_lies_beyond() {
        let rate = r(48_000, 1);
        for (seconds, rate, index, offset) in [
            (r(1, 3), rate, 16_000, 0.0),
            (r(-1, 3), rate, -16_000, 0.0),
            (r(1, 7), rate, 6857, 1.0 / 7.0),
            (r(-1, 7), rate, -6857, -1.0 / 7.0),
            // Of two samples as near, the later one.
            (r(5, 96_000), rate, 3, -0.5),
            (r(-5, 96_000), rate, -2, -0.5),
            // A rate of 48 kHz slowed for television is a fraction.
            (r(1001, 1000), r(48_000_000, 1001), 48_000, 0.0),
            (r(i64::MAX, 1), Rational::ONE, i64::MAX, 0.0),
        ] {
            let expected = Some(SamplePosition { index, offset });
            assert_eq!(Seconds(seconds).sample(rate), expected, "{seconds:?}");
            let near = Seconds::<DoubleDouble>::from(Seconds(seconds)).sample(rate);
            let near = near.expect("a sample");
            // The rounding of a third may put a place between two samples to either side.
            let apart = Rational::new(near.index - index, 1).expect("a small number");
            let off = apart.to_double_double().to_f64() + near.offset - offset;
            assert!(
                off.abs() < 1e-16 && near.offset.abs() <= 0.5,
                "{near:?}, not {expected:?}"
            );
        }
    }

    #[test]
    fn there_is_no_sample_beyond_64_bits_and_none_without_a_rate() {
        let whole_day = Seconds(r(86_400, 1));
        for rate in [Rational::ZERO, r(-1, 1)] {
            assert_eq!(whole_day.sample(rate), None);
            assert_eq!(Seconds::<DoubleDouble>::from(whole_day).sample(rate), None);
        }
        assert_eq!(whole_day.sample(r(i64::MAX, 1)), None);
        for seconds in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, 1e19, -1e19] {
            assert_eq!(Seconds(DoubleDouble::from_f64(seconds)).sample(Rational::ONE), None);
        }
    }
}
