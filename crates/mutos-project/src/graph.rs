// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The file of the graph (docs/DESIGN.md §11.3): the uppermost network, and then the definitions of subgraphs, in the order
//! of their numbers.

use std::fmt::{self, Write as _};
use std::num::NonZeroUsize;
use std::sync::Arc;

use mutos_graph::{
    By, Constant, Definition, Domain, Entrance, Graph, Id, Kind, Name, Network, Node, Output, Parameter, Role, Setting,
    Sink, Slot, Source, Table,
};

use crate::kept::{Keeper, Kept, Read, Unknown, attributes, once};
use crate::reader::{Filling, Parts, Reader, Told, Whole, told, told_by};
use crate::scales::named;
use crate::values::{
    Below, Channels, Fixed, Kind as OfSpace, first_line, layout, name, other_lines, slot, space, value,
};
use crate::words::{Fault, Gathered, Numbering, Page, Stop, Words, Wrong, id, text, whole};

/// What the file of the graph holds.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct GraphFile {
    /// The graph.
    pub graph: Graph,
    /// What the user calls nodes, rows and definitions.
    pub names: Table<Id, String>,
    /// What this version does not know.
    pub kept: Kept,
}

/// A thing whose lines are being read: its number, its line, and what has come of it.
struct Open<Parts> {
    id: Id,
    line: usize,
    parts: Parts,
}

struct NodeParts {
    kind: Kind,
    rows: Vec<Id>,
    settings: Gathered<Slot, Setting>,
    goes_by: Gathered<Role, By>,
}

#[derive(Default)]
struct NetworkParts {
    nodes: Gathered<Id, Node>,
    edges: Gathered<Sink, Source>,
}

#[derive(Default)]
struct DefinitionParts {
    inputs: Gathered<Name, Entrance>,
    outputs: Gathered<Name, Output>,
    parameters: Gathered<Name, Parameter>,
}

/// To what something belongs that has lines of its own, or that this version cannot read: a setting of the node, or a parameter
/// or a port of the definition.
enum Target {
    Setting(Slot),
    Parameter(Name, Domain),
    Input(Name),
    Output(Name),
}

/// The place at which the file is being read.
#[derive(Default)]
struct Place {
    numbers: Numbering,
    keeper: Keeper,
    filling: Option<Filling<Target>>,
    names: Gathered<Id, String>,
    /// The node, the network and the definition whose lines come now. The uppermost network is that of none.
    node: Option<Open<NodeParts>>,
    network: NetworkParts,
    definition: Option<Open<DefinitionParts>>,
    uppermost: Network,
    /// Whether none of these is open, as the line of a definition could not be read.
    is_between: bool,
    definitions: Gathered<Id, Definition>,
}

type At<'a> = (usize, Words<'a>);

/// The number and the port of `#5.out`.
fn port(word: &str) -> Result<(Id, Slot), Fault> {
    let (node, port) = word.split_once('.').ok_or(Fault::Word)?;
    Ok((id(node)?, slot(port)?))
}

/// The port into which an edge leads, in the network of a definition or in the uppermost one. An output port of the definition
/// has the number of that.
pub(crate) fn sink(word: &str, own: Option<Id>) -> Result<Sink, Fault> {
    let (id, slot) = port(word)?;
    if Some(id) == own {
        Ok(Sink::Output(plain(slot)?))
    } else {
        Ok(Sink::Node(id, slot))
    }
}

/// The name of a port that has no row.
fn plain(slot: Slot) -> Result<Name, Fault> {
    if slot.row.is_some() {
        Err(Fault::Word)
    } else {
        Ok(slot.name)
    }
}

/// What a parameter can be set to: `log/Hz`, `layouts`, `numbers/2`.
fn domain(word: &str) -> Result<Domain, Fault> {
    Ok(match word {
        "layouts" => Domain::Layouts,
        "spaces" => Domain::Spaces,
        "numbers" => Domain::Numbers(None),
        "curves" => Domain::Curves,
        "media" => Domain::Media,
        "things" => Domain::Things,
        "texts" => Domain::Texts,
        _ => match word.strip_prefix("numbers/") {
            Some(columns) => Domain::Numbers(Some(NonZeroUsize::new(whole(columns)?).ok_or(Fault::Number)?)),
            None => Domain::Values(space(word)?),
        },
    })
}

