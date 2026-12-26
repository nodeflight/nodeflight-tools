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

//! Peripheral types and their description files, `.nfperiph`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use nf_kdl::Node;

use crate::diagnostic::Diagnostic;
use crate::format::Format;
use crate::reader::{Location, ParsedFile, Reader};

/// Peripheral type: the driver of a kind of hardware unit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralType {
    pub name: String,
    /// What modules see of it.
    pub interface: InterfaceType,
    pub doc: String,
    /// In the order of the resource words of a `per` line.
    pub slots: Vec<Slot>,
    pub location: Location,
}

/// Interface of a peripheral towards the modules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterfaceType {
    Gpio,
    Serial,
    Pwm,
    Spi,
}

/// Place for one resource of a peripheral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub name: String,
    pub kind: ResourceKind,
    pub doc: String,
    pub location: Location,
}

/// Kind of a resource, the prefix of its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResourceKind {
    Dma,
    Pin,
}

impl fmt::Display for InterfaceType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Gpio => "gpio",
            Self::Serial => "serial",
            Self::Pwm => "pwm",
            Self::Spi => "spi",
        })
    }
}

impl ResourceKind {
    /// Returns the word of the description, the prefix of the resources.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pin => "pin",
            Self::Dma => "dma",
        }
    }
}

/// Description of a peripheral type.
#[derive(Debug, Clone)]
pub(super) struct Declaration {
    pub(super) peripheral: Arc<PeripheralType>,
    pub(super) numbering: Option<Numbering>,
}

/// Rule of a type whose instances are numbered hardware units.
#[derive(Debug, Clone, Copy)]
pub(super) struct Numbering {
    /// Index, from 0, of the storage argument that holds the unit.
    pub(super) storage: usize,
    /// Lowest unit.
    pub(super) first: i64,
}

/// Peripheral types, by name.
pub(super) type Declarations = BTreeMap<String, Declaration>;

const INTERFACES: [(&str, InterfaceType); 4] = [
    ("gpio", InterfaceType::Gpio),
    ("serial", InterfaceType::Serial),
    ("pwm", InterfaceType::Pwm),
    ("spi", InterfaceType::Spi),
];

const RESOURCE_KINDS: [(&str, ResourceKind); 2] =
    [("pin", ResourceKind::Pin), ("dma", ResourceKind::Dma)];

/// Reads a file of peripheral types.
pub(super) fn read(
    file: &ParsedFile<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<Vec<Declaration>> {
    file.read(Format::Peripherals, errors, |reader, header, nodes| {
        let mut result = Vec::new();
        let mut names = BTreeSet::new();
        for node in nodes {
            if node.name().value.as_str() != "peripheral" {
                reader.unknown_node(node);
            } else if let Some(declaration) = peripheral(reader, node) {
                let name = &declaration.peripheral.name;
                if !names.insert(name.clone()) {
                    reader.duplicate(node.name().span, "peripheral", name);
                }
                result.push(declaration);
            }
        }
        if nodes.is_empty() {
            reader.missing_node(header, "peripheral");
        }
        Some(result)
    })
}

fn peripheral(reader: &mut Reader<'_>, node: &Node) -> Option<Declaration> {
    const CHILDREN: [&str; 3] = ["doc", "unit", "arg"];
    let name = reader.arguments(node).map(|[value]| value);
    let identifier = name.and_then(|value| reader.identifier(value));
    reader.properties(node, &["type"]);
    let interface = reader.required(node, "type");
    let interface = interface.and_then(|value| reader.keyword(&value, &INTERFACES));
    reader.children(node, &CHILDREN);
    let doc = reader.doc(node);
    reader.order(node, &CHILDREN);

    let mut numbering = None;
    let mut slots: Vec<Slot> = Vec::new();
    for child in node.children() {
        match child.name().value.as_str() {
            "unit" if numbering.is_some() => reader.duplicate_node(child),
            "unit" => numbering = Some(unit(reader, child)),
            "arg" => {
                if let Some(slot) = slot(reader, child) {
                    if slots.iter().any(|s| s.name == slot.name) {
                        reader.duplicate(child.name().span, "arg", &slot.name);
                    }
                    slots.push(slot);
                }
            }
            _ => {}
        }
    }
    Some(Declaration {
        peripheral: Arc::new(PeripheralType {
            name: identifier?,
            interface: interface?,
            doc: doc?,
            slots,
            location: reader.location(name?),
        }),
        numbering: numbering.flatten(),
    })
}

fn unit(reader: &mut Reader<'_>, node: &Node) -> Option<Numbering> {
    reader.arguments::<0>(node);
    reader.properties(node, &["storage", "first"]);
    reader.children(node, &[]);
    let mut integer = |key, min| {
        let value = reader.required(node, key)?;
        reader.integer_within(key, &value, min, i64::from(i32::MAX))
    };
    let (storage, first) = (integer("storage", 1), integer("first", 0));
    Some(Numbering {
        storage: usize::try_from(storage? - 1).ok()?,
        first: first?,
    })
}

fn slot(reader: &mut Reader<'_>, node: &Node) -> Option<Slot> {
    let name = reader.arguments(node).map(|[value]| value);
    let identifier = name.and_then(|value| reader.identifier(value));
    reader.properties(node, &["kind"]);
    let kind = reader.required(node, "kind");
    let kind = kind.and_then(|value| reader.keyword(&value, &RESOURCE_KINDS));
    reader.children(node, &["doc"]);
    let doc = reader.doc(node);
    Some(Slot {
        name: identifier?,
        kind: kind?,
        doc: doc?,
        location: reader.location(name?),
    })
}
