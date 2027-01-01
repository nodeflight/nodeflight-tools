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

//! Peripherals, and what the catalog offers.

use std::collections::BTreeMap;

use nf_core::catalog::{
    self, Bounds, Constant, Direction, DisplayUnit, Export, Number, Presence, Resource,
    ResourceKind, SchedulePort,
};
use nf_core::compile::Allocation;
use nf_core::model::{self, ArgumentValue, BlockKind, Name, Named};
use nf_core::netlist::{Instruction, Netlist};
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use super::graph::number;
use super::{Query, is_false, shown, unknown};
use crate::command::json::{self, Scalar};
use crate::error::{Error, PROJECT};
use crate::pins::natural;
use crate::revision::Revisions;
use crate::storage::Storage;

/// Peripherals of the project and of the board.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Peripherals {
    /// Path of the hardware file.
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// `None` when the hardware file is missing or not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peripheral: Option<Vec<Peripheral>>,
    /// Peripherals that the board defines, without those that the hardware file
    /// replaces; `None` when the catalog is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board: Option<Vec<Tag>>,
    /// `None` for a project that does not load.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computed: Option<TakenResources>,
    /// Revision of the hardware file.
    #[serde(skip_serializing_if = "Revisions::is_empty")]
    pub revision: Revisions,
}

/// Pins and DMA streams in use, as the compiler counts them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TakenResources {
    /// Sorted by name. A resource with two items is an error.
    pub resource: Vec<TakenResource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TakenResource {
    pub name: String,
    /// Tag of the peripheral that has it.
    pub peripheral: String,
    pub slot: String,
    /// Blocks of the top graph that use the peripheral; empty for one of a module of an
    /// `/int` file.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub block: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Peripheral {
    #[serde(with = "json::one")]
    pub name: Name,
    #[serde(with = "json::one")]
    pub instance: Name,
    #[serde(with = "json::map", skip_serializing_if = "BTreeMap::is_empty")]
    pub slot: BTreeMap<String, Name>,
    #[serde(flatten)]
    pub usage: Usage,
}

/// What other files tell of a peripheral.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// Interface, which decides the arguments that take the peripheral.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    /// Blocks of the top graph that use the peripheral, as far as their
    /// modules are known.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub block: Vec<String>,
}

/// Peripheral that a `per` line of the board defines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tag {
    pub name: String,
    pub instance: String,
    #[serde(flatten)]
    pub usage: Usage,
}

/// Names of the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Catalog {
    pub module: Vec<Entry>,
    pub quantity: Vec<Quantity>,
    pub peripheral: Vec<PeripheralType>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub name: String,
    pub doc: String,
    #[serde(flatten)]
    pub flags: Flags,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Quantity {
    pub name: String,
    pub symbol: String,
    pub doc: String,
}

/// Type of peripheral with its instances on the chip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeripheralType {
    pub name: String,
    #[serde(rename = "type")]
    pub interface: String,
    pub doc: String,
    pub instance: Vec<String>,
}

/// What a user has to know before using a module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Flags {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// Module type of the catalog with the file that describes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CatalogModule {
    #[serde(flatten)]
    pub module: Module,
    /// Revision of the file. It is left out while the project does not load,
    /// since a batch then cannot name a file of the catalog.
    #[serde(skip_serializing_if = "Revisions::is_empty")]
    pub revision: Revisions,
}

/// Module type.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Module {
    pub name: String,
    pub doc: String,
    #[serde(flatten)]
    pub flags: Flags,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub arg: Vec<Argument>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<Output>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Argument {
    pub name: String,
    #[serde(flatten)]
    pub kind: ArgumentKind,
    pub doc: String,
}