struct Among<'a>(&'a Domain);

impl fmt::Display for Among<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            Domain::Values(space) => return OfSpace(space).fmt(f),
            Domain::Numbers(Some(columns)) => return write!(f, "numbers/{columns}"),
            Domain::Numbers(None) => "numbers",
            Domain::Layouts => "layouts",
            Domain::Spaces => "spaces",
            Domain::Curves => "curves",
            Domain::Media => "media",
            Domain::Things => "things",
            Domain::Texts => "texts",
            Domain::Unknown(text) => first_line(text),
        })
    }
}

/// What an input port of a definition takes, by the words behind its name, and what is not known of it.
fn entrance(mut words: Words<'_>) -> Result<(Entrance, Unknown), Fault> {
    let output = output(&mut words)?;
    let mut default = None;
    let unknown = attributes(words, |attribute, word| match attribute {
        "default" => once(&mut default, word),
        _ => Ok(false),
    })?;
    let entrance = match (output, default) {
        (Output::Audio(layout), None) => Entrance::Audio(layout),
        (Output::Notes, None) => Entrance::Notes,
        (Output::Control(space), Some(default)) => {
            let default = value(default)?;
            Entrance::Control { space, default }
        }
        (Output::Control(_), None) => return Err(Fault::Missing),
        _ => return Err(Fault::Surplus),
    };
    Ok((entrance, unknown))
}

/// The same of what an output port gives.
fn exit(mut words: Words<'_>) -> Result<(Output, Unknown), Fault> {
    let output = output(&mut words)?;
    Ok((output, attributes(words, |_, _| Ok(false))?))
}

fn output(words: &mut Words<'_>) -> Result<Output, Fault> {
    Ok(match words.next()? {
        "audio" => Output::Audio(words.try_next()?.map(layout).transpose()?),
        "notes" => Output::Notes,
        sort => Output::Control(space(sort)?),
    })
}

/// The same of what a parameter can be set to, and of what it is set to where nothing sets it.
fn a_domain(mut words: Words<'_>) -> Result<(Domain, Told, Unknown), Fault> {
    let domain = words.read(domain)?;
    let mut default = None;
    let unknown = attributes(words, |attribute, word| match attribute {
        "default" => once(&mut default, word),
        _ => Ok(false),
    })?;
    Ok((domain, told(default.ok_or(Fault::Missing)?)?, unknown))
}

impl Place {
    fn around(&self) -> Option<Id> {
        self.definition.as_ref().map(|open| open.id)
    }

    fn end_node(&mut self) -> Result<(), Stop> {
        let Some(Open { id, line, mut parts }) = self.node.take() else {
            return Ok(());
        };
        let node = Node {
            kind: parts.kind,
            rows: parts.rows,
            settings: parts.settings.take()?,
            goes_by: parts.goes_by.take()?,
        };
        Ok(self.network.nodes.push(id, line, node)?)
    }

    /// Ends the definition, or the uppermost network, whose lines have come.
    fn end_network(&mut self) -> Result<(), Stop> {
        if std::mem::replace(&mut self.is_between, true) {
            return Ok(());
        }
        self.end_node()?;
        let network = Network {
            nodes: self.network.nodes.take()?,
            edges: self.network.edges.take()?,
        };
        let Some(Open { id, line, mut parts }) = self.definition.take() else {
            self.uppermost = network;
            return Ok(());
        };
        let definition = Definition {
            inputs: parts.inputs.take()?,
            outputs: parts.outputs.take()?,
            parameters: parts.parameters.take()?,
            network,
        };
        Ok(self.definitions.push(id, line, definition)?)
    }

