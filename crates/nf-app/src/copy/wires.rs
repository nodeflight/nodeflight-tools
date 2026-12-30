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

//! Wires from cut blocks, labels and tags to the items that stay, on their way through a
//! cut and a paste.
//!
//! The text of a cut names the wires and the revision of the graph before the cut. The
//! names prove nothing: a block of the same name can be another one by now. A wire
//! comes back only when the undo history leads from the present state to the cut and
//! shows the same input without a source in every state between. The same applies to a
//! label and to an outport.

use std::collections::BTreeSet;
use std::fmt;

use nf_core::Shown;
use nf_core::catalog::{ArgumentKind, LinkType, VectorSize};
use nf_core::model::{
    Block, BlockKind, Graph, GraphReference, Inport, Label, Name, Named, Outport, Point, Project,
    QuantityText, Source, WireReference,
};
use nf_kdl::{Node, Value};

use super::Selection;
use super::restore::{CutOrigin, History, Past, PastedCut, parse_graph, source_file};
use crate::command::json::wire_reference;
use crate::command::{ChangedLabel, Command, LabelWire, Setting, WireChange};
use crate::revision::Revision;
use crate::snapshot::Snapshot;

/// Name of the node of a wire.
const NODE: &str = "wire";

/// Cut that a text comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Cut {
    /// Graph file before the cut.
    revision: Revision,
    /// Wires that the cut has removed from blocks, labels and outports outside the copy.
    wires: Vec<Wire>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wire {
    from: Port,
    to: End,
}

/// End of a wire at an item that stays.
#[derive(Debug, Clone, PartialEq, Eq)]
enum End {
    Input { port: Port, signature: Signature },
    Label(Name),
    Outport(Name),
}

/// Output or input of a block, or tag of a label.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Port {
    block: Name,
    port: Name,
}

/// Declaration of an input. The history has the graph files and not the catalog, so
/// this tells a changed module.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Signature {
    /// `None` for an instance of a graph, whose inports declare none.
    kind: Option<LinkType>,
    quantity: Option<String>,
}

/// Wire of a cut that a paste does not restore.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftWire {
    /// Output as `<block>.<output>` or tag as `<label>.<tag>`, with the names in the copy.
    pub from: String,
    /// Input as `<block>.<input>`, or name of a label or an outport.
    pub to: String,
    pub reason: LeftReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftReason {
    /// The paste goes to another graph than the one of the cut.
    OtherGraph,
    /// The input has a wire or a param.
    InUse,
    /// The label has a source.
    LabelInUse,
    /// The signal has another label.
    SignalNamed,
    /// The outport has a source.
    OutportInUse,
    /// The graph has no such block, or the block no such input.
    UnknownInput,
    UnknownLabel,
    UnknownOutport,
    /// The new block has no such output, or the graph no such label for the tag.
    UnknownOutput,
    /// The block or the input can be another one than at the cut, or the input had a
    /// source since.
    Changed,
    /// The label can be another one than at the cut, or had a source since.
    LabelChanged,
    /// The outport can be another one than at the cut, or had a source since.
    OutportChanged,
    /// The undo history does not have the cut.
    UnknownCut,
}

impl fmt::Display for LeftReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OtherGraph => "other graph",
            Self::InUse => "input in use",
            Self::LabelInUse => "label in use",
            Self::SignalNamed => "signal has label",
            Self::OutportInUse => "outport in use",
            Self::UnknownInput => "unknown input",
            Self::UnknownLabel => "unknown label",
            Self::UnknownOutport => "unknown outport",
            Self::UnknownOutput => "unknown output",
            Self::Changed => "input changed since cut",
            Self::LabelChanged => "label changed since cut",
            Self::OutportChanged => "outport changed since cut",
            Self::UnknownCut => "cut not in history",
        })
    }
}

impl fmt::Display for LeftWire {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} to {} ({})", self.from, self.to, self.reason)
    }
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.block, self.port)
    }
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Input { port, .. } => port.fmt(f),
            Self::Label(name) | Self::Outport(name) => name.fmt(f),
        }
    }
}

