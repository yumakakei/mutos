// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The settings of a project: what each is where the project tells it, and where it tells nothing or what cannot be.

use std::collections::TryReserveError;
use std::sync::Arc;

use mutos_edit::{Basis, Changes, Edit, Problem, Project, ProjectSetting, Refused, Scope, Step};
use mutos_graph::{Constant, Constants, Fraction, Id, Interface, Kinds, Layout, Name, Node, Real, Role, Value, Weight};
use mutos_timeline::Rational;

/// No kinds of nodes at all.
struct NoKinds;

impl Kinds for NoKinds {
    fn interface(&self, _: Id, _: &Node, _: Constants<'_>) -> Result<Option<Interface>, TryReserveError> {
        Ok(None)
    }

    fn serves(&self, _: Id, _: &Role) -> bool {
        false
    }
}

fn name(text: &str) -> Name {
    Name::new(text).expect("a name")
}

fn word(text: &str) -> Constant {
    Constant::Value(Value::Choice(name(text)))
}

fn number(x: f64) -> Constant {
    Constant::Value(Value::Number(Real::new(x).expect("a number")))
}

const fn whole(x: i64) -> Constant {
    Constant::Value(Value::Whole(x))
}

fn fraction(numerator: i64, denominator: i64) -> Constant {
    Constant::Value(Value::Fraction(
        Fraction::new(numerator, denominator).expect("a fraction"),
    ))
}

fn unread() -> Constant {
    Constant::Unknown(Arc::new("5:5".to_owned()))
}

/// A project of one setting, or of none.
fn with(setting: &str, constant: Option<Constant>) -> Project {
    let mut project = Project::default();
    if let Some(constant) = constant {
        project.settings.insert(name(setting), constant).expect("memory");
    }
    project
}

/// What is wrong with a project, and how much that weighs.
fn found(project: &Project) -> Vec<(Weight, Problem)> {
    let told = match project.check(&NoKinds) {
        Ok(()) => vec![],
        Err(Refused::Problems(problems)) => problems,
        Err(refused) => panic!("{refused}"),
    };
    let aside = project.rest(&NoKinds).expect("something").aside;
    assert!(
        aside.iter().map(|(_, problem)| problem).eq(&told),
        "{aside:?}, {told:?}"
    );
    aside
}

#[test]
fn a_rate_is_told_exactly_or_not_at_all() {
    let rate = |numerator, denominator| Rational::new(numerator, denominator);
    let hertz = Fraction::new(48_000_000, 1001).expect("a fraction");
    for (told, expected) in [
        (None, None),
        (Some(word("none")), None),
        (Some(whole(48_000)), rate(48_000, 1)),
        (Some(fraction(48_000_000, 1001)), rate(48_000_000, 1001)),
        (Some(number(44_100.0)), rate(44_100, 1)),
        // This binary64 is another number than the fraction, and is taken as it is.
        (Some(number(hertz.to_f64())), rate(6_590_479_287_368_631, 1 << 37)),
        (Some(whole(i64::MAX)), rate(i64::MAX, 1)),
    ] {
        let project = with("rate", told.clone());
        assert_eq!(project.rate(), expected, "{told:?}");
        assert_eq!(found(&project), [], "{told:?}");
    }
    // What is no number above 0, or none with which times can be counted, is as good as nothing, and is told.
    for wrong in [
        whole(0),
        whole(-48_000),
        number(1e300),
        number(1e-300),
        number(f64::INFINITY),
        Constant::Thing(Id::FIRST),
    ] {
        let project = with("rate", Some(wrong.clone()));
        assert_eq!(project.rate(), None, "{wrong:?}");
        assert_eq!(
            found(&project),
            [(Weight::Part, Problem::Setting(name("rate")))],
            "{wrong:?}"
        );
    }
    let project = with("rate", Some(unread()));
    assert_eq!(project.rate(), None);
    assert_eq!(
        found(&project),
        [(Weight::Unknown, Problem::UnknownValue(name("rate")))]
    );
}

#[test]
fn every_other_setting_has_a_default() {
    let least = f64::from_bits(523 << 52);
    assert!((least.log2() + 500.0).abs() < 1e-9, "2 to the power of −500");
    let of = |project: &Project| {
        (
            project.clip_basis(),
            project.flush_below().to_bits(),
            project.carries_nonfinite(),
        )
    };
    let default = (Basis::Beat, least.to_bits(), false);
    assert_eq!(of(&Project::default()), default);
    let (basis, flush, state) = ("clip-basis", "flush-below", "nonfinite-state");
    for (setting, told, expected) in [
        (basis, word("second"), (Basis::Second, default.1, false)),
        (basis, word("beat"), default),
        (flush, whole(0), (Basis::Beat, 0, false)),
        (flush, number(1e-9), (Basis::Beat, 1e-9_f64.to_bits(), false)),
        (flush, fraction(1, 3), (Basis::Beat, (1.0_f64 / 3.0).to_bits(), false)),
        (state, word("carry"), (Basis::Beat, default.1, true)),
        (state, word("reset"), default),
    ] {
        let project = with(setting, Some(told.clone()));
        assert_eq!(of(&project), expected, "{setting} {told:?}");
        assert_eq!(found(&project), [], "{setting} {told:?}");
    }
    let stereo = Layout::named("stereo").expect("memory").expect("a layout");
    // A word may be one of a later version. A number is none in any.
    for (setting, told, weight) in [
        (basis, word("frame"), Weight::Unknown),
        (basis, Constant::Value(Value::Switch(true)), Weight::Unknown),
        (basis, unread(), Weight::Unknown),
        (basis, whole(1), Weight::Part),
        (flush, word("none"), Weight::Part),
        (flush, number(f64::INFINITY), Weight::Part),
        (flush, unread(), Weight::Unknown),
        (state, word("limit"), Weight::Unknown),
        (state, Constant::Layout(stereo), Weight::Part),
    ] {
        let project = with(setting, Some(told.clone()));
        assert_eq!(of(&project), default, "{setting} {told:?}");
        let problem = match weight {
            Weight::Unknown => Problem::UnknownValue(name(setting)),
            _ => Problem::Setting(name(setting)),
        };
        assert_eq!(found(&project), [(weight, problem)], "{setting} {told:?}");
    }
}