    /// The attributes of a thing of a kind with a number: its name, and what is not known.
    fn thing(
        &mut self,
        level: usize,
        at: At<'_>,
        (kind, id): (&'static str, Id),
        words: Words<'_>,
    ) -> Result<(), Stop> {
        let mut called = None;
        let unknown = attributes(words, |name, value| match name {
            "name" => once(&mut called, text(value)?),
            _ => Ok(false),
        })?;
        self.keeper.thing(level, at, (kind, id), unknown)?;
        // A thing whose name has nothing in it has none.
        if let Some(called) = called.filter(|name| !name.is_empty()) {
            self.names.push(id, at.0, called)?;
        }
        Ok(())
    }

    fn a_node(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.end_node()?;
        let id = words.read(id)?;
        let kind = match words.next()? {
            "lane" => Kind::Lane,
            "subgraph" => Kind::Subgraph(words.read(crate::words::id)?),
            built_in => Kind::BuiltIn(name(built_in)?),
        };
        self.thing(self.around().map_or(0, |_| 1), at, ("node", id), words)?;
        let (rows, settings, goes_by) = (Vec::new(), Gathered::default(), Gathered::default());
        let parts = NodeParts {
            kind,
            rows,
            settings,
            goes_by,
        };
        self.node = Some(Open { id, line: at.0, parts });
        Ok(())
    }

    fn row(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        if self.node.is_none() {
            return Err(Fault::Place.into());
        }
        let id = self.numbers.read(&mut words)?;
        self.thing(self.around().map_or(1, |_| 2), at, ("row", id), words)?;
        let rows = &mut self.node.as_mut().ok_or(Fault::Place)?.parts.rows;
        rows.try_reserve(1)?;
        rows.push(id);
        Ok(())
    }

    fn a_definition(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.end_network()?;
        let id = words.read(id)?;
        self.thing(0, at, ("definition", id), words)?;
        let parts = DefinitionParts::default();
        self.definition = Some(Open { id, line: at.0, parts });
        self.is_between = false;
        Ok(())
    }

    fn set(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        if self.node.is_none() {
            return Err(Fault::Place.into());
        }
        let slot = words.read(slot)?;
        let (first, constant) = told_by(&mut words)?;
        let unknown = attributes(words, |_, _| Ok(false))?;
        let setting = match (first.strip_prefix('@').map(name), constant) {
            (Some(Ok(outward)), _) => Setting::Outward(outward),
            (Some(Err(Fault::Memory)), _) => return Err(Fault::Memory.into()),
            (_, Told::Whole(constant)) => Setting::Constant(constant),
            (_, Told::Below(parts)) => return self.begin(at, Target::Setting(slot), (first, parts), unknown),
        };
        self.setting(at, slot, setting, unknown)
    }

    /// The guide by which a node goes for a role.
    fn by(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        let level = self.around().map_or(1, |_| 2);
        let node = self.node.as_mut().ok_or(Fault::Place)?;
        let role = Role::of(words.read(name)?);
        let by = match words.next()? {
            "none" => By::None,
            word => match word.strip_prefix('@') {
                Some(outward) => By::Outward(name(outward)?),
                None => By::Guide(id(word)?),
            },
        };
        let unknown = attributes(words, |_, _| Ok(false))?;
        let told = format_args!("by {}", role.name());
        self.keeper.told(level, at, (Some(node.id), told), unknown)?;
        Ok(node.parts.goes_by.push(role, at.0, by)?)
    }

    fn begin(&mut self, at: At<'_>, target: Target, begun: (&str, Parts), unknown: Unknown) -> Result<(), Stop> {
        self.filling = Some(Filling::new(target, at, begun, unknown)?);
        Ok(())
    }

    /// Something of the definition that this version cannot read behind its name: all of that, as it stands.
    fn unread(&mut self, at: At<'_>, target: Target, rest: &str, why: Fault) -> Result<(), Stop> {
        if why.is_of_words() {
            self.begin(at, target, (rest, Parts::Unknown(why)), Unknown::default())
        } else {
            Err(why.into())
        }
    }

    fn setting(&mut self, at: At<'_>, slot: Slot, setting: Setting, unknown: Unknown) -> Result<(), Stop> {
        let level = self.around().map_or(1, |_| 2);
        let node = self.node.as_mut().ok_or(Fault::Place)?;
        let told = format_args!("set {slot:?}");
        self.keeper.told(level, at, (Some(node.id), told), unknown)?;
        Ok(node.parts.settings.push(slot, at.0, setting)?)
    }

    fn edge(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.end_node()?;
        let own = self.around();
        let (source, sink) = (words.read(port)?, words.read(|word| sink(word, own))?);
        let unknown = attributes(words, |_, _| Ok(false))?;
        let source = match source {
            (id, slot) if Some(id) == own => Source::Input(plain(slot)?),
            (id, slot) => Source::Node(id, slot),
        };
        let told = format_args!("edge {sink:?}");
        self.keeper.told(own.map_or(0, |_| 1), at, (own, told), unknown)?;
        Ok(self.network.edges.push(sink, at.0, source)?)
    }

    /// A port of the definition.
    fn port(&mut self, kind: &str, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.end_node()?;
        if self.definition.is_none() {
            return Err(Fault::Place.into());
        }
        let name = words.read(name)?;
        let rest = words.rest();
        if kind == "input" {
            match entrance(words) {
                Ok((entrance, unknown)) => self.input(at, name, entrance, unknown),
                Err(why) => self.unread(at, Target::Input(name), rest, why),
            }
        } else {
            match exit(words) {
                Ok((output, unknown)) => self.output(at, name, output, unknown),
                Err(why) => self.unread(at, Target::Output(name), rest, why),
            }
        }
    }

    fn input(&mut self, at: At<'_>, name: Name, input: Entrance, unknown: Unknown) -> Result<(), Stop> {
        let definition = self.definition.as_mut().ok_or(Fault::Place)?;
        let told = format_args!("input {name}");
        self.keeper.told(1, at, (Some(definition.id), told), unknown)?;
        Ok(definition.parts.inputs.push(name, at.0, input)?)
    }

    fn output(&mut self, at: At<'_>, name: Name, output: Output, unknown: Unknown) -> Result<(), Stop> {
        let definition = self.definition.as_mut().ok_or(Fault::Place)?;
        let told = format_args!("output {name}");
        self.keeper.told(1, at, (Some(definition.id), told), unknown)?;
        Ok(definition.parts.outputs.push(name, at.0, output)?)
    }

    fn a_parameter(&mut self, at: At<'_>, mut words: Words<'_>) -> Result<(), Stop> {
        self.end_node()?;
        if self.definition.is_none() {
            return Err(Fault::Place.into());
        }
        let name = words.read(name)?;
        let rest = words.rest();
        match a_domain(words) {
            Ok((domain, Told::Whole(default), unknown)) => {
                self.parameter(at, name, Parameter { domain, default }, unknown)
            }
            Ok((domain, Told::Below(parts), unknown)) => {
                self.begin(at, Target::Parameter(name, domain), (rest, parts), unknown)
            }
            Err(why) => self.unread(at, Target::Parameter(name, Domain::Texts), rest, why),
        }
    }

    fn parameter(&mut self, at: At<'_>, name: Name, parameter: Parameter, unknown: Unknown) -> Result<(), Stop> {
        let definition = self.definition.as_mut().ok_or(Fault::Place)?;
        let told = format_args!("parameter {name}");
        self.keeper.told(1, at, (Some(definition.id), told), unknown)?;
        Ok(definition.parts.parameters.push(name, at.0, parameter)?)
    }
}

impl Reader for Place {
    type Target = Target;