/// Kind of an argument with its properties. An input is a `link`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ArgumentKind {
    Peripheral {
        #[serde(rename = "type")]
        accepts: String,
        #[serde(skip_serializing_if = "is_false")]
        optional: bool,
    },
    Scheduler {
        #[serde(serialize_with = "shown")]
        dir: Direction,
        /// Nominal rate in Hz that the module fixes, of a schedule with `dir` out.
        #[serde(skip_serializing_if = "Option::is_none")]
        rate: Option<Scalar>,
        /// The schedule can be one of an earlier stage.
        #[serde(skip_serializing_if = "is_false")]
        any_stage: bool,
        #[serde(skip_serializing_if = "is_false")]
        optional: bool,
    },
    Link {
        #[serde(flatten)]
        signal: Signal,
        /// The input is meant to read single samples of a faster source.
        #[serde(skip_serializing_if = "is_false")]
        downsample: bool,
        #[serde(flatten, serialize_with = "words")]
        presence: Presence,
    },
    Const {
        #[serde(flatten)]
        value: ValueType,
        #[serde(flatten)]
        omission: Omission,
    },
    String {
        #[serde(skip_serializing_if = "is_false")]
        optional: bool,
    },
    #[serde(rename = "string")]
    Instance {
        /// Module of the blocks that the string names.
        #[serde(rename = "instance")]
        module: String,
    },
}

/// Writes the property `optional`, `list` with the least number of links, or none.
fn words<S: Serializer>(presence: &Presence, serializer: S) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(None)?;
    match presence {
        Presence::Required => {}
        Presence::Optional => map.serialize_entry("optional", &true)?,
        Presence::List(least) => map.serialize_entry("list", &least.count())?,
    }
    map.end()
}

/// Type of a link or an output with its quantity and range.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Signal {
    Float {
        #[serde(flatten)]
        number: Numeric<f32>,
        /// Unit that tools show the values in, which are in rad/s here.
        #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
        unit: Option<DisplayUnit>,
    },
    /// Vector: a `float` with the number of its values.
    #[serde(rename = "float")]
    Floats {
        size: u8,
        quantity: String,
        #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
        unit: Option<DisplayUnit>,
    },
    Int(Numeric<i32>),
    Bool,
    Arming,
    Heartbeat,
}

/// Type of a constant with its quantity and range.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ValueType {
    Float {
        #[serde(flatten)]
        number: Numeric<f32>,
        /// As in [`Signal::Float`].
        #[serde(skip_serializing_if = "Option::is_none", with = "json::optional")]
        unit: Option<DisplayUnit>,
    },
    Int(Numeric<i32>),
    Bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Numeric<T> {
    pub quantity: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<T>,
}

/// Effect of leaving out a constant.
#[derive(Debug, Clone, PartialEq)]
pub enum Omission {
    /// The constant is required.
    Invalid,
    Default(Scalar),
    /// The module works without the constant.
    Optional,
}

impl Serialize for Omission {
    /// Writes the property `default` or `optional`, or none.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        match self {
            Self::Invalid => {}
            Self::Default(value) => map.serialize_entry("default", value)?,
            Self::Optional => map.serialize_entry("optional", &true)?,
        }
        map.end()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Output {
    pub name: String,
    #[serde(flatten)]
    pub signal: Signal,
    pub doc: String,
}

/// Peripheral instance of the chip with the resources that its slots accept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Chip {
    pub instance: String,
    /// Name of the peripheral type.
    pub peripheral: String,
    #[serde(rename = "type")]
    pub interface: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub slot: Vec<ChipSlot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChipSlot {
    pub name: String,
    pub doc: String,
    /// `pin_none` and `dma_none` stand for a slot that is left out.
    pub resource: Vec<String>,
}

/// Pins and DMA streams of the chip.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChipResources {
    /// Name of the chip.
    pub target: String,
    /// Sorted by name, as `dma`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pin: Vec<ChipResource>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dma: Vec<ChipResource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChipResource {
    pub name: String,
    /// Slots that accept the resource, by peripheral instance.
    pub slot: BTreeMap<String, Vec<String>>,
}

