// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Resampling by powers of 2 through cascades of halfband stages (docs/ALGORITHMS.md §2.1): a plan
//! of m stages, each converting by 2, decimates by 2ᵐ or interpolates by 2ᵐ.
//!
//! Stage ℓ, from 1 beside the base rate fₛ to m beside the highest, runs between 2^(ℓ−1)fₛ and
//! 2^ℓfₛ, and its passband is given in cycles per sample of its higher rate. A decimator's stage
//! folds the band [1/2 − p, 1/2] of its input onto its passband [0, p] as it keeps every second
//! sample, and an interpolator's stage puts there the image of its passband as it inserts a 0
//! between its samples, so that each stage stops that band: for a passband of p₀ cycles per sample
//! of the base rate, stage ℓ passes p₀/2^ℓ and stops [1/2 − p₀/2^ℓ, 1/2], whose transition
//! 1/2 − p₀/2^(ℓ−1) is the narrowest at stage 1. A decimator runs its stages from m down to 1, so
//! that its last stage is the steepest, and an interpolator from 1 up to m, so that its first is.
//!
//! Each stage is a Kaiser-windowed halfband, of linear phase ([`kaiser`]), or an elliptic halfband
//! of two allpass paths, lighter and of less delay ([`elliptic`]), each designed in double-double
//! for its own passband and attenuation ([`Specification`]). Running a stage allocates nothing,
//! and gives the same output however its input is divided ([`Decimator`], [`Interpolator`]).

use std::collections::TryReserveError;
use std::fmt;

use crate::arch;
use crate::dd::{DoubleDouble, exact_f64};
use crate::level::Level;

pub mod elliptic;
pub mod kaiser;
mod run;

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
    /// The attenuation of its stopband [1/2 − p, 1/2], in decibels above 0.
    pub attenuation: f64,
}

/// The specifications of the m = `stages` stages that resample by 2ᵐ, from stage 1 beside the base
/// rate: each of `kind`, stage ℓ passing p₀/2^ℓ, p₀ = `passband` in cycles per sample of the base
/// rate, and stopping its band by `attenuation` decibels. A plan takes them as they are or with any
/// stage's changed.
///
/// # Errors
///
/// [`Error::Passband`] unless p₀ lies in (0, 1/2); [`Error::Memory`] where their memory cannot be
/// had.
pub fn specifications(stages: u32, passband: f64, attenuation: f64, kind: Kind) -> Result<Vec<Specification>, Error> {
    if !(passband > 0.0 && passband < 0.5) {
        return Err(Error::Passband);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(usize::try_from(stages).map_err(|_| Error::Length)?)?;
    let mut stage_passband = passband;
    for _ in 0..stages {
        stage_passband *= 0.5;
        out.push(Specification {
            kind,
            passband: stage_passband,
            attenuation,
        });
    }
    Ok(out)
}

/// A stage's design.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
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
            Self::Windowed(design) => exact_f64(u64::try_from(design.taps.len() - 1).expect("a count of taps")),
            Self::Elliptic(design) => elliptic::delay(&design.coefficients),
        }
    }

    /// The stage's response at t = `turns` cycles per sample of its higher rate, in double-double,
    /// with a bound of each part's error: (320n + 300)u² for an elliptic stage of n coefficients,
    /// whose response is at most 1 in size, and (3d + 160)u²·B for a windowed one, B = Σ|cₖ|, which
    /// bounds its response's size.
    fn response(&self, turns: f64) -> ((DoubleDouble, DoubleDouble), f64, f64) {
        let u2 = f64::from_bits((1023 - 106) << 52);
        match self {
            Self::Windowed(design) => {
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

/// The order in which a Kaiser-windowed stage sums its terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// The two inputs that a tap takes added first, for (d + 1)/2 fused steps from the outermost pair to
    /// the innermost: the portable form's.
    Pairs,
    /// Each input by a fused step of its own, d + 1 of them from the oldest to the newest: the kernels',
    /// which hand each input to all lanes of a vector at once.
    Inputs,
}

/// A plan of halfband stages, from stage 1 beside the base rate: their designs, and what the kernels
/// of its level go by.
#[derive(Debug)]
pub struct Plan {
    stages: Vec<Stage>,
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
    Windowed(arch::Windowed),
    Elliptic(arch::Paths),
}

impl Laid {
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
    /// # Errors
    ///
    /// As each stage's design gives them ([`kaiser::design`], [`elliptic::design`]), and
    /// [`Error::Memory`] where the plan's memory cannot be had.
    pub fn new(specifications: &[Specification]) -> Result<Self, Error> {
        let mut stages = Vec::new();
        stages.try_reserve_exact(specifications.len())?;
        for specification in specifications {
            stages.push(match specification.kind {
                Kind::Windowed => Stage::Windowed(kaiser::design(specification.passband, specification.attenuation)?),
                Kind::Elliptic => Stage::Elliptic(elliptic::design(specification.passband, specification.attenuation)?),
            });
        }
        let plan = Self {
            stages,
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

    /// The order in which a windowed stage, by its place among [`Plan::stages`], sums its terms at the
    /// plan's level.
    #[must_use]
    pub fn order(&self, stage: usize) -> Order {
        match self.kernels.get(stage) {
            Some(Laid::Windowed(_)) => Order::Inputs,
            _ => Order::Pairs,
        }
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
