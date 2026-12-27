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

//! What is known about the quantity of a wire.

use std::collections::BTreeSet;
use std::fmt;

use nf_app::Snapshot;
use nf_core::catalog::{ArgumentKind, ValueType};
use nf_core::model::{BlockKind, Source, WireReference};

use crate::picture::{ItemId, PortId, WireId};

/// Quantity without a unit, as the graph format writes it.
const ONE: &str = "1";
/// Graphs to follow at most to the module at the end of a wire. A graph that contains
/// itself has no end.
const MAX_DEPTH: usize = 32;

/// Quantity of a wire, for a reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireQuantity {
    /// As the graph format writes it.
    Known(String),
    /// The instances of the graph differ in it.
    Several(BTreeSet<String>),
    /// The wire carries a bool, which has none.
    Bool,
    /// The compiler has not found one.
    Unknown,
}

impl fmt::Display for WireQuantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Known(text) => f.write_str(text),
            Self::Several(texts) => {
                let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
                write!(f, "different between instances: {}", texts.join(", "))
            }
            Self::Bool => f.write_str("none, bool"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

impl WireQuantity {
    /// Makes the value from those of the instances of the graph.
    pub(crate) fn new(texts: &BTreeSet<String>, is_bool: impl FnOnce() -> bool) -> Self {
        match (texts.first(), texts.len()) {
            (Some(text), 1) => Self::Known(text.clone()),
            (Some(_), _) => Self::Several(texts.clone()),
            (None, _) if is_bool() => Self::Bool,
            (None, _) => Self::Unknown,
        }
    }

    /// Returns the text at the wire. A number without a unit has none: most wires
    /// carry one.
    pub(crate) fn label(&self) -> Option<&str> {
        match self {
            Self::Known(text) if text != ONE => Some(text),
            Self::Known(_) | Self::Several(_) | Self::Bool | Self::Unknown => None,
        }
    }
}

/// Returns whether the wire from `source` to `target` carries a bool.
pub(crate) fn is_bool(project: &Snapshot, path: &str, source: &WireId, target: &WireId) -> bool {
    let of_source = match (&source.block, &source.port) {
        (ItemId::Block(block), PortId::Output(output)) => {
            type_of_output(project, path, block, output, MAX_DEPTH)
        }
        (ItemId::Inport(name), _) => type_of_inport(project, path, name, MAX_DEPTH),
        _ => None,
    };
    let kind = of_source.or_else(|| match (&target.block, &target.port) {
        (ItemId::Block(block), PortId::Input(input)) => {
            type_of_input(project, path, block, input, MAX_DEPTH)
        }
        _ => None,
    });
    kind == Some(ValueType::Bool)
}

fn type_of_output(
    project: &Snapshot,
    path: &str,
    block: &str,
    output: &str,
    depth: usize,
) -> Option<ValueType> {
    let depth = depth.checked_sub(1)?;
    let (_, graph) = project.graph(path)?;
    match &graph.blocks.get(block)?.kind {
        BlockKind::Module(module) => {
            let module = project.project().catalog().modules.get(&module.value)?;
            let output = module.outputs.iter().find(|own| own.name == output)?;
            Some(output.signal.value_type())
        }
        BlockKind::Graph { .. } => {
            let path = project.target(path, block)?;
            let (_, graph) = project.graph(path)?;
            match &graph.outports.get(output)?.from.value {
                WireReference::Output { block, output } => {
                    type_of_output(project, path, block, output, depth)
                }
                WireReference::Inport(name) => type_of_inport(project, path, name, depth),
            }
        }
    }
}

fn type_of_input(
    project: &Snapshot,
    path: &str,
    block: &str,
    input: &str,
    depth: usize,
) -> Option<ValueType> {
    let depth = depth.checked_sub(1)?;
    let (_, graph) = project.graph(path)?;
    match &graph.blocks.get(block)?.kind {
        BlockKind::Module(module) => {
            let module = project.project().catalog().modules.get(&module.value)?;
            let argument = module.arguments.iter().find(|own| own.name == input)?;
            match &argument.kind {
                ArgumentKind::Link { signal, .. } => Some(signal.value_type()),
                _ => None,
            }
        }
        BlockKind::Graph { .. } => {
            type_of_inport(project, project.target(path, block)?, input, depth)
        }
    }
}

/// Returns the type of a block that reads an inport. All have the same type in a valid
/// project.
fn type_of_inport(project: &Snapshot, path: &str, inport: &str, depth: usize) -> Option<ValueType> {
    let (_, graph) = project.graph(path)?;
    let is_read = |source: &Source| match source {
        Source::Wire { from, .. } => {
            matches!(&from.value, WireReference::Inport(name) if name.as_str() == inport)
        }
        Source::Param(_) => false,
    };
    graph.blocks.iter().find_map(|block| {
        let input = block.inputs.iter().find(|own| is_read(&own.source))?;
        type_of_input(project, path, &block.name.value, &input.name.value, depth)
    })
}
