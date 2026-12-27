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

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nf_core::Shown;
use nf_core::catalog::{ArgumentKind, ValueType};
use nf_core::model::{
    Block, BlockKind, Graph, GraphReference, Inport, Name, Point, Project, ProjectPath,
    QuantityText, Source, SourceFile, WireReference,
};
use nf_kdl::Node;

use crate::command::Command;
use crate::command::json::wire_reference;
use crate::revision::Revision;
use crate::snapshot::Snapshot;
use crate::storage::Storage;
use crate::workspace::{Cause, Step, Workspace};

/// Name of the node of a wire.
const NODE: &str = "wire";

/// Wires that a cut has removed from blocks outside the copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Cut {
    /// Graph file before the cut.
    revision: Revision,
    /// At least one.
    wires: Vec<Wire>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Wire {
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
    kind: Option<ValueType>,
    quantity: Option<String>,
}

/// Wires of a cut for [`Workspace::restore_wires`], with the new names of the blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutWires {
    /// Project path of the graph.
    path: String,
    revision: Revision,
    /// Whether the blocks are at the places that they had.
    is_in_place: bool,
    wires: Vec<PastedWire>,
    /// Wires that the paste rules out already.
    left: Vec<LeftWire>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PastedWire {
    wire: Wire,
    /// New name of the block with the output.
    block: Name,
}

/// Result of [`Workspace::restore_wires`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RestoredWires {
    /// Commands for the batch of the paste, after those that add the blocks.
    pub commands: Vec<Command>,
    pub left: Vec<LeftWire>,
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
    fn left(&self, reason: LeftReason) -> LeftWire {
        LeftWire {
            from: self.from.to_string(),
            to: self.to.to_string(),
            reason,
        }
    }

    /// Reads a node. The error is a headline.
    fn read(node: &Node, content: &Graph) -> Result<Self, String> {
        let known = ["from", "to", "type", "quantity"];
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
        let types = [ValueType::Float, ValueType::Int, ValueType::Bool];
        let kind = text("type")?.map(|text| {
            let kind = types.into_iter().find(|kind| kind.to_string() == text);
            kind.ok_or_else(|| format!("Unknown type {}", Shown(&text)))
        });
        let quantity = text("quantity")?.map(|text| match QuantityText::new(&text) {
            Some(_) => Ok(text),
            None => Err(format!("Invalid quantity {}", Shown(&text))),
        });
        let signature = Signature {
            kind: kind.transpose()?,
            quantity: quantity.transpose()?,
        };
        Ok(Self {
            from,
            to,
            signature,
        })
    }
}

