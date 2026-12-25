// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Resampling by powers of 2 through cascades of stages (docs/ALGORITHMS.md §2.1): a plan
//! of m stages, each converting by 2, decimates by 2ᵐ or interpolates by 2ᵐ.
//!
//! Stage ℓ, from 1 beside the base rate fₛ to m beside the highest, runs between 2^(ℓ−1)fₛ and
//! 2^ℓfₛ, and its passband is given in cycles per sample of its higher rate. A decimator runs its
//! stages from m down to 1, and an interpolator from 1 up to m.
//!
//! **The stage beside the base rate is an edge.** Whatever lies above the base rate's Nyquist frequency
//! folds into the band below it as a decimator keeps every second sample, and an interpolator puts
//! images of the band there as it inserts a 0 between its samples. An edge stops all of that, right from
//! the Nyquist frequency on. Its response falls from 1 to 0 below it, between its passband's end and the
//! Nyquist frequency: a filter cannot do without this band, and its width is the shorter the longer the filter is.
//!
//! **The others are halfbands,** which cost half as much. One folds the band [1/2 − p, 1/2] of its
//! higher rate onto its passband [0, p], and stops that. Above the first stage, its passband is the
//! whole band of the base rate, 1/2^(ℓ+1), and what folds beyond that is stopped by the stages that follow.
//! Beside the base rate a halfband would not do: its response at the Nyquist frequency is 1/2, by its
//! symmetry, or √½ of an elliptic one, so that what lies about it folds back. A plan for the whole band takes none
//! there ([`Plan::new`]). Only where the signal holds nothing about that frequency, or another filter stops it, do halfbands
//! stand alone, in a plan for the part of the band that they pass ([`Plan::within`]).
//!
//! **What folds is bounded over the whole band,** from 0 up to the Nyquist frequency, and all of it together, through all
//! stages ([`Plan::aliasing`]). The bound holds for the coefficients as they are, their rounding included, and between the
//! points that it is computed from.
//!
//! A halfband is Kaiser-windowed, of linear phase ([`kaiser`]), or elliptic, of two allpass paths,
//! lighter and of less delay, but of another delay at each frequency ([`elliptic`]). Each stage is
//! designed in double-double for its own passband and attenuation ([`Specification`]). Running a stage allocates nothing,
//! and its outputs keep their bounds of error however its input is divided ([`Decimator`], [`Interpolator`]).

use core::f64::consts::LOG2_10;
use std::collections::TryReserveError;
use std::fmt;

use crate::arch;
use crate::level::Level;
use mutos_math::dd::{DoubleDouble, exact_f64};
use mutos_math::elementary::{exp2, log2};

pub mod elliptic;
pub mod kaiser;
mod run;
mod sections;

pub use crate::flush::{Flush, Nonfinite};
pub use run::{Decimator, Interpolator};

/// 20 log₁₀ 2⁵³ ≈ 319.09 decibels, the attenuation of u = 2⁻⁵³: binary64 attests no stopband below
/// it, and a design asked for more is the design for this.
pub const ATTESTED: f64 = 319.091_795_403_820_1;

/// Why a plan or a design cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A passband does not lie in (0, 1/4) of its stage's higher rate, or (0, 1/2) of the base
    /// rate.
    Passband,
    /// An attenuation is not above 0, or is NaN.
    Attenuation,
    /// The band of a plan does not lie in (0, 1/2] cycles per sample of the base rate, or a stage does not stop all that folds
    /// onto it: a halfband that does not pass all of it, as none beside the base rate passes the whole band.
    Band,
    /// A stage is longer than binary64 can design or attest: an elliptic stage's order beyond
    /// [`elliptic::LARGEST_ORDER`], or a windowed stage whose length passes 2⁶⁴ − 1, whose window's
    /// I₀(β) passes binary64, or whose half length passes [`kaiser::LARGEST_HALF`].
    Length,
    /// The memory that a plan or a design takes cannot be had.
    Memory(TryReserveError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Passband => f.write_str("a passband outside (0, 1/4) of its stage's higher rate"),
            Self::Attenuation => f.write_str("an attenuation not above 0 decibels"),
            Self::Band => f.write_str("a stage that does not stop all that folds onto the band"),
            Self::Length => f.write_str("a stage longer than binary64 can design or attest"),
            Self::Memory(error) => write!(f, "the memory of a halfband plan: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Memory(error) => Some(error),
            _ => None,
        }
    }
}

