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

use std::collections::BTreeSet;

use nf_core::Span;
use nf_core::catalog::{
    Argument, ArgumentKind, Direction, DisplayUnit, LinkType, Measure, Module, Quantity,
    RateSource, Units, ValueType,
};
use nf_core::compile;
use nf_core::format::{FileKind, Format};
use nf_core::model::{Orientation, Side};
use nf_core::netlist::{Keyword, format_float};
use nf_kdl::Node;

use super::describe::{self, section};
use super::document::Document;
use super::label::{Labels, Source, doc};
use super::project::{first_text, text_of};
use super::snapshot::Snapshot;
use super::symbol::{self, BlockType, Local, LocalKind, Symbol, Tag, block_types};
use super::uses::{Uses, Values};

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
    if let Some((word, text)) = input(snapshot, path, offset) {
        span.get_or_insert(word);
        texts.push(text);
    }
    if let Some((word, constant)) = constant(snapshot, path, offset) {
        span.get_or_insert(word);
        texts.extend(constant);
    }
    let Some(span) = span else {
        return side(&*snapshot.document(path).ok()?, offset);
    };
    Some(Hover {
        span,
        text: texts.join("\n\n---\n\n"),
    })
}

/// Longest list of values per instance.
const MAX_VALUES: usize = 20;

/// Adds the value of an item to the facts, or a list to `lists` where the
/// instances of the graph have different ones.
fn add_values(title: &str, values: Values, facts: &mut Vec<String>, lists: &mut String) {
    match values {
        Values::None => {}
        Values::Common(value) => facts.push(value),
        Values::Differing(values) => {
            *lists += &format!("\n\n{title} per instance:\n");
            for (name, value) in values.iter().take(MAX_VALUES) {
                let value = value.as_deref().unwrap_or("not known");
                *lists += &format!("\n- {name}: {value}");
            }
            if let Some(rest) = values.len().checked_sub(MAX_VALUES + 1) {
                *lists += &format!("\n- {} more", rest + 1);
            }
        }
    }
}

/// Returns the node of the file, and the one in it, that contain `offset`.
fn nodes_at(document: &Document, offset: usize) -> Option<(&Node, &Node)> {
    let contains = |node: &&Node| {
        let span = node.span();
        span.is_some_and(|s| s.start <= offset && offset <= s.end)
    };
    let outer = document.nodes().iter().find(contains)?;
    Some((outer, outer.children().iter().find(contains)?))
}

/// Describes the quantity of the input whose name or source is at `offset`.
fn input(snapshot: &Snapshot, path: &str, offset: usize) -> Option<(Span, String)> {
    let document = snapshot.document(path).ok()?;
    if document.format() != Some(Format::Graph) {
        return None;
    }
    let (block, node) = nodes_at(&document, offset)?;
    if block.name().value.as_str() != "block" || node.name().value.as_str() != "input" {
        return None;
    }
    let source = node.prop("from").or_else(|| node.prop("param"));
    let words = [node.args().next(), source].into_iter().flatten();
    let mut words = words.filter_map(|word| word.span);
    let word = words.find(|s| s.start <= offset && offset <= s.end)?;
    let (block, input) = (first_text(block)?, first_text(node)?);
    let catalog = snapshot.catalog_of(path);
    let units = catalog
        .as_ref()
        .and_then(|catalog| catalog.known()?.units());
    let uses = Uses::of(snapshot, path);
    let values = uses.values(|of| Some(describe::quantity(of.input(&block, &input)?, units)));
    let ranges = uses.values(|of| Some(values_text(of.range(&block, &input)?)));
    if values == Values::None && ranges == Values::None {
        return None;
    }
    let (mut facts, mut lists) = (Vec::new(), String::new());
    add_values("Quantity", values, &mut facts, &mut lists);
    add_values("Range", ranges, &mut facts, &mut lists);
    let name = format!("{block}.{input}");
    let text = section("input", &name, &facts.join(", "), "");
    Some((word, text + &lists))
}