impl<S: Storage> Query<'_, '_, S> {
    /// Returns the peripherals that a block of the top graph can use.
    pub fn peripherals(&self) -> Peripherals {
        let sources = &self.sources;
        let catalog = sources.catalog.as_ref();
        let project = sources.project.as_ref();
        let path = project.and_then(|project| project.hardware.as_ref());
        let hardware = sources.hardware.as_ref();
        let peripherals = hardware.map(|hardware| {
            let peripherals = hardware.peripherals.iter();
            let peripherals = peripherals.map(|peripheral| Peripheral {
                name: peripheral.name.value.clone(),
                instance: peripheral.instance.value.clone(),
                slot: peripheral
                    .assigned()
                    .map(|slot| (slot.name().to_owned(), slot.resource.value.clone()))
                    .collect(),
                usage: self.usage(peripheral.name(), &peripheral.instance.value),
            });
            peripherals.collect()
        });
        let board = catalog.map(|catalog| {
            let mut tags = board_tags(catalog);
            let own = hardware.into_iter().flat_map(|h| &h.peripherals);
            for peripheral in own {
                tags.remove(peripheral.name());
            }
            let tags = tags.into_iter().map(|(name, instance)| Tag {
                usage: self.usage(&name, &instance),
                name,
                instance,
            });
            tags.collect()
        });
        Peripherals {
            path: path.map(|path| path.value.to_string()),
            doc: hardware.and_then(|hardware| hardware.doc.clone()),
            peripheral: peripherals,
            board,
            computed: self
                .allocation()
                .map(|allocation| TakenResources::new(&allocation)),
            revision: sources.revisions(path.map(|path| &path.value)),
        }
    }

    fn usage(&self, tag: &str, instance: &str) -> Usage {
        let catalog = self.sources.catalog.as_ref();
        let instance = catalog.and_then(|catalog| catalog.hardware.instance(instance));
        let top = self.sources.top().and_then(|top| self.sources.graph(top));
        let blocks = top.into_iter().flat_map(|graph| &graph.blocks);
        let is_user = |block: &&model::Block| {
            let BlockKind::Module(module) = &block.kind else {
                return false;
            };
            let module = catalog.and_then(|catalog| catalog.modules.get(&module.value));
            module.is_some_and(|module| {
                module.arguments.iter().any(|argument| {
                    let given = block.arguments.get(&argument.name);
                    matches!(argument.kind, catalog::ArgumentKind::Peripheral { .. })
                        && given.is_some_and(
                            |given| matches!(&given.value.value, ArgumentValue::Text(text) if text == tag),
                        )
                })
            })
        };
        Usage {
            interface: instance.map(|i| i.peripheral_type().interface.to_string()),
            block: blocks
                .filter(is_user)
                .map(|block| block.name().to_owned())
                .collect(),
        }
    }

    /// Returns the names of the catalog.
    pub fn catalog(&self) -> Result<Catalog, Error> {
        let catalog = self.known_catalog()?;
        let modules = catalog.modules.iter().map(|module| Entry {
            name: module.name.clone(),
            doc: module.doc.clone(),
            flags: Flags::new(module),
        });
        let quantities = catalog.units.iter().map(|(name, unit)| Quantity {
            name: name.to_owned(),
            symbol: unit.symbol.clone(),
            doc: unit.doc.clone(),
        });
        let mut types: BTreeMap<&str, PeripheralType> = BTreeMap::new();
        for (name, instance) in catalog.hardware.instances() {
            let kind = instance.peripheral_type();
            let entry = types.entry(&kind.name).or_insert_with(|| PeripheralType {
                name: kind.name.clone(),
                interface: kind.interface.to_string(),
                doc: kind.doc.clone(),
                instance: Vec::new(),
            });
            entry.instance.push(name.to_owned());
        }
        Ok(Catalog {
            module: modules.collect(),
            quantity: quantities.collect(),
            peripheral: types.into_values().collect(),
        })
    }