impl Port {
    fn reference(&self) -> WireReference {
        WireReference::Output {
            block: self.block.clone(),
            output: self.port.clone(),
        }
    }
}

impl Wire {
    pub(super) fn left(&self, reason: LeftReason) -> LeftWire {
        LeftWire {
            from: self.from.to_string(),
            to: self.to.to_string(),
            reason,
        }
    }

    fn is_to_label(&self) -> bool {
        matches!(self.to, End::Label(_))
    }

    /// Reads a node. `has` tells which sources the text has. The error is a headline.
    fn read(
        node: &Node,
        content: &Graph,
        has: impl Fn(&WireReference) -> bool,
    ) -> Result<Self, String> {
        let known = ["from", "to", "outport", "type", "size", "quantity"];
        let mut keys = node.props().map(|(key, _)| key.value.to_string());
        if let Some(key) = keys.find(|key| !known.contains(&key.as_str())) {
            return Err(format!("Unknown property {} of wire", Shown(&key)));
        }
        if node.args().next().is_some() || !node.children().is_empty() {
            return Err(format!("Unexpected content of node {NODE}"));
        }
        let text = |key: &str| match node.prop(key).map(|value| value.value.as_text()) {
            Some(Some(text)) => Ok(Some(text.into_owned())),
            Some(None) => Err(format!("Expected text for property {key}")),
            None => Ok(None),
        };
        let end = |key: &str| {
            let text = text(key)?.ok_or_else(|| format!("Missing property {key} of wire"))?;
            let invalid = || format!("Invalid port {} of wire", Shown(&text));
            wire_reference(&text).ok_or_else(invalid)
        };
        let from = end("from")?;
        let WireReference::Output { block, output } = &from else {
            return Err(format!("Invalid port {from} of wire"));
        };
        if !has(&from) {
            return Err(format!("Unknown block {block} of wire"));
        }
        let is_tag = content.blocks.get(block).is_none() || content.label_of(&from).is_some();
        let from = Port {
            block: block.clone(),
            port: output.clone(),
        };
        if let Some(outport) = text("outport")? {
            let mut keys = ["to", "type", "size", "quantity"].into_iter();
            if let Some(key) = keys.find(|key| node.prop(key).is_some()) {
                return Err(format!("Unexpected property {key} of wire to outport"));
            }
            let invalid = || format!("Invalid outport {} of wire", Shown(&outport));
            let to = End::Outport(Name::new(&outport).ok_or_else(invalid)?);
            return Ok(Self { from, to });
        }
        let to = match end("to")? {
            WireReference::Output { block, output } => Port {
                block,
                port: output,
            },
            WireReference::Inport(label) => {
                if content.labels.get(&label).is_some() {
                    return Err(format!("Unexpected copied label {label} of wire"));
                }
                if is_tag {
                    return Err(format!("Unexpected wire of tag {from} to label"));
                }
                let mut keys = ["type", "quantity"].into_iter();
                if let Some(key) = keys.find(|key| node.prop(key).is_some()) {
                    return Err(format!("Unexpected property {key} of wire to label"));
                }
                let to = End::Label(label);
                return Ok(Self { from, to });
            }
        };
        if content.blocks.get(&to.block).is_some() {
            return Err(format!("Unexpected copied block {} of wire", to.block));
        }
        let kind = text("type")?.map(|text| {
            LinkType::parse(&text).ok_or_else(|| format!("Unknown type {}", Shown(&text)))
        });
        let kind = match (kind.transpose()?, node.prop("size")) {
            (kind, None) => kind,
            (kind, Some(size)) => Some(vector(kind, &size.value)?),
        };
        let quantity = text("quantity")?.map(|text| match QuantityText::new(&text) {
            Some(_) => Ok(text),
            None => Err(format!("Invalid quantity {}", Shown(&text))),
        });
        let signature = Signature {
            kind,
            quantity: quantity.transpose()?,
        };
        let to = End::Input {
            port: to,
            signature,
        };
        Ok(Self { from, to })
    }
}