    const KINDS: &[&str] = &[
        "node",
        "row",
        "by",
        "set",
        "edge",
        "definition",
        "input",
        "output",
        "parameter",
        "numbers",
        "point",
    ];

    fn keeper(&mut self) -> &mut Keeper {
        &mut self.keeper
    }

    fn filling(&mut self) -> &mut Option<Filling<Target>> {
        &mut self.filling
    }

    fn level(&self, kind: &str) -> Option<usize> {
        let around = usize::from(self.definition.is_some());
        match kind {
            "definition" => Some(0),
            _ if self.is_between => None,
            "node" | "edge" => Some(around),
            "row" | "by" | "set" => self.node.is_some().then_some(around + 1),
            "input" | "output" | "parameter" => self.definition.is_some().then_some(1),
            _ => None,
        }
    }

    fn known(&mut self, line: usize, kind: &str, words: Words<'_>) -> Result<(), Stop> {
        let at = (line, words);
        match kind {
            "definition" => self.a_definition(at, words),
            _ if self.is_between => Err(Fault::Place.into()),
            "node" => self.a_node(at, words),
            "row" => self.row(at, words),
            "by" => self.by(at, words),
            "set" => self.set(at, words),
            "edge" => self.edge(at, words),
            "input" | "output" => self.port(kind, at, words),
            "parameter" => self.a_parameter(at, words),
            _ => Err(Fault::Place.into()),
        }
    }

