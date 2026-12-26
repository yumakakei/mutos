// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Channel layouts (docs/DESIGN.md §2.4): what each channel of an audio signal means, one after the other. They are data and
//! no list of formats, so that any places of loudspeakers and Ambisonics of any order can be told. Two layouts are the same
//! where their channels are, in the same order.

use std::collections::TryReserveError;
use std::fmt;
use std::sync::Arc;

use crate::Real;

/// Where a loudspeaker stands, seen from the listener.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Place {
    azimuth: Real,
    elevation: Real,
    distance: Option<Real>,
}

impl Place {
    /// The place at an azimuth, in degrees from the front to the left, at an elevation, in degrees from the height of the ears
    /// up, and, where it matters, at a distance in metres. An azimuth goes round, and is told from above −180 to 180.
    ///
    /// None where a number is not finite, the elevation beyond 90 degrees up or down, or the distance below 0.
    #[must_use]
    pub fn new(azimuth: f64, elevation: f64, distance: Option<f64>) -> Option<Self> {
        // Each step is exact, so that an angle within the range stays as it is.
        let azimuth = match Real::finite(azimuth)?.get() % 360.0 {
            left if left > 180.0 => left - 360.0,
            right if right <= -180.0 => right + 360.0,
            azimuth => azimuth,
        };
        let distance = match distance {
            None => None,
            Some(metres) => Some(Real::finite(metres).filter(|metres| metres.get() >= 0.0)?),
        };
        Some(Self {
            azimuth: Real::finite(azimuth)?,
            elevation: Real::finite(elevation).filter(|degrees| degrees.get().abs() <= 90.0)?,
            distance,
        })
    }

    /// The azimuth in degrees, from above −180 to 180: 0 in front, 90 to the left.
    #[must_use]
    pub fn azimuth(self) -> f64 {
        self.azimuth.get()
    }

    /// The elevation in degrees, from −90 to 90.
    #[must_use]
    pub fn elevation(self) -> f64 {
        self.elevation.get()
    }

    /// The distance in metres; none where the direction alone is told.
    #[must_use]
    pub fn distance(self) -> Option<f64> {
        self.distance.map(Real::get)
    }
}

/// How the components of Ambisonics are normalized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Normalization {
    /// Schmidt's semi-normalization, that of `AmbiX`.
    Sn3d,
    /// Full three-dimensional normalization.
    N3d,
    /// Furse and Malham's, by the largest value.
    FuMa,
}

/// An ear.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ear {
    /// The left one.
    Left,
    /// The right one.
    Right,
}

/// The SHA-512 of a file, which names it by its contents.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Digest(pub [u8; 64]);

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// What a channel means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    /// A signal without a place.
    Mono,
    /// What a loudspeaker at a place is to play.
    Speaker(Place),
    /// What a loudspeaker for the lowest frequencies at a place is to play, and those alone.
    LowFrequency(Place),
    /// A component of Ambisonics: the spherical harmonic of degree n, from 0 up without a limit, and of order m, from −n to
    /// n.
    Ambisonic {
        /// The degree n, which much of the literature of audio calls the order.
        degree: u32,
        /// The order m.
        order: i32,
        /// How it is normalized.
        normalization: Normalization,
    },
    /// What an ear is to hear.
    Ear {
        /// Which one.
        ear: Ear,
        /// The file of the head-related transfer function by which it was made, if that is known.
        response: Option<Digest>,
    },
    /// The sum of the left and the right channel.
    Mid,
    /// Their difference.
    Side,
    /// One that says nothing of itself but which it is, such as an input of a device.
    Numbered(u32),
}

/// The channels of an audio signal, at least one, in their order. A copy shares them.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Layout(Arc<Vec<Channel>>);

impl Layout {
    /// The layout of these channels.
    ///
    /// None where there is no channel, or a component of Ambisonics has an order beyond its degree.
    ///
    /// # Errors
    ///
    /// Where there is no memory for them.
    pub fn new(channels: &[Channel]) -> Result<Option<Self>, TryReserveError> {
        let is_one = |channel: &Channel| match channel {
            Channel::Ambisonic { degree, order, .. } => order.unsigned_abs() <= *degree,
            _ => true,
        };
        if channels.is_empty() || !channels.iter().all(is_one) {
            return Ok(None);
        }
        let mut own = Vec::new();
        own.try_reserve_exact(channels.len())?;
        own.extend_from_slice(channels);
        Ok(Some(Self(Arc::new(own))))
    }

