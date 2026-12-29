// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The first part of the check: whether everything of which a graph speaks is there, and there once.

use std::collections::TryReserveError;

use crate::problem::{Problem, What};
use crate::table::{filled, push};
use crate::{Entrance, Graph, Id, Kind, Sink, Source};

/// Adds what is wrong with the numbers, the nodes and the edges of all networks to a list.
pub(crate) fn check(graph: &Graph, problems: &mut Vec<Problem>) -> Result<(), TryReserveError> {
    numbers(graph, problems)?;
    for (within, network) in graph.networks() {
        let mut add = |what| push(problems, Problem { within, what });
        for (id, node) in network.nodes.entries() {
            match &node.kind {
                Kind::Subgraph(definition) if graph.definitions.get(definition).is_none() => {
                    add(What::NoDefinition(*id))?;
                }
                Kind::Lane if within.is_some() => add(What::LaneWithin(*id))?,
                _ => {}
            }
        }
        let own = within.and_then(|id| graph.definitions.get(&id));
        // The definition of which a node is an instance, whose ports are known here. Those of other nodes come later.
        let instance = |id: &Id| match network.nodes.get(id)?.kind {
            Kind::Subgraph(definition) => graph.definitions.get(&definition),
            _ => None,
        };
        for (sink, source) in network.edges.entries() {
            let ends = match sink {
                Sink::Output(name) => own.is_some_and(|own| own.outputs.get(name).is_some()),
                Sink::Node(id, slot) => match instance(id) {
                    Some(definition) => slot.row.is_none() && definition.inputs.get(&slot.name).is_some(),
                    None => network.nodes.get(id).is_some(),
                },
            };
            let begins = match source {
                Source::Input(name) => own.is_some_and(|own| own.inputs.get(name).is_some()),
                Source::Node(id, slot) => match instance(id) {
                    Some(definition) => slot.row.is_none() && definition.outputs.get(&slot.name).is_some(),
                    None => network.nodes.get(id).is_some(),
                },
            };
            if !ends {
                add(What::NoSink(sink.clone()))?;
            }
            if !begins {
                add(What::NoSource(sink.clone()))?;
            }
        }
        for (name, entrance) in own.map_or(&[][..], |own| own.inputs.entries()) {
            if matches!(entrance, Entrance::Control { space, default } if !space.admits(default)) {
                add(What::Default(name.clone()))?;
            }
        }
        for (name, parameter) in own.map_or(&[][..], |own| own.parameters.entries()) {
            if parameter.refuses(&parameter.default).is_some() {
                add(What::Default(name.clone()))?;
            }
            if own.is_some_and(|own| own.inputs.get(name).is_some()) {
                add(What::SameName(name.clone()))?;
            }
        }
    }
    Ok(())
}

/// Finds the numbers that more than one thing has.
fn numbers(graph: &Graph, problems: &mut Vec<Problem>) -> Result<(), TryReserveError> {
    let mut all = Vec::new();
    for (within, network) in graph.networks() {
        all.try_reserve(1 + network.nodes.len())?;
        all.extend(within.map(|id| (id, None)));
        for (id, node) in network.nodes.entries() {
            push(&mut all, (*id, within))?;
            all.try_reserve(node.rows.len())?;
            all.extend(node.rows.iter().map(|row| (*row, within)));
        }
    }
    all.sort_unstable();
    for pair in all.windows(2) {
        let (id, within) = pair[1];
        if pair[0].0 == id {
            push(
                problems,
                Problem {
                    within,
                    what: What::Number(id),
                },
            )?;
        }
    }
    Ok(())
}

/// The definitions, by their places in the table, in an order in which each comes after those of which it has instances.
/// Where one contains itself, the first way by which it does is added to the list, and the order ends there: all the ways
/// could be far more than the graph has nodes.
pub(crate) fn order(graph: &Graph, problems: &mut Vec<Problem>) -> Result<Vec<usize>, TryReserveError> {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        New,
        Open,
        Done,
    }
    let definitions = graph.definitions.entries();
    let (mut order, mut states) = (Vec::new(), filled(State::New, definitions.len())?);
    order.try_reserve_exact(definitions.len())?;
    // The definitions that are being gone through, each within the one before it, with the node at which each stands.
    let mut open: Vec<(usize, usize)> = Vec::new();
    for first in 0..definitions.len() {
        if states[first] == State::New {
            push(&mut open, (first, 0))?;
            states[first] = State::Open;
        }
        while let Some((at, next)) = open.last_mut() {
            let Some((_, node)) = definitions[*at].1.network.nodes.entries().get(*next) else {
                states[*at] = State::Done;
                order.push(*at);
                open.pop();
                continue;
            };
            *next += 1;
            let Kind::Subgraph(id) = node.kind else {
                continue;
            };
            let Some(inner) = graph.definitions.position(&id) else {
                continue;
            };
            match states[inner] {
                State::Done => {}
                State::New => {
                    states[inner] = State::Open;
                    push(&mut open, (inner, 0))?;
                }
                State::Open => {
                    let from = open.iter().position(|(at, _)| *at == inner).unwrap_or(0);
                    let mut circle = Vec::new();
                    circle.try_reserve_exact(open.len() - from)?;
                    circle.extend(open[from..].iter().map(|(at, _)| definitions[*at].0));
                    let (within, what) = (Some(id), What::ContainsItself(circle));
                    push(problems, Problem { within, what })?;
                    return Ok(order);
                }
            }
        }
    }
    Ok(order)
}