    /// Returns the module type `name`.
    pub fn module(&self, name: &str) -> Result<CatalogModule, Error> {
        let module = self.known_catalog()?.modules.get(name);
        let module = module.ok_or_else(|| unknown("module", name))?;
        let path = &module.location.path;
        let revision = self.view.revision(path).ok();
        Ok(CatalogModule {
            module: Module::new(module),
            revision: revision
                .map(|r| (path.to_string(), r))
                .into_iter()
                .collect(),
        })
    }

    /// Returns the peripheral instance `name` of the chip.
    pub fn chip(&self, name: &str) -> Result<Chip, Error> {
        let instance = self.known_catalog()?.hardware.instance(name);
        let instance = instance.ok_or_else(|| unknown("instance", name))?;
        let kind = instance.peripheral_type();
        let slots = instance.slots().map(|(slot, accepted)| ChipSlot {
            name: slot.name.clone(),
            doc: slot.doc.clone(),
            resource: accepted.iter().map(ToString::to_string).collect(),
        });
        Ok(Chip {
            instance: name.to_owned(),
            peripheral: kind.name.clone(),
            interface: kind.interface.to_string(),
            slot: slots.collect(),
        })
    }

    /// Returns the pins and DMA streams of the chip that a peripheral can take.
    pub fn chip_resources(&self) -> Result<ChipResources, Error> {
        let hardware = &self.known_catalog()?.hardware;
        let mut pins = BTreeMap::new();
        let mut streams = BTreeMap::new();
        for (instance, found) in hardware.instances() {
            for (slot, accepted) in found.slots() {
                let resources = match slot.kind {
                    ResourceKind::Pin => &mut pins,
                    ResourceKind::Dma => &mut streams,
                };
                for resource in accepted {
                    let Resource::Claimed(name) = resource else {
                        continue;
                    };
                    let slots: &mut BTreeMap<String, Vec<String>> =
                        resources.entry(name.as_str()).or_default();
                    let slots = slots.entry(instance.to_owned()).or_default();
                    slots.push(slot.name.clone());
                }
            }
        }
        let list = |resources: BTreeMap<&str, BTreeMap<String, Vec<String>>>| {
            let resources = resources.into_iter().map(|(name, slot)| ChipResource {
                name: name.to_owned(),
                slot,
            });
            let mut resources: Vec<_> = resources.collect();
            resources.sort_by(|a, b| natural(&a.name, &b.name));
            resources
        };
        Ok(ChipResources {
            target: hardware.target().to_owned(),
            pin: list(pins),
            dma: list(streams),
        })
    }

    fn known_catalog(&self) -> Result<&Export, Error> {
        let catalog = self.sources.catalog.as_ref();
        catalog.ok_or_else(|| Error::new(PROJECT, "Unknown catalog".to_owned()))
    }
}

/// Returns the instances of the `per` lines of the board by tag. A later line
/// replaces an earlier one.
pub(crate) fn board_tags(catalog: &Export) -> BTreeMap<String, String> {
    let mut tags = BTreeMap::new();
    if let Some(file) = &catalog.defaults {
        for statement in Netlist::parse(file.bytes.as_slice()).statements() {
            if let Ok(Instruction::Per {
                tag, peripheral, ..
            }) = statement.instruction()
            {
                tags.insert(tag.value.clone(), peripheral.value.clone());
            }
        }
    }
    tags
}

impl Flags {
    fn new(module: &catalog::Module) -> Self {
        Self {
            class: module.class.map(catalog::Class::as_str),
            warning: module.warning.clone(),
        }
    }
}

impl TakenResources {
    fn new(allocation: &Allocation) -> Self {
        let claims = allocation.claims().map(|claim| TakenResource {
            name: claim.resource.to_owned(),
            peripheral: claim.peripheral.tag.clone(),
            slot: claim.slot.to_owned(),
            block: claim
                .peripheral
                .uses()
                .iter()
                .map(|found| found.block.clone())
                .collect(),
        });
        let mut resource: Vec<_> = claims.collect();
        // The first of two items is the one that has the resource by the compiler.
        resource.sort_by(|a, b| natural(&a.name, &b.name));
        Self { resource }
    }
}

