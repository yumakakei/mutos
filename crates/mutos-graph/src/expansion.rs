// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A graph whose subgraphs are expanded (docs/DESIGN.md §3.4): what is computed, node by node.

use std::collections::TryReserveError;
use std::ops::Range;

use crate::check::Checked;
use crate::inference::{NO_INPUTS, NO_PARAMETERS};
use crate::table::{filled, push};
use crate::wiring::{Origin, Part, Wired, Wiring};
use crate::{
    Constant, Constants, Guided, Id, Input, Interface, Layout, Name, Node, Output, Parameter, Role, Sink, Slot, Table,
    Takes, Value,
};

/// The nodes of a graph with every subgraph expanded, each with where its signals come from. Nodes are told by their places
/// in it, from 0 on: those of the uppermost network come first, in the order of their numbers, and then what each instance is
/// made of, in the same way.
#[derive(Debug)]
pub struct Expansion<'c> {
    checked: &'c Checked<'c>,
    instances: Vec<Instance>,
    nodes: Vec<Leaf<'c>>,
    feeds: Vec<(&'c Slot, Feed<'c>)>,
    order: Vec<usize>,
    layouts: Vec<Option<Layout>>,
    keys: Vec<Key<'c>>,
}

/// An instance of a definition, or the uppermost network, which comes first and lies in itself.
#[derive(Clone, Copy, Debug)]
struct Instance {
    /// The place of the instance in which it lies.
    within: usize,
    /// Its number as a node there; none of the uppermost network.
    id: Option<Id>,
    context: usize,
    /// The place of its first node.
    from: usize,
    /// Where what its input ports are given begins, in a list of all instances'.
    given: usize,
}

/// A node of the expansion.
#[derive(Clone, Debug)]
pub struct Leaf<'c> {
    /// Its number, which nodes of several instances of a definition share.
    pub id: Id,
    /// The node.
    pub node: &'c Node,
    /// Its ports; none where its kind is not known.
    pub interface: Option<&'c Interface>,
    instance: usize,
    feeds: Range<usize>,
}

/// What an input port is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed<'c> {
    /// Nothing: silence, or no notes.
    Nothing,
    /// A value that stays as it is.
    Constant(&'c Value),
    /// What a node gives at a port.
    Node {
        /// The place of the node.
        at: usize,
        /// The port.
        slot: &'c Slot,
    },
}

/// A key of another layout than that of the node that it drives, which is allowed where the node makes one signal of it, and
/// told to the user wherever it is so (docs/DESIGN.md §3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key<'c> {
    /// The place of the node.
    pub node: usize,
    /// The port of the key.
    pub slot: &'c Slot,
    /// The layout of the key.
    pub key: Layout,
    /// That of the node.
    pub layout: Layout,
}

impl<'c> Expansion<'c> {
    pub(crate) fn of(checked: &'c Checked<'c>) -> Result<Self, TryReserveError> {
        let mut expansion = Self {
            checked,
            instances: Vec::new(),
            nodes: Vec::new(),
            feeds: Vec::new(),
            order: Vec::new(),
            layouts: Vec::new(),
            keys: Vec::new(),
        };
        expansion.nodes.try_reserve_exact(checked.whole.size)?;
        // What the input ports of all instances are given, and the instances that are still to be expanded, the next one
        // last, so that the nodes come one after the other.
        let (mut given, mut open) = (Vec::new(), Vec::new());
        push(
            &mut open,
            Instance {
                within: 0,
                id: None,
                context: checked.uppermost,
                from: 0,
                given: 0,
            },
        )?;
        while let Some(instance) = open.pop() {
            expansion.enter(instance, &mut given, &mut open)?;
        }
        expansion.order = expansion.ordered()?;
        expansion.find_layouts()?;
        Ok(expansion)
    }

    /// The network of an instance with its wiring.
    fn wired(checked: &'c Checked<'c>, instance: Instance) -> (Wired<'c, 'c>, &'c Wiring<'c>) {
        let definition = checked.contexts[instance.context].definition;
        let own = definition.map(|at| &checked.graph.definitions.entries()[at].1);
        let wired = Wired {
            network: own.map_or(&checked.graph.network, |own| &own.network),
            inputs: own.map_or(NO_INPUTS, |own| &own.inputs),
            definitions: &checked.graph.definitions,
            wirings: &checked.wirings,
        };
        (wired, definition.map_or(&checked.whole, |at| &checked.wirings[at]))
    }

