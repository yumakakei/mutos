// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What of a project cannot be computed as it is meant, as something stands with it that this version of MUTOS does not know and
//! without which it would not sound right (docs/DESIGN.md §11.3): a line or an attribute with `!` before it.

use mutos_edit::{Problem, Refused, Rest};
use mutos_graph::{
    Domain, Entrance, Graph, Guided, Id, Kind, Kinds, Network, Output, Refusal, Role, Sink, Weight, What,
};
use mutos_timeline::Content;

use crate::document::Document;
use crate::kept::{Kept, has_mark};
use crate::values::first_line;
use crate::words::written;

/// Texts tell in this way that there is no memory for them.
const fn memory(_: std::fmt::Error) -> Refused {
    Refused::Memory
}

/// The numbers of nodes and lanes that cannot be computed as they are meant.
struct Silent<'a> {
    graph: &'a Graph,
    all: Vec<Id>,
}

impl<'a> Silent<'a> {
    fn put(&mut self, id: Id) -> Result<(), Refused> {
        self.all.try_reserve(1)?;
        self.all.push(id);
        Ok(())
    }

    /// The networks, each with the number of its definition.
    fn networks(&self) -> impl Iterator<Item = (Option<Id>, &'a Network)> + use<'a> {
        let definitions = self.graph.definitions.entries().iter();
        let within = definitions.map(|(id, definition)| (Some(*id), &definition.network));
        within.chain([(None, &self.graph.network)])
    }

    /// The nodes to which something belongs: itself, the one that has a row, or the instances of a definition.
    fn nodes_of(&mut self, id: Id) -> Result<(), Refused> {
        let nodes = self.networks().flat_map(|(_, network)| network.nodes.entries());
        let mut nodes =
            nodes.filter(|(own, node)| *own == id || node.rows.contains(&id) || node.kind == Kind::Subgraph(id));
        nodes.try_for_each(|(own, _)| self.put(*own))
    }

    /// That into which an edge leads: a node, or out of a definition.
    fn end_of(&mut self, within: Option<Id>, sink: &Sink) -> Result<(), Refused> {
        let end = match sink {
            Sink::Node(id, _) => Some(*id),
            Sink::Output(_) => within,
        };
        end.map_or(Ok(()), |end| self.nodes_of(end))
    }

    /// The nodes with which something stands that is not known and is marked.
    fn beside(&mut self, kept: &Kept) -> Result<(), Refused> {
        for (within, told) in kept.vital() {
            if !told.starts_with("edge ") {
                within.map_or(Ok(()), |id| self.nodes_of(id))?;
                continue;
            }
            let own = self.networks().find(|(other, _)| *other == within);
            for (sink, _) in own.map_or(&[][..], |(_, network)| network.edges.entries()) {
                if written(format_args!("edge {sink:?}")).map_err(memory)? == told {
                    self.end_of(within, sink)?;
                }
            }
        }
        Ok(())
    }

    /// The nodes that have a marked parameter, port or value which a later version alone knows.
    fn within(&mut self, kept: &Kept, aside: &[(Weight, Problem)]) -> Result<(), Refused> {
        for (_, problem) in aside {
            let Problem::Graph(problem) = problem else { continue };
            match &problem.what {
                What::UnknownParameter(id, slot) | What::UnknownValue(id, slot) => {
                    let told = format_args!("set {slot:?}");
                    if kept.is_marked(Some(*id), told).map_err(memory)? {
                        self.put(*id)?;
                    }
                }
                What::UnknownRole(id, role) => {
                    let told = format_args!("by {}", role.name());
                    if kept.is_marked(Some(*id), told).map_err(memory)? {
                        self.put(*id)?;
                    }
                }
                What::UnknownSource(sink) | What::UnknownSink(sink) => {
                    let told = format_args!("edge {sink:?}");
                    if kept.is_marked(problem.within, told).map_err(memory)? {
                        self.end_of(problem.within, sink)?;
                    }
                }
                _ => {}
            }
        }
        for (id, definition) in self.graph.definitions.entries() {
            // The attributes of what cannot be read are a part of that.
            let inputs = definition.inputs.entries().iter().map(|(name, input)| match input {
                Entrance::Unknown(text) => Some(("input", name, text)),
                _ => None,
            });
            let outputs = definition.outputs.entries().iter().map(|(name, output)| match output {
                Output::Unknown(text) => Some(("output", name, text)),
                _ => None,
            });
            let parameters = definition
                .parameters
                .entries()
                .iter()
                .map(|(name, own)| match &own.domain {
                    Domain::Unknown(text) => Some(("parameter", name, text)),
                    _ => None,
                });
            for (kind, name, text) in inputs.chain(outputs).chain(parameters).flatten() {
                let told = format_args!("{kind} {name}");
                if has_mark(first_line(text)) || kept.is_marked(Some(*id), told).map_err(memory)? {
                    self.nodes_of(*id)?;
                }
            }
        }
        Ok(())
    }
}

impl Document {
    /// What can be computed of the project. Among the nodes and lanes that cannot be computed as they are meant are those here
    /// with which something stands that this version does not know, and without which they would not sound right.
    ///
    /// # Errors
    ///
    /// As those of [`mutos_edit::Project::rest`].
    pub fn rest(&self, kinds: &dyn Kinds) -> Result<Rest<'_>, Refused> {
        let mut rest = self.project.rest(kinds)?;
        let mut silent = Silent {
            graph: &self.project.graph,
            all: std::mem::take(&mut rest.silent),
        };
        let kept = &self.kept.graph;
        silent.beside(kept)?;
        silent.within(kept, &rest.aside)?;
        self.lanes(&mut silent)?;
        self.guided(&mut silent, rest.graph.graph(), kinds)?;
        if self.is_set_by_a_later_version(&rest.aside)? {
            // The nodes of the lanes are among these, and all that sounds comes through one of them.
            let mut nodes = self.project.graph.network.nodes.entries().iter();
            nodes.try_for_each(|(id, _)| silent.put(*id))?;
        }
        let mut all = silent.all;
        all.sort_unstable();
        all.dedup();
        rest.silent = all;
        Ok(rest)
    }

