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
use nf_core::catalog::{LinkType, ValueType};

use crate::picture::{ItemId, PortId, WireId};

/// Quantity without a unit, as the graph format writes it.
const ONE: &str = "1";

/// Quantity of a wire, for a reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireQuantity {
    /// As the graph format writes it.
    Known(String),
    /// The instances of the graph differ in it.
    Several(BTreeSet<String>),
    /// The wire carries a bool, which has none.
    Bool,
    /// The wire carries a permit, which has none.
    Arming,
    /// The wire carries a heartbeat, which has none.
    Heartbeat,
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
            Self::Arming => f.write_str("none, arming"),
            Self::Heartbeat => f.write_str("none, heartbeat"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}

impl WireQuantity {
    /// Makes the value from those of the instances of the graph, and the type of the
    /// wire.
    pub(crate) fn new(
        texts: &BTreeSet<String>,
        link_type: impl FnOnce() -> Option<LinkType>,
    ) -> Self {
        match (texts.first(), texts.len()) {
            (Some(text), 1) => Self::Known(text.clone()),
            (Some(_), _) => Self::Several(texts.clone()),
            (None, _) => match link_type() {
                Some(LinkType::Value(ValueType::Bool)) => Self::Bool,
                Some(LinkType::Arming) => Self::Arming,
                Some(LinkType::Heartbeat) => Self::Heartbeat,
                Some(LinkType::Value(ValueType::Float | ValueType::Int) | LinkType::Floats(_))
                | None => Self::Unknown,
            },
        }
    }

    /// Returns the text at the wire. A number without a unit has none: most wires
    /// carry one.
    pub(crate) fn label(&self) -> Option<&str> {
        match self {
            Self::Known(text) if text != ONE => Some(text),
            Self::Known(_)
            | Self::Several(_)
            | Self::Bool
            | Self::Arming
            | Self::Heartbeat
            | Self::Unknown => None,
        }
    }
}

/// Returns the type of the wires from an output or an inport; `None` when no known module gives
/// it.
pub(crate) fn type_of_start(project: &Snapshot, path: &str, start: &WireId) -> Option<LinkType> {
    match (&start.block, &start.port) {
        (ItemId::Block(block), PortId::Output(output)) => project.output_type(path, block, output),
        (ItemId::Inport(name), _) => project.inport_type(path, name),
        _ => None,
    }
}

/// Returns the type of the wire from the output or inport `source` to `target`; `None`
/// when no known module gives it.
pub(crate) fn type_of(
    project: &Snapshot,
    path: &str,
    source: &WireId,
    target: &WireId,
) -> Option<LinkType> {
    type_of_start(project, path, source).or_else(|| match (&target.block, &target.port) {
        (ItemId::Block(block), PortId::Input(input)) => project.input_type(path, block, input),
        _ => None,
    })
}