/// Returns the type of a vector whose values have the type `kind`. The error is a
/// headline.
fn vector(kind: Option<LinkType>, size: &Value) -> Result<LinkType, String> {
    let number = match size {
        Value::Integer(number) => number.to_i64(),
        _ => None,
    };
    let number = number.and_then(|number| u8::try_from(number).ok());
    let known = number.and_then(VectorSize::new);
    let known = known.ok_or_else(|| format!("Invalid size {size} of wire"))?;
    let vector = kind.and_then(|kind| kind.with_size(known));
    vector.ok_or_else(|| "Unexpected size of wire without type float".to_owned())
}

impl Cut {
    /// Finds the wires from the items to other ones.
    pub(super) fn of(project: &Snapshot, path: &str, items: &Selection<'_>) -> Option<Self> {
        let (_, graph) = project.graph(path)?;
        let blocks = &items.blocks;
        let is_cut = |from: &WireReference| match from {
            WireReference::Inport(_) => false,
            WireReference::Output { block, output } => match graph.label_of(from) {
                Some(_) => items.tags.contains(&(block.as_str(), output.as_str())),
                None => blocks.contains(block.as_str()),
            },
        };
        let port = |from: &WireReference| match from {
            WireReference::Output { block, output } if is_cut(from) => Some(Port {
                block: block.clone(),
                port: output.clone(),
            }),
            _ => None,
        };
        let readers = graph.blocks.iter();
        let readers = readers.filter(|reader| !blocks.contains(reader.name.value.as_str()));
        let wires = readers.flat_map(|reader| {
            reader.inputs.iter().filter_map(|input| {
                let Source::Wire { from, .. } = &input.source else {
                    return None;
                };
                let input = &input.name.value;
                let signature = project.signature(path, reader, input);
                let to = End::Input {
                    port: Port {
                        block: reader.name.value.clone(),
                        port: input.clone(),
                    },
                    signature: signature.unwrap_or(Signature {
                        kind: None,
                        quantity: None,
                    }),
                };
                port(&from.value).map(|from| Wire { from, to })
            })
        });
        let staying = graph.labels.iter();
        let staying = staying.filter(|label| !items.labels.contains(label.name()));
        let labels = staying.filter_map(|label| {
            let from = &label.source.as_ref()?.from.value;
            let to = End::Label(label.name.value.clone());
            // A tag feeds no label.
            let from = port(from).filter(|_| graph.label_of(from).is_none())?;
            Some(Wire { from, to })
        });
        let outports = graph.outports.iter().filter_map(|outport| {
            let from = port(&outport.from.as_ref()?.value)?;
            let to = End::Outport(outport.name.value.clone());
            Some(Wire { from, to })
        });
        let wires: Vec<Wire> = wires.chain(labels).chain(outports).collect();
        let revision = project.revision(path)?;
        Some(Self { revision, wires })
    }

    /// Returns the revision for the first node of the text.
    pub(super) fn revision(&self) -> Revision {
        self.revision
    }

    /// Writes the nodes, each on a line of its own.
    pub(super) fn to_text(&self) -> String {
        let lines = self.wires.iter().map(|wire| {
            let (from, to) = (&wire.from, &wire.to);
            let signature = match to {
                End::Input { signature, .. } => signature,
                End::Label(name) => return format!("    {NODE} from=\"{from}\" to=\"{name}\"\n"),
                End::Outport(name) => {
                    return format!("    {NODE} from=\"{from}\" outport=\"{name}\"\n");
                }
            };
            let Signature { kind, quantity } = signature;
            let kind = kind.map(|kind| {
                let size = kind.size().map(|size| format!(" size={size}"));
                format!(" type={}{}", kind.as_str(), size.unwrap_or_default())
            });
            let kind = kind.unwrap_or_default();
            let quantity = quantity.as_ref();
            let quantity = quantity.map(|text| format!(" quantity=\"{text}\""));
            let quantity = quantity.unwrap_or_default();
            format!("    {NODE} from=\"{from}\" to=\"{to}\"{kind}{quantity}\n")
        });
        lines.collect()
    }

