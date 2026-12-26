// NodeFlight - platform for embedded control systems
// Copyright (C) Max Sikström
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Documentation of the name at a position.

use nf_core::Span;
use nf_core::catalog::{ArgumentKind, Direction, Quantity};
use nf_core::format::Format;
use nf_core::model::{Orientation, Side};
use nf_core::netlist::Keyword;
use nf_kdl::Node;

use super::describe::{self, section};
use super::document::Document;
use super::project::{first_text, text_of};
use super::snapshot::Snapshot;
use super::symbol::{self, BlockType, Local, LocalKind, Symbol, block_types};

/// Text for a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hover {
    /// Range of the name.
    pub span: Span,
    /// Text in Markdown.
    pub text: String,
}

/// Describes the name at `offset`, and the argument or slot that it is the
/// value of, or the side of a port.
pub fn hover(snapshot: &Snapshot, path: &str, offset: usize) -> Option<Hover> {
    let mut texts: Vec<String> = Vec::new();
    let mut span: Option<Span> = None;
    for occurrence in symbol::at(snapshot, path, offset) {
        if let Some(text) = describe(snapshot, path, &occurrence.symbol)
            && !texts.contains(&text)
        {
            texts.push(text);
            span.get_or_insert(occurrence.span);
        }
    }
    let Some(span) = span else {
        return side(&*snapshot.document(path).ok()?, offset);
    };
    Some(Hover {
        span,
        text: texts.join("\n\n---\n\n"),
    })
}

/// Describes the property `side` at `offset`: the side of the port in the
/// diagram, which depends on the orientation of its block.
fn side(document: &Document, offset: usize) -> Option<Hover> {
    if document.format() != Some(Format::Graph) {
        return None;
    }
    let contains = |span: Option<Span>| span.filter(|s| s.start <= offset && offset <= s.end);
    let mut blocks = document.nodes().iter();
    let block = blocks.find(|node| contains(node.span()).is_some())?;
    let mut ports = block.children().iter();
    let port = ports.find(|node| contains(node.span()).is_some())?;
    let kind = port.name().value.as_str();
    if block.name().value.as_str() != "block" || !matches!(kind, "input" | "output") {
        return None;
    }
    let mut properties = port.props();
    let (key, value) = properties.find(|(key, _)| key.value.as_str() == "side")?;
    let span = contains(key.span).or_else(|| contains(value.span))?;
    let side = Side::parse(&value.value.as_text()?)?;
    let mut nodes = block.children().iter();
    let at = nodes.find(|node| node.name().value.as_str() == "at");
    let orientation = at.and_then(|at| text_of(at, "orient"));
    let orientation = orientation.map_or(Some(Orientation::default()), |word| {
        Orientation::parse(&word)
    })?;
    let mut facts = format!("of {kind} `{}`", first_text(port)?);
    let drawn = side.turned(orientation);
    if drawn != side {
        facts += &format!(", drawn on the {drawn} with orientation {orientation}");
    }
    let text = section("side", &side.to_string(), &facts, "");
    Some(Hover { span, text })
}

/// Describes a symbol as the file `path` uses it.
pub fn describe(snapshot: &Snapshot, path: &str, symbol: &Symbol) -> Option<String> {
    let catalog = snapshot.catalog_of(path);
    let known = catalog.as_ref().and_then(|catalog| catalog.known());
    match symbol {
        Symbol::Module(name) => {
            let known = known?;
            Some(describe::module(known.modules()?.get(name)?, known))
        }
        Symbol::Argument { module, name } => {
            let known = known?;
            let module = known.modules()?.get(module)?;
            let argument = module.arguments.iter().find(|a| a.name == *name)?;
            Some(describe::argument(module, argument, known))
        }
        Symbol::Output { module, name } => {
            let known = known?;
            let module = known.modules()?.get(module)?;
            let output = module.outputs.iter().find(|o| o.name == *name)?;
            Some(describe::output(module, output, known))
        }
        Symbol::PeripheralType(name) => {
            let node = snapshot.description(path, Format::Peripherals, "peripheral", name)?;
            let interface = text_of(&node, "type").unwrap_or_default();
            let facts = format!("interface {interface}");
            Some(section("peripheral type", name, &facts, &doc(&node)))
        }
        Symbol::Slot { peripheral, name } => {
            let node = snapshot.description(path, Format::Peripherals, "peripheral", peripheral)?;
            let slot = node.children().iter().find(|child| {
                child.name().value.as_str() == "arg" && first_text(child).as_ref() == Some(name)
            })?;
            let kind = text_of(slot, "kind").unwrap_or_default();
            let name = format!("{peripheral}.{name}");
            Some(section("slot", &name, &kind, &doc(slot)))
        }
        Symbol::Instance(name) => {
            let hardware = known?.hardware()?;
            let instance = hardware.instance(name)?;
            let mut facts = format!("of target `{}`", hardware.target());
            for (slot, resources) in instance.slots() {
                let resources: Vec<String> = resources.iter().map(ToString::to_string).collect();
                facts += &format!("\n- `{}`: {}", slot.name, resources.join(", "));
            }
            let peripheral = describe::peripheral(instance.peripheral_type());
            let text = section("peripheral", name, &facts, "");
            Some(format!("{text}\n\n{peripheral}"))
        }
        Symbol::Quantity(name) => {
            let unit = known?.units()?.get(name)?;
            let facts = format!("unit {}", unit.symbol);
            Some(section("quantity", name, &facts, &unit.doc))
        }
        // The name says everything.
        Symbol::Resource(_) | Symbol::Target(_) => None,
        Symbol::File(file) => {
            let document = snapshot.document(file).ok()?;
            let mut nodes = document.nodes().iter();
            let node = nodes.find(|node| node.name().value.as_str() == "doc");
            let doc = node.and_then(first_text).unwrap_or_default();
            Some(section("file", super::path::name(file), "", &doc))
        }
        Symbol::Local(local) => {
            if FileOf::of(&local.scope) == FileOf::Netlist {
                netlist_name(snapshot, path, local)
            } else {
                project_name(snapshot, path, local)
            }
        }
    }
}