impl From<TryReserveError> for Error {
    fn from(error: TryReserveError) -> Self {
        Self::Memory(error)
    }
}

/// The kind of a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The Kaiser-windowed filter of the stage beside the base rate, of linear phase, which stops all from that rate's
    /// Nyquist frequency on ([`kaiser::edge`]).
    Edge,
    /// A Kaiser-windowed halfband, of linear phase ([`kaiser`]).
    Windowed,
    /// An elliptic halfband of two allpass paths ([`elliptic`]).
    Elliptic,
}

/// What a stage is designed for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Specification {
    /// Its kind.
    pub kind: Kind,
    /// Its passband p in cycles per sample of its higher rate, in (0, 1/4).
    pub passband: f64,
    /// The attenuation of its stopband, in decibels above 0: of [1/2 − p, 1/2], or, of an edge, of [1/4, 1/2].
    pub attenuation: f64,
}

/// The specifications of the m = `stages` stages that resample by 2ᵐ, from stage 1 beside the base
/// rate. That is an edge, which passes up to p₀ = `passband` cycles per sample of the base rate and stops all from the
/// Nyquist frequency on. The others are halfbands of `kind`, each of which passes the whole band of the base rate. A plan
/// takes them as they are or with any stage's changed.
///
/// So the plan keeps its promise over the whole band of the base rate, from 0 up to the Nyquist frequency: all that folds onto
/// a frequency of it, or all the images of one, 2ᵐ − 1 of them, are stopped by A = `attenuation` decibels together
/// ([`Plan::aliasing`]), as far as binary64 attests such a stopband. What lies up to p₀ passes, and only between p₀ and the
/// Nyquist frequency does the response fall. To that end each stage stops its band by more than A: by as many times as the
/// bound of what folds counts one stage's, 20 log₁₀ Σⱼ M^(j−1)S^(m−j) decibels, j from 1 to m, some 10 to 13 for three stages.
/// M and S are what that bound takes for the stages below and above, at the most that it can find where each stage stops A
/// decibels.
///
/// # Errors
///
/// [`Error::Passband`] unless p₀ lies in (0, 1/2); [`Error::Attenuation`] unless A is above 0; and [`Error::Memory`] where
/// their memory cannot be had.
pub fn specifications(stages: u32, passband: f64, attenuation: f64, kind: Kind) -> Result<Vec<Specification>, Error> {
    if !(passband > 0.0 && passband < 0.5) {
        return Err(Error::Passband);
    }
    if attenuation.is_nan() || attenuation <= 0.0 {
        return Err(Error::Attenuation);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(usize::try_from(stages).map_err(|_| Error::Length)?)?;
    // 1/cos(π/16), by which a bound from points lies above what it bounds at most, and what a stage of A decibels leaves.
    let (above, left) = (1.0196, exp2(-(attenuation * LOG2_10) / 20.0));
    let below = above * (1.0 + left);
    let pair = match kind {
        Kind::Elliptic => core::f64::consts::SQRT_2,
        Kind::Edge | Kind::Windowed => above * 2.0_f64.mul_add(left, 1.0),
    };
    // Σ M^(j−1)S^(m−j) by Horner's rule, and 2⁻¹⁰ of it for what the rounding of the coefficients moves.
    let (mut sum, mut power) = (0.0_f64, 1.0_f64);
    for _ in 0..stages {
        sum = sum.mul_add(pair, power);
        power *= below;
    }
    let attenuation = if stages > 1 {
        (20.0 / LOG2_10).mul_add(log2(sum * (1.0 + f64::from_bits((1023 - 10) << 52))), attenuation)
    } else {
        attenuation
    };
    // The base rate's Nyquist frequency, in cycles per sample of the stage's higher rate.
    let mut whole = 0.5;
    for stage in 0..stages {
        whole *= 0.5;
        let (kind, passband) = if stage == 0 {
            (Kind::Edge, 0.5 * passband)
        } else {
            (kind, whole)
        };
        out.push(Specification {
            kind,
            passband,
            attenuation,
        });
    }
    Ok(out)
}

/// A stage's design.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// The filter of the stage beside the base rate.
    Edge(kaiser::Design),
    /// A Kaiser-windowed halfband.
    Windowed(kaiser::Design),
    /// An elliptic halfband.
    Elliptic(elliptic::Design),
}

