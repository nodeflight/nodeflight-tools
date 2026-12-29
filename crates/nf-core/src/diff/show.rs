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

//! Text of the changes, one line each: `<item>: <change>`.

use std::fmt::{Display, Formatter, Result};

use nf_kdl::{Shown, Text, Value};

use super::graph::{bindings, default, quantity, range};
use super::{
    BlockChange, Constant, ContentEdit, Edit, GraphChange, GraphEntryChange, HardwareChange,
    InportChange, LabelChange, LayoutChange, LibraryChange, LibraryEntryChange, LineChange,
    ManifestChange, OutportChange, Pair, ParamChange, PeripheralChange, Placed, ProjectChange,
    Range, ScheduleChange, StageChange, VariableChange,
};
use crate::compile::WireTarget;
use crate::model::{
    Block, BlockKind, Inport, LibraryEntry, Name, Outport, Param, Peripheral, Point, ScheduleRole,
    Size, Source, Stage, Tool, WireReference,
};
use crate::netlist::Statement;
use crate::schema::field::Keyword;

/// Value as a file spells it.
struct Quoted<'a>(&'a str);

impl Display for Quoted<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        let text = Value::Text(Text::quoted(self.0)).to_string();
        Shown(&text).fmt(f)
    }
}

impl Display for Constant<'_> {
    /// Writes a name bare and every other text quoted.
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Text(text) if Name::new(text).is_some() => f.write_str(text),
            Self::Text(text) => Quoted(text).fmt(f),
            Self::Number(number) => number.fmt(f),
            Self::Bool(value) => Value::Bool(*value).fmt(f),
        }
    }
}

impl<T: Display> Display for Edit<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Added(new) => write!(f, "added {new}"),
            Self::Removed(old) => write!(f, "removed {old}"),
            Self::Changed { old, new } => write!(f, "{old} -> {new}"),
        }
    }
}

impl<T: Display> Display for Pair<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "{} -> {}", self.old, self.new)
    }
}

impl Display for ContentEdit {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        f.write_str(match self {
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Changed => "changed",
        })
    }
}

impl Display for Range {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "{} to {}", self.min, self.max)
    }
}

/// Items joined by a comma and a space.
struct List<I>(I);

impl<I: IntoIterator<Item: Display> + Clone> Display for List<I> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        for (index, item) in self.0.clone().into_iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            item.fmt(f)?;
        }
        Ok(())
    }
}

/// Writes an addition or a removal with a description that may be empty.
fn write_edit(f: &mut Formatter<'_>, edit: ContentEdit, description: &str) -> Result {
    match description {
        "" => edit.fmt(f),
        _ => write!(f, "{edit} {description}"),
    }
}

impl Display for GraphChange<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Doc(edit) => write!(f, "doc: {edit}"),
            Self::Schedule { name, change } => {
                write!(f, "schedule {name}")?;
                match change {
                    ScheduleChange::Role(edit) => write_role(f, edit),
                    ScheduleChange::Doc(edit) => write!(f, " doc: {edit}"),
                }
            }
            Self::Param { name, change } => {
                write!(f, "param {name}")?;
                match change {
                    ParamChange::Added(param) => write!(f, ": added {}", declaration(param)),
                    ParamChange::Removed(param) => write!(f, ": removed {}", declaration(param)),
                    ParamChange::Type(change) => write!(f, " type: {change}"),
                    ParamChange::Quantity(edit) => write!(f, " quantity: {edit}"),
                    ParamChange::Unit(edit) => write!(f, " unit: {edit}"),
                    ParamChange::Default(change) => write!(f, " default: {change}"),
                    ParamChange::Range(edit) => write!(f, " range: {edit}"),
                    ParamChange::Doc(edit) => write!(f, " doc: {edit}"),
                }
            }
            Self::Inport { name, change } => {
                write!(f, "inport {name}")?;
                let quantity = |port: &Inport| {
                    let quantity = port.quantity.as_ref();
                    quantity.map_or_else(String::new, |text| format!("quantity {}", text.value))
                };
                match change {
                    InportChange::Added(port) => {
                        f.write_str(": ")?;
                        write_edit(f, ContentEdit::Added, &quantity(port))
                    }
                    InportChange::Removed(port) => {
                        f.write_str(": ")?;
                        write_edit(f, ContentEdit::Removed, &quantity(port))
                    }
                    InportChange::Quantity(edit) => write!(f, " quantity: {edit}"),
                    InportChange::Doc(edit) => write!(f, " doc: {edit}"),
                }
            }
            Self::Outport { name, change } => {
                write!(f, "outport {name}")?;
                let source = |port: &Outport| {
                    let from = port.from.as_ref();
                    from.map_or_else(String::new, |from| from.value.to_string())
                };
                match change {
                    OutportChange::Added(port) => {
                        f.write_str(": ")?;
                        write_edit(f, ContentEdit::Added, &source(port))
                    }
                    OutportChange::Removed(port) => {
                        f.write_str(": ")?;
                        write_edit(f, ContentEdit::Removed, &source(port))
                    }
                    OutportChange::Source(edit @ Edit::Changed { .. }) => write!(f, ": {edit}"),
                    // Without `from`, the line would be that of the outport itself.
                    OutportChange::Source(edit) => write!(f, " from: {edit}"),
                    OutportChange::Doc(edit) => write!(f, " doc: {edit}"),
                }
            }
            Self::LabelDoc { name, edit } => write!(f, "label {name} doc: {edit}"),
            Self::Block { name, change } => match change {
                BlockChange::Added(block) => write!(f, "block {name}: added {}", instance(block)),
                BlockChange::Removed(block) => {
                    write!(f, "block {name}: removed {}", instance(block))
                }
                BlockChange::Renamed { from } => write!(f, "block {from}: renamed to {name}"),
                BlockChange::Kind(change) => {
                    write!(f, "block {name}")?;
                    write_kind(f, change)
                }
                BlockChange::Argument { name: key, edit } => {
                    write!(f, "block {name} arg {key}: {edit}")
                }
                BlockChange::Binding { name: param, edit } => {
                    let edit = edit.map(|param| format!("@{param}"));
                    write!(f, "block {name} param {param}: {edit}")
                }
                BlockChange::Input { name: input, edit } => write!(f, "{name}.{input}: {edit}"),
                BlockChange::Doc(edit) => write!(f, "block {name} doc: {edit}"),
            },
        }
    }
}

