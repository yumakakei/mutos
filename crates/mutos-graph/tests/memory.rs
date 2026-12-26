// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Wherever memory runs out while a graph is checked or its subgraphs are expanded, that is told, and nothing else is found.

use std::collections::TryReserveError;

use mutos_graph::{Constants, Id, Interface, Kinds, Node, Refusal};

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
}

#[test]
fn graphs_are_checked_and_expanded_with_any_memory() {
    let mut state = 7;
    let mut right = 0;
    for _ in 0..600 {
        let bytes = scarce::drawn(&mut state, 40);
        let graph = properties::made_of(&bytes);
        let what = format!("{graph:?}");
        let found = whatever_is_refused(&what, || match graph.check(&Rich) {
            Ok(checked) => Some(Ok(checked.size())),
            Err(Refusal::Problems(problems)) => Some(Err(problems)),
            Err(Refusal::Memory(_)) => None,
        });
        if found.is_ok() {
            right += 1;
            let checked = graph.check(&Rich).expect("no problem");
            whatever_is_refused(&what, || {
                let expansion = checked.expand().ok()?;
                Some(with_all(|| format!("{:?} {:?}", expansion.nodes(), expansion.order())))
            });
        }
    }
    assert!(right > 100, "{right}");
}