    /// The structural parameters of the definition of an instance.
    fn parameters(checked: &'c Checked<'c>, instance: Instance) -> &'c Table<Name, Parameter> {
        let definition = checked.contexts[instance.context].definition;
        definition.map_or(NO_PARAMETERS, |at| {
            &checked.graph.definitions.entries()[at].1.parameters
        })
    }

    /// Adds the nodes of an instance, and puts the instances in it aside.
    fn enter(
        &mut self,
        instance: Instance,
        given: &mut Vec<Feed<'c>>,
        open: &mut Vec<Instance>,
    ) -> Result<(), TryReserveError> {
        let checked = self.checked;
        let context = &checked.contexts[instance.context];
        let (wired, wiring) = Self::wired(checked, instance);
        let set = |node| Constants {
            node,
            outward: Self::parameters(checked, instance),
            set: &context.set,
        };
        let place = self.instances.len();
        push(&mut self.instances, instance)?;
        let aside = open.len();
        for (at, (id, node)) in wired.network.nodes.entries().iter().enumerate() {
            let feed = |given: &[Feed<'c>], origin: Origin<'c>| match origin {
                Origin::Nothing => Feed::Nothing,
                Origin::Constant(value) => Feed::Constant(value),
                Origin::Outward(name) => set(node).outward(name).map_or(Feed::Nothing, Feed::Constant),
                Origin::Input(input) => given[instance.given + input],
                Origin::Node { at, slot } => Feed::Node {
                    at: instance.from + at,
                    slot,
                },
            };
            let begins = |source| wired.origin(wiring, source);
            match wiring.parts[at] {
                Part::Node(_) => {
                    let first = self.feeds.len();
                    let interface = context.interfaces[at].as_ref();
                    match interface {
                        None => {
                            for (sink, source) in wired.network.edges_into(*id) {
                                if let Sink::Node(_, slot) = sink {
                                    push(&mut self.feeds, (slot, feed(given, begins(source))))?;
                                }
                            }
                        }
                        Some(interface) => {
                            for (slot, input) in interface.inputs.entries() {
                                let source = wired.network.edges.get(&Sink::Node(*id, slot.clone()));
                                let feed = match (feed(given, source.map_or(Origin::Nothing, begins)), input) {
                                    (Feed::Nothing, Input::Control { default, .. }) => {
                                        Feed::Constant(set(node).value(slot).unwrap_or(default))
                                    }
                                    (feed, _) => feed,
                                };
                                push(&mut self.feeds, (slot, feed))?;
                            }
                        }
                    }
                    push(
                        &mut self.nodes,
                        Leaf {
                            id: *id,
                            node,
                            interface,
                            instance: place,
                            feeds: first..self.feeds.len(),
                        },
                    )?;
                }
                Part::Instance { definition, from } => {
                    let Some(inner) = context.instances[at] else { continue };
                    if checked.wirings[definition].size == 0 {
                        // Nothing in it is computed, and what goes through it is known without it.
                        continue;
                    }
                    let first = given.len();
                    for input in 0..checked.graph.definitions.entries()[definition].1.inputs.len() {
                        let feed = feed(given, wired.entered(wiring, at, definition, input));
                        push(given, feed)?;
                    }
                    push(
                        open,
                        Instance {
                            within: place,
                            id: Some(*id),
                            context: inner,
                            from: instance.from + from,
                            given: first,
                        },
                    )?;
                }
            }
        }
        // The last one put aside is the next one taken up.
        open[aside..].reverse();
        Ok(())
    }

    /// The nodes in an order in which each comes after those that feed it, and otherwise as early as it can.
    fn ordered(&self) -> Result<Vec<usize>, TryReserveError> {
        let fed_by = |node: &Leaf<'c>| {
            self.feeds[node.feeds.clone()]
                .iter()
                .filter_map(|(_, feed)| match feed {
                    Feed::Node { at, .. } => Some(*at),
                    _ => None,
                })
        };
        // How many ports of others each node feeds, and from where on these are in the list of all.
        let mut firsts = filled(0_usize, self.nodes.len() + 1)?;
        for node in &self.nodes {
            fed_by(node).for_each(|at| firsts[at + 1] += 1);
        }
        for at in 0..self.nodes.len() {
            firsts[at + 1] += firsts[at];
        }
        let mut ends = filled(0_usize, self.nodes.len())?;
        ends.copy_from_slice(&firsts[..self.nodes.len()]);
        let mut fed = filled(0_usize, firsts[self.nodes.len()])?;
        let mut waits = filled(0_usize, self.nodes.len())?;
        for (at, node) in self.nodes.iter().enumerate() {
            for before in fed_by(node) {
                fed[ends[before]] = at;
                ends[before] += 1;
                waits[at] += 1;
            }
        }
        let mut order = Vec::new();
        order.try_reserve_exact(self.nodes.len())?;
        order.extend((0..self.nodes.len()).filter(|at| waits[*at] == 0));
        let mut next = 0;
        while let Some(&at) = order.get(next) {
            next += 1;
            for &after in &fed[firsts[at]..firsts[at + 1]] {
                waits[after] -= 1;
                if waits[after] == 0 {
                    order.push(after);
                }
            }
        }
        Ok(order)
    }

    /// Finds the layout of each node in the order of the signals, and the keys that have another one.
    fn find_layouts(&mut self) -> Result<(), TryReserveError> {
        self.layouts = filled(None, self.nodes.len())?;
        for next in 0..self.order.len() {
            let at = self.order[next];
            let Some(interface) = self.nodes[at].interface else {
                continue;
            };
            let audio = |takes: Takes| {
                let feeds = self.feeds[self.nodes[at].feeds.clone()].iter();
                feeds.filter(move |(slot, _)| match interface.inputs.get(slot) {
                    Some(Input::Audio(own)) => *own == takes,
                    _ => false,
                })
            };
            let own = audio(Takes::Own).find_map(|(_, feed)| self.layout_of(*feed)).cloned();
            let mut keys = Vec::new();
            if let Some(own) = &own {
                for (slot, feed) in audio(Takes::Key) {
                    if let Some(key) = self.layout_of(*feed).filter(|key| *key != own) {
                        push(
                            &mut keys,
                            Key {
                                node: at,
                                slot,
                                key: key.clone(),
                                layout: own.clone(),
                            },
                        )?;
                    }
                }
            }
            self.keys.try_reserve(keys.len())?;
            self.keys.append(&mut keys);
            self.layouts[at] = own;
        }
        Ok(())
    }

    /// The layout of the audio that a port is given, where that is known.
    #[must_use]
    pub fn layout_of(&self, feed: Feed<'_>) -> Option<&Layout> {
        let Feed::Node { at, slot } = feed else {
            return None;
        };
        match self.nodes[at].interface?.outputs.get(slot)? {
            Output::Audio(Some(layout)) => Some(layout),
            Output::Audio(None) => self.layouts[at].as_ref(),
            _ => None,
        }
    }

    /// The nodes.
    #[must_use]
    pub fn nodes(&self) -> &[Leaf<'c>] {
        &self.nodes
    }

    /// What the input ports of a node are given, in the order of these: of all of them, or, where its kind is not known, of
    /// those to which an edge leads.
    #[must_use]
    pub fn feeds(&self, node: usize) -> &[(&'c Slot, Feed<'c>)] {
        &self.feeds[self.nodes[node].feeds.clone()]
    }

    /// The nodes in an order in which each comes after all that feed it.
    #[must_use]
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// The layout that a node takes on from its inputs; none where nothing comes there, or its kind is not known.
    #[must_use]
    pub fn layout(&self, node: usize) -> Option<&Layout> {
        self.layouts[node].as_ref()
    }

    /// The keys that have another layout than what they drive.
    #[must_use]
    pub fn keys(&self) -> &[Key<'c>] {
        &self.keys
    }

    /// The numbers of the instances in which a node lies, from the innermost out.
    pub fn within(&self, node: usize) -> impl Iterator<Item = Id> {
        let mut at = self.nodes[node].instance;
        std::iter::from_fn(move || {
            let instance = self.instances[at];
            at = instance.within;
            instance.id
        })
    }

    /// The guide by which a node goes for a role, as the graph tells it: by itself, or else by the innermost instance in which it lies
    /// and that tells one. None where nothing here tells it, so that the node goes by that of the notes which it gets, or of the
    /// whole timeline.
    #[must_use]
    pub fn guide(&self, node: usize, role: &Role) -> Option<Guided> {
        let leaf = &self.nodes[node];
        let (mut node, mut instance) = (leaf.node, self.instances[leaf.instance]);
        loop {
            let constants = self.constants(node, instance);
            if let Some(guide) = constants.guide(role) {
                return Some(guide);
            }
            let id = instance.id?;
            instance = self.instances[instance.within];
            node = Self::wired(self.checked, instance).0.network.nodes.get(&id)?;
        }
    }

    /// What the parameters of a node are set to that lies in an instance.
    fn constants(&self, node: &'c Node, instance: Instance) -> Constants<'c> {
        Constants {
            node,
            outward: Self::parameters(self.checked, instance),
            set: &self.checked.contexts[instance.context].set,
        }
    }

    /// What a structural parameter of a node is, set or by default ([`Constants::of`]); none where the node has no such parameter,
    /// or its kind is not known.
    #[must_use]
    pub fn constant(&self, node: usize, slot: &Slot) -> Option<Constant> {
        let leaf = &self.nodes[node];
        let constants = self.constants(leaf.node, self.instances[leaf.instance]);
        Some(constants.of(slot, leaf.interface?.parameters.get(slot)?))
    }
}
