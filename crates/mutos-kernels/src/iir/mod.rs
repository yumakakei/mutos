// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! IIR filters as cascades of second-order sections (docs/ALGORITHMS.md §2.3): a [`Plan`] of
//! sections in one of three structures, direct form I, transposed direct form II or the
//! state-variable filter of trapezoidal integration, run by a [`Filter`] that holds one channel's
//! states; their frequency response; and the second-order designs of [`design`].
//!
//! A section is H(z) = (b₀ + b₁z⁻¹ + b₂z⁻²)/(1 + a₁z⁻¹ + a₂z⁻²), a first-order one the same with
//! b₂ = a₂ = 0. A plan holds its sections as they are given, and, for the state-variable structure,
//! the coefficients that realize each, computed from it in double-double and rounded once.

use std::collections::TryReserveError;
use std::fmt;

use crate::dd::DoubleDouble;
use crate::elementary::cos_sin_2pi_dd;

pub mod design;
pub mod prototype;
mod run;
pub mod transform;

pub use crate::flush::{Flush, Nonfinite};
pub use run::Filter;

/// u² = 2⁻¹⁰⁶.
const U2: f64 = f64::from_bits((1023 - 106) << 52);

/// Why a plan or a design cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// A coefficient is not finite, or a design's would not be.
    Coefficient,
    /// The state-variable structure was asked of a section whose poles do not lie inside the unit
    /// circle, which no state-variable filter of trapezoidal integration realizes.
    Unstable,
    /// A design's frequency does not lie in (0, 1/2) cycles per sample.
    Frequency,
    /// A design's Q is not above 0, or is not finite.
    Quality,
    /// A design's gain in decibels is not finite.
    Gain,
    /// A prototype's order is 0, beyond what it takes, or odd for Linkwitz and Riley's; or a
    /// design's sections, rounded to binary64, do not keep their poles inside the unit circle.
    Order,
    /// A prototype's ripple or attenuation in decibels is not finite and above 0, an elliptic one's
    /// attenuation not above its ripple, or its roots or gain lie beyond binary64's range; or a
    /// prototype given to the transform has a gain or a root not finite, a complex root without
    /// its conjugate, or more zeros than poles.
    Specification,
    /// A band's edges do not lie in (0, 1/2) cycles per sample, or a bandpass's or a bandstop's do not
    /// rise.
    Band,
    /// A matched design asks for a square root below 0, beyond what the method matches.
    Unmatched,
    /// The memory of a plan or of a filter's states cannot be had.
    Memory(TryReserveError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Coefficient => f.write_str("a coefficient that is not finite"),
            Self::Unstable => f.write_str("a state-variable section whose poles do not lie inside the unit circle"),
            Self::Frequency => f.write_str("a frequency outside (0, 1/2) cycles per sample"),
            Self::Quality => f.write_str("a Q that is not finite and above 0"),
            Self::Gain => f.write_str("a gain that is not finite"),
            Self::Order => f.write_str("an order that no design takes in binary64"),
            Self::Specification => f.write_str("a prototype's specification or roots beyond what it takes"),
            Self::Band => f.write_str("band edges outside (0, 1/2) cycles per sample or not rising"),
            Self::Unmatched => f.write_str("a matched design beyond what the method matches"),
            Self::Memory(error) => write!(f, "the memory of an IIR filter: {error}"),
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

/// A second-order section, (b₀ + b₁z⁻¹ + b₂z⁻²)/(1 + a₁z⁻¹ + a₂z⁻²); with b₂ = a₂ = 0 a first-order
/// one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// b₀.
    pub b0: f64,
    /// b₁.
    pub b1: f64,
    /// b₂.
    pub b2: f64,
    /// a₁.
    pub a1: f64,
    /// a₂.
    pub a2: f64,
}

impl Section {
    /// Whether the section is of the first order: b₂ = a₂ = 0.
    #[must_use]
    pub fn is_first_order(&self) -> bool {
        self.b2 == 0.0 && self.a2 == 0.0
    }