    /// The channels.
    #[must_use]
    pub fn channels(&self) -> &[Channel] {
        &self.0
    }

    /// The layout that goes by a name: `mono`, `stereo`, `mid-side`, `5.1`, `7.1`, `5.1.2`, `5.1.4`, `7.1.4` or `22.2`. A
    /// name is short for the channels, and nothing more. The loudspeakers stand where ITU-R BS.2051 has them, in its order.
    /// None for any other name.
    ///
    /// # Errors
    ///
    /// Where there is no memory for the channels.
    pub fn named(name: &str) -> Result<Option<Self>, TryReserveError> {
        let labels = match name {
            "mono" => return Self::new(&[Channel::Mono]),
            "mid-side" => return Self::new(&[Channel::Mid, Channel::Side]),
            _ => NAMED.iter().find(|(other, _)| *other == name),
        };
        let mut channels = Vec::new();
        for label in labels.into_iter().flat_map(|(_, labels)| labels.split(' ')) {
            channels.try_reserve(1)?;
            channels.extend(loudspeaker(label));
        }
        Self::new(&channels)
    }
}

impl fmt::Debug for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.channels()).finish()
    }
}

/// The loudspeakers of the layouts that have names, by the labels of ITU-R BS.2051.
const NAMED: [(&str, &str); 7] = [
    ("stereo", "M+030 M-030"),
    ("5.1", "M+030 M-030 M+000 LFE1 M+110 M-110"),
    ("7.1", "M+030 M-030 M+000 LFE1 M+090 M-090 M+135 M-135"),
    ("5.1.2", "M+030 M-030 M+000 LFE1 M+110 M-110 U+030 U-030"),
    ("5.1.4", "M+030 M-030 M+000 LFE1 M+110 M-110 U+030 U-030 U+110 U-110"),
    (
        "7.1.4",
        "M+030 M-030 M+000 LFE1 M+090 M-090 M+135 M-135 U+045 U-045 U+135 U-135",
    ),
    (
        "22.2",
        "M+060 M-060 M+000 LFE1 M+135 M-135 M+030 M-030 M+180 LFE2 M+090 M-090 \
         U+045 U-045 U+000 T+000 U+135 U-135 U+090 U-090 U+180 B+000 B+045 B-045",
    ),
];

/// The loudspeaker of a label: M, U, B or T for the height of the ears, above it, below it or on top, and the azimuth; LFE1
/// and LFE2 for low frequencies, on the left and on the right.
fn loudspeaker(label: &str) -> Option<Channel> {
    let place = |azimuth, elevation| Place::new(azimuth, elevation, None);
    match label {
        "LFE1" => return place(45.0, -30.0).map(Channel::LowFrequency),
        "LFE2" => return place(-45.0, -30.0).map(Channel::LowFrequency),
        _ => {}
    }
    let (height, azimuth) = label.split_at_checked(1)?;
    let elevation = match height {
        "M" => 0.0,
        "U" => 30.0,
        "B" => -30.0,
        "T" => 90.0,
        _ => return None,
    };
    place(azimuth.parse().ok()?, elevation).map(Channel::Speaker)
}

#[cfg(test)]
mod tests {
    use super::{Channel, Digest, Ear, Layout, NAMED, Normalization, Place};

    fn layout(channels: &[Channel]) -> Option<Layout> {
        Layout::new(channels).expect("memory for a few channels")
    }

    #[test]
    fn an_azimuth_goes_round_and_keeps_its_digits() {
        for (told, held) in [
            (30.0, 30.0),
            (-0.1, -0.1),
            (180.0, 180.0),
            (-180.0, 180.0),
            (330.0, -30.0),
            (-270.0, 90.0),
            (720.5, 0.5),
            (-1e-300, -1e-300),
        ] {
            let place = Place::new(told, 0.0, None).expect("a direction");
            assert_eq!(place.azimuth().total_cmp(&held), std::cmp::Ordering::Equal, "{told}");
        }
        for (azimuth, elevation, distance) in [
            (f64::NAN, 0.0, None),
            (f64::INFINITY, 0.0, None),
            (0.0, 90.5, None),
            (0.0, f64::NAN, None),
            (0.0, 0.0, Some(-1.0)),
            (0.0, 0.0, Some(f64::INFINITY)),
        ] {
            assert_eq!(Place::new(azimuth, elevation, distance), None);
        }
    }