impl Stage {
    /// The stage's delay in samples of its higher rate: d for a windowed stage of 2d + 1 taps, the
    /// same at every frequency, and an elliptic stage's group delay at 0 Hz ([`elliptic::delay`]).
    ///
    /// # Panics
    ///
    /// If a windowed stage has no tap or 2⁵³ taps or more, which no design has.
    #[must_use]
    pub fn delay(&self) -> f64 {
        match self {
            Self::Edge(design) | Self::Windowed(design) => {
                exact_f64(u64::try_from(design.taps.len() - 1).expect("a count of taps"))
            }
            Self::Elliptic(design) => elliptic::delay(&design.coefficients),
        }
    }

    /// What [`Plan::aliasing`] takes of the stage, bounds all: δ, the largest magnitude of its response over the w = `width`
    /// cycles per sample below half its higher rate; M, the same from 0 to 1/4; and S, the largest sum of its magnitudes at two
    /// frequencies half a turn apart. An elliptic stage's paths pass every frequency by a magnitude of 1, so that its response,
    /// their mean, is never greater, and the powers of two such frequencies sum to 1, their magnitudes to √2 at most. Its
    /// design bounds what it leaves over as many cycles below half the rate as it passes, and a plan has none that passes fewer
    /// than w ([`Plan::within`]).
    fn extremes(&self, width: f64) -> [f64; 3] {
        let of = |bound: Option<f64>| bound.unwrap_or(f64::INFINITY);
        match self {
            Self::Edge(design) | Self::Windowed(design) => {
                let stopped = kaiser::bound(&design.taps, width).map(|bound| bound.value);
                [stopped, kaiser::largest(&design.taps), kaiser::paired(&design.taps)].map(of)
            }
            Self::Elliptic(design) => [design.bound, 1.0, core::f64::consts::SQRT_2.next_up()],
        }
    }

    /// The passband that the stage was designed for, in cycles per sample of its higher rate, and how far from 1 the magnitude
    /// of its response is there at most. That of an elliptic stage is √(1 − δ²) at least, δ what it leaves of its
    /// stopband, as the powers of the two sum to 1.
    fn passed(&self) -> (f64, f64) {
        match self {
            Self::Edge(design) | Self::Windowed(design) => (design.passband, design.ripple),
            Self::Elliptic(design) => (design.passband, (design.bound * design.bound).next_up()),
        }
    }

    /// The stage's response at t = `turns` cycles per sample of its higher rate, in double-double,
    /// with a bound of each part's error: (320n + 300)u² for an elliptic stage of n coefficients,
    /// whose response is at most 1 in size, and (3d + 160)u²·B for a windowed one, B = Σ|cₖ|, which
    /// bounds its response's size.
    fn response(&self, turns: f64) -> ((DoubleDouble, DoubleDouble), f64, f64) {
        let u2 = f64::from_bits((1023 - 106) << 52);
        match self {
            Self::Edge(design) | Self::Windowed(design) => {
                let size: f64 = design.taps.iter().skip(1).map(|h| 2.0 * h.abs()).sum::<f64>() + design.taps[0].abs();
                let size = size * 1.000_001;
                let half = exact_f64(u64::try_from(design.taps.len() - 1).expect("a count of taps"));
                (
                    kaiser::response_dd(&design.taps, turns),
                    3.0_f64.mul_add(half, 160.0) * u2 * size,
                    size,
                )
            }
            Self::Elliptic(design) => {
                let count = exact_f64(u64::try_from(design.coefficients.len()).expect("a count of coefficients"));
                (
                    elliptic::response_dd(&design.coefficients, turns),
                    320.0_f64.mul_add(count, 300.0) * u2,
                    1.0,
                )
            }
        }
    }
}