    /// Whether the section's poles lie inside the unit circle: |a₁| < 1 for a first-order one, and
    /// |a₂| < 1 and |a₁| < 1 + a₂ for a second-order one, each comparison exact.
    #[must_use]
    pub fn is_stable(&self) -> bool {
        if self.is_first_order() {
            self.a1.abs() < 1.0
        } else {
            self.a2.abs() < 1.0 && self.a1.abs() < 1.0 + self.a2 && self.a1.abs() - 1.0 < self.a2
        }
    }

    /// The section's response at t = `turns` cycles per sample, in double-double, with a bound of
    /// its error and a bound of its size. z⁻¹ and z⁻² are the cosine and sine of t and of 2t, exact
    /// arguments, within 71u² and 51u² of themselves; the numerator and the denominator are within
    /// eₙ = 80u²(|b₀| + |b₁| + |b₂|) and e = 80u²(1 + |a₁| + |a₂|) of theirs, so that the quotient,
    /// itself within 40u² of its own value, lies within (eₙ + |Ĥ|e)/(|D̂| − e) + 40u²|Ĥ| of H, |Ĥ|
    /// and |D̂| taken from the computed parts. The bound is +∞ where e is not below |D̂|.
    #[must_use]
    pub fn response_dd(&self, turns: f64) -> ((DoubleDouble, DoubleDouble), f64, f64) {
        let one = DoubleDouble::from_f64(1.0);
        let (c1, s1) = cos_sin_2pi_dd(DoubleDouble::from_f64(turns));
        let (c2, s2) = cos_sin_2pi_dd(DoubleDouble::from_f64(2.0 * turns));
        // z⁻ᵏ = cos 2πkt − i sin 2πkt.
        let numerator = (
            DoubleDouble::from_f64(self.b0) + c1.mul_f64(self.b1) + c2.mul_f64(self.b2),
            -(s1.mul_f64(self.b1) + s2.mul_f64(self.b2)),
        );
        let denominator = (
            one + c1.mul_f64(self.a1) + c2.mul_f64(self.a2),
            -(s1.mul_f64(self.a1) + s2.mul_f64(self.a2)),
        );
        let size = denominator.0 * denominator.0 + denominator.1 * denominator.1;
        let re = (numerator.0 * denominator.0 + numerator.1 * denominator.1) / size;
        let im = (numerator.1 * denominator.0 - numerator.0 * denominator.1) / size;
        let magnitude = re.hi.abs() + im.hi.abs();
        let below = size.hi.sqrt() * (1.0 - f64::EPSILON);
        let numerator_error = 80.0 * U2 * (self.b0.abs() + self.b1.abs() + self.b2.abs());
        let denominator_error = 80.0 * U2 * (1.0 + self.a1.abs() + self.a2.abs());
        let bound = if denominator_error < below {
            (numerator_error + magnitude * denominator_error) / (below - denominator_error) + 40.0 * U2 * magnitude
        } else {
            f64::INFINITY
        };
        ((re, im), bound * 1.01, magnitude + bound)
    }

    /// [`Section::response_dd`] rounded once a part.
    #[must_use]
    pub fn response(&self, turns: f64) -> (f64, f64) {
        let ((re, im), _, _) = self.response_dd(turns);
        (re.to_f64() + 0.0, im.to_f64() + 0.0)
    }
}

/// The structure in which a plan runs its sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Structure {
    /// Direct form I: y = b₀x + b₁x₁ + b₂x₂ − a₁y₁ − a₂y₂, its states the last two inputs and the last
    /// two outputs.
    DirectI,
    /// Transposed direct form II: y = b₀x + s₁, s₁ ← b₁x − a₁y + s₂, s₂ ← b₂x − a₂y.
    TransposedII,
    /// The state-variable filter of trapezoidal integration (Zavalishin's TPT, after Simper), whose
    /// parameters move without breaking its stability.
    StateVariable,
}