fn write_role(f: &mut Formatter<'_>, edit: &Edit<ScheduleRole>) -> Result {
    let priority = |role: &ScheduleRole| match role {
        ScheduleRole::Definition { priority } => Some(priority.value),
        ScheduleRole::Port => None,
    };
    let described = |role| priority(role).map_or(String::new(), |p| format!("priority {p}"));
    match edit {
        Edit::Added(role) => {
            f.write_str(": ")?;
            write_edit(f, ContentEdit::Added, &described(role))
        }
        Edit::Removed(role) => {
            f.write_str(": ")?;
            write_edit(f, ContentEdit::Removed, &described(role))
        }
        Edit::Changed { old, new } => match Edit::join(priority(old), priority(new)) {
            Some(edit) => write!(f, " priority: {edit}"),
            // Two ports do not differ.
            None => Ok(()),
        },
    }
}

fn declaration(param: &Param) -> String {
    let kind = &param.kind;
    let mut text = kind.to_string();
    if let Some(quantity) = quantity(kind) {
        text.push_str(&format!(", quantity {quantity}"));
    }
    if let Some(unit) = kind.unit() {
        text.push_str(&format!(", unit {unit}"));
    }
    text.push_str(&format!(", default {}", default(kind)));
    if let Some(range) = range(kind) {
        text.push_str(&format!(", range {range}"));
    }
    text
}

impl Display for Source {
    /// Writes a param as `@<name>`, as in a netlist, and an open input as `no source`,
    /// which is no name.
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Wire { from, .. } => from.value.fmt(f),
            Self::Param(param) => write!(f, "@{}", param.value),
            Self::Open => f.write_str("no source"),
        }
    }
}

/// Describes a block: `<module>(<argument>=<value>, <input>=<source>)`.
fn instance(block: &Block) -> String {
    let arguments = block.arguments.iter();
    let arguments = arguments.map(|argument| {
        let value = Constant::from(&argument.value.value);
        format!("{}={value}", argument.name)
    });
    let bindings = bindings(block).iter();
    let bindings = bindings.map(|b| format!("param {}=@{}", b.name.value, b.from.value));
    let inputs = block.inputs.iter();
    let inputs = inputs.map(|input| format!("{}={}", input.name.value, input.source));
    // Sorted, since the order in the file has no meaning.
    let sorted = |items: &mut dyn Iterator<Item = String>| {
        let mut items: Vec<_> = items.collect();
        items.sort();
        items
    };
    let mut items = sorted(&mut { arguments });
    items.extend(sorted(&mut { bindings }));
    items.extend(sorted(&mut { inputs }));
    let kind = kind(&block.kind);
    if items.is_empty() {
        kind
    } else {
        format!("{kind}({})", items.join(", "))
    }
}

fn kind(kind: &BlockKind) -> String {
    match kind {
        BlockKind::Module(module) => module.value.to_string(),
        BlockKind::Graph { reference, .. } => format!("graph {}", reference.value),
    }
}