/// A plan of halfband stages, from stage 1 beside the base rate: their designs, and what the kernels
/// of its level go by.
#[derive(Debug)]
pub struct Plan {
    stages: Vec<Stage>,
    /// How far the band reaches that the plan is for, in cycles per sample of the base rate.
    band: f64,
    /// Each stage's coefficients laid out for the level's kernels.
    kernels: Vec<Laid>,
    level: Level,
    /// The most signals that go through it side by side, as an elliptic stage has kernels for.
    beside: usize,
}

/// What the kernels of a level go by for a stage.
#[derive(Debug)]
enum Laid {
    /// None, as the portable form serves the stage.
    Portable,
    /// The odd taps of an edge, and the even ones.
    Edge([arch::Windowed; 2]),
    Windowed(arch::Windowed),
    Elliptic(arch::Paths),
}

impl Laid {
    /// The taps of an edge, where the kernels take them.
    const fn edge(&self) -> Option<&[arch::Windowed; 2]> {
        match self {
            Self::Edge(windowed) => Some(windowed),
            _ => None,
        }
    }

    /// The taps of a windowed stage, where the kernels take them.
    const fn windowed(&self) -> Option<&arch::Windowed> {
        match self {
            Self::Windowed(windowed) => Some(windowed),
            _ => None,
        }
    }

    /// The coefficients of an elliptic stage, where the kernels take them.
    const fn elliptic(&self) -> Option<&arch::Paths> {
        match self {
            Self::Elliptic(paths) => Some(paths),
            _ => None,
        }
    }
}

impl Plan {
    /// The plan of these stages' specifications, from stage 1 beside the base rate, for the level that
    /// this processor runs best; with no stage, the plan resamples by 1.
    ///
    /// It is for the whole band of the base rate, from 0 up to the Nyquist frequency, and each stage has to stop all that folds
    /// onto that: stage 1 is an edge, and the halfbands above it pass the whole band.
    ///
    /// # Errors
    ///
    /// [`Error::Band`] where a stage does not; else as each stage's design gives them ([`kaiser::edge`], [`kaiser::design`],
    /// [`elliptic::design`]), and [`Error::Memory`] where the plan's memory cannot be had.
    pub fn new(specifications: &[Specification]) -> Result<Self, Error> {
        Self::within(0.5, specifications)
    }

    /// The same for the part of the band from 0 to `band` cycles per sample of the base rate, for signals that hold nothing
    /// above it, or whose part above it another filter stops, as that of the lowest rate of a chain does. Stage 1 may then be a
    /// halfband. What the plan promises ([`Plan::aliasing`], [`Plan::passed`]) holds for that part, and nothing for the rest.
    ///
    /// # Errors
    ///
    /// [`Error::Band`] unless the band reaches above 0 and no further than 1/2; and as [`Plan::new`].
    pub fn within(band: f64, specifications: &[Specification]) -> Result<Self, Error> {
        if !(band > 0.0 && band <= 0.5) {
            return Err(Error::Band);
        }
        // Stage ℓ folds what lies within band/2^ℓ of half its higher rate onto the band. A halfband stops what lies within its
        // passband of that, and an edge all from a quarter of the rate on.
        let mut scale = 1.0;
        for specification in specifications {
            scale *= 2.0;
            let passed = scale * specification.passband;
            if specification.kind != Kind::Edge && passed > 0.0 && passed < band {
                return Err(Error::Band);
            }
        }
        let mut stages = Vec::new();
        stages.try_reserve_exact(specifications.len())?;
        for specification in specifications {
            stages.push(match specification.kind {
                Kind::Edge => Stage::Edge(kaiser::edge(specification.passband, specification.attenuation)?),
                Kind::Windowed => Stage::Windowed(kaiser::design(specification.passband, specification.attenuation)?),
                Kind::Elliptic => Stage::Elliptic(elliptic::design(specification.passband, specification.attenuation)?),
            });
        }
        let plan = Self {
            stages,
            band,
            kernels: Vec::new(),
            level: Level::PORTABLE,
            beside: 1,
        };
        plan.at(Level::best())
    }