impl Module {
    pub(super) fn new(module: &catalog::Module) -> Self {
        let arguments = module.arguments.iter().map(|argument| Argument {
            name: argument.name.clone(),
            kind: ArgumentKind::new(&argument.kind),
            doc: argument.doc.clone(),
        });
        let outputs = module.outputs.iter().map(|output| Output {
            name: output.name.clone(),
            signal: Signal::new(&output.signal),
            doc: output.doc.clone(),
        });
        Self {
            name: module.name.clone(),
            doc: module.doc.clone(),
            flags: Flags::new(module),
            arg: arguments.collect(),
            output: outputs.collect(),
        }
    }
}

impl ArgumentKind {
    fn new(kind: &catalog::ArgumentKind) -> Self {
        match kind {
            catalog::ArgumentKind::Peripheral { request, optional } => Self::Peripheral {
                accepts: request.filter().to_string(),
                optional: *optional,
            },
            catalog::ArgumentKind::Schedule { port, optional } => Self::Scheduler {
                dir: port.direction(),
                rate: match port {
                    SchedulePort::In { .. } => None,
                    SchedulePort::Out { rate } => rate.and_then(|rate| number(&rate.to_string())),
                },
                any_stage: kind.takes_any_stage(),
                optional: *optional,
            },
            catalog::ArgumentKind::Link {
                signal,
                downsample,
                presence,
            } => Self::Link {
                signal: Signal::new(signal),
                downsample: *downsample,
                presence: *presence,
            },
            catalog::ArgumentKind::Const(constant) => {
                let (value, omission) = match constant {
                    Constant::Float { numeric, omission } => (
                        ValueType::Float {
                            number: Numeric::new(numeric.quantity.quantity(), &numeric.range),
                            unit: numeric.quantity.unit(),
                        },
                        Omission::new(omission, Scalar::Float),
                    ),
                    Constant::Int { numeric, omission } => (
                        ValueType::Int(Numeric::new(&numeric.quantity, &numeric.range)),
                        Omission::new(omission, |value| Scalar::Integer(value.into())),
                    ),
                    Constant::Bool { omission } => {
                        (ValueType::Bool, Omission::new(omission, Scalar::Bool))
                    }
                };
                Self::Const { value, omission }
            }
            catalog::ArgumentKind::Text { optional } => Self::String {
                optional: *optional,
            },
            catalog::ArgumentKind::Instance { module } => Self::Instance {
                module: module.clone(),
            },
        }
    }
}

impl Omission {
    fn new<T: Copy>(omission: &catalog::Omission<T>, scalar: impl Fn(T) -> Scalar) -> Self {
        match omission {
            catalog::Omission::Invalid => Self::Invalid,
            catalog::Omission::Default(value) => Self::Default(scalar(*value)),
            catalog::Omission::Dash => Self::Optional,
        }
    }
}

impl Signal {
    fn new(signal: &catalog::Signal) -> Self {
        match signal {
            catalog::Signal::Float(numeric) => Self::Float {
                number: Numeric::new(numeric.quantity.quantity(), &numeric.range),
                unit: numeric.quantity.unit(),
            },
            catalog::Signal::Floats { size, quantity } => Self::Floats {
                size: size.get(),
                quantity: quantity.quantity().to_string(),
                unit: quantity.unit(),
            },
            catalog::Signal::Int(numeric) => {
                Self::Int(Numeric::new(&numeric.quantity, &numeric.range))
            }
            catalog::Signal::Bool => Self::Bool,
            catalog::Signal::Arming => Self::Arming,
            catalog::Signal::Heartbeat => Self::Heartbeat,
        }
    }
}

impl<T: Number> Numeric<T> {
    fn new(quantity: &catalog::Quantity, range: &Bounds<T>) -> Self {
        let Bounds { min, max } = *range;
        Self {
            quantity: quantity.to_string(),
            min,
            max,
        }
    }
}