    fn filled(&mut self, at: At<'_>, target: Target, whole: Whole, unknown: Unknown) -> Result<(), Stop> {
        match (target, whole) {
            (Target::Setting(slot), Whole::Constant(constant)) => {
                self.setting(at, slot, Setting::Constant(constant), unknown)
            }
            (Target::Setting(slot), Whole::Unknown(text)) => {
                let constant = Constant::Unknown(Arc::new(text));
                self.setting(at, slot, Setting::Constant(constant), unknown)
            }
            (Target::Parameter(name, domain), Whole::Constant(default)) => {
                self.parameter(at, name, Parameter { domain, default }, unknown)
            }
            // All that stands behind its name is told by it, the attributes too.
            (Target::Parameter(name, _), Whole::Unknown(text)) => {
                let (domain, default) = (Domain::Unknown(Arc::new(text)), Constant::Unknown(Arc::default()));
                self.parameter(at, name, Parameter { domain, default }, Unknown::default())
            }
            (Target::Input(name), Whole::Unknown(text)) => {
                self.input(at, name, Entrance::Unknown(Arc::new(text)), Unknown::default())
            }
            (Target::Output(name), Whole::Unknown(text)) => {
                self.output(at, name, Output::Unknown(Arc::new(text)), Unknown::default())
            }
            _ => Ok(()),
        }
    }
}

impl GraphFile {
    /// Reads the file.
    ///
    /// # Errors
    ///
    /// Where a line stands in nothing, a number or a port comes twice, or the file is not whole. That the graph is right, this
    /// does not tell: [`Graph::check`] does.
    pub fn read(text: &str) -> Result<Read<Self>, Wrong> {
        Self::read_with(text, &mut Numbering::default())
    }

    /// Reads the file as someone may have written it by hand: rows without a number get one. A node and a definition need
    /// theirs, as others name them by it.
    ///
    /// # Errors
    ///
    /// Likewise.
    pub fn read_with(text: &str, numbers: &mut Numbering) -> Result<Read<Self>, Wrong> {
        let mut place = Place {
            numbers: *numbers,
            ..Place::default()
        };
        place.read_all(text, "graph")?;
        let given = place.numbers;
        let mut end = || {
            place.end_network()?;
            let graph = Graph {
                network: std::mem::take(&mut place.uppermost),
                definitions: place.definitions.take()?,
            };
            if graph.network == Network::default() && graph.definitions != Table::EMPTY {
                place.keeper.lead()?;
            }
            let (names, keeper) = (place.names.take()?, std::mem::take(&mut place.keeper));
            Ok(keeper.finish(|kept| Self { graph, names, kept })?)
        };
        let read = end().map_err(|stop: Stop| stop.at(text.lines().count()))?;
        *numbers = given;
        Ok(read)
    }

    /// Writes the file: of the same contents always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn write(&self) -> Result<String, fmt::Error> {
        let (names, kept) = (&self.names, &self.kept);
        Writer { names, kept }.file(&self.graph)
    }
}

/// How the things of a graph are written: with their names, and what this version does not know of them.
pub(crate) struct Writer<'a> {
    pub(crate) names: &'a Table<Id, String>,
    pub(crate) kept: &'a Kept,
}