    /// The plan of the same stages for another level of instruction set.
    ///
    /// # Errors
    ///
    /// [`Error::Memory`] where the plan's memory cannot be had.
    pub fn at(mut self, level: Level) -> Result<Self, Error> {
        self.kernels.clear();
        self.kernels.try_reserve_exact(self.stages.len())?;
        for stage in &self.stages {
            let laid = match stage {
                Stage::Edge(design) => {
                    let (odd, even) = (&design.taps[..], &design.taps[..design.taps.len() - 1]);
                    let odd = arch::Windowed::of_every_second(level, odd)?;
                    let even = arch::Windowed::of_every_second(level, even)?;
                    odd.zip(even).map(|(odd, even)| Laid::Edge([odd, even]))
                }
                Stage::Windowed(design) => arch::Windowed::new(level, &design.taps)?.map(Laid::Windowed),
                Stage::Elliptic(design) => arch::Paths::new(level, &design.coefficients)?.map(Laid::Elliptic),
            };
            self.kernels.push(laid.unwrap_or(Laid::Portable));
        }
        self.level = level;
        let mut paths = self.kernels.iter().filter_map(Laid::elliptic);
        self.beside = paths.next().map_or(1, arch::Paths::most);
        Ok(self)
    }

    /// How many of so many signals, at least one, go through the plan together: as many as an elliptic stage has kernels
    /// for side by side.
    fn side_by_side(&self, signals: usize) -> usize {
        match signals.min(self.beside) {
            4.. => 4,
            2.. => 2,
            _ => 1,
        }
    }

    /// The level of instruction set that the plan is for.
    #[must_use]
    pub fn level(&self) -> Level {
        self.level
    }

    /// The stages' designs, from stage 1 beside the base rate.
    #[must_use]
    pub fn stages(&self) -> &[Stage] {
        &self.stages
    }

    /// The plan's delay in samples of the base rate: each stage's [`Stage::delay`] over 2^ℓ, summed
    /// from stage 1, exact for windowed stages while the sum has room in binary64.
    #[must_use]
    pub fn delay(&self) -> f64 {
        let mut scale = 1.0;
        self.stages.iter().fold(0.0, |sum, stage| {
            scale *= 0.5;
            stage.delay().mul_add(scale, sum)
        })
    }

    /// How far the band reaches that the plan is for, in cycles per sample of the base rate: 1/2 for the whole band.
    #[must_use]
    pub const fn band(&self) -> f64 {
        self.band
    }

    /// The bound of all that folds onto any one frequency of the plan's band together, which reaches from 0 up to the Nyquist
    /// frequency of the base rate unless the plan is for a part of it ([`Plan::within`]):
    /// what components of amplitude 1 at each of the 2ᵐ − 1 frequencies that a decimator folds onto it add to its output at
    /// most, and the sum of the amplitudes of the images that an interpolator leaves of one of amplitude 1.
    ///
    /// That is Σₖ |H((f + k)/2ᵐ)|, k from 1 to 2ᵐ − 1, of the plan's response H at every f in [−b, b] cycles per sample of
    /// the base rate, b = 1/2 for the whole band. Stage i sees such a frequency at (f + k)/2ⁱ. Where 2^(j−1) is the largest power
    /// of 2 that divides k, that is within b/2ʲ of 1/2 for stage j, which leaves δⱼ of it at most, and f/2ⁱ for each stage i below, which
    /// makes it Mᵢ times as large at most. For each stage i above, the k of one such j come in pairs that are half a turn apart
    /// there, and whose magnitudes sum to Sᵢ at most. So the sum is at most Σⱼ Π_(i<j) Mᵢ · δⱼ · Π_(i>j) Sᵢ, each of
    /// which is a bound for the coefficients as they are, their rounding included ([`kaiser::bound`], [`elliptic::bound`]);
    /// it is raised by 2⁻⁴⁰ of itself for its own roundings.
    ///
    /// It takes some 32d² steps for each stage of 2d + 1 taps.
    #[must_use]
    pub fn aliasing(&self) -> f64 {
        let (mut sum, mut below, mut width) = (0.0_f64, 1.0_f64, self.band);
        for stage in &self.stages {
            width *= 0.5;
            let [stopped, largest, paired] = stage.extremes(width);
            sum = sum.mul_add(paired, below * stopped);
            below *= largest;
        }
        sum * (1.0 + f64::from_bits((1023 - 40) << 52))
    }