    /// Whether something that is not known and is marked stands among the settings of the project, by which all is computed.
    fn is_set_by_a_later_version(&self, aside: &[(Weight, Problem)]) -> Result<bool, Refused> {
        let kept = &self.kept.settings;
        if kept.vital().next().is_some() {
            return Ok(true);
        }
        for (_, problem) in aside {
            if let Problem::UnknownSetting(name) | Problem::UnknownValue(name) = problem
                && kept.is_marked(None, format_args!("set {name}")).map_err(memory)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether something that is not known and is marked stands in a guide, or in a scale of which it tells.
    fn is_vital(&self, guide: Id) -> bool {
        let content = self.project.timeline.guides.get(&guide);
        let has_scale = |scale: Id| content.is_some_and(|content| content.tells_of(scale));
        let mut scales = self.kept.scales.vital().filter_map(|(within, _)| within);
        let mut guides = self.kept.guides.vital();
        guides.any(|(within, _)| within == Some(guide)) || scales.any(has_scale)
    }

    /// Whether it stands in the line that tells by which guide that goes for a role which does not tell it.
    fn is_role_vital(&self, role: &Role) -> bool {
        let by = |told: &str| told.strip_prefix("by ") == Some(role.name());
        let mut lines = self.kept.guides.vital();
        lines.any(|(within, told)| within.is_none() && by(told))
    }

    /// The nodes that go by such a guide, in the graph of what can be computed.
    fn guided(&self, silent: &mut Silent<'_>, graph: &Graph, kinds: &dyn Kinds) -> Result<(), Refused> {
        if self.kept.guides.vital().next().is_none() && self.kept.scales.vital().next().is_none() {
            return Ok(());
        }
        let kinds = self.project.kinds(kinds);
        let checked = match graph.check(&kinds) {
            Ok(checked) => checked,
            Err(Refusal::Memory(_)) => return Err(Refused::Memory),
            Err(Refusal::Problems(problems)) => unreachable!("{problems:?} in what is left of a graph"),
        };
        let nodes = checked.expand()?;
        for (at, node) in nodes.nodes().iter().enumerate() {
            let mut roles = node.interface.map_or(&[][..], |own| own.goes_by.entries()).iter();
            let is_marked = roles.any(|(role, ())| match nodes.guide(at, role) {
                Some(Guided::By(guide)) => self.is_vital(guide),
                Some(Guided::ByNone) => false,
                // Where it goes by that of its notes, their lane is silent.
                None => {
                    let guide = self.project.timeline.guide(None, role);
                    guide.is_some_and(|guide| self.is_vital(guide)) || self.is_role_vital(role)
                }
            });
            if is_marked {
                silent.put(node.id)?;
            }
        }
        Ok(())
    }

    /// The lanes in whose files something stands that is not known and is marked, and those that go by such a tempo or, where
    /// they have notes, by such a tuning, or by one of whose scales is such: these tell when and how high the notes sound.
    fn lanes(&self, silent: &mut Silent<'_>) -> Result<(), Refused> {
        let (timeline, kept) = (&self.project.timeline, &self.kept);
        for (id, kept) in kept.lanes.entries() {
            if kept.vital().next().is_some() {
                silent.put(*id)?;
            }
        }
        for (id, lane) in timeline.lanes.entries() {
            let has_notes = matches!(lane.content, Content::Notes(_));
            let mut roles = [Role::Tempo, Role::Tuning].into_iter();
            let is_marked = roles.any(|role| {
                let guide = timeline.guide(Some(lane), &role);
                let is_own = lane.goes_by.get(&role).is_some();
                let is_marked =
                    guide.is_some_and(|guide| self.is_vital(guide)) || (!is_own && self.is_role_vital(&role));
                is_marked && (has_notes || role == Role::Tempo)
            });
            if is_marked {
                silent.put(*id)?;
            }
        }
        Ok(())
    }
}