#[derive(PartialEq, Eq)]
enum FileOf {
    Netlist,
    Project,
}

impl FileOf {
    fn of(path: &str) -> Self {
        match nf_core::format::FileKind::of_path(path) {
            Some(nf_core::format::FileKind::Netlist) => Self::Netlist,
            _ => Self::Project,
        }
    }
}

/// Returns the text of the `doc` node of a node.
fn doc(node: &Node) -> String {
    let mut children = node.children().iter();
    let doc = children.find(|child| child.name().value.as_str() == "doc");
    doc.and_then(first_text).unwrap_or_default()
}

/// Describes a name of a graph or a hardware file.
fn project_name(snapshot: &Snapshot, path: &str, local: &Local) -> Option<String> {
    let document = snapshot.document(&local.scope).ok()?;
    let word = match local.kind {
        LocalKind::Block => "block",
        LocalKind::Param => "param",
        LocalKind::Schedule => "schedule",
        LocalKind::Inport => "inport",
        LocalKind::Outport => "outport",
        LocalKind::Peripheral => "peripheral",
        LocalKind::Stage => return None,
    };
    let mut nodes = document.nodes().iter();
    let node = nodes.find(|node| {
        node.name().value.as_str() == word && first_text(node).as_ref() == Some(&local.name)
    })?;
    let projects = snapshot.projects_of(&local.scope);
    let project = projects.first();
    let is_top = project.is_some_and(|project| project.top.as_ref() == Some(&local.scope));
    let mut facts: Vec<String> = Vec::new();
    match local.kind {
        LocalKind::Param => {
            facts.extend(text_of(node, "type"));
            facts.extend(property_quantity(snapshot, path, node));
            for key in ["default", "min", "max"] {
                facts.extend(node.prop(key).map(|value| format!("{key} {}", value.value)));
            }
            if is_top && let Some(project) = project {
                let mut value = None;
                for file in &project.variables {
                    let Ok(document) = snapshot.document(file) else {
                        continue;
                    };
                    let nodes = document.nodes().iter();
                    let own = nodes.filter(|node| first_text(node).as_ref() == Some(&local.name));
                    let own = own.filter_map(|node| node.args().nth(1)).next_back();
                    value = own.map(|own| own.value.to_string()).or(value);
                }
                facts.extend(value.map(|value| format!("value {value}")));
            }
        }
        LocalKind::Schedule => {
            facts.extend(
                node.prop("priority")
                    .map(|p| format!("priority {}", p.value)),
            );
            if is_top && let Some(project) = project {
                let analysis = snapshot.analysis(&project.path);
                let rate = analysis.computed().and_then(|c| {
                    let mut rates = c.rates.iter();
                    rates
                        .find(|(name, _)| ***name == local.name)
                        .map(|(_, rate)| rate.clone())
                });
                facts.push(rate_text(rate));
            }
        }
        LocalKind::Inport => facts.extend(property_quantity(snapshot, path, node)),
        LocalKind::Outport => {
            facts.extend(text_of(node, "from").map(|from| format!("from `{from}`")));
        }
        LocalKind::Block => {
            for key in ["module", "graph"] {
                facts.extend(text_of(node, key).map(|name| format!("{key} `{name}`")));
            }
            if is_top && let Some(project) = project {
                let analysis = snapshot.analysis(&project.path);
                let place = analysis.computed().and_then(|computed| {
                    let mut places = computed.places.iter();
                    places
                        .find(|(name, _)| ***name == local.name)
                        .map(|(_, place)| {
                            format!("runs as number {} of `{}`", place.place, place.schedule)
                        })
                });
                facts.extend(place);
            }
        }
        LocalKind::Peripheral => {
            for (key, value) in node.props() {
                facts.push(format!("{} `{}`", key.value.as_str(), value.value));
            }
        }
        LocalKind::Stage => {}
    }
    let mut text = section(word, &local.name, &facts.join(", "), &doc(node));
    // What a block is tells more than its name.
    if local.kind == LocalKind::Block {
        let mut types = block_types(&document, project.map(|p| &**p));
        let inner = match types.remove(&local.name) {
            Some(BlockType::Module(module)) => Some(Symbol::Module(module)),
            Some(BlockType::Graph(graph)) => graph.map(Symbol::File),
            None => None,
        };
        if let Some(inner) = inner.and_then(|inner| describe(snapshot, path, &inner)) {
            text += "\n\n---\n\n";
            text += &inner;
        }
    }
    Some(text)
}