/// Describes the constant whose value is at `offset`, or whose name is there in a graph,
/// when its module chooses a unit: the argument, unless its name describes it already,
/// and the value in the unit.
fn constant(snapshot: &Snapshot, path: &str, offset: usize) -> Option<(Span, Vec<String>)> {
    let document = snapshot.document(path).ok()?;
    let contains = |span: Span| span.start <= offset && offset <= span.end;
    let catalog = snapshot.catalog_of(path)?;
    let known = catalog.known()?;
    let text = |module: &Module, argument: &Argument, block: &str, value: &str| {
        let ArgumentKind::Const(constant) = &argument.kind else {
            return None;
        };
        let unit = constant.measure()?.unit()?;
        let name = format!("{block}.{}", argument.name);
        let value = section("value", &name, &describe::value(Some(unit), value), "");
        Some((describe::argument(module, argument, known), value))
    };
    if document.kind() == Some(FileKind::Netlist) {
        let mut statements = document.netlist().statements();
        return statements.find_map(|statement| {
            let [instance, module, words @ ..] = &statement.arguments[..] else {
                return None;
            };
            if statement.keyword() != Ok(Keyword::Mod) {
                return None;
            }
            let module = known.modules()?.get(&module.value)?;
            let mut pairs = module.arguments.iter().zip(words);
            let (argument, word) = pairs.find(|(_, word)| contains(word.span))?;
            // The word describes its argument already.
            let (_, value) = text(module, argument, &instance.value, &word.value)?;
            Some((word.span, vec![value]))
        });
    }
    if document.format() != Some(Format::Graph) {
        return None;
    }
    let (block, node) = nodes_at(&document, offset)?;
    if block.name().value.as_str() != "block" || node.name().value.as_str() != "arg" {
        return None;
    }
    let module = known.modules()?.get(&text_of(block, "module")?)?;
    node.props().find_map(|(key, value)| {
        let is_at_key = key.span.is_some_and(contains);
        let word = if is_at_key { key.span } else { value.span };
        let word = word.filter(|span| contains(*span))?;
        let mut arguments = module.arguments.iter();
        let argument = arguments.find(|own| own.name == key.value.as_str())?;
        let name = first_text(block)?;
        let (argument, value) = text(module, argument, &name, &value.value.to_string())?;
        let argument = (!is_at_key).then_some(argument);
        Some((word, argument.into_iter().chain([value]).collect()))
    })
}

/// Describes the property `side` at `offset`: the side of the port in the
/// diagram, which depends on the orientation of its block.
fn side(document: &Document, offset: usize) -> Option<Hover> {
    if document.format() != Some(Format::Graph) {
        return None;
    }
    let contains = |span: Option<Span>| span.filter(|s| s.start <= offset && offset <= s.end);
    let (block, port) = nodes_at(document, offset)?;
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
        Symbol::PeripheralType(described) => {
            let catalog = snapshot.catalog_of(path)?;
            let node = catalog.described_type(described)?;
            let interface = text_of(node, "type").unwrap_or_default();
            let facts = format!("interface {interface}");
            Some(section(
                "peripheral type",
                &described.name,
                &facts,
                &doc(node),
            ))
        }
        Symbol::Slot { peripheral, name } => {
            let catalog = snapshot.catalog_of(path)?;
            let node = catalog.described_type(peripheral)?;
            let slot = node.children().iter().find(|child| {
                child.name().value.as_str() == "arg" && first_text(child).as_ref() == Some(name)
            })?;
            let kind = text_of(slot, "kind").unwrap_or_default();
            let name = format!("{}.{name}", peripheral.name);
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
        Symbol::Tag(tag) => tag_name(snapshot, tag),
    }
}

#[derive(PartialEq, Eq)]
enum FileOf {
    Netlist,
    Project,
}

impl FileOf {
    fn of(path: &str) -> Self {
        match FileKind::of_path(path) {
            Some(FileKind::Netlist) => Self::Netlist,
            _ => Self::Project,
        }
    }
}

/// Describes a tag as its label, whose source it stands for.
fn tag_name(snapshot: &Snapshot, tag: &Tag) -> Option<String> {
    let document = snapshot.document(&tag.scope).ok()?;
    let labels = Labels::of(&document);
    let name = format!("{}.{}", tag.label, tag.name);
    let label = labels.of_reference(&name)?;
    let mut facts = vec![format!("of label `{}`", tag.label)];
    let mut lists = String::new();
    add_source(
        snapshot,
        &document,
        label.source.as_deref(),
        &mut facts,
        &mut lists,
    );
    Some(section("tag", &name, &facts.join(", "), &label.doc) + &lists)
}