/// What a screen shows of a setting is what is computed with.
#[test]
fn a_setting_is_what_is_told_of_it() {
    let constants = [
        word("none"),
        word("second"),
        word("carry"),
        word("frame"),
        whole(48_000),
        whole(0),
        fraction(-1, 3),
        fraction(48_000_000, 1001),
        number(1e300),
        number(f64::INFINITY),
        unread(),
    ];
    for setting in ProjectSetting::ALL {
        assert_eq!(ProjectSetting::of(&name(setting.name())), Some(setting));
        let parameter = setting.parameter().expect("memory");
        for told in constants.iter().cloned().map(Some).chain([None]) {
            let project = with(setting.name(), told.clone());
            let shown = project.setting(setting).expect("memory");
            assert_eq!(parameter.refuses(&shown), None, "{setting:?} {told:?}");
            let is_told = told.is_some() && found(&project).is_empty();
            let expected = if is_told { told.clone() } else { None };
            assert_eq!(
                shown,
                parameter.settle(&expected.unwrap_or(parameter.default.clone())),
                "{setting:?} {told:?}"
            );
            let is_word = |text| shown == word(text);
            match (setting, &shown) {
                (ProjectSetting::Rate, _) if is_word("none") => assert_eq!(project.rate(), None),
                (ProjectSetting::Rate, Constant::Value(Value::Number(rate))) => {
                    let own = project.rate().expect("a rate");
                    let [numerator, denominator] = [own.numerator(), own.denominator()].map(|part| {
                        let nearest: f64 = part.to_string().parse().expect("a number");
                        nearest
                    });
                    // Five numbers are rounded here, each by half a unit of its last place at most.
                    let ratio = numerator / denominator / rate.get();
                    assert!((ratio - 1.0).abs() <= 3.0 * f64::EPSILON, "{told:?}: {own:?}");
                }
                (ProjectSetting::ClipBasis, _) => assert_eq!(project.clip_basis() == Basis::Second, is_word("second")),
                (ProjectSetting::FlushBelow, Constant::Value(Value::Number(below))) => {
                    assert_eq!(project.flush_below().to_bits(), below.get().to_bits());
                }
                (ProjectSetting::NonfiniteState, _) => assert_eq!(project.carries_nonfinite(), is_word("carry")),
                other => panic!("{other:?}"),
            }
        }
    }
    assert_eq!(ProjectSetting::of(&name("tempo")), None);
}

#[test]
fn a_step_sets_what_is_known_and_tells_whether_it_is_heard() {
    let step = |setting, constant| {
        let edit = Edit::Project(Changes::one(name(setting), constant));
        let (name, movement) = (String::new(), None);
        Step {
            name,
            edits: vec![edit],
            movement,
        }
    };
    let made = |project: &mut Project, setting, constant| project.apply(&mut step(setting, constant).edits, &NoKinds);
    let mut project = Project::default();
    for (setting, constant, is_heard) in [
        ("rate", whole(48_000), true),
        ("flush-below", whole(0), true),
        ("nonfinite-state", word("carry"), true),
        ("clip-basis", word("second"), false),
        // Users and scripts have names of their own.
        ("x-colour", word("red"), false),
    ] {
        let scope = made(&mut project, setting, Some(constant)).expect("a setting");
        let expected = if is_heard { Scope::All } else { Scope::default() };
        assert_eq!(scope, expected, "{setting}");
    }
    let before = project.settings.clone();
    for (setting, constant, problem) in [
        ("block", whole(64), Problem::UnknownSetting(name("block"))),
        ("clip-basis", word("frame"), Problem::UnknownValue(name("clip-basis"))),
        ("rate", whole(0), Problem::Setting(name("rate"))),
    ] {
        let refused = made(&mut project, setting, Some(constant));
        assert_eq!(refused, Err(Refused::Problems(vec![problem])), "{setting}");
        assert_eq!(project.settings, before);
    }
    // In a project in which a later version has set something, another setting can still be changed, and that be taken away.
    project.settings.insert(name("block"), whole(64)).expect("memory");
    made(&mut project, "clip-basis", Some(word("beat"))).expect("a setting");
    assert!(
        made(&mut project, "rate", Some(whole(0))).is_err(),
        "wrong weighs more than unknown"
    );
    made(&mut project, "rate", None).expect("no setting");
    made(&mut project, "block", None).expect("no setting");
    assert_eq!((found(&project), project.rate()), (vec![], None));
}
