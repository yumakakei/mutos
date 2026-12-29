// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The settings of a project that this version of MUTOS knows (docs/DESIGN.md §11.2): what each is called and can be, and what it
//! is where a project does not tell it.

use std::collections::TryReserveError;
use std::sync::Arc;

use mutos_graph::{Constant, Domain, Name, NameError, Parameter, Real, Space, Unit, Value, Weight};
use mutos_timeline::Rational;

use crate::project::{Problem, Project};

/// 2⁻⁵⁰⁰.
const FLUSH_BELOW: f64 = f64::from_bits((1023 - 500) << 52);

/// A setting of a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProjectSetting {
    /// The sample rate in hertz, that of all that flows in the graph (§2.3). It has no default, as none would be right for all
    /// projects: nothing can be computed of one that does not tell it.
    Rate,
    /// On which basis of time new clips of audio stand (§4.1). Those that are there tell it themselves.
    ClipBasis,
    /// The magnitude below which a recursive state is set to 0 (docs/NODES.md §1.4). By 0 none is.
    FlushBelow,
    /// What becomes of a recursive state that is no finite number (likewise).
    NonfiniteState,
}

/// One of the two bases of time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// Beats, which move in time as the tempo changes.
    Beat,
    /// Seconds, which stay.
    Second,
}

/// The name of a text, which is one.
fn name(text: &str) -> Result<Name, TryReserveError> {
    Name::new(text).map_err(|error| match error {
        NameError::Memory(error) => error,
        NameError::Characters => unreachable!("{text} is a name"),
    })
}

/// A choice between names, the first of which is the default.
fn choice(names: [&str; 2]) -> Result<(Space, Value), TryReserveError> {
    let default = Value::Choice(name(names[0])?);
    let mut all = Vec::new();
    all.try_reserve_exact(names.len())?;
    for text in names {
        all.push(name(text)?);
    }
    Ok((Space::Choice(Arc::new(all)), default))
}

impl ProjectSetting {
    /// All of them.
    pub const ALL: [Self; 4] = [Self::Rate, Self::ClipBasis, Self::FlushBelow, Self::NonfiniteState];

    /// Its name, by which the file of the settings has it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rate => "rate",
            Self::ClipBasis => "clip-basis",
            Self::FlushBelow => "flush-below",
            Self::NonfiniteState => "nonfinite-state",
        }
    }

    /// The setting of a name.
    #[must_use]
    pub fn of(name: &Name) -> Option<Self> {
        Self::ALL.into_iter().find(|own| own.name() == name.as_str())
    }

    /// What it can be, and what it is where a project does not tell it.
    ///
    /// # Errors
    ///
    /// Where there is no memory for that.
    pub fn parameter(self) -> Result<Parameter, TryReserveError> {
        let (space, default) = match self {
            Self::Rate => (Space::Logarithmic(Unit::Hertz), Value::Choice(name("none")?)),
            Self::ClipBasis => choice(["beat", "second"])?,
            Self::FlushBelow => {
                let below = Real::finite(FLUSH_BELOW).unwrap_or(Real::ZERO);
                (Space::Linear(Unit::One), Value::Number(below))
            }
            Self::NonfiniteState => choice(["reset", "carry"])?,
        };
        Ok(Parameter {
            domain: Domain::Values(space),
            default: Constant::Value(default),
        })
    }

    /// Whether what is computed goes by it.
    pub(crate) const fn is_heard(self) -> bool {
        !matches!(self, Self::ClipBasis)
    }

    /// What is in the way of setting it to a constant.
    fn refuses(self, constant: &Constant) -> Result<Option<Weight>, TryReserveError> {
        let refused = self.parameter()?.refuses(constant);
        // Times are counted by the rate in fractions, and some numbers above 0 are too large for these, or too small.
        let is_countless = self == Self::Rate && !constant.is_none() && rate_of(constant).is_none();
        Ok(refused.or(is_countless.then_some(Weight::Part)))
    }
}

fn rate_of(constant: &Constant) -> Option<Rational> {
    match constant {
        Constant::Value(value) => Rational::of_value(value).filter(|rate| *rate > Rational::ZERO),
        _ => None,
    }
}

/// What a constant is called, where it is a choice.
fn choice_of(constant: &Constant) -> Option<&str> {
    match constant {
        Constant::Value(Value::Choice(name)) => Some(name.as_str()),
        _ => None,
    }
}

impl Project {
    /// What the project tells of a setting.
    fn told(&self, setting: ProjectSetting) -> Option<&Constant> {
        let settings = self.settings.entries();
        let at = settings.binary_search_by(|(name, _)| name.as_str().cmp(setting.name()));
        at.ok().map(|at| &settings[at].1)
    }

    /// What a setting of the project is: what it tells, or the default where it tells nothing or something that the setting cannot
    /// be. A value is one of the setting's space.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn setting(&self, setting: ProjectSetting) -> Result<Constant, TryReserveError> {
        let parameter = setting.parameter()?;
        if let Some(told) = self.told(setting)
            && setting.refuses(told)?.is_none()
        {
            return Ok(parameter.settle(told));
        }
        Ok(parameter.default)
    }

    /// The sample rate in hertz, exactly as the project tells it; none where it does not.
    #[must_use]
    pub fn rate(&self) -> Option<Rational> {
        self.told(ProjectSetting::Rate).and_then(rate_of)
    }

    /// The basis of time on which new clips of audio stand.
    #[must_use]
    pub fn clip_basis(&self) -> Basis {
        match self.told(ProjectSetting::ClipBasis).and_then(choice_of) {
            Some("second") => Basis::Second,
            _ => Basis::Beat,
        }
    }

    /// The magnitude below which recursive states are set to 0.
    #[must_use]
    pub fn flush_below(&self) -> f64 {
        let told = match self.told(ProjectSetting::FlushBelow) {
            Some(Constant::Value(value)) => match Space::Linear(Unit::One).settle(value.clone()) {
                Value::Number(number) => Some(number.get()),
                _ => None,
            },
            _ => None,
        };
        told.filter(|below| below.is_finite()).unwrap_or(FLUSH_BELOW)
    }

    /// Whether recursive states that are no finite numbers stay as they are, rather than being set to 0.
    #[must_use]
    pub fn carries_nonfinite(&self) -> bool {
        self.told(ProjectSetting::NonfiniteState).and_then(choice_of) == Some("carry")
    }

    /// What is wrong or unknown among the settings of these names.
    pub(crate) fn wrong_settings<'a>(
        &self,
        names: impl Iterator<Item = &'a Name>,
    ) -> Result<Vec<Problem>, TryReserveError> {
        let mut wrong = Vec::new();
        for name in names {
            let Some(constant) = self.settings.get(name) else {
                continue;
            };
            let problem = match ProjectSetting::of(name) {
                Some(setting) => match setting.refuses(constant)? {
                    None => continue,
                    Some(Weight::Unknown) => Problem::UnknownValue(name.clone()),
                    Some(_) => Problem::Setting(name.clone()),
                },
                // It belongs to a user or to a script.
                None if name.as_str().starts_with("x-") => continue,
                None => Problem::UnknownSetting(name.clone()),
            };
            wrong.try_reserve(1)?;
            wrong.push(problem);
        }
        Ok(wrong)
    }
}

/// The names of settings, each of which comes with something.
pub(crate) fn names<V>(settings: &[(Name, V)]) -> impl Iterator<Item = &Name> {
    settings.iter().map(|(name, _)| name)
}