/// The coefficients by which the state-variable structure realizes a section.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StateVariableSection {
    /// A second-order section: c₁ = 1/(1 + g(g + k)), c₂ = gc₁ and c₃ = gc₂, and the mix m₀, m₁ and
    /// m₂ of its input, its band output and its low output.
    Second {
        /// c₁.
        c1: f64,
        /// c₂.
        c2: f64,
        /// c₃.
        c3: f64,
        /// m₀.
        m0: f64,
        /// m₁.
        m1: f64,
        /// m₂.
        m2: f64,
    },
    /// A first-order section: G = g/(1 + g), and the mix m₀ and m₁ of its input and its low output.
    First {
        /// G.
        gain: f64,
        /// m₀.
        m0: f64,
        /// m₁.
        m1: f64,
    },
}

impl StateVariableSection {
    /// The state-variable coefficients of a stable section, in double-double and rounded once each;
    /// not finite where the section's poles lie on or beyond the unit circle.
    ///
    /// With the bilinear map s = (1/g)(1 − z⁻¹)/(1 + z⁻¹), the second-order denominator
    /// s² + ks + 1 becomes ((1 + gk + g²) + (2g² − 2)z⁻¹ + (1 − gk + g²)z⁻²)/(g²(1 + z⁻¹)²), so that
    /// c₁ = 1/(1 + gk + g²) = (1 − a₁ + a₂)/4, c₃ = g²c₁ = (1 + a₁ + a₂)/4 and c₂ = √(c₁c₃), all
    /// above 0 inside the triangle of stability. The output m₀x + m₁v₁ + m₂v₂ is
    /// (m₀(s² + ks + 1) + m₁s + m₂)/(s² + ks + 1), so that m₀ = (b₀ − b₁ + b₂)/(4c₁),
    /// m₁ = ((b₀ − b₂) − m₀(1 − a₂))/(2c₂) and m₂ = (b₀ + b₁ + b₂)/(4c₃) − m₀. A first-order section
    /// takes g = (1 + a₁)/(1 − a₁): G = (1 + a₁)/2, m₀ = (b₀ − b₁)/(1 − a₁) and
    /// m₁ = (b₀ + b₁)/(1 + a₁) − m₀.
    #[must_use]
    pub fn of(section: &Section) -> Self {
        let one = DoubleDouble::from_f64(1.0);
        let [b0, b1, b2, a1, a2] =
            [section.b0, section.b1, section.b2, section.a1, section.a2].map(DoubleDouble::from_f64);
        if section.is_first_order() {
            let m0 = (b0 - b1) / (one - a1);
            let m1 = (b0 + b1) / (one + a1) - m0;
            return Self::First {
                gain: (one + a1).scaled(-1).to_f64(),
                m0: m0.to_f64(),
                m1: m1.to_f64(),
            };
        }
        let c1 = (one - a1 + a2).scaled(-2);
        let c3 = (one + a1 + a2).scaled(-2);
        let c2 = (c1 * c3).sqrt();
        let m0 = (b0 - b1 + b2) / c1.scaled(2);
        let m1 = ((b0 - b2) - m0 * (one - a2)) / c2.scaled(1);
        let m2 = (b0 + b1 + b2) / c3.scaled(2) - m0;
        Self::Second {
            c1: c1.to_f64(),
            c2: c2.to_f64(),
            c3: c3.to_f64(),
            m0: m0.to_f64(),
            m1: m1.to_f64(),
            m2: m2.to_f64(),
        }
    }
}

/// A plan of sections in one structure, read-only, which every channel that runs it shares.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    sections: Vec<Section>,
    structure: Structure,
    variables: Vec<StateVariableSection>,
}