    /// The loudspeakers of ITU-R BS.2051's systems B, D, H and J and of its layout 0+7+0, as the reference renderer of the
    /// EBU has them: azimuth and elevation, and those for low frequencies.
    #[test]
    fn layouts_with_names_are_short_for_their_channels() {
        let direction = |(azimuth, elevation)| Place::new(azimuth, elevation, None).expect("a direction");
        let (ear, up) = (0.0, 30.0);
        let front = [(30.0, ear), (-30.0, ear), (0.0, ear), (45.0, -30.0)];
        let sides = [(90.0, ear), (-90.0, ear), (135.0, ear), (-135.0, ear)];
        let five = [front.as_slice(), &[(110.0, ear), (-110.0, ear)]].concat();
        let seven = [front.as_slice(), &sides].concat();
        let (near, far) = ([(30.0, up), (-30.0, up)], [(110.0, up), (-110.0, up)]);
        let corners = [(45.0, up), (-45.0, up), (135.0, up), (-135.0, up)];
        #[rustfmt::skip]
        let all = [
            (60.0, ear), (-60.0, ear), (0.0, ear), (45.0, -30.0), (135.0, ear), (-135.0, ear), (30.0, ear), (-30.0, ear),
            (180.0, ear), (-45.0, -30.0), (90.0, ear), (-90.0, ear), (45.0, up), (-45.0, up), (0.0, up), (0.0, 90.0),
            (135.0, up), (-135.0, up), (90.0, up), (-90.0, up), (180.0, up), (0.0, -30.0), (45.0, -30.0), (-45.0, -30.0),
        ];
        let named = |name| Layout::named(name).expect("memory for a few channels");
        for (name, low, directions) in [
            ("stereo", &[][..], front[..2].to_vec()),
            ("5.1", &[3], five.clone()),
            ("7.1", &[3], seven.clone()),
            ("5.1.2", &[3], [five.as_slice(), &near].concat()),
            ("5.1.4", &[3], [five.as_slice(), &near, &far].concat()),
            ("7.1.4", &[3], [seven.as_slice(), &corners].concat()),
            ("22.2", &[3, 9], all.to_vec()),
        ] {
            let channel = |(at, told)| {
                let place = direction(told);
                if low.contains(&at) {
                    Channel::LowFrequency(place)
                } else {
                    Channel::Speaker(place)
                }
            };
            let channels: Vec<Channel> = directions.into_iter().enumerate().map(channel).collect();
            assert_eq!(named(name), layout(&channels), "{name}");
        }
        assert_eq!(NAMED.len(), 7, "each has been looked at");
        assert_eq!(named("mono"), layout(&[Channel::Mono]));
        assert_eq!(named("mid-side"), layout(&[Channel::Mid, Channel::Side]));
        assert_eq!((named("quadro"), named("")), (None, None));
    }

    #[test]
    fn layouts_are_the_same_where_their_channels_are() {
        let place = |distance| Place::new(30.0, 0.0, distance).expect("a place");
        let [anywhere, near] = [None, Some(1.5)].map(|distance| layout(&[Channel::Speaker(place(distance))]));
        assert_ne!(anywhere, near, "a direction is not a place");
        let ambisonic = |degree, order, normalization| Channel::Ambisonic {
            degree,
            order,
            normalization,
        };
        let sn3d = Normalization::Sn3d;
        let first = [(0, 0), (1, -1), (1, 0), (1, 1)].map(|(n, m)| ambisonic(n, m, sn3d));
        assert!(layout(&first).is_some());
        let mut swapped = first;
        swapped.swap(1, 2);
        assert_ne!(layout(&first), layout(&swapped), "their order counts");
        assert_ne!(
            layout(&[ambisonic(1, 0, sn3d)]),
            layout(&[ambisonic(1, 0, Normalization::N3d)])
        );
        assert!(
            layout(&[ambisonic(u32::MAX, i32::MIN, sn3d)]).is_some(),
            "degrees have no limit"
        );
        assert_eq!(layout(&[ambisonic(2, -3, sn3d)]), None);
        assert_eq!(layout(&[]), None);
        let ear = |response| Channel::Ear {
            ear: Ear::Left,
            response,
        };
        assert_ne!(layout(&[ear(None)]), layout(&[ear(Some(Digest([7; 64])))]));
    }
}