    /// Reads the wires among the nodes and returns the other nodes. The error is a
    /// headline.
    pub(super) fn read(
        revision: Option<Revision>,
        nodes: &[Node],
        content: &Graph,
        has: impl Fn(&WireReference) -> bool,
    ) -> Result<(Option<Self>, Vec<Node>), String> {
        let is_wire = |node: &&Node| node.name().value.to_string() == NODE;
        let (nodes, others): (Vec<&Node>, Vec<&Node>) = nodes.iter().partition(is_wire);
        let others = others.into_iter().cloned().collect();
        let wires = nodes
            .into_iter()
            .map(|node| Wire::read(node, content, &has));
        let wires = wires.collect::<Result<Vec<Wire>, String>>()?;
        let mut ends = BTreeSet::new();
        // A label and an outport can have one name.
        let mut is_new = |to: &End| ends.insert((matches!(to, End::Outport(_)), to.to_string()));
        if let Some(wire) = wires.iter().find(|wire| !is_new(&wire.to)) {
            return Err(format!("Duplicate wire to {}", wire.to));
        }
        match revision {
            Some(revision) => Ok((Some(Self { revision, wires }), others)),
            None if wires.is_empty() => Ok((None, others)),
            None => Err("Missing property cut".to_owned()),
        }
    }

    /// Returns what the paste of the items can restore.
    pub(super) fn pasted(&self, pasting: &super::Pasting<'_>) -> PastedCut {
        if !pasting.is_same {
            let left = self.wires.iter();
            return PastedCut {
                origin: None,
                left: left.map(|wire| wire.left(LeftReason::OtherGraph)).collect(),
            };
        }
        let labels = pasting.copy.labels.iter();
        let sources = labels.filter_map(|label| label.source.as_ref());
        let sources = sources.filter_map(|source| pasting.label_source(&source.from.value));
        let mut named: BTreeSet<WireReference> = sources.map(|(from, _)| from).collect();
        let (mut wires, mut left) = (Vec::new(), Vec::new());
        for wire in &self.wires {
            match pasting.source(&wire.from.reference()) {
                // The text of a graph with an error can have two labels for one signal.
                Some((from, true)) if wire.is_to_label() && named.contains(&from) => {
                    left.push(wire.left(LeftReason::SignalNamed));
                }
                Some((from, true)) => {
                    if wire.is_to_label() {
                        named.insert(from.clone());
                    }
                    wires.push((wire.clone(), from));
                }
                _ => left.push(wire.left(LeftReason::UnknownOutput)),
            }
        }
        let blocks = pasting.blocks.iter();
        let blocks = blocks.filter_map(|(old, new)| Some((Name::new(old)?, new.clone())));
        let labels = pasting.labels.keys().filter_map(|name| Name::new(name));
        PastedCut {
            origin: Some(CutOrigin {
                path: pasting.path.to_owned(),
                revision: self.revision,
                is_in_place: pasting.offset == Point { x: 0, y: 0 },
                blocks: blocks.collect(),
                labels: labels.collect(),
                tags: pasting.tags.keys().cloned().collect(),
                wires,
            }),
            left,
        }
    }
}

impl Snapshot {
    /// Returns the declaration of an input; `None` when the block has no such input.
    fn signature(&self, path: &str, block: &Block, input: &str) -> Option<Signature> {
        match &block.kind {
            BlockKind::Module(module) => {
                let argument = self.module(&module.value)?.input(input)?;
                let ArgumentKind::Link { signal, .. } = &argument.kind else {
                    return None;
                };
                Some(Signature {
                    kind: Some(signal.link_type()),
                    quantity: signal.quantity().map(ToString::to_string),
                })
            }
            BlockKind::Graph { reference, .. } => {
                let inport = self
                    .referenced(path, &reference.value)?
                    .inports
                    .get(input)?;
                let quantity = inport.quantity.as_ref();
                Some(Signature {
                    kind: None,
                    quantity: quantity.map(|text| text.value.to_string()),
                })
            }
        }
    }
}

/// Returns whether an input has no source, with or without a node in the file.
fn is_open(block: &Block, input: &Name) -> bool {
    let input = block.inputs.get(input);
    input.is_none_or(|input| matches!(input.source, Source::Open))
}