fn write_kind(f: &mut Formatter<'_>, change: &Pair<&BlockKind>) -> Result {
    match (change.old, change.new) {
        (BlockKind::Module(old), BlockKind::Module(new)) => {
            write!(f, " module: {} -> {}", old.value, new.value)
        }
        (BlockKind::Graph { reference: old, .. }, BlockKind::Graph { reference: new, .. }) => {
            write!(f, " graph: {} -> {}", old.value, new.value)
        }
        (old, new) => write!(f, ": {} -> {}", kind(old), kind(new)),
    }
}

impl Display for Point {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "{} {}", self.x, self.y)
    }
}

impl Display for Size {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "{} {}", self.width(), self.height())
    }
}

impl Display for Placed<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Inport(name) => write!(f, "inport {name}"),
            Self::Outport(name) => write!(f, "outport {name}"),
            Self::Label(name) => write!(f, "label {name}"),
            Self::Tag { label, tag } => write!(f, "label {label} tag {tag}"),
            Self::Block(name) => write!(f, "block {name}"),
        }
    }
}

impl Display for LayoutChange<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Position { item, change } => write!(f, "{item} at: {change}"),
            Self::Size { block, edit } => write!(f, "block {block} size: {edit}"),
            Self::Shown { block, edit } => {
                let edit = edit.clone().map(|names| List(names).to_string());
                write!(f, "block {block} show: {edit}")
            }
            Self::Orientation { item, change } => write!(f, "{item} orient: {change}"),
            Self::InputSide {
                block,
                input,
                change,
            } => write!(f, "{block}.{input} side: {change}"),
            Self::OutputSide {
                block,
                output,
                change,
            } => write!(f, "block {block} output {output} side: {change}"),
            Self::Bends {
                block,
                input,
                change,
            } => write_bends(f, format_args!("{block}.{input}"), change),
            Self::Label { name, change } => write_label(f, name, change),
            Self::Reference { target, change } => {
                match target {
                    WireTarget::Input { .. } => write!(f, "{target}")?,
                    WireTarget::Outport(name) => write!(f, "outport {name}")?,
                }
                write!(f, " from: {change}")
            }
            Self::Note { text, edit } => write!(f, "note {}: {edit}", Quoted(text)),
        }
    }
}

/// Writes the bends of the wire to an item.
fn write_bends(f: &mut Formatter<'_>, item: impl Display, change: &Pair<&[Point]>) -> Result {
    let points = |points: &[Point]| (!points.is_empty()).then(|| List(points.iter()).to_string());
    match Edit::join(points(change.old), points(change.new)) {
        Some(edit) => write!(f, "{item} via: {edit}"),
        // Two wires without bends do not differ.
        None => Ok(()),
    }
}

fn write_label(f: &mut Formatter<'_>, name: &str, change: &LabelChange<'_>) -> Result {
    let source =
        |source: &Option<&WireReference>| source.map_or_else(String::new, ToString::to_string);
    match change {
        LabelChange::Added(from) => {
            write!(f, "label {name}: ")?;
            write_edit(f, ContentEdit::Added, &source(from))
        }
        LabelChange::Removed(from) => {
            write!(f, "label {name}: ")?;
            write_edit(f, ContentEdit::Removed, &source(from))
        }
        LabelChange::Renamed { from } => write!(f, "label {from}: renamed to {name}"),
        LabelChange::Source(edit) => write!(f, "label {name} from: {edit}"),
        LabelChange::Bends(change) => write_bends(f, format_args!("label {name}"), change),
        LabelChange::TagAdded(tag) => write!(f, "label {name} tag {tag}: added"),
        LabelChange::TagRemoved(tag) => write!(f, "label {name} tag {tag}: removed"),
    }
}

impl Display for LineChange<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        let line = |statement: &Statement| {
            let words = statement.words().map(|word| match word.value.as_str() {
                text if text.is_empty() || text.contains([' ', '\n']) => format!("\"{text}\""),
                text => text.to_owned(),
            });
            words.collect::<Vec<_>>().join(" ")
        };
        match self {
            Self::Added(statement) => write!(f, "line: added {}", Shown(&line(statement))),
            Self::Removed(statement) => write!(f, "line: removed {}", Shown(&line(statement))),
        }
    }
}

impl Display for VariableChange<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        write!(f, "value {}: {}", self.name, self.edit)
    }
}

impl Display for HardwareChange<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        let (tag, change) = match self {
            Self::Doc(edit) => return write!(f, "doc: {edit}"),
            Self::Peripheral { tag, change } => (tag, change),
        };
        write!(f, "peripheral {tag}")?;
        match change {
            PeripheralChange::Added(peripheral) => write!(f, ": added {}", resources(peripheral)),
            PeripheralChange::Removed(peripheral) => {
                write!(f, ": removed {}", resources(peripheral))
            }
            PeripheralChange::Instance(change) => write!(f, " instance: {change}"),
            PeripheralChange::Slot { slot, edit } => write!(f, " slot {slot}: {edit}"),
        }
    }
}

