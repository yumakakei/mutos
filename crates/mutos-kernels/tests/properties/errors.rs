// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the errors of a part are measured by: its exact outputs in double-double, and the bound that an analysis of the
//! roundings gives them for any input and any order of the operations (docs/DESIGN.md §6.1). Every form of a part, at every level
//! and however its input is divided, is held to that, and none to what another form gives: an error that two forms shared would
//! pass.
//!
//! That bound alone decides whether a form is accurate. Beside it, the errors of long runs over noise are compared with what as
//! many independent roundings add up to in the root mean square. This is a model and bounds nothing, but it finds what the
//! bound leaves room for: a form that loses digits without need.

use std::fmt::{Debug, Display};

use mutos_math::dd::DoubleDouble;

/// The unit of rounding of binary64, u = 2⁻⁵³.
pub const U: f64 = f64::EPSILON / 2.0;

/// The least positive number of binary64, 2⁻¹⁰⁷⁴, twice as much as a rounding below the normal numbers errs by at most.
pub const TINY: f64 = f64::from_bits(1);

/// The magnitude up to which the references hold: beyond it, a sum in one order may pass binary64's numbers, and in another
/// not.
pub const LARGE: f64 = f64::from_bits((1023 + 900) << 52);

/// How many times the root mean square that independent roundings add up to an error's may be, in the check beside the bound: a form
/// may take the operations in another order than the documentation of its part states, by which the sums that it rounds are of
/// other sizes, but none may lose half a bit.
pub const ROOM: f64 = 1.25;

/// γ(m) = mu/(1 − mu), which bounds the relative error of a product of m factors 1 + δ, |δ| ≤ u.
#[must_use]
pub fn gamma(roundings: u32) -> f64 {
    let sum = f64::from(roundings) * U;
    sum / (1.0 - sum)
}

/// The variance of the rounding of a value `x` to binary64, all errors within half a unit of its last place alike: a twelfth
/// of the square of that unit, which is at least `least`; and 0 for 0, which is exact.
#[must_use]
pub fn variance(x: f64, least: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return 0.0;
    }
    let exponent = f64::from_bits(x.to_bits() & (0x7FF << 52));
    let place = (exponent * f64::EPSILON).max(least);
    place * place / 12.0
}

/// The numbers that the exact runs are taken in, and the responses to an error.
pub trait Number: Copy + std::ops::Add<Output = Self> + std::ops::Sub<Output = Self> {
    /// The number of a binary64, exactly.
    fn of(x: f64) -> Self;
    /// The product.
    fn times(self, y: Self) -> Self;
    /// The number rounded to binary64.
    fn rounded(self) -> f64;
}

impl Number for f64 {
    fn of(x: f64) -> Self {
        x
    }

    fn times(self, y: f64) -> Self {
        self * y
    }

    fn rounded(self) -> f64 {
        self
    }
}

impl Number for DoubleDouble {
    fn of(x: f64) -> Self {
        Self::from_f64(x)
    }

    fn times(self, y: Self) -> Self {
        self * y
    }

    fn rounded(self) -> f64 {
        self.hi
    }
}

/// A run some of whose states the rule of `engine.nonfinite_state` has set to 0. An error that is on its way through a section
/// goes on from there by the section's other states alone, so that the responses of the part, by which its errors are bounded
/// otherwise, do not tell what becomes of it.
pub trait Reset: Debug {
    /// What the output at this place may err by at most: every error of the run, as many times as much as this run makes of it on
    /// the way there.
    fn bound(&self, output: usize) -> f64;
}

/// The exact outputs of a run, and the bounds of the error of every form of it.
#[derive(Debug)]
pub struct Reference {
    /// The outputs in double-double, a NaN where one is not finite, as far as they are known: from the first one on that goes
    /// by a value beyond [`LARGE`], none is.
    pub outputs: Vec<DoubleDouble>,
    /// What no output may err by more than, for any order of the operations; nothing is promised where it is infinite.
    pub worst: f64,
    /// The root mean square over noise of what the roundings of the part's own order add up to, taken as independent: no bound, but
    /// what the check beside it goes by.
    pub usual: f64,
    /// The run, where some of its states were set to 0: an output may err by the greater one of its own bound and `worst`.
    pub reset: Option<Box<dyn Reset>>,
}

impl Reference {
    /// Panics unless these outputs, those from place `from` on, lie within the worst-case bound of the exact ones, and are not
    /// finite where those are not. Which number that is not finite an output is goes by the order of the operations.
    pub fn holds(&self, what: impl Display, from: usize, outputs: &[f64]) {
        if !self.worst.is_finite() {
            return;
        }
        let known = self.outputs.get(from..).unwrap_or(&[]);
        for (index, (&got, &want)) in outputs.iter().zip(known).enumerate() {
            if want.hi.is_finite() {
                let error = (DoubleDouble::from_f64(got) - want).hi.abs();
                let place = from + index;
                let own = || self.reset.as_ref().map_or(0.0, |run| run.bound(place));
                // A NaN is within no bound.
                assert!(
                    error <= self.worst || error <= own(),
                    "{what}: output {place} is {got:e}, {error:e} from the exact {:e}, beyond {:e} and {:e}",
                    want.hi,
                    self.worst,
                    own()
                );
            } else {
                assert!(
                    !got.is_finite(),
                    "{what}: output {} is {got:e}, but a number that is not finite goes into it",
                    from + index
                );
            }
        }
    }