/// Returns the entry that a reference of a graph of the project leads to.
fn entry(project: &Project, reference: &GraphReference) -> Option<String> {
    match reference {
        GraphReference::Own(name) => {
            let entry = project.graphs.get(name)?;
            Some(entry.path.value.to_string())
        }
        GraphReference::Library { library, .. } => {
            let entry = project.libraries.get(library)?;
            Some(entry.path.value.to_string())
        }
    }
}

impl History<'_> {
    /// Returns the item `name` as it was before the cut, when it is the present one, had
    /// the wire then, and had no source since.
    fn before_cut<'h, T: PartialEq>(
        &'h self,
        name: &Name,
        present: &'h T,
        find: impl Fn(&'h Graph) -> Option<&'h T>,
        is_open: impl Fn(&T) -> bool,
        has_wire: impl Fn(&T) -> bool,
    ) -> Option<&'h T> {
        let mut later = present;
        for (index, past) in self.steps.iter().enumerate() {
            let is_cut = index + 1 == self.steps.len();
            if let Some(graph) = &past.graph {
                let before = find(graph)?;
                let is_same = past.keeps(name, || before == later);
                if !is_same || !is_open(later) || is_cut && !has_wire(before) {
                    return None;
                }
                later = before;
            }
        }
        Some(later)
    }

    /// Returns the block of the input `to` as it was before the cut, when the input is the
    /// one of the present block `reader` and had no source since the wire from `from`.
    fn origin<'h>(&'h self, from: &Port, to: &Port, reader: &'h Block) -> Option<&'h Block> {
        let (block, input) = (&to.block, &to.port);
        let has_wire = |block: &Block| {
            let source = block.inputs.get(input).map(|input| &input.source);
            matches!(source, Some(Source::Wire { from: own, .. })
                if own.value == from.reference())
        };
        let origin = self.before_cut(
            block,
            reader,
            |graph| graph.blocks.get(block),
            |block| is_open(block, input),
            has_wire,
        )?;
        let is_kept = match &reader.kind {
            BlockKind::Module(_) => true,
            BlockKind::Graph { reference, .. } => self.keeps_inport(&reference.value, block, input),
        };
        is_kept.then_some(origin)
    }

    /// Returns whether the instance `block` has led to the same inport since the cut.
    fn keeps_inport(&self, reference: &GraphReference, block: &Name, inport: &Name) -> bool {
        let project = self.present.project().project().content();
        let present = entry(project, reference);
        let is_same_entry = |past: &Past<'_>| match past.text(self.project_path) {
            None => true,
            Some(text) => {
                let file = source_file(self.project_path, text.unwrap_or_default());
                let before = Project::parse(&file).ok();
                before.and_then(|before| entry(&before, reference)) == present
            }
        };
        if !self.steps.iter().all(is_same_entry) {
            return false;
        }
        let find = |graph: &Graph| -> Option<Inport> { graph.inports.get(inport).cloned() };
        let target = self.present.target(self.path, block);
        let Some((path, graph)) = target.and_then(|path| Some((path, self.present.graph(path)?.1)))
        else {
            return false;
        };
        let mut later = find(graph);
        self.steps.iter().all(|past| {
            let Some(text) = past.text(path) else {
                return true;
            };
            let graph = text.and_then(|text| parse_graph(path, text));
            let before = graph.as_ref().and_then(find);
            let is_same = before.is_some() && past.keeps(inport, || before == later);
            later = before;
            is_same
        })
    }
}

