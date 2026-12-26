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

//! Hardware, `.nfhw`.

use nf_kdl::Node;

use super::items::named;
use super::{At, Items, Key, Name, Named, Place};
use crate::schema::{Build, Model, Schema, View, doc_node, tables};

/// Peripheral instances with their pins and DMA streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hardware {
    pub doc: Option<String>,
    /// Peripherals, sorted by tag.
    pub peripherals: Items<Peripheral>,
}

/// Instance of the chip under a tag.
///
/// Two are equal when they mean the same: a slot with `pin_none` or
/// `dma_none` equals one that is left out, as in the canonical form.
#[derive(Debug, Clone)]
pub struct Peripheral {
    pub node: Place,
    /// The tag.
    pub name: At<Name>,
    /// Name in the description of the chip, such as `uart3`.
    pub instance: At<Name>,
    /// Slots in the order of the file, also those that the file sets to
    /// `pin_none` or `dma_none`.
    pub slots: Items<SlotAssignment>,
}

/// Resource in a slot of a peripheral.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotAssignment {
    pub slot: Key,
    /// Its place is the slot.
    pub resource: At<Name>,
}

named!(Peripheral);

impl Peripheral {
    /// Returns the slots that have a resource.
    pub fn assigned(&self) -> impl Iterator<Item = &SlotAssignment> {
        self.slots.iter().filter(|slot| !slot.is_empty())
    }
}

impl PartialEq for Peripheral {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.instance == other.instance
            && self.assigned().eq(other.assigned())
    }
}

impl Eq for Peripheral {}

impl SlotAssignment {
    /// Returns whether the slot has no resource, the default of a slot.
    pub fn is_empty(&self) -> bool {
        tables::NO_RESOURCE.contains(&self.resource.value.as_str())
    }
}

impl Named for SlotAssignment {
    fn name(&self) -> &str {
        self.slot.as_str()
    }
}

impl Model for Hardware {
    const SCHEMA: &'static Schema = &tables::HARDWARE;

    fn read(file: &View<'_>) -> Option<Self> {
        let peripheral = |node: &View<'_>| {
            let slots = node.open_keys().into_iter().map(|slot| {
                Some(SlotAssignment {
                    slot: slot.clone(),
                    resource: node.property(slot.as_str())?,
                })
            });
            Some(Peripheral {
                node: node.place(),
                name: node.argument(0)?,
                instance: node.property("instance")?,
                slots: Items::new(slots.collect::<Option<_>>()?)?,
            })
        };
        Some(Self {
            doc: file.doc(),
            peripherals: Items::new(file.read_all("peripheral", peripheral)?)?,
        })
    }

    fn write(&self) -> Vec<Node> {
        let mut nodes: Vec<Node> = doc_node(&self.doc).into_iter().collect();
        nodes.extend(self.peripherals.iter().map(|peripheral| {
            let node = Node::build("peripheral")
                .argument(&peripheral.name.value)
                .with("instance", &peripheral.instance.value);
            let slots = peripheral.slots.iter();
            slots.fold(node, |node, slot| {
                node.with(slot.slot.as_str(), &slot.resource.value)
            })
        }));
        nodes
    }
}