/// Adds the source of a label with its type and its quantity.
fn add_source(
    snapshot: &Snapshot,
    document: &Document,
    reference: Option<&str>,
    facts: &mut Vec<String>,
    lists: &mut String,
) {
    let Some(reference) = reference else {
        facts.push("without source".to_owned());
        return;
    };
    facts.push(format!("from `{reference}`"));
    let source = Source::of(snapshot, document, reference);
    let link_type = source.link_type();
    facts.extend(link_type.map(|link_type| link_type.to_string()));
    if matches!(
        link_type,
        Some(LinkType::Arming | LinkType::Heartbeat | LinkType::Value(ValueType::Bool))
    ) {
        return;
    }
    let catalog = snapshot.catalog_of(document.path());
    let units = catalog
        .as_ref()
        .and_then(|catalog| catalog.known()?.units());
    let uses = Uses::of(snapshot, document.path());
    let mut values = uses.values(|of| Some(describe::quantity(source.quantity(of)?, units)));
    if values == Values::None
        && let Some(quantity) = source.declared()
    {
        values = Values::Common(describe::quantity(quantity, units));
    }
    add_values("Quantity", values, facts, lists);
}

/// Describes a name of a graph or a hardware file.
fn project_name(snapshot: &Snapshot, path: &str, local: &Local) -> Option<String> {
    let document = snapshot.document(&local.scope).ok()?;
    let word = match local.kind {
        LocalKind::Block => "block",
        LocalKind::Label => "label",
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
    let scopes = snapshot.scopes_of(&local.scope);
    let project = scopes.first().and_then(|scope| scope.project());
    let uses = Uses::of(snapshot, &local.scope);
    let catalog = snapshot.catalog_of(path);
    let units = catalog
        .as_ref()
        .and_then(|catalog| catalog.known()?.units());
    let mut lists = String::new();
    let is_top = project.is_some_and(|project| project.top.as_ref() == Some(&local.scope));
    let mut facts: Vec<String> = Vec::new();
    match local.kind {
        LocalKind::Param => {
            facts.extend(text_of(node, "type"));
            let unit = unit_of(node);
            facts.extend(property_quantity(node, units));
            for key in ["default", "min", "max"] {
                let value = node.prop(key);
                let value = value.map(|own| describe::value(unit, &own.value.to_string()));
                facts.extend(value.map(|value| format!("{key} {value}")));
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
                let value = value.map(|value| describe::value(unit, &value));
                facts.extend(value.map(|value| format!("value {value}")));
            }
            let values = uses.values(|of| {
                let (param, value) = of.param(&local.name)?;
                // A param of an instance has a name of its own in each.
                let is_own = of.owns(param, &local.name);
                let bound = (!is_own).then(|| format!(" of `{param}`"));
                let value = describe::value(unit, value);
                Some(format!("value {value}{}", bound.unwrap_or_default()))
            });
            add_values("Value", values, &mut facts, &mut lists);
        }
        LocalKind::Schedule => {
            facts.extend(
                node.prop("priority")
                    .map(|p| format!("priority {}", p.value)),
            );
            let rates = uses.values(|of| {
                let rate = rate_text(of.rate(&local.name));
                Some(match of.schedule(&local.name) {
                    Some(schedule) => format!("`{schedule}`, {rate}"),
                    None => rate,
                })
            });
            if is_top && rates == Values::None {
                facts.push(rate_text(None));
            }
            add_values("Rate", rates, &mut facts, &mut lists);
        }
        LocalKind::Inport => {
            facts.extend(property_quantity(node, units));
            let values = uses.values(|of| {
                let quantity = describe::quantity(of.inport(&local.name)?, units);
                Some(format!("reads {quantity}"))
            });
            add_values("Quantity", values, &mut facts, &mut lists);
            let ranges = uses.values(|of| Some(values_text(of.inport_range(&local.name)?)));
            add_values("Range", ranges, &mut facts, &mut lists);
        }
        LocalKind::Outport => {
            facts.extend(text_of(node, "from").map(|from| format!("from `{from}`")));
        }
        LocalKind::Label => {
            let from = text_of(node, "from");
            add_source(snapshot, &document, from.as_deref(), &mut facts, &mut lists);
        }
        LocalKind::Block => {
            for key in ["module", "graph"] {
                facts.extend(text_of(node, key).map(|name| format!("{key} `{name}`")));
            }
            let places = uses.values(|of| {
                let place = of.place(&local.name)?;
                Some(format!(
                    "runs as number {} of `{}`",
                    place.place, place.schedule
                ))
            });
            add_values("Execution order", places, &mut facts, &mut lists);
        }
        LocalKind::Peripheral => {
            for (key, value) in node.props() {
                facts.push(format!("{} `{}`", key.value.as_str(), value.value));
            }
        }
        LocalKind::Stage => {}
    }
    let mut text = section(word, &local.name, &facts.join(", "), &doc(node)) + &lists;
    // What a block is tells more than its name.
    if local.kind == LocalKind::Block {
        let mut types = block_types(&document, scopes.first());
        let inner = match types.remove(&local.name) {
            Some(BlockType::Module(module)) => Some(Symbol::Module(module)),
            Some(BlockType::Graph { path, .. }) => path.map(Symbol::File),
            None => None,
        };
        if let Some(inner) = inner.and_then(|inner| describe(snapshot, path, &inner)) {
            text += "\n\n---\n\n";
            text += &inner;
        }
    }
    Some(text)
}

/// Describes the range that the compiler calculates.
fn values_text(range: compile::Span) -> String {
    format!("values {range}")
}

/// Returns the quantity that a node declares, with its unit.
fn property_quantity(node: &Node, units: Option<&Units>) -> Option<String> {
    let quantity = Quantity::parse(&text_of(node, "quantity")?)?;
    let measure = Measure::new(quantity, unit_of(node))?;
    Some(describe::measure(&measure, units))
}

/// Returns the unit that the declaration of a param chooses; `None` for one that it
/// cannot have.
pub fn unit_of(node: &Node) -> Option<DisplayUnit> {
    let unit = DisplayUnit::parse(&text_of(node, "unit")?)?;
    let quantity = Quantity::parse(&text_of(node, "quantity")?)?;
    let is_float = text_of(node, "type").as_deref() == Some(ValueType::Float.as_str());
    (is_float && DisplayUnit::fits(&quantity)).then_some(unit)
}

fn rate_text(rate: Option<&str>) -> String {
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
        LocalKind::Stage | LocalKind::Label | LocalKind::Inport | LocalKind::Outport => {
            return None;
        }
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
            facts.push(rate_text(
                snapshot.netlist_rate(path, &local.name).as_deref(),
            ));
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

/// Rate of a schedule of a netlist as its source tells it.
enum NetlistRate {
    /// In Hz, as it is written.
    Fixed(String),
    Divided {
        by: u32,
        from: String,
    },
}

impl Snapshot {
    /// Returns the rate in Hz of a schedule of a netlist, from the instance that
    /// drives it, or from the source of the schedule that it follows.
    fn netlist_rate(&self, path: &str, schedule: &str) -> Option<String> {
        let mut schedule = schedule.to_owned();
        let mut factor = 1.0;
        let mut seen = BTreeSet::new();
        while seen.insert(schedule.clone()) {
            match self.netlist_source(path, &schedule)? {
                NetlistRate::Fixed(rate) if seen.len() == 1 => return Some(rate),
                NetlistRate::Fixed(rate) => {
                    let rate: f64 = rate.parse().ok()?;
                    #[expect(clippy::cast_possible_truncation)]
                    return format_float((rate / factor) as f32);
                }
                NetlistRate::Divided { by, from } => {
                    factor *= f64::from(by);
                    schedule = from;
                }
            }
        }
        None
    }

    /// Returns what the instance that drives a schedule of a netlist tells about its rate.
    fn netlist_source(&self, path: &str, schedule: &str) -> Option<NetlistRate> {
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
            let mut pairs = module.arguments.iter().zip(words);
            let (driver, _) = pairs.find(|(argument, word)| {
                argument.kind.direction() == Some(Direction::Out) && word.value == schedule
            })?;
            match module.rate_source(driver)? {
                RateSource::Module(rate) => Some(NetlistRate::Fixed(rate.to_string())),
                RateSource::Argument(index) => {
                    Some(NetlistRate::Fixed(words.get(index)?.value.clone()))
                }
                RateSource::Divided(divider) => {
                    let by = words.get(divider.factor)?.value.parse().ok()?;
                    let from = words.get(divider.source)?.value.clone();
                    (by > 0).then_some(NetlistRate::Divided { by, from })
                }
            }
        });
        rates.into_iter().next()
    }
}