impl Writer<'_> {
    pub(crate) fn file(&self, graph: &Graph) -> Result<String, fmt::Error> {
        let mut page = Page::new("graph")?;
        self.kept.head(&mut page)?;
        self.network(&mut page, None, &graph.network)?;
        self.kept.within(&mut page, 0, None, "")?;
        for (id, definition) in graph.definitions.entries() {
            page.part()?;
            self.definition(&mut page, *id, definition)?;
        }
        Ok(page.finish())
    }

    /// The end of the line of a thing of a kind with a number.
    fn thing(&self, page: &mut Page, kind: &str, id: Id) -> fmt::Result {
        named(page, self.names.get(&id).map_or("", String::as_str))?;
        self.kept.end(page, Some(id), kind)
    }

    pub(crate) fn definition(&self, page: &mut Page, id: Id, definition: &Definition) -> fmt::Result {
        self.kept.before(page, 0, id)?;
        write!(page, "definition #{id}")?;
        self.thing(page, "definition", id)?;
        for (name, input) in definition.inputs.entries() {
            self.input(page, id, name, input)?;
        }
        for (name, output) in definition.outputs.entries() {
            self.output(page, id, name, output)?;
        }
        for (name, parameter) in definition.parameters.entries() {
            self.parameter(page, id, name, parameter)?;
        }
        self.network(page, Some(id), &definition.network)?;
        self.kept.within(page, 1, Some(id), "definition")
    }

    /// An input port of a definition.
    pub(crate) fn input(&self, page: &mut Page, own: Id, name: &Name, input: &Entrance) -> fmt::Result {
        let told = format_args!("input {name}");
        write!(page, "  input {name}")?;
        match input {
            Entrance::Audio(None) => page.write_str(" audio"),
            Entrance::Audio(Some(layout)) => write!(page, " audio {}", Channels(layout)),
            Entrance::Notes => page.write_str(" notes"),
            Entrance::Control { space, default } => {
                let default = Constant::Value(default.clone());
                write!(page, " {} default={}", OfSpace(space), Fixed(&default))
            }
            Entrance::Unknown(text) => return self.unread(page, own, told, text),
        }?;
        self.kept.whole(page, 1, Some(own), told)
    }

    /// The end of the line of something in a definition that this version cannot read behind its name, and all below it.
    fn unread(&self, page: &mut Page, own: Id, told: fmt::Arguments<'_>, text: &str) -> fmt::Result {
        let first = first_line(text);
        write!(page, "{}{first}", if first.is_empty() { "" } else { " " })?;
        self.kept.end(page, Some(own), told)?;
        other_lines(page, 1, text)
    }

    pub(crate) fn output(&self, page: &mut Page, own: Id, name: &Name, output: &Output) -> fmt::Result {
        let told = format_args!("output {name}");
        write!(page, "  output {name}")?;
        match output {
            Output::Audio(None) => page.write_str(" audio"),
            Output::Audio(Some(layout)) => write!(page, " audio {}", Channels(layout)),
            Output::Notes => page.write_str(" notes"),
            Output::Control(space) => write!(page, " {}", OfSpace(space)),
            Output::Unknown(text) => return self.unread(page, own, told, text),
        }?;
        self.kept.whole(page, 1, Some(own), told)
    }

    pub(crate) fn parameter(&self, page: &mut Page, own: Id, name: &Name, parameter: &Parameter) -> fmt::Result {
        let Parameter { domain, default } = parameter;
        let (within, told) = (Some(own), format_args!("parameter {name}"));
        if let Domain::Unknown(text) = domain {
            write!(page, "  parameter {name}")?;
            return self.unread(page, own, told, text);
        }
        write!(page, "  parameter {name} {} default={}", Among(domain), Fixed(default))?;
        self.kept.end(page, within, told)?;
        Below(default, self.kept, within, told).write(page, 2)?;
        self.kept.within(page, 2, within, told)
    }

    /// The nodes and edges of a network, a step further in where it is that of a definition.
    fn network(&self, page: &mut Page, own: Option<Id>, network: &Network) -> fmt::Result {
        for (id, node) in network.nodes.entries() {
            self.node(page, usize::from(own.is_some()), *id, node)?;
        }
        for (sink, source) in network.edges.entries() {
            self.edge(page, own, sink, source)?;
        }
        Ok(())
    }

    /// A node, with all that stands in its lines.
    pub(crate) fn node(&self, page: &mut Page, depth: usize, id: Id, node: &Node) -> fmt::Result {
        self.kept.before(page, depth, id)?;
        write!(page, "{:1$}node #{id} ", "", 2 * depth)?;
        match &node.kind {
            Kind::BuiltIn(name) => write!(page, "{name}"),
            Kind::Lane => page.write_str("lane"),
            Kind::Subgraph(definition) => write!(page, "subgraph #{definition}"),
        }?;
        self.thing(page, "node", id)?;
        for row in &node.rows {
            self.row(page, depth + 1, *row)?;
        }
        for (role, by) in node.goes_by.entries() {
            self.by(page, depth + 1, id, role, by)?;
        }
        for (slot, setting) in node.settings.entries() {
            self.setting(page, depth + 1, id, slot, setting)?;
        }
        self.kept.within(page, depth + 1, Some(id), "node")
    }

    pub(crate) fn row(&self, page: &mut Page, depth: usize, id: Id) -> fmt::Result {
        self.kept.before(page, depth, id)?;
        write!(page, "{:1$}row #{id}", "", 2 * depth)?;
        self.thing(page, "row", id)?;
        self.kept.within(page, depth + 1, Some(id), "row")
    }

    /// The guide by which a node goes for a role.
    pub(crate) fn by(&self, page: &mut Page, depth: usize, node: Id, role: &Role, by: &By) -> fmt::Result {
        write!(page, "{:1$}by {2} ", "", 2 * depth, role.name())?;
        match by {
            By::Guide(guide) => write!(page, "#{guide}"),
            By::None => page.write_str("none"),
            By::Outward(name) => write!(page, "@{name}"),
        }?;
        self.kept
            .whole(page, depth, Some(node), format_args!("by {}", role.name()))
    }

    pub(crate) fn setting(
        &self,
        page: &mut Page,
        depth: usize,
        node: Id,
        slot: &Slot,
        setting: &Setting,
    ) -> fmt::Result {
        let (within, told) = (Some(node), format_args!("set {slot:?}"));
        write!(page, "{:1$}set {slot:?} ", "", 2 * depth)?;
        match setting {
            Setting::Constant(constant) => write!(page, "{}", Fixed(constant)),
            Setting::Outward(name) => write!(page, "@{name}"),
        }?;
        self.kept.end(page, within, told)?;
        if let Setting::Constant(constant) = setting {
            Below(constant, self.kept, within, told).write(page, depth + 1)?;
        }
        self.kept.within(page, depth + 1, within, told)
    }

    /// An edge of the network of a definition, or of the uppermost one.
    pub(crate) fn edge(&self, page: &mut Page, own: Option<Id>, sink: &Sink, source: &Source) -> fmt::Result {
        let depth = usize::from(own.is_some());
        write!(
            page,
            "{:1$}edge {2} {3}",
            "",
            2 * depth,
            Begins(own, source),
            Ends(own, sink)
        )?;
        self.kept.whole(page, depth, own, format_args!("edge {sink:?}"))
    }
}

/// Where an edge begins, in the network of a definition or in the uppermost one. An input port of the definition gives what
/// comes there.
struct Begins<'a>(Option<Id>, &'a Source);

impl fmt::Display for Begins<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.1, self.0) {
            (Source::Node(id, slot), _) => write!(f, "#{id}.{slot:?}"),
            (Source::Input(name), Some(own)) => write!(f, "#{own}.{name}"),
            (Source::Input(_), None) => Ok(()),
        }
    }
}

/// Where it ends. An output port of the definition takes what goes out.
pub(crate) struct Ends<'a>(pub(crate) Option<Id>, pub(crate) &'a Sink);

impl fmt::Display for Ends<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.1, self.0) {
            (Sink::Node(id, slot), _) => write!(f, "#{id}.{slot:?}"),
            (Sink::Output(name), Some(own)) => write!(f, "#{own}.{name}"),
            (Sink::Output(_), None) => Ok(()),
        }
    }
}
