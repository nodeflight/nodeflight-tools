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

//! Peripherals of the chip of one target.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use super::memory::Flash;
use super::peripheral::{PeripheralType, ResourceKind, Slot};

/// Peripheral instances of a chip, by name, and its flash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hardware {
    pub(super) target: String,
    pub(super) instances: BTreeMap<String, Instance>,
    pub(super) flash: Option<Flash>,
}

/// Peripheral instance: `uart3`, `gpio_a00`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    peripheral: Arc<PeripheralType>,
    /// Per slot of the type the resources that it accepts.
    accepted: Vec<Vec<Resource>>,
    shared: Shared,
}

/// Hardware with one setting that an instance shares with others of its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shared {
    /// None that the descriptions tell.
    None,
    /// Timer with this number, whose channels have one rate and one mode.
    Timer(i64),
    /// Edge interrupt with this number, for one pin at a time.
    EdgeInterrupt(u32),
    /// Edge interrupts of all pins, for this number of them at a time.
    EdgeInterrupts(u32),
}

/// Resource of a chip. `Display` writes its name: `pin_a00`, `dma_none`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Resource {
    /// No resource, which any number of slots take.
    None(ResourceKind),
    /// Pin or DMA stream, which one slot takes. Holds the name.
    Claimed(String),
}

impl Hardware {
    /// Returns the name of the chip.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// Returns the flash; `None` when the firmware runs as a process of the host.
    pub fn flash(&self) -> Option<&Flash> {
        self.flash.as_ref()
    }

    /// Returns the instance `name`.
    pub fn instance(&self, name: &str) -> Option<&Instance> {
        self.instances.get(name)
    }

    /// Returns the instance `name` with the name as the catalog has it.
    pub(crate) fn named_instance(&self, name: &str) -> Option<(&str, &Instance)> {
        let (name, instance) = self.instances.get_key_value(name)?;
        Some((name, instance))
    }

    /// Returns the instances with their names, sorted.
    pub fn instances(&self) -> impl Iterator<Item = (&str, &Instance)> {
        let instances = self.instances.iter();
        instances.map(|(name, instance)| (name.as_str(), instance))
    }
}

impl Instance {
    /// Builds an instance with the resources of each slot of `peripheral`.
    pub(super) fn new(
        peripheral: Arc<PeripheralType>,
        accepted: Vec<Vec<Resource>>,
        shared: Shared,
    ) -> Self {
        debug_assert_eq!(peripheral.slots.len(), accepted.len());
        Self {
            peripheral,
            accepted,
            shared,
        }
    }

    /// Returns the type of the instance.
    pub fn peripheral_type(&self) -> &PeripheralType {
        &self.peripheral
    }

    /// Returns the hardware that the instance shares.
    pub fn shared(&self) -> Shared {
        self.shared
    }

    /// Returns the slots with the resources that they accept, in the order of
    /// the resource words of a `per` line.
    pub fn slots(&self) -> impl ExactSizeIterator<Item = (&Slot, &[Resource])> {
        let accepted = self.accepted.iter().map(Vec::as_slice);
        self.peripheral.slots.iter().zip(accepted)
    }
}

impl Resource {
    /// Returns whether `word` is the name of the resource.
    pub fn is_named(&self, word: &str) -> bool {
        match self {
            Self::None(kind) => word
                .strip_prefix(kind.as_str())
                .is_some_and(|rest| rest == "_none"),
            Self::Claimed(name) => word == name,
        }
    }
}

impl fmt::Display for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None(kind) => write!(f, "{}_none", kind.as_str()),
            Self::Claimed(name) => f.write_str(name),
        }
    }
}
