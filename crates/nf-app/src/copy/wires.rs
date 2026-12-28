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

//! Wires from cut blocks to the blocks that stay, on their way through a cut and a
//! paste.
//!
//! The text of a cut names the wires and the revision of the graph before the cut. The
//! names prove nothing: a block of the same name can be another one by now. A wire
//! comes back only when the undo history leads from the present state to the cut and
//! shows the same input without a source in every state between.

use std::collections::BTreeSet;
use std::fmt;

use nf_core::Shown;
use nf_core::catalog::{ArgumentKind, LinkType, VectorSize};
use nf_core::model::{
    Block, BlockKind, Graph, GraphReference, Inport, Name, Point, Project, QuantityText, Source,
    WireReference,
};
use nf_kdl::{Node, Value};

use super::restore::{CutOrigin, History, Past, PastedCut, parse_graph, source_file};
use crate::command::Command;
use crate::command::json::wire_reference;
use crate::revision::Revision;
use crate::snapshot::Snapshot;

/// Name of the node of a wire.
const NODE: &str = "wire";

/// Cut that a text comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Cut {
    /// Graph file before the cut.
    revision: Revision,
    /// Wires that the cut has removed from blocks outside the copy.
    wires: Vec<Wire>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wire {
    from: Port,
    to: Port,
    signature: Signature,
}

/// Output or input of a block.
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
    /// Output as `<block>.<output>`, with the name in the copy.
    pub from: String,
    /// Input as `<block>.<input>`.
    pub to: String,
    pub reason: LeftReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftReason {
    /// The paste goes to another graph than the one of the cut.
    OtherGraph,
    /// The input has a wire or a param.
    InUse,
    /// The graph has no such block, or the block no such input.
    UnknownInput,
    UnknownOutput,
    /// The block or the input can be another one than at the cut, or the input had a
    /// source since.
    Changed,
    /// The undo history does not have the cut.
    UnknownCut,
}

impl fmt::Display for LeftReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OtherGraph => "other graph",
            Self::InUse => "input in use",
            Self::UnknownInput => "unknown input",
            Self::UnknownOutput => "unknown output",
            Self::Changed => "input changed since cut",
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

impl Wire {
    pub(super) fn left(&self, reason: LeftReason) -> LeftWire {
        LeftWire {
            from: self.from.to_string(),
            to: self.to.to_string(),
            reason,
        }
    }