    /// The root mean square of the errors of a whole run's outputs over what independent roundings add up to.
    #[must_use]
    pub fn over_usual(&self, outputs: &[f64]) -> f64 {
        assert_eq!(outputs.len(), self.outputs.len(), "an exact output for each");
        // Taken over the bound, so that no square leaves binary64's numbers.
        let sum: f64 = outputs
            .iter()
            .zip(&self.outputs)
            .map(|(&got, &want)| {
                let error = (DoubleDouble::from_f64(got) - want).hi / self.usual;
                error * error
            })
            .sum();
        let count = u32::try_from(outputs.len()).expect("a count of outputs");
        (sum / f64::from(count)).sqrt()
    }

    /// Panics unless a whole run over noise errs at most `room` times as much as independent roundings do, in the root mean
    /// square: the check for lost digits beside [`Reference::holds`].
    pub fn holds_usually(&self, what: impl Display, room: f64, outputs: &[f64]) {
        let over = self.over_usual(outputs);
        assert!(
            over <= room,
            "{what}: the errors' root mean square is {over} times what independent roundings add up to, {:e}",
            self.usual
        );
    }
}

/// The size of some terms, by which what is made of them errs: 0 where one of them is not finite, as no number that is
/// finite goes by it, and the others are held to theirs.
pub fn counted(terms: f64) -> f64 {
    if terms.is_finite() { terms } else { 0.0 }
}

/// How the errors that enter a run at one place reach its outputs: the sum of the magnitudes of the response to one, and the sum
/// of its squares, over as many samples as the run has.
#[derive(Clone, Copy, Debug)]
pub struct Reach {
    pub worst: f64,
    pub squares: f64,
    /// The first for errors that come once in some samples, up to [`WINDOW`] of them, each counted for the samples that
    /// lie before it: the sum of the greatest magnitudes of the response among as many samples before each.
    pub spread: f64,
    /// One over the size of the error that the first and the last of these are the response to; the squares are those of
    /// the response to an error of 1.
    pub per: f64,
}

impl Default for Reach {
    /// Of an error that reaches no output.
    fn default() -> Self {
        Self {
            worst: 0.0,
            squares: 0.0,
            spread: 0.0,
            per: 1.0,
        }
    }
}

/// The most samples that a form takes at a time.
pub const WINDOW: usize = 8;

/// The greatest of the last magnitudes, as many as [`WINDOW`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Window([f64; WINDOW]);

impl Window {
    /// Takes one more.
    pub fn take(&mut self, magnitude: f64) {
        self.0.rotate_right(1);
        self.0[0] = magnitude;
    }

    #[must_use]
    pub fn greatest(&self) -> f64 {
        self.0.iter().fold(0.0, |most, size| size.max(most))
    }
}

impl Reach {
    /// What errors of this size at most, one in each sample, make of an output at most.
    #[must_use]
    pub fn worst_of(&self, error: f64) -> f64 {
        self.of_errors(self.worst, error)
    }

    /// The same of errors that come once in some samples.
    #[must_use]
    pub fn spread_of(&self, error: f64) -> f64 {
        self.of_errors(self.spread, error)
    }

    /// `sum` times `error` times `per`, in the order in which no digit of it is lost below binary64's normal numbers.
    fn of_errors(&self, sum: f64, error: f64) -> f64 {
        let each = sum * self.per;
        if each >= f64::MIN_POSITIVE {
            each * error
        } else {
            sum * (error * self.per)
        }
    }

    /// Of the response to an error on its way through several sections, which `run` gives for one of the size that it is
    /// told, with the least of the sections' largest outputs. An error of 1 may leave a section below binary64's normal
    /// numbers, or as 0, where a signal and its errors, which are larger, do not: one of 2⁴⁵⁰ or 2⁹⁰⁰ is taken then.
    pub fn through(mut run: impl FnMut(f64) -> (Self, f64)) -> Self {
        let (mut reach, mut least) = run(1.0);
        for exponent in [450, 900] {
            if least >= 2.0_f64.powi(-900) {
                break;
            }
            let (larger, its_least) = run(2.0_f64.powi(exponent));
            if !(larger.worst.is_finite() && larger.spread.is_finite()) {
                break;
            }
            (reach, least) = (larger, its_least);
        }
        reach
    }

    /// Of the response to an error of 1, whose samples `next` gives, with the largest magnitude of what it keeps, over
    /// `length` of them, or until all that it keeps is below 2⁻⁹⁰⁰ of the largest output: of so little no section makes 2⁸⁰⁰ times
    /// as much again. All is raised by 2⁻²⁰ of itself for that, and by N²u of it for binary64's own roundings here, which in a run
    /// of N samples add up to half as much of an output at most, where both poles of a section lie at 1.
    pub fn of(length: usize, next: impl FnMut(usize) -> (f64, f64)) -> Self {
        Self::of_size(length, 1.0, next)
    }

    /// The same of the response to an error of this size, a power of 2.
    pub fn of_size(length: usize, size: f64, mut next: impl FnMut(usize) -> (f64, f64)) -> Self {
        let (mut reach, mut largest) = (Self::default(), 0.0_f64);
        let mut window = Window::default();
        for n in 0..length {
            let (y, kept) = next(n);
            reach.worst += y.abs();
            reach.squares += (y / size) * (y / size);
            window.take(y.abs());
            reach.spread += window.greatest();
            largest = largest.max(y.abs());
            if largest > 0.0 && y.abs().max(kept) <= largest * 2.0_f64.powi(-900) {
                break;
            }
        }
        // The samples after the last one that are within a window of it.
        for _ in 1..WINDOW {
            window.take(0.0);
            reach.spread += window.greatest();
        }
        let samples = f64::from(u32::try_from(length).expect("a length"));
        let raised = (samples * samples).mul_add(U, 1.0 + 2.0_f64.powi(-20));
        Self {
            worst: raised * reach.worst,
            squares: raised * reach.squares,
            spread: raised * reach.spread,
            per: 1.0 / size,
        }
    }
}