/// Describes a peripheral: `<instance>(<slot>=<resource>)`.
fn resources(peripheral: &Peripheral) -> String {
    let slots = peripheral.assigned();
    let slots = slots.map(|slot| format!("{}={}", slot.slot, slot.resource.value));
    let mut slots: Vec<_> = slots.collect();
    slots.sort();
    let instance = &peripheral.instance.value;
    if slots.is_empty() {
        instance.to_string()
    } else {
        format!("{instance}({})", slots.join(", "))
    }
}

impl<P: Display> Display for GraphEntryChange<'_, P> {
    /// Writes the end of the line, from the name of the graph on.
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Added(path) => write!(f, ": added {path}"),
            Self::Removed(path) => write!(f, ": removed {path}"),
            Self::Path(change) => write!(f, " path: {change}"),
        }
    }
}

impl Display for LibraryChange<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Name(edit) => write!(f, "name: {edit}"),
            Self::Version(edit) => write!(f, "version: {edit}"),
            Self::Doc(edit) => write!(f, "doc: {edit}"),
            Self::Requirement { library, edit } => write!(f, "library {library} version: {edit}"),
            Self::Graph { name, change } => write!(f, "graph {name}{change}"),
        }
    }
}

impl Display for ProjectChange<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Name(edit) => write!(f, "name: {edit}"),
            Self::Doc(edit) => write!(f, "doc: {edit}"),
            Self::Catalog(edit) => write!(f, "catalog path: {edit}"),
            Self::Top(edit) => write!(f, "top path: {edit}"),
            Self::Hardware(edit) => write!(f, "hardware path: {edit}"),
            Self::Variables(edit) => {
                let edit = edit.clone().map(|paths| List(paths).to_string());
                write!(f, "variables paths: {edit}")
            }
            Self::Library { name, change } => {
                let entry = |entry: &LibraryEntry| {
                    format!("{}, version {}", entry.path.value, entry.version.value)
                };
                write!(f, "library {name}")?;
                match change {
                    LibraryEntryChange::Added(new) => write!(f, ": added {}", entry(new)),
                    LibraryEntryChange::Removed(old) => write!(f, ": removed {}", entry(old)),
                    LibraryEntryChange::Path(change) => write!(f, " path: {change}"),
                    LibraryEntryChange::Version(change) => write!(f, " required: {change}"),
                }
            }
            Self::Graph { name, change } => write!(f, "graph {name}{change}"),
            Self::Output(edit) => write!(f, "output dir: {edit}"),
            Self::StageOrder(edit) => {
                let edit = edit.clone().map(|names| List(names).to_string());
                write!(f, "stages: {edit}")
            }
            Self::Stage { name, change } => {
                let blocks = |stage: &Stage| {
                    let blocks = stage.include.iter().flat_map(|include| &include.blocks);
                    let mut blocks: Vec<_> = blocks.map(|block| block.value.as_str()).collect();
                    blocks.sort_unstable();
                    blocks.join(", ")
                };
                write!(f, "stage {name}")?;
                match change {
                    StageChange::Added(new) => {
                        f.write_str(": ")?;
                        write_edit(f, ContentEdit::Added, &blocks(new))
                    }
                    StageChange::Removed(old) => {
                        f.write_str(": ")?;
                        write_edit(f, ContentEdit::Removed, &blocks(old))
                    }
                    StageChange::BlockAdded(block) => write!(f, " block {block}: added"),
                    StageChange::BlockRemoved(block) => write!(f, " block {block}: removed"),
                }
            }
            Self::AiDefault(change) => {
                let (old, new) = (change.old.word(), change.new.word());
                write!(f, "ai default: {old} -> {new}")
            }
            Self::AiLevel { path, edit } => {
                write!(f, "ai level {path}: {}", edit.map(Keyword::word))
            }
            Self::AiLock { path, edit } => write!(f, "ai lock {path}: {edit}"),
        }
    }
}

impl Display for ManifestChange<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result {
        match self {
            Self::Project(edit) => write!(f, "project: {edit}"),
            Self::Tool(edit) => {
                let edit = edit.map(|tool: &Tool| format!("{} {}", tool.name, tool.version));
                write!(f, "tool: {edit}")
            }
            Self::Deployment(edit) => write!(f, "catalog deployment: {edit}"),
            Self::Commit(edit) => write!(f, "catalog firmware-commit: {edit}"),
            Self::BuildId(edit) => write!(f, "catalog build-id: {edit}"),
            Self::ConfigDigest(edit) => write!(f, "config-digest: {edit}"),
            Self::ParamDigest(edit) => write!(f, "param-digest: {edit}"),
            Self::File { path, edit } => write!(f, "file {path}: {edit}"),
            Self::Source { path, edit } => write!(f, "source {path}: {edit}"),
        }
    }
}