    /// Reads a node. The error is a headline.
    fn read(node: &Node, content: &Graph) -> Result<Self, String> {
        let known = ["from", "to", "type", "size", "quantity"];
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
        let port = |key: &str| {
            let text = text(key)?.ok_or_else(|| format!("Missing property {key} of wire"))?;
            match wire_reference(&text) {
                Some(WireReference::Output { block, output }) => Ok(Port {
                    block,
                    port: output,
                }),
                _ => Err(format!("Invalid port {} of wire", Shown(&text))),
            }
        };
        let (from, to) = (port("from")?, port("to")?);
        if content.blocks.get(&from.block).is_none() {
            return Err(format!("Unknown block {} of wire", from.block));
        }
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
        Ok(Self {
            from,
            to,
            signature,
        })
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
    /// Finds the wires from the blocks to other ones.
    pub(super) fn of(project: &Snapshot, path: &str, blocks: &BTreeSet<&str>) -> Option<Self> {
        let (_, graph) = project.graph(path)?;
        let readers = graph.blocks.iter();
        let readers = readers.filter(|reader| !blocks.contains(reader.name.value.as_str()));
        let wires = readers.flat_map(|reader| {
            reader.inputs.iter().filter_map(|input| {
                let Source::Wire { from, .. } = &input.source else {
                    return None;
                };
                let WireReference::Output { block, output } = &from.value else {
                    return None;
                };
                let input = &input.name.value;
                blocks.contains(block.as_str()).then(|| Wire {
                    from: Port {
                        block: block.clone(),
                        port: output.clone(),
                    },
                    to: Port {
                        block: reader.name.value.clone(),
                        port: input.clone(),
                    },
                    signature: project.signature(path, reader, input).unwrap_or(Signature {
                        kind: None,
                        quantity: None,
                    }),
                })
            })
        });
        let wires: Vec<Wire> = wires.collect();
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
            let Signature { kind, quantity } = &wire.signature;
            let kind = kind.map(|kind| {
                let size = kind.size().map(|size| format!(" size={size}"));
                format!(" type={}{}", kind.as_str(), size.unwrap_or_default())
            });
            let kind = kind.unwrap_or_default();
            let quantity = quantity.as_ref();
            let quantity = quantity.map(|text| format!(" quantity=\"{text}\""));
            let quantity = quantity.unwrap_or_default();
            let (from, to) = (&wire.from, &wire.to);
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
    ) -> Result<(Option<Self>, Vec<Node>), String> {
        let is_wire = |node: &&Node| node.name().value.to_string() == NODE;
        let (nodes, others): (Vec<&Node>, Vec<&Node>) = nodes.iter().partition(is_wire);
        let others = others.into_iter().cloned().collect();
        let wires = nodes.into_iter().map(|node| Wire::read(node, content));
        let wires = wires.collect::<Result<Vec<Wire>, String>>()?;
        let mut inputs = BTreeSet::new();
        if let Some(wire) = wires.iter().find(|wire| !inputs.insert(&wire.to)) {
            return Err(format!("Duplicate wire to {}", wire.to));
        }
        match revision {
            Some(revision) => Ok((Some(Self { revision, wires }), others)),
            None if wires.is_empty() => Ok((None, others)),
            None => Err("Missing property cut".to_owned()),
        }
    }

    /// Returns what the paste of the blocks can restore.
    pub(super) fn pasted(&self, pasting: &super::Pasting<'_>) -> PastedCut {
        if !pasting.is_same {
            let left = self.wires.iter();
            return PastedCut {
                origin: None,
                left: left.map(|wire| wire.left(LeftReason::OtherGraph)).collect(),
            };
        }
        let has_output = |wire: &&Wire| {
            let block = pasting.copy.blocks.get(&wire.from.block);
            block.is_some_and(|block| {
                let (project, path) = (pasting.project, pasting.path);
                project.has_output(path, block, &wire.from.port)
            })
        };
        let (wires, unknown): (Vec<&Wire>, Vec<&Wire>) = self.wires.iter().partition(has_output);
        let left = unknown.into_iter();
        let blocks = pasting.blocks.iter();
        let blocks = blocks.filter_map(|(old, new)| Some((Name::new(old)?, new.clone())));
        PastedCut {
            origin: Some(CutOrigin {
                path: pasting.path.to_owned(),
                revision: self.revision,
                is_in_place: pasting.offset == Point { x: 0, y: 0 },
                blocks: blocks.collect(),
                wires: wires.into_iter().cloned().collect(),
            }),
            left: left
                .map(|wire| wire.left(LeftReason::UnknownOutput))
                .collect(),
        }
    }
}

impl Snapshot {
    /// Returns the declaration of an input; `None` when the block has no such input.
    fn signature(&self, path: &str, block: &Block, input: &str) -> Option<Signature> {
        match &block.kind {
            BlockKind::Module(module) => {
                let mut arguments = self.module(&module.value)?.arguments.iter();
                let argument = arguments.find(|argument| argument.name == input)?;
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
    /// Returns the block that `wire` led to as it was before the cut, when its input is
    /// the one of the present block `reader` and had no source since.
    fn origin<'h>(&'h self, wire: &Wire, reader: &'h Block) -> Option<&'h Block> {
        let (block, input) = (&wire.to.block, &wire.to.port);
        let is_open = |block: &Block| block.inputs.get(input).is_none();
        let has_wire = |block: &Block| {
            let source = block.inputs.get(input).map(|input| &input.source);
            matches!(source, Some(Source::Wire { from, .. })
                if from.value.to_string() == wire.from.to_string())
        };
        let mut later = reader;
        for (index, past) in self.steps.iter().enumerate() {
            let is_cut = index + 1 == self.steps.len();
            if let Some(graph) = &past.graph {
                let before = graph.blocks.get(block)?;
                let is_same = past.keeps(block, || before == later);
                if !is_same || !is_open(later) || is_cut && !has_wire(before) {
                    return None;
                }
                later = before;
            }
        }
        let is_kept = match &reader.kind {
            BlockKind::Module(_) => true,
            BlockKind::Graph { reference, .. } => self.keeps_inport(&reference.value, block, input),
        };
        is_kept.then_some(later)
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

/// Returns the command that leads a wire of a cut from its new block to the input that
/// it had.
///
/// An input that has a source keeps it. Its bends come back when both ends are at the
/// places that they had.
pub(super) fn connect(
    cut: &CutOrigin,
    wire: &Wire,
    present: &Snapshot,
    history: Option<&History<'_>>,
) -> Result<Command, LeftReason> {
    let Wire {
        from,
        to,
        signature,
    } = wire;
    let graph = present.graph(&cut.path).map(|(_, graph)| graph);
    let reader = graph.and_then(|graph| graph.blocks.get(&to.block));
    let reader = reader.ok_or(LeftReason::UnknownInput)?;
    if reader.inputs.get(&to.port).is_some() {
        return Err(LeftReason::InUse);
    }
    let declared = present.signature(&cut.path, reader, &to.port);
    let declared = declared.ok_or(LeftReason::UnknownInput)?;
    let history = history.ok_or(LeftReason::UnknownCut)?;
    let origin = history.origin(wire, reader);
    let origin = origin.filter(|_| declared == *signature);
    let origin = origin.ok_or(LeftReason::Changed)?;
    let block = cut.blocks.get(&from.block);
    let block = block.ok_or(LeftReason::UnknownOutput)?;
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
        from: WireReference::Output {
            block: block.clone(),
            output: from.port.clone(),
        },
        side: Some(*side),
        via: if is_in_place { via.clone() } else { Vec::new() },
    })
}
