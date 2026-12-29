// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What can be computed of a graph in which something is wrong, or that a later version has written: the graph without what
//! the problems speak of (docs/DESIGN.md §11.2). An edge that leads nowhere, or whose ends do not fit together, is left out,
//! and so is a setting that a parameter cannot have, which then has its default.

use std::collections::TryReserveError;

use crate::problem::{Problem, Refusal, Weight, What};
use crate::table::push;
use crate::{By, Definition, Graph, Id, Kind, Kinds, Network, Node, Role, Sink, Slot, Source};

/// What can be computed of a graph.
#[derive(Debug)]
pub struct Rest<'a> {
    whole: &'a Graph,
    /// The graph without what is left out; none where nothing is.
    part: Option<Graph>,
    /// Why something is left out, each reason once, in their order.
    pub aside: Vec<Problem>,
}

impl Rest<'_> {
    /// The graph without what is left out. It is right: [`Graph::check`] finds nothing in it.
    #[must_use]
    pub fn graph(&self) -> &Graph {
        self.part.as_ref().unwrap_or(self.whole)
    }
}

impl Graph {
    /// What can be computed of the graph, given the kinds of nodes that there are.
    ///
    /// This looks at the graph once where nothing is wrong. Else it does so three times at most: what is not there hides what
    /// does not fit, and without the edges at which the ends did not fit, all others do, as they did beside these. What is found
    /// at once is left out at once, so that seldom an edge goes whose layouts would fit without another one. And
    /// what is left out of a definition is so at all of its instances.
    ///
    /// # Errors
    ///
    /// Where a problem concerns the graph as a whole, as signals that go round for ever do: that, and all others that can be told
    /// at once. Or where there is no memory for the graph without them.
    pub fn rest(&self, kinds: &dyn Kinds) -> Result<Rest<'_>, Refusal> {
        let mut rest = Rest {
            whole: self,
            part: None,
            aside: Vec::new(),
        };
        let mut times = 0;
        loop {
            let found = rest.graph().check(kinds).map(|_| ());
            times += 1;
            debug_assert!(times <= 3, "a problem that others hid behind two of them");
            let is_whole = |problems: &[Problem]| {
                let mut problems = problems.iter();
                problems.any(|problem| problem.what.weight() == Weight::Whole)
            };
            let (is_over, mut problems) = match found {
                Ok(()) => (true, Vec::new()),
                Err(Refusal::Problems(problems)) => (is_whole(&problems), problems),
                Err(memory) => return Err(memory),
            };
            if !is_over {
                let part = rest.graph().without(&problems)?;
                rest.part = Some(part);
            }
            rest.aside.try_reserve(problems.len())?;
            rest.aside.append(&mut problems);
            if is_over {
                rest.aside.sort_unstable();
                rest.aside.dedup();
                return if is_whole(&rest.aside) {
                    Err(Refusal::Problems(rest.aside))
                } else {
                    Ok(rest)
                };
            }
        }
    }

    /// The number that nothing here has, though the graph tells of it, where that is what a problem finds. Whoever knows that
    /// something else has it, as what a later version has written, knows that nothing is wrong.
    #[must_use]
    pub fn missing(&self, problem: &Problem) -> Option<Id> {
        let network = match problem.within {
            None => &self.network,
            Some(id) => &self.definitions.get(&id)?.network,
        };
        let told = match &problem.what {
            What::NoDefinition(id) => match network.nodes.get(id)?.kind {
                Kind::Subgraph(definition) => return Some(definition),
                _ => return None,
            },
            What::NoSink(Sink::Node(id, _)) => *id,
            What::NoGuide(id, role) => match network.nodes.get(id)?.goes_by.get(role)? {
                By::Guide(guide) => return Some(*guide),
                _ => return None,
            },
            What::NoSource(sink) => match network.edges.get(sink)? {
                Source::Node(id, _) => *id,
                Source::Input(_) => return None,
            },
            _ => return None,
        };
        network.nodes.get(&told).is_none().then_some(told)
    }

    /// A copy of the graph without what these problems speak of.
    fn without(&self, problems: &[Problem]) -> Result<Self, TryReserveError> {
        let aside = Aside::of(problems)?;
        Ok(Self {
            network: aside.network(None, &self.network)?,
            definitions: self.definitions.copied(|id, definition| {
                Ok(Some(Definition {
                    inputs: definition.inputs.copied(|_, input| Ok(Some(input.clone())))?,
                    outputs: definition.outputs.copied(|_, output| Ok(Some(output.clone())))?,
                    parameters: definition
                        .parameters
                        .copied(|_, parameter| Ok(Some(parameter.clone())))?,
                    network: aside.network(Some(*id), &definition.network)?,
                }))
            })?,
        })
    }
}