fn property_quantity(snapshot: &Snapshot, path: &str, node: &Node) -> Option<String> {
    let quantity = Quantity::parse(&text_of(node, "quantity")?)?;
    let catalog = snapshot.catalog_of(path);
    let units = catalog
        .as_ref()
        .and_then(|catalog| catalog.known()?.units());
    Some(describe::quantity(&quantity, units))
}

fn rate_text(rate: Option<String>) -> String {
    rate.map_or("rate not known".to_owned(), |rate| {
        format!("rate {rate} Hz")
    })
}

/// Describes a name of a netlist by the line that defines it.
fn netlist_name(snapshot: &Snapshot, path: &str, local: &Local) -> Option<String> {
    let load = snapshot.load_of(path);
    let keyword = match local.kind {
        LocalKind::Block => Keyword::Mod,
        LocalKind::Param => Keyword::Var,
        LocalKind::Schedule => Keyword::Sch,
        LocalKind::Peripheral => Keyword::Per,
        LocalKind::Stage | LocalKind::Inport | LocalKind::Outport => return None,
    };
    let lines = snapshot.statements(&load.files(), |_, statement| {
        let words: Vec<String> = statement.words().map(|word| word.value.clone()).collect();
        let is_line = statement.keyword() == Ok(keyword) && words.get(1) == Some(&local.name);
        is_line.then_some(words)
    });
    let line = lines.into_iter().next()?;
    let mut facts = Vec::new();
    let mut inner = None;
    match keyword {
        Keyword::Var => {
            let mut words = line.iter().skip(2);
            facts.extend(words.next().cloned());
            facts.extend(words.next().map(|value| format!("value {value}")));
            if let (Some(min), Some(max)) = (words.next(), words.next()) {
                facts.push(format!("range {min} to {max}"));
            }
        }
        Keyword::Sch => {
            facts.extend(line.get(2).map(|priority| format!("priority {priority}")));
            facts.push(rate_text(snapshot.netlist_rate(path, &local.name)));
        }
        Keyword::Per => {
            let instance = line.get(2)?;
            facts.push(format!("`{}`", line[2..].join(" ")));
            inner = describe(snapshot, path, &Symbol::Instance(instance.clone()));
        }
        _ => {
            let module = line.get(2)?;
            facts.push(format!("module `{module}`"));
            inner = describe(snapshot, path, &Symbol::Module(module.clone()));
        }
    }
    let kind = match local.kind {
        LocalKind::Block => "instance",
        LocalKind::Param => "parameter",
        LocalKind::Schedule => "schedule",
        _ => "tag",
    };
    let mut text = section(kind, &local.name, &facts.join(", "), "");
    if let Some(inner) = inner {
        text += "\n\n---\n\n";
        text += &inner;
    }
    Some(text)
}

impl Snapshot {
    /// Returns the top-level node of a name in the description files of the
    /// catalog of `path`.
    fn description(&self, path: &str, format: Format, kind: &str, name: &str) -> Option<Node> {
        let catalog = self.catalog_of(path)?;
        let nodes = catalog
            .of_format(format)
            .flat_map(|document| document.nodes());
        let mut nodes = nodes.filter(|node| node.name().value.as_str() == kind);
        nodes
            .find(|node| first_text(node).as_deref() == Some(name))
            .cloned()
    }

    /// Returns the rate in Hz of a schedule of a netlist: the only constant
    /// with the quantity `1/time` of the instance that drives it.
    fn netlist_rate(&self, path: &str, schedule: &str) -> Option<String> {
        let load = self.load_of(path);
        let catalog = self.catalog_of(path)?;
        let rates = self.statements(&load.files(), |_, statement| {
            let [_, module, words @ ..] = &statement.arguments[..] else {
                return None;
            };
            if statement.keyword() != Ok(Keyword::Mod) {
                return None;
            }
            let module = catalog.module(&module.value)?;
            let pairs = || module.arguments.iter().zip(words);
            let is_driver = pairs().any(|(argument, word)| {
                let direction = match &argument.kind {
                    ArgumentKind::Schedule { direction, .. } => Some(*direction),
                    _ => None,
                };
                direction == Some(Direction::Out) && word.value == schedule
            });
            if !is_driver {
                return None;
            }
            let frequency = Quantity::parse("1/time");
            let mut rates = pairs().filter(|(argument, _)| match &argument.kind {
                ArgumentKind::Const(constant) => constant.quantity() == frequency.as_ref(),
                _ => false,
            });
            match (rates.next(), rates.next()) {
                (Some((_, word)), None) => Some(word.value.clone()),
                _ => None,
            }
        });
        rates.into_iter().next()
    }
}
