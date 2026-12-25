// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The integers of MIDI, and the numbers from 0 to 1 that they stand for (docs/DESIGN.md §4.4).
//!
//! The same velocity has 7 bits in MIDI 1.0 and 16 in MIDI 2.0, and the standard tells how an integer goes from few bits to
//! more (M2-115-U). A number from 0 to 1 is what it comes to when this has no end.

/// How the standard takes an integer to more bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scaling {
    /// The least, the middle and the greatest integer stay what they are, and stand for 0, 1/2 and 1 with any number of bits.
    /// So do velocities and most controllers.
    MinCenterMax,
    /// Zeros follow, as behind a number of a fixed point. The greatest integer stands for less than 1.
    ZeroExtension,
}

/// The middle and the greatest one of the integers of so many bits.
const fn bounds<const BITS: u32>() -> [u32; 2] {
    const { assert!(1 < BITS && BITS <= 32, "MIDI has integers of 2 to 32 bits") };
    [1 << (BITS - 1), u32::MAX >> (32 - BITS)]
}

impl Scaling {
    /// The number that an integer of so many bits stands for, to the nearest binary64. One of more bits counts as the
    /// greatest.
    #[must_use]
    pub fn number<const BITS: u32>(self, integer: u32) -> f64 {
        let [middle, greatest] = bounds::<BITS>();
        let integer = integer.min(greatest);
        match self {
            // Above the middle, all bits but the highest are repeated without end. The sum of these is a fraction.
            Self::MinCenterMax if integer > middle => f64::from(integer - 1) / f64::from(greatest - 1),
            _ => f64::from(integer) / (2.0 * f64::from(middle)),
        }
    }

    /// The integer of so many bits whose number is nearest to this one; beyond the ends, that at the end.
    #[must_use]
    pub fn integer<const BITS: u32>(self, number: f64) -> u32 {
        let [middle, greatest] = bounds::<BITS>();
        let whole = match self {
            Self::MinCenterMax if number > 0.5 => number * f64::from(greatest - 1) + 1.0,
            _ => number * (2.0 * f64::from(middle)),
        };
        nearest(whole).min(greatest)
    }
}

/// The nearest whole number that there is.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a number beyond the integers becomes the one at the end, and no number becomes 0"
)]
fn nearest(x: f64) -> u32 {
    x.round_ties_even() as u32
}

#[cfg(test)]
mod tests {
    use super::Scaling::{self, MinCenterMax, ZeroExtension};

    /// One step of the integers of 16 bits, and one of those of 32.
    const STEPS: [f64; 2] = [1.0 / 65_536.0, 1.0 / 4_294_967_296.0];

    fn come_back<const BITS: u32>(scaling: Scaling) {
        let greatest = u32::MAX >> (32 - BITS);
        let comes_back = |integer| {
            let number = scaling.number::<BITS>(integer);
            assert_eq!(scaling.integer::<BITS>(number), integer, "{scaling:?}, {BITS} bits");
            number
        };
        // All of them, or many in equal steps, stand for numbers that rise.
        let step = usize::try_from(greatest / 0xFFFF).map_or(1, |step| step.max(1));
        let numbers: Vec<f64> = (0..=greatest).step_by(step).map(comes_back).collect();
        assert!(numbers.is_sorted_by(|low, high| low < high));
        assert!(numbers.iter().all(|number| (0.0..=1.0).contains(number)));
        for near in [0, greatest / 2, greatest] {
            for integer in near.saturating_sub(99)..=near.saturating_add(99).min(greatest) {
                comes_back(integer);
            }
        }
    }

    #[test]
    fn integers_come_back() {
        for scaling in [MinCenterMax, ZeroExtension] {
            come_back::<2>(scaling);
            come_back::<7>(scaling);
            come_back::<14>(scaling);
            come_back::<16>(scaling);
            come_back::<32>(scaling);
        }
    }

    #[test]
    fn the_ends_and_the_middle_are_the_same_with_any_number_of_bits() {
        let of_7 = [0, 64, 127].map(|integer| MinCenterMax.number::<7>(integer));
        let of_14 = [0, 0x2000, 0x3FFF].map(|integer| MinCenterMax.number::<14>(integer));
        let of_16 = [0, 0x8000, 0xFFFF].map(|integer| MinCenterMax.number::<16>(integer));
        let of_32 = [0, 0x8000_0000, u32::MAX].map(|integer| MinCenterMax.number::<32>(integer));
        for of in [of_7, of_14, of_16, of_32] {
            assert_eq!(of.map(f64::to_bits), [0.0, 0.5, 1.0_f64].map(f64::to_bits));
        }
        let fixed = [0, 64, 127].map(|integer| ZeroExtension.number::<7>(integer));
        assert_eq!(fixed.map(f64::to_bits), [0.0, 0.5, 127.0 / 128.0].map(f64::to_bits));
        // More than there is counts as the end.
        assert_eq!(
            [-1.0, 0.0, 1.0, 2.0, f64::NAN].map(|x| MinCenterMax.integer::<7>(x)),
            [0, 0, 127, 127, 0]
        );
        assert_eq!(
            [-1.0, 1.0, 2.0].map(|x| ZeroExtension.integer::<32>(x)),
            [0, u32::MAX, u32::MAX]
        );
        assert_eq!(MinCenterMax.number::<7>(500).to_bits(), 1.0_f64.to_bits());
    }

    #[test]
    fn a_value_of_few_bits_is_the_same_as_the_standard_makes_of_it() {
        // The examples of M2-115-U, tables 5 to 7.
        for (of_7, of_16, of_32) in [
            (0, 0x0000, 0x0000_0000),
            (5, 0x0A00, 0x0A00_0000),
            (30, 0x3C00, 0x3C00_0000),
            (32, 0x4000, 0x4000_0000),
            (64, 0x8000, 0x8000_0000),
            (70, 0x8C30, 0x8C30_C30C),
            (96, 0xC104, 0xC104_1041),
            (120, 0xF1C7, 0xF1C7_1C71),
            (127, 0xFFFF, 0xFFFF_FFFF),
        ] {
            let number = MinCenterMax.number::<7>(of_7);
            // The standard's integers are the first bits of the number, as many as there are.
            let first = [ZeroExtension.number::<16>(of_16), ZeroExtension.number::<32>(of_32)];
            assert!((0.0..=STEPS[0]).contains(&(number - first[0])), "{of_7}: {number}");
            assert!((0.0..=STEPS[1]).contains(&(number - first[1])), "{of_7}: {number}");
            // And they stand for the same number, to within one of their steps.
            let same = [MinCenterMax.number::<16>(of_16), MinCenterMax.number::<32>(of_32)];
            assert!((number - same[0]).abs() < STEPS[0], "{of_7}: {number}, {same:?}");
            assert!((number - same[1]).abs() < STEPS[1], "{of_7}: {number}, {same:?}");
            assert_eq!(same.map(|number| MinCenterMax.integer::<7>(number)), [of_7; 2]);
        }
        for (of_16, of_32) in [
            (30, 0x001E_0000),
            (40000, 0x9C40_3880),
            (49152, 0xC000_8001),
            (65000, 0xFDE8_FBD1),
        ] {
            let [number, same] = [MinCenterMax.number::<16>(of_16), MinCenterMax.number::<32>(of_32)];
            assert!((number - same).abs() < STEPS[1], "{of_16}: {number}, {same}");
        }
    }
}
