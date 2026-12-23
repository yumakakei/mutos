// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The discrete Fourier transform of any length (docs/ALGORITHMS.md §2.8).
//!
//! [`ComplexFft`] is the plan of the transform of n complex numbers,
//! Xₖ = Σⱼ xⱼ e^(−2πi·jk/n), forward, and with e^(+2πi·jk/n), inverse, neither normalized, as
//! FFTW does: the inverse of the forward transform is n times the input. [`RealFft`] is the plan of
//! the transform of n real numbers, giving its bins 0 to ⌊n/2⌋, and of its inverse. Both take
//! complex numbers as an array of real parts and one of imaginary parts, which vectors of any
//! length read and write without rearranging them, in the transforms and in what takes the bins.
//!
//! A plan is made once, off the audio thread, and is a function of its length alone (docs/
//! ALGORITHMS.md §1): its factorization into radices, or Bluestein's algorithm where the length has
//! large prime factors, chosen by a fixed count of operations and never by measuring time, and its
//! twiddles, computed in double-double and rounded once (`turns`), the same bits on every system.
//! Running a plan allocates nothing: the caller hands it a scratch buffer of
//! [`ComplexFft::scratch_length`] numbers, so that one read-only plan can serve several nodes.
//!
//! Where the arrays lie changes no result, but the time: a transform is fastest where each array begins at a cache
//! line, and where no two of them begin within about 1 KB of one another, counted within a page of 4096 bytes. A
//! processor that compares addresses by their lowest 12 bits first takes a write to one array for one to the
//! number of another that it reads next.
//!
//! Each plan bounds its own error ([`ErrorBound`]), from an analysis of the roundings of the
//! operations that it runs, which the tests hold it to against references in double-double.

mod bluestein;
mod mixed;
mod real;
mod stages;
pub mod turns;

use std::collections::TryReserveError;
use std::fmt;

pub use real::RealFft;

use crate::level::Level;

/// The unit of rounding of binary64, u = 2⁻⁵³.
const U: f64 = f64::EPSILON / 2.0;

/// μ, the bound of a twiddle's error relative to its size: u for the rounding of each part, and
/// 2⁻⁴⁰ of that for the double-double's own error (`turns`).
const MU: f64 = U * (1.0 + 1.0 / 1_099_511_627_776.0);

/// A complex number of two binary64.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex {
    /// The real part.
    pub re: f64,
    /// The imaginary part.
    pub im: f64,
}

impl Complex {
    /// 0.
    pub const ZERO: Self = Self { re: 0.0, im: 0.0 };

    /// re + i·im.
    #[must_use]
    pub const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
}

/// The bound of a transform's error: the computed transform ŷ of an input x lies within
/// `scale·‖x‖₂ + floor` of the exact transform y in the 2-norm, wherever no step of it overflows.
/// `floor` bounds what roundings below binary64's normal numbers add; it matters only for inputs
/// within some orders of magnitude of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErrorBound {
    /// The factor of the input's 2-norm.
    pub scale: f64,
    /// The bound of what underflow adds, absolutely.
    pub floor: f64,
}

/// Why a plan cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    /// A transform of no numbers, which is not defined.
    ZeroLength,
    /// A length beyond what the reduction of the twiddles' angles takes, 2⁵¹ for the complex
    /// transform, whose Bluestein form takes twiddles of twice its length, far beyond any memory.
    TooLong,
    /// The plan's memory could not be had.
    Memory(TryReserveError),
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroLength => write!(f, "a transform of no numbers"),
            Self::TooLong => write!(f, "a transform longer than 2^51"),
            Self::Memory(error) => write!(f, "the plan's memory could not be had: {error}"),
        }
    }
}

impl std::error::Error for PlanError {}

impl From<TryReserveError> for PlanError {
    fn from(error: TryReserveError) -> Self {
        Self::Memory(error)
    }
}

/// The longest complex transform: 2⁵¹, below which twice the length is a denominator that the
/// reduction of angles takes (`turns::LIMIT`).
const LONGEST: usize = 1 << 51;

/// The plan of the complex transform of one length.
#[derive(Debug)]
pub struct ComplexFft {
    /// How the transform is computed.
    form: Form,
    /// The bound of its error.
    bound: ErrorBound,
    level: Level,
}

/// How a complex transform is computed.
#[derive(Debug)]
enum Form {
    /// Radices 2, 4, 8 and odd primes, in stages (`mixed`).
    Mixed(mixed::Mixed),
    /// Bluestein's algorithm, through transforms of a length whose prime factors are 2, 3 and 5.
    Bluestein(Box<bluestein::Bluestein>),
}

