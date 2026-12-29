// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Wherever memory runs out while a step is made, it is so as a whole or not at all, and the latter is told. The history gives up
//! its oldest steps first. To undo a step and to make it again takes no memory.

use std::collections::TryReserveError;

use mutos_edit::{Changes, Edit, History, Project, Refused, Scope, Step};
use mutos_graph::{Constants, Id, Interface, Kinds, Node, Role, Space, Unit, Value};
use mutos_timeline::Steps;

mod properties;
#[path = "../../mutos-graph/tests/scarce/mod.rs"]
mod scarce;

use properties::Grown;
use properties::graphs::kinds::TestKinds;
use scarce::{whatever_is_refused, with_all, with_none, with_refused};

/// The kinds of the tests, which get all the memory that they ask for.
struct Rich;

impl Kinds for Rich {
    fn interface(&self, id: Id, node: &Node, set: Constants<'_>) -> Result<Option<Interface>, TryReserveError> {
        with_all(|| TestKinds.interface(id, node, set))
    }

    fn serves(&self, guide: Id, role: &Role) -> bool {
        TestKinds.serves(guide, role)
    }
}

/// The project after something, or none where that tells that there is no memory. Then the project is as it was, and else what
/// it tells to be concerned is all that has changed, or more.
fn after(before: &Project, project: Project, done: Result<Scope, Refused>) -> Option<(Project, Option<Refused>)> {
    with_all(|| match done {
        Err(Refused::Memory) => {
            assert_eq!(project, *before);
            None
        }
        Err(refused) => Some((project, Some(refused))),
        Ok(scope) => {
            properties::is_told(before, &project, &scope);
            Some((project, None))
        }
    })
}

#[test]
fn steps_are_made_and_undone_with_any_memory() {
    let mut state = 10;
    let mut made = 0;
    for _ in 0..300 {
        let grown = Grown::new(&scarce::drawn(&mut state, 100));
        let what = format!("{:?}\nof {:?}", grown.step(), grown.project());
        let before = grown.project();
        // Twice the same step, of which the second joins the first or is refused.
        let begun = |steps: usize| {
            with_all(|| {
                let (mut project, mut history) = (grown.project(), History::default());
                for _ in 0..steps {
                    _ = history.make(&mut project, grown.step(), &TestKinds);
                }
                (project, history)
            })
        };
        let last = begun(1).0;
        let (_, refused) = whatever_is_refused(&what, || {
            let (mut project, mut history) = begun(0);
            let step = with_all(|| grown.step());
            let done = history.make(&mut project, step, &Rich);
            after(&before, project, done)
        });
        if refused.is_some() || last == before {
            continue;
        }
        made += 1;
        whatever_is_refused(&what, || {
            let (mut project, mut history) = begun(1);
            let step = with_all(|| grown.step());
            let done = history.make(&mut project, step, &Rich);
            after(&last, project, done)
        });
        whatever_is_refused(&what, || {
            let (mut project, mut history) = begun(1);
            let scope = history.undo(&mut project).expect("a step");
            after(&last, project, Ok(scope))
        });
        whatever_is_refused(&what, || {
            let (mut project, mut history) = begun(1);
            with_all(|| history.undo(&mut project).expect("a step"));
            let undone = with_all(|| properties::copy(&project));
            let scope = history.redo(&mut project).expect("a step");
            after(&undone, project, Ok(scope))
        });
        // What can be computed is told, where something is wrong as well.
        let mut wrong = begun(1).0;
        with_all(|| _ = wrong.timeline.lanes.remove(&Id::FIRST));
        for project in [&last, &wrong] {
            whatever_is_refused(&what, || match project.rest(&Rich) {
                Err(Refused::Memory) => None,
                Err(refused) => Some(with_all(|| format!("{refused:?}"))),
                Ok(rest) => Some(with_all(|| format!("{:?} {:?}", rest.silent, rest.aside))),
            });
        }
        // Nor where there is no memory at all.
        let (mut project, mut history) = begun(1);
        let undone = with_none(|| history.undo(&mut project)).expect("a step");
        let begun = Project {
            next: last.next,
            ..properties::copy(&before)
        };
        assert_eq!(project, begun);
        properties::is_told(&last, &project, &undone);
        let made = with_none(|| history.redo(&mut project)).expect("a step");
        assert_eq!(project, last);
        properties::is_told(&begun, &project, &made);
    }
    assert!(made > 100, "{made}");
}

/// A step that brings a list of values, with its number for a name.
fn new_list(number: u64) -> Step {
    let list = Steps {
        name: String::new(),
        space: Space::Whole(Unit::One),
        values: vec![Value::Whole(1)],
    };
    let id = Id::new(number).expect("a number");
    Step {
        name: number.to_string(),
        edits: vec![Edit::Steps(Changes::one(id, Some(list)))],
        movement: None,
    }
}

#[test]
fn the_history_gives_up_its_oldest_steps_where_there_is_no_memory() {
    // Four steps, of which the last one is undone.
    let begun = || {
        let (mut project, mut history) = (Project::default(), History::default());
        for number in 1..=4 {
            history
                .make(&mut project, new_list(number), &TestKinds)
                .expect("memory");
        }
        history.undo(&mut project).expect("a step");
        (project, history)
    };
    // So many requests in a row are refused, and then all are met. Some can do without: what they are for is told otherwise.
    let mut seen = Vec::new();
    for refused in 0..40 {
        let (mut project, mut history) = begun();
        let step = new_list(5);
        let is_made = with_refused(refused, || history.make(&mut project, step, &TestKinds).is_ok());
        let mut names = Vec::new();
        while let Some(name) = history.next_to_undo().map(str::to_owned) {
            names.push(name);
            history.undo(&mut project).expect("a step");
        }
        // Of the steps before it the latest are left, and none is made again that had been undone. Where all have been given up,
        // it is refused.
        let left = names.len();
        assert_eq!(names, ["5", "3", "2", "1"][..left], "{refused}");
        assert_eq!(is_made, left > 0, "{refused}");
        if seen.last() != Some(&left) {
            seen.push(left);
        }
        if !is_made {
            break;
        }
    }
    assert_eq!(seen, [4, 3, 2, 1, 0]);
}