impl Cut {
    /// Finds the wires from the blocks to other ones; `None` when there are none.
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
        (!wires.is_empty()).then_some(Self { revision, wires })
    }

    /// Returns the revision for the first node of the text.
    pub(super) fn revision(&self) -> Revision {
        self.revision
    }

    /// Writes the nodes, each on a line of its own.
    pub(super) fn to_text(&self) -> String {
        let lines = self.wires.iter().map(|wire| {
            let Signature { kind, quantity } = &wire.signature;
            let kind = kind.map(|kind| format!(" type={kind}")).unwrap_or_default();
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
        match (revision, wires.is_empty()) {
            (None, true) => Ok((None, others)),
            (Some(revision), false) => Ok((Some(Self { revision, wires }), others)),
            (None, false) => Err("Missing property cut".to_owned()),
            (Some(_), true) => Err(format!("Missing node {NODE}")),
        }
    }

    /// Returns the wires of the blocks that a paste adds.
    pub(super) fn pasted(&self, pasting: &super::Pasting<'_>) -> CutWires {
        let (mut wires, mut left) = (Vec::new(), Vec::new());
        for wire in &self.wires {
            let block = pasting.copy.blocks.get(&wire.from.block);
            let name = pasting.blocks.get(wire.from.block.as_str());
            let has_output = |block| {
                let (project, path) = (pasting.project, pasting.path);
                project.has_output(path, block, &wire.from.port)
            };
            match name.filter(|_| block.is_some_and(has_output)) {
                _ if !pasting.is_same => left.push(wire.left(LeftReason::OtherGraph)),
                None => left.push(wire.left(LeftReason::UnknownOutput)),
                Some(name) => wires.push(PastedWire {
                    wire: wire.clone(),
                    block: name.clone(),
                }),
            }
        }
        CutWires {
            path: pasting.path.to_owned(),
            revision: self.revision,
            is_in_place: pasting.offset == Point { x: 0, y: 0 },
            wires,
            left,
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
                    kind: Some(signal.value_type()),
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

/// State of the files before a step of the history, of those that the step changes.
struct Past<'a> {
    step: &'a Step,
    texts: BTreeMap<ProjectPath, Option<Vec<u8>>>,
    /// Graph of the cut, when the step changes it.
    graph: Option<Graph>,
}

impl Past<'_> {
    /// Returns the content of a file. The outer `None` is a file that the step does not
    /// change, the inner one no file.
    fn text(&self, path: &str) -> Option<Option<&[u8]>> {
        let mut texts = self.texts.iter();
        let (_, text) = texts.find(|(own, _)| own.as_str() == path)?;
        Some(text.as_deref())
    }

    /// Returns whether an item that both states have under `name` is the same one.
    /// `is_equal` compares the contents: a reload or a restore can replace anything.
    fn keeps(&self, name: &Name, is_equal: impl FnOnce() -> bool) -> bool {
        match self.step.cause() {
            Cause::Commands { names } => !names.contains(name),
            Cause::Texts => is_equal(),
        }
    }
}

fn source_file(path: &str, bytes: &[u8]) -> SourceFile {
    SourceFile {
        name: path.to_owned(),
        bytes: bytes.to_vec(),
    }
}

fn parse_graph(path: &str, bytes: &[u8]) -> Option<Graph> {
    Graph::parse(&source_file(path, bytes)).ok()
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

/// Way from the present state back to a cut.
struct History<'a> {
    /// Project path of the graph of the cut.
    path: &'a str,
    project_path: &'a str,
    present: &'a Snapshot,
    /// The newest step first. The last one is the cut.
    steps: Vec<Past<'a>>,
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

impl<S: Storage> Workspace<S> {
    /// Returns the commands that lead the wires of a cut from the pasted blocks to the
    /// inputs that they had, for the batch of the paste.
    ///
    /// An input that has a source keeps it. A wire is left out unless the history shows
    /// that its input is the one of the cut. Its bends come back when both ends are at
    /// the places that they had.
    pub fn restore_wires(&self, cut: &CutWires) -> RestoredWires {
        let mut restored = RestoredWires {
            commands: Vec::new(),
            left: cut.left.clone(),
        };
        let Some(present) = self.snapshot().filter(|_| !cut.wires.is_empty()) else {
            return restored;
        };
        let history = self.history_to(&present, cut);
        for pasted in &cut.wires {
            match connect(cut, pasted, &present, history.as_ref()) {
                Ok(command) => restored.commands.push(command),
                Err(reason) => restored.left.push(pasted.wire.left(reason)),
            }
        }
        restored
    }

    /// Walks back to the last step that began with the graph of the cut. A cut that was
    /// taken back is not among the steps.
    fn history_to<'a>(&'a self, present: &'a Snapshot, cut: &'a CutWires) -> Option<History<'a>> {
        let mut texts = self.present_texts();
        let mut steps = Vec::new();
        for step in self.undo_steps() {
            let before = step.before(&texts)?;
            let mut past = Past {
                step,
                texts: before.clone(),
                graph: None,
            };
            texts.extend(before);
            let mut is_cut = false;
            if let Some(text) = past.text(&cut.path) {
                let text = text?;
                is_cut = Revision::of(text) == cut.revision;
                past.graph = Some(parse_graph(&cut.path, text)?);
            }
            steps.push(past);
            if is_cut {
                return Some(History {
                    path: &cut.path,
                    project_path: self.project.as_str(),
                    present,
                    steps,
                });
            }
        }
        None
    }
}

fn connect(
    cut: &CutWires,
    pasted: &PastedWire,
    present: &Snapshot,
    history: Option<&History<'_>>,
) -> Result<Command, LeftReason> {
    let Wire {
        from,
        to,
        signature,
    } = &pasted.wire;
    let graph = present.graph(&cut.path).map(|(_, graph)| graph);
    let reader = graph.and_then(|graph| graph.blocks.get(&to.block));
    let reader = reader.ok_or(LeftReason::UnknownInput)?;
    if reader.inputs.get(&to.port).is_some() {
        return Err(LeftReason::InUse);
    }
    let declared = present.signature(&cut.path, reader, &to.port);
    let declared = declared.ok_or(LeftReason::UnknownInput)?;
    let history = history.ok_or(LeftReason::UnknownCut)?;
    let origin = history.origin(&pasted.wire, reader);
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
        from: WireReference::Output {
            block: pasted.block.clone(),
            output: from.port.clone(),
        },
        side: Some(*side),
        via: if is_in_place { via.clone() } else { Vec::new() },
    })
}