/// Returns the command that leads a wire of a cut from its new source `from` to the input,
/// the label or the outport that it had.
///
/// An end that has a source keeps it. Its bends come back when both ends are at the
/// places that they had.
pub(super) fn connect(
    cut: &CutOrigin,
    wire: &Wire,
    from: &WireReference,
    present: &Snapshot,
    history: Option<&History<'_>>,
) -> Result<Command, LeftReason> {
    let graph = present.graph(&cut.path).map(|(_, graph)| graph);
    let (to, signature) = match &wire.to {
        End::Input { port, signature } => (port, signature),
        End::Label(name) => {
            let label = graph.and_then(|graph| graph.labels.get(name));
            let label = label.ok_or(LeftReason::UnknownLabel)?;
            return connect_label(cut, wire, from, label, history);
        }
        End::Outport(name) => {
            let outport = graph.and_then(|graph| graph.outports.get(name));
            let outport = outport.ok_or(LeftReason::UnknownOutport)?;
            return connect_outport(cut, wire, from, outport, history);
        }
    };
    let reader = graph.and_then(|graph| graph.blocks.get(&to.block));
    let reader = reader.ok_or(LeftReason::UnknownInput)?;
    if !is_open(reader, &to.port) {
        return Err(LeftReason::InUse);
    }
    let declared = present.signature(&cut.path, reader, &to.port);
    let declared = declared.ok_or(LeftReason::UnknownInput)?;
    let history = history.ok_or(LeftReason::UnknownCut)?;
    let origin = history.origin(&wire.from, to, reader);
    let origin = origin.filter(|_| declared == *signature);
    let origin = origin.ok_or(LeftReason::Changed)?;
    let input = origin.inputs.get(&to.port);
    let Some(Source::Wire { side, via, .. }) = input.map(|input| &input.source) else {
        return Err(LeftReason::Changed);
    };
    let place = |block: &Block| (block.position, block.orientation, block.size);
    let is_in_place = cut.is_in_place && place(origin) == place(reader);
    Ok(Command::Connect {
        graph: cut.path.clone(),
        block: to.block.clone(),
        input: to.port.clone(),
        from: from.clone(),
        side: Some(*side),
        via: if is_in_place { via.clone() } else { Vec::new() },
    })
}

fn connect_label(
    cut: &CutOrigin,
    wire: &Wire,
    from: &WireReference,
    label: &Label,
    history: Option<&History<'_>>,
) -> Result<Command, LeftReason> {
    if label.source.is_some() {
        return Err(LeftReason::LabelInUse);
    }
    let history = history.ok_or(LeftReason::UnknownCut)?;
    let name = &label.name.value;
    let has_wire = |label: &Label| {
        let source = label.source.as_ref();
        source.is_some_and(|source| source.from.value == wire.from.reference())
    };
    let origin = history.before_cut(
        name,
        label,
        |graph| graph.labels.get(name),
        |label| label.source.is_none(),
        has_wire,
    );
    let origin = origin.ok_or(LeftReason::LabelChanged)?;
    let place = |label: &Label| (label.position, label.orientation);
    let is_in_place = cut.is_in_place && place(origin) == place(label);
    let source = origin.source.iter().filter(|_| is_in_place);
    let via = source.flat_map(|source| source.via.iter().copied());
    Ok(Command::ChangeLabel(ChangedLabel {
        graph: cut.path.clone(),
        name: name.clone(),
        wire: WireChange::Replace(LabelWire {
            from: from.clone(),
            via: via.collect(),
        }),
        at: None,
        orient: None,
        doc: Setting::Keep,
    }))
}

fn connect_outport(
    cut: &CutOrigin,
    wire: &Wire,
    from: &WireReference,
    outport: &Outport,
    history: Option<&History<'_>>,
) -> Result<Command, LeftReason> {
    if outport.from.is_some() {
        return Err(LeftReason::OutportInUse);
    }
    let history = history.ok_or(LeftReason::UnknownCut)?;
    let name = &outport.name.value;
    let has_wire = |outport: &Outport| {
        let source = outport.from.as_ref();
        source.is_some_and(|source| source.value == wire.from.reference())
    };
    let origin = history.before_cut(
        name,
        outport,
        |graph| graph.outports.get(name),
        |outport| outport.from.is_none(),
        has_wire,
    );
    origin.ok_or(LeftReason::OutportChanged)?;
    Ok(Command::ChangeOutport {
        graph: cut.path.clone(),
        name: name.clone(),
        from: Setting::Set(from.clone()),
        at: None,
        doc: Setting::Keep,
        index: None,
    })
}
