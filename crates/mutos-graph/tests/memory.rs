// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Wherever memory runs out while a graph is checked or its subgraphs are expanded, that is told, and nothing else is found.

use std::collections::TryReserveError;

use mutos_graph::{Constants, Id, Interface, Kinds, Node, Refusal, Role, Table};

mod properties;
mod scarce;

use properties::kinds::TestKinds;
use scarce::{whatever_is_refused, with_all};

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

#[test]
fn graphs_are_checked_and_expanded_with_any_memory() {
    let mut state = 7;
    let (mut right, mut left) = (0, 0);
    for _ in 0..600 {
        let bytes = scarce::drawn(&mut state, 40);
        let graph = properties::made_of(&bytes);
        let what = format!("{graph:?}");
        let found = whatever_is_refused(&what, || match graph.check(&Rich) {
            Ok(checked) => Some(Ok(checked.size())),
            Err(Refusal::Problems(problems)) => Some(Err(problems)),
            Err(Refusal::Memory(_)) => None,
        });
        let rest = whatever_is_refused(&what, || match graph.rest(&Rich) {
            Ok(rest) => Some(Ok(with_all(|| format!("{:?} {:?}", rest.graph(), rest.aside)))),
            Err(Refusal::Problems(problems)) => Some(Err(problems)),
            Err(Refusal::Memory(_)) => None,
        });
        left += usize::from(rest.is_ok() && found.is_err());
        if found.is_ok() {
            right += 1;
            let checked = graph.check(&Rich).expect("no problem");
            whatever_is_refused(&what, || {
                let expansion = checked.expand().ok()?;
                Some(with_all(|| format!("{:?} {:?}", expansion.nodes(), expansion.order())))
            });
        }
    }
    assert!(right > 100 && left > 100, "{right}, {left}");
}

#[test]
fn a_table_gives_and_takes_with_any_memory_and_always_takes_back() {
    let mut state = 11;
    for _ in 0..400 {
        let bytes = scarce::drawn(&mut state, 24);
        let (own, given) = bytes.split_at(bytes.len() / 2);
        // Many entries or few, of which each key comes once.
        let keys = |of: &[u8]| of.iter().copied().collect::<std::collections::BTreeSet<u8>>();
        let table = || {
            let entries = keys(own).into_iter().map(|key| (key, u32::from(key)));
            Table::of(entries.collect()).expect("different keys")
        };
        let changes = || {
            let entries = keys(given).into_iter().map(|key| (key, u32::from(key) + 1000));
            let some = entries.map(|(key, value)| (key, (!key.is_multiple_of(3)).then_some(value)));
            some.collect::<Vec<_>>()
        };
        let what = format!("{own:?} and {given:?}");
        whatever_is_refused(&what, || {
            let (mut table, mut changes) = with_all(|| (table(), changes()));
            let before = with_all(|| (table.clone(), changes.clone()));
            if table.exchange(&mut changes).is_err() {
                with_all(|| assert_eq!((table, changes), before));
                return None;
            }
            // The way back needs no memory at all.
            let (after, mut back) = with_all(|| (table.clone(), changes.clone()));
            let none = scarce::with_none(|| table.exchange(&mut changes).is_ok());
            with_all(|| {
                assert!(none, "{what}");
                assert_eq!((table, changes), before, "{what}");
                back.shrink_to_fit();
                Some((after, back))
            })
        });
    }
}