impl ComplexFft {
    /// The plan of the transform of `length` complex numbers.
    ///
    /// # Errors
    ///
    /// [`PlanError::ZeroLength`] for a length of 0, [`PlanError::TooLong`] beyond 2⁵¹, and
    /// [`PlanError::Memory`] where the plan's memory cannot be had.
    pub fn new(length: usize) -> Result<Self, PlanError> {
        if length == 0 {
            return Err(PlanError::ZeroLength);
        }
        if length > LONGEST {
            return Err(PlanError::TooLong);
        }
        let factors = mixed::factors(length);
        let form = if bluestein::chosen(length, &factors) {
            Form::Bluestein(Box::new(bluestein::Bluestein::new(length)?))
        } else {
            Form::Mixed(mixed::Mixed::new(length, &factors)?)
        };
        let bound = match &form {
            Form::Mixed(plan) => plan.bound(),
            Form::Bluestein(plan) => plan.bound(),
        };
        let plan = Self {
            form,
            bound,
            level: Level::PORTABLE,
        };
        Ok(plan.at(Level::best()))
    }

    /// The plan of the same transform for another level of instruction set, which gives the same bits, as every level takes
    /// the same operations.
    #[must_use]
    pub fn at(mut self, level: Level) -> Self {
        match &mut self.form {
            Form::Mixed(plan) => plan.set(level),
            Form::Bluestein(plan) => plan.set(level),
        }
        self.level = level;
        self
    }

    /// The level of instruction set that the plan is for.
    #[must_use]
    pub fn level(&self) -> Level {
        self.level
    }

    /// The length of the transform.
    #[must_use]
    pub fn length(&self) -> usize {
        match &self.form {
            Form::Mixed(plan) => plan.length(),
            Form::Bluestein(plan) => plan.length(),
        }
    }

    /// How many numbers the scratch buffer of [`forward`](Self::forward) and
    /// [`inverse`](Self::inverse) holds at least.
    #[must_use]
    pub fn scratch_length(&self) -> usize {
        match &self.form {
            Form::Mixed(plan) => plan.scratch_length(),
            Form::Bluestein(plan) => plan.scratch_length(),
        }
    }

    /// The radices of the stages, in their order, or those of the transforms inside Bluestein's
    /// algorithm with its length: the plan's choice, which the tests and the documentation show.
    #[must_use]
    pub fn radices(&self) -> (&[usize], Option<usize>) {
        match &self.form {
            Form::Mixed(plan) => (plan.radices(), None),
            Form::Bluestein(plan) => (plan.radices(), Some(plan.inner_length())),
        }
    }

    /// The bound of the error of [`forward`](Self::forward) and [`inverse`](Self::inverse).
    #[must_use]
    pub fn error_bound(&self) -> ErrorBound {
        self.bound
    }

    /// The forward transform of the numbers re + i·im, in place.
    ///
    /// # Panics
    ///
    /// If `re` and `im` are not the plan's length long, or `scratch` is shorter than
    /// [`scratch_length`](Self::scratch_length).
    pub fn forward(&self, re: &mut [f64], im: &mut [f64], scratch: &mut [f64]) {
        for part in [&*re, &*im] {
            assert_eq!(
                part.len(),
                self.length(),
                "the numbers of a transform of the plan's length"
            );
        }
        assert!(
            scratch.len() >= self.scratch_length(),
            "a scratch buffer as long as the plan asks"
        );
        match &self.form {
            Form::Mixed(plan) => plan.run(re, im, scratch),
            Form::Bluestein(plan) => plan.run(re, im, scratch),
        }
    }

    /// The forward transform of the numbers whose real and imaginary parts are the `pairs`, in turn, into re + i·im, of the
    /// plan's length each.
    fn forward_pairs(&self, pairs: &[f64], re: &mut [f64], im: &mut [f64], scratch: &mut [f64]) {
        if let Form::Mixed(plan) = &self.form
            && plan.run_pairs(pairs, re, im, scratch)
        {
            return;
        }
        for (&[real, imaginary], (re, im)) in pairs.as_chunks::<2>().0.iter().zip(re.iter_mut().zip(&mut *im)) {
            (*re, *im) = (real, imaginary);
        }
        self.forward(re, im, scratch);
    }

    /// The inverse transform of the numbers re + i·im, in place, not normalized: the forward one
    /// with the parts exchanged before and after it, exactly, as exchanging them takes z to i·z̄.
    ///
    /// # Panics
    ///
    /// As [`forward`](Self::forward).
    pub fn inverse(&self, re: &mut [f64], im: &mut [f64], scratch: &mut [f64]) {
        self.forward(im, re, scratch);
    }
}

/// The least subnormal binary64, 2⁻¹⁰⁷⁴, exactly: the floors of the bounds are counted in it, and
/// not through `f64::powi`, whose accuracy Rust leaves unspecified.
const TINY: f64 = f64::from_bits(1);

/// x·(1 + 2⁻⁴⁰), raising a bound computed in binary64 above the roundings of its own computation.
fn raised(x: f64) -> f64 {
    x * (1.0 + 2.0f64.powi(-40))
}