impl Plan {
    /// The plan of these sections, in their order, in `structure`.
    ///
    /// # Errors
    ///
    /// [`Error::Coefficient`] where a coefficient is not finite; [`Error::Unstable`] where the
    /// state-variable structure is asked of a section whose poles do not lie inside the unit
    /// circle, or whose coefficients for it are not finite; [`Error::Memory`] where its memory
    /// cannot be had.
    pub fn new(sections: &[Section], structure: Structure) -> Result<Self, Error> {
        if !sections
            .iter()
            .all(|s| [s.b0, s.b1, s.b2, s.a1, s.a2].iter().all(|c| c.is_finite()))
        {
            return Err(Error::Coefficient);
        }
        let mut kept = Vec::new();
        kept.try_reserve_exact(sections.len())?;
        kept.extend_from_slice(sections);
        let mut variables = Vec::new();
        if structure == Structure::StateVariable {
            variables.try_reserve_exact(sections.len())?;
            for section in sections {
                if !section.is_stable() {
                    return Err(Error::Unstable);
                }
                let variable = StateVariableSection::of(section);
                let finite = match variable {
                    StateVariableSection::Second { c1, c2, c3, m0, m1, m2 } => {
                        [c1, c2, c3, m0, m1, m2].iter().all(|c| c.is_finite())
                    }
                    StateVariableSection::First { gain, m0, m1 } => [gain, m0, m1].iter().all(|c| c.is_finite()),
                };
                if !finite {
                    return Err(Error::Unstable);
                }
                variables.push(variable);
            }
        }
        Ok(Self {
            sections: kept,
            structure,
            variables,
        })
    }

    /// The sections, in their order.
    #[must_use]
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// The structure.
    #[must_use]
    pub fn structure(&self) -> Structure {
        self.structure
    }

    /// The state-variable coefficients of the sections, where the structure is the state-variable
    /// one; none elsewhere.
    #[must_use]
    pub fn state_variable_sections(&self) -> &[StateVariableSection] {
        &self.variables
    }

    /// The response of the plan's sections at t = `turns` cycles per sample, their product in
    /// double-double, rounded once a part: each part within u of itself and
    /// [`Plan::response_bound`] of its value; 1 with no section. A state-variable plan realizes its
    /// sections through coefficients rounded from them, which this does not take.
    #[must_use]
    pub fn response(&self, turns: f64) -> (f64, f64) {
        let ((re, im), _) = self.response_dd(turns);
        (re.to_f64() + 0.0, im.to_f64() + 0.0)
    }

    /// The bound of [`Plan::response`]'s error beyond the rounding of its parts: with each section's
    /// response within eⱼ of its value and Mⱼ at least its size, the product lies within
    /// Σⱼ eⱼ Π_(i≠j)(Mᵢ + eᵢ) of the exact one, and each of the products of double-doubles rounds
    /// within 20u² of Π(Mᵢ + eᵢ); computed in binary64 and raised by 2⁻⁴⁰ of itself for its own
    /// roundings.
    #[must_use]
    pub fn response_bound(&self, turns: f64) -> f64 {
        self.response_dd(turns).1
    }

    /// The product of the sections' responses in double-double, and its bound.
    fn response_dd(&self, turns: f64) -> ((DoubleDouble, DoubleDouble), f64) {
        let mut product = (DoubleDouble::from_f64(1.0), DoubleDouble::from_f64(0.0));
        let (mut bound, mut size) = (0.0_f64, 1.0_f64);
        for section in &self.sections {
            let ((re, im), error, most) = section.response_dd(turns);
            product = (product.0 * re - product.1 * im, product.0 * im + product.1 * re);
            bound = bound.mul_add(most, error * size);
            size *= most;
        }
        let count = crate::dd::exact_f64(u64::try_from(self.sections.len()).unwrap_or(0));
        let bound = (20.0 * U2 * count).mul_add(size, bound) * (1.0 + f64::from_bits((1023 - 40) << 52));
        (product, bound)
    }
}
