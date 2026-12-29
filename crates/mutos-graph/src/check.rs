// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The check of a graph, and what can be told of one that is right.

use std::collections::TryReserveError;

use crate::inference::{Context, Inference, NO_INPUTS};
use crate::problem::{Problem, Refusal};
use crate::table::{filled, push};
use crate::wiring::{Wired, Wiring};
use crate::{Graph, Id, Kind, Kinds, Name, Table, structure};

/// A graph that is right: it is all there, no signal goes round for ever, and every port gets what it takes. It cannot be
/// changed while this is held.
#[derive(Debug)]
pub struct Checked<'a> {
    pub(crate) graph: &'a Graph,
    pub(crate) whole: Wiring<'a>,
    /// The wirings of the definitions, by their places in the table.
    pub(crate) wirings: Vec<Wiring<'a>>,
    pub(crate) contexts: Vec<Context>,
    /// The place of the uppermost network's context.
    pub(crate) uppermost: usize,
}

impl Graph {
    /// Looks whether the graph is right, given the kinds of nodes that there are. A definition is looked at as each of its
    /// instances sets it, and one that has none, as its defaults do.
    ///
    /// This takes a time in proportion to the size of the graph and of its definitions, not to that of the graph expanded,
    /// unless the instances of a definition set its structural parameters in many different ways.
    ///
    /// # Errors
    ///
    /// Where something is wrong or not known, all of it that can be told at once: what is not there hides what goes round, and
    /// that what does not fit. [`Graph::rest`] tells what can be computed without it. Or where there is no memory to look at
    /// it.
    pub fn check(&self, kinds: &dyn Kinds) -> Result<Checked<'_>, Refusal> {
        let mut problems = Vec::new();
        structure::check(self, &mut problems)?;
        let order = structure::order(self, &mut problems)?;
        refuse(&mut problems)?;

        let definitions = self.definitions.entries();
        let mut wirings = Vec::new();
        wirings.try_reserve_exact(definitions.len())?;
        wirings.extend(definitions.iter().map(|_| Wiring::default()));
        // A definition cannot be looked at while there is something wrong with one of which it has an instance.
        let mut wrong = filled(false, definitions.len())?;
        for at in order {
            let (id, definition) = &definitions[at];
            wrong[at] = definition
                .network
                .nodes
                .entries()
                .iter()
                .any(|(_, node)| match node.kind {
                    Kind::Subgraph(inner) => self.definitions.position(&inner).is_some_and(|inner| wrong[inner]),
                    _ => false,
                });
            if wrong[at] {
                continue;
            }
            let wired = Wired {
                network: &definition.network,
                inputs: &definition.inputs,
                definitions: &self.definitions,
                wirings: &wirings,
            };
            match wired.wiring(&definition.outputs)? {
                Ok(wiring) => wirings[at] = wiring,
                Err(what) => {
                    wrong[at] = true;
                    let within = Some(*id);
                    push(&mut problems, Problem { within, what })?;
                }
            }
        }
        refuse(&mut problems)?;
        let wired = Wired {
            network: &self.network,
            inputs: NO_INPUTS,
            definitions: &self.definitions,
            wirings: &wirings,
        };
        let whole = match wired.wiring(&Table::EMPTY)? {
            Ok(wiring) => wiring,
            Err(what) => {
                push(&mut problems, Problem { within: None, what })?;
                return Err(Refusal::Problems(problems));
            }
        };

        let mut inference = Inference::new(self, &whole, &wirings, kinds, problems);
        let uppermost = inference.enter(None)?;
        for at in self.unused()? {
            inference.enter(Some(at))?;
        }
        let Inference {
            contexts, mut problems, ..
        } = inference;
        refuse(&mut problems)?;
        Ok(Checked {
            graph: self,
            whole,
            wirings,
            contexts,
            uppermost,
        })
    }
}

impl Graph {
    /// The definitions of which there is no instance anywhere, by their places in the table.
    fn unused(&self) -> Result<Vec<usize>, TryReserveError> {
        let mut used = filled(false, self.definitions.len())?;
        for (_, network) in self.networks() {
            for (_, node) in network.nodes.entries() {
                if let Kind::Subgraph(id) = node.kind
                    && let Some(at) = self.definitions.position(&id)
                {
                    used[at] = true;
                }
            }
        }
        let mut unused = Vec::new();
        unused.try_reserve_exact(used.len())?;
        unused.extend((0..used.len()).filter(|at| !used[*at]));
        Ok(unused)
    }
}

/// Refuses a graph with problems, each told once.
fn refuse(problems: &mut Vec<Problem>) -> Result<(), Refusal> {
    if problems.is_empty() {
        return Ok(());
    }
    problems.sort_unstable();
    problems.dedup();
    Err(Refusal::Problems(std::mem::take(problems)))
}

impl Checked<'_> {
    /// How many nodes there are where every subgraph is expanded, those that are instances not among them.
    #[must_use]
    pub fn size(&self) -> usize {
        self.whole.size
    }

    /// Whether a signal gets from an input port of a definition to an output port of it; none where one of these is not
    /// there.
    #[must_use]
    pub fn reaches(&self, definition: Id, input: &Name, output: &Name) -> Option<bool> {
        let at = self.graph.definitions.position(&definition)?;
        let ports = &self.graph.definitions.entries()[at].1;
        let (input, output) = (ports.inputs.position(input)?, ports.outputs.position(output)?);
        Some(self.wirings[at].reaches(input, output))
    }

    /// The graph with every subgraph expanded.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it: [`Checked::size`] tells how many nodes there would be.
    pub fn expand(&self) -> Result<crate::Expansion<'_>, TryReserveError> {
        crate::Expansion::of(self)
    }
}