/// What is left out of networks, each by the definition in whose network it lies, if in one: nodes, edges by where they lead,
/// settings, and what nodes go by. All lists rise.
#[derive(Default)]
struct Aside<'a> {
    nodes: Vec<(Option<Id>, Id)>,
    edges: Vec<(Option<Id>, &'a Sink)>,
    settings: Vec<(Option<Id>, Id, &'a Slot)>,
    guides: Vec<(Option<Id>, Id, &'a Role)>,
}

impl<'a> Aside<'a> {
    fn of(problems: &'a [Problem]) -> Result<Self, TryReserveError> {
        let mut aside = Self::default();
        for Problem { within, what } in problems {
            match what {
                What::NoDefinition(id) | What::LaneWithin(id) => push(&mut aside.nodes, (*within, *id))?,
                What::NoSource(sink)
                | What::NoSink(sink)
                | What::UnknownSource(sink)
                | What::UnknownSink(sink)
                | What::Type { sink, .. }
                | What::Layout { sink, .. } => push(&mut aside.edges, (*within, sink))?,
                What::NoParameter(id, slot)
                | What::Setting(id, slot)
                | What::UnknownParameter(id, slot)
                | What::UnknownValue(id, slot) => push(&mut aside.settings, (*within, *id, slot))?,
                What::GuideWithin(id, role)
                | What::NoGuide(id, role)
                | What::GoesBy(id, role)
                | What::UnknownRole(id, role) => push(&mut aside.guides, (*within, *id, role))?,
                What::Number(_)
                | What::ContainsItself(_)
                | What::Default(_)
                | What::SameName(_)
                | What::Circle(_)
                | What::Size => {}
            }
        }
        aside.nodes.sort_unstable();
        aside.edges.sort_unstable();
        aside.settings.sort_unstable();
        aside.guides.sort_unstable();
        Ok(aside)
    }

    /// A copy of a network without what is left out of it, and without the edges at nodes that are.
    fn network(&self, within: Option<Id>, network: &Network) -> Result<Network, TryReserveError> {
        let is_gone = |id: &Id| self.nodes.binary_search(&(within, *id)).is_ok();
        Ok(Network {
            nodes: network.nodes.copied(|id, node| {
                if is_gone(id) {
                    return Ok(None);
                }
                let mut rows = Vec::new();
                rows.try_reserve_exact(node.rows.len())?;
                rows.extend_from_slice(&node.rows);
                let settings = node.settings.copied(|slot, setting| {
                    let is_gone = self.settings.binary_search(&(within, *id, slot)).is_ok();
                    Ok((!is_gone).then(|| setting.clone()))
                })?;
                Ok(Some(Node {
                    kind: node.kind.clone(),
                    rows,
                    settings,
                    goes_by: node.goes_by.copied(|role, by| {
                        let is_gone = self.guides.binary_search(&(within, *id, role)).is_ok();
                        Ok((!is_gone).then(|| by.clone()))
                    })?,
                }))
            })?,
            edges: network.edges.copied(|sink, source| {
                let leads_there = matches!(sink, Sink::Node(id, _) if is_gone(id));
                let comes_from_there = matches!(source, Source::Node(id, _) if is_gone(id));
                let is_gone = leads_there || comes_from_there || self.edges.binary_search(&(within, sink)).is_ok();
                Ok((!is_gone).then(|| source.clone()))
            })?,
        })
    }
}