    /// The plan's passband, in cycles per sample of the base rate, the narrowest of its stages' within its band, and the bound of how far from 1
    /// the magnitude of its response is there: Π(1 + rᵢ) − 1 of what each stage's is at most, raised by 2⁻⁴⁰ of itself and u for
    /// its own roundings. Where every stage is of linear phase, that is how far the plan is from a mere delay.
    #[must_use]
    pub fn passed(&self) -> (f64, f64) {
        let (mut passband, mut ripple, mut scale) = (self.band, 0.0_f64, 1.0_f64);
        for stage in &self.stages {
            scale *= 2.0;
            let (its, most) = stage.passed();
            passband = passband.min(scale * its);
            ripple = ripple.mul_add(1.0 + most, most);
        }
        (passband, ripple * (1.0 + f64::from_bits((1023 - 40) << 52)))
    }

    /// The plan's response at t = `turns` cycles per sample of its highest rate, as (real,
    /// imaginary) parts: the product of its stages' responses, stage ℓ at t·2^(m−ℓ) cycles per
    /// sample of its higher rate, in double-double, rounded once a part. It is the response of a
    /// decimator to what reaches its base rate unfolded, and that of an interpolator, whose stages'
    /// gain of 2 makes up for the zeros it inserts, to its input; with no stage it is 1. Each part
    /// lies within u of itself and [`Plan::response_bound`] of its value.
    #[must_use]
    pub fn response(&self, turns: f64) -> (f64, f64) {
        let (re, im, _) = self.response_dd(turns);
        (re.to_f64() + 0.0, im.to_f64() + 0.0)
    }

    /// The bound of [`Plan::response`]'s error beyond the rounding of its parts at t = `turns`:
    /// with each stage's response Ĥⱼ within eⱼ of its value Hⱼ and Mⱼ at least |Hⱼ|, the product lies
    /// within Σⱼ eⱼ Π_(i≠j) (Mᵢ + eᵢ) of the exact one, and each of the m − 1 products of
    /// double-doubles rounds within 20u² of Π(Mᵢ + eᵢ); computed in binary64 and raised by 2⁻⁴⁰ of
    /// itself for its own roundings.
    #[must_use]
    pub fn response_bound(&self, turns: f64) -> f64 {
        self.response_dd(turns).2
    }

    /// The product of the stages' responses in double-double, and its bound.
    fn response_dd(&self, turns: f64) -> (DoubleDouble, DoubleDouble, f64) {
        let u2 = f64::from_bits((1023 - 106) << 52);
        let mut product = (DoubleDouble::from_f64(1.0), DoubleDouble::from_f64(0.0));
        let (mut bound, mut size) = (0.0_f64, 1.0_f64);
        let mut scale = 1.0_f64;
        for stage in self.stages.iter().rev() {
            let ((re, im), error, most) = stage.response(turns * scale);
            product = (product.0 * re - product.1 * im, product.0 * im + product.1 * re);
            bound = bound.mul_add(most + error, error * size);
            size *= most + error;
            scale *= 2.0;
        }
        let count = exact_f64(u64::try_from(self.stages.len().saturating_sub(1)).expect("a count of stages"));
        let bound = (20.0 * u2 * count).mul_add(size, bound) * (1.0 + f64::from_bits((1023 - 40) << 52));
        (product.0, product.1, bound)
    }
}

/// A whole binary64 of [0, 2⁶⁴) as an integer.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a whole binary64 of [0, 2^64) converts exactly"
)]
fn whole_u64(value: f64) -> u64 {
    value as u64
}
