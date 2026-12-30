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

//! Chip families: the `family` node of `.nfchip` files.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::sync::Arc;

use nf_kdl::{Node, Span, Spanned, Value};

use super::peripheral::{self, Declarations, PeripheralType, ResourceKind};
use super::resource::{self, Class, Kind, Place};
use crate::reader::{
    HARDWARE, NAME, REFERENCE, Reader, SCHEMA, identifier, integer, property, show,
};

/// Options of an instance: the firmware counts them in 8 bits.
const MAX_OPTIONS: usize = 255;
/// Largest alternate function of a pin.
const MAX_FUNCTION: i64 = 15;

/// Instances and resources of every chip of a family.
#[derive(Debug)]
pub(super) struct Family {
    pub(super) name: String,
    pub(super) memory: MemoryKind,
    pub(super) kinds: BTreeMap<ResourceKind, Kind>,
    /// Types with one instance per pin, by name.
    pub(super) groups: BTreeMap<String, Arc<PeripheralType>>,
    /// Other instances, by name.
    pub(super) instances: BTreeMap<String, FamilyInstance>,
}

/// Place of the images of the chips of a family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MemoryKind {
    /// Process of the host: the chips have no memory nodes.
    Host,
    Flash,
}

/// Named instance of a family.
#[derive(Debug)]
pub(super) struct FamilyInstance {
    pub(super) peripheral: Arc<PeripheralType>,
    pub(super) options: Options,
}

/// Declarations of an instance.
#[derive(Debug)]
pub(super) enum Options {
    /// The same on every chip.
    Plain(Declared),
    /// By variant, of which a chip picks one.
    Variants(BTreeMap<String, Declared>),
}

/// Options of one declaration of an instance.
#[derive(Debug)]
pub(super) struct Declared {
    pub(super) options: Vec<SlotOption>,
    /// Number of the timer that the instance is a channel of.
    pub(super) timer: Option<i64>,
    /// Of the name of the node.
    pub(super) span: Option<Span>,
}

/// Resource that a slot accepts.
#[derive(Debug)]
pub(super) struct SlotOption {
    /// Index of the slot in the type.
    pub(super) slot: usize,
    pub(super) kind: ResourceKind,
    pub(super) place: Place,
    /// Of the name of the resource.
    pub(super) span: Option<Span>,
}

const MEMORY_KINDS: [(&str, MemoryKind); 2] =
    [("host", MemoryKind::Host), ("flash", MemoryKind::Flash)];

/// Returns the resource kind that a node or a `with` entry names.
pub(super) fn resource_kind(word: &str) -> Option<ResourceKind> {
    match word {
        "pin" => Some(ResourceKind::Pin),
        "dma" => Some(ResourceKind::Dma),
        _ => None,
    }
}

/// Reads a `family` node; `None` when it has an error.
pub(super) fn read(reader: &mut Reader<'_>, node: &Node, types: &Declarations) -> Option<Family> {
    let errors = reader.error_count();
    let name = reader
        .arguments(node)
        .and_then(|[value]| reader.identifier(value));
    reader.properties(node, &["memory"]);
    let memory = reader.required(node, "memory");
    let memory = memory.and_then(|value| reader.keyword(&value, &MEMORY_KINDS));
    let mut builder = Builder {
        types,
        kinds: BTreeMap::new(),
        first_instance: None,
        groups: BTreeMap::new(),
        instances: BTreeMap::new(),
    };
    for child in node.children() {
        builder.child(reader, child);
    }
    builder.check_group_names(reader);
    if reader.error_count() > errors {
        return None;
    }
    let kinds = builder.kinds.into_iter();
    Some(Family {
        name: name?,
        memory: memory?,
        kinds: kinds.filter_map(|(k, v)| Some((k, v?))).collect(),
        groups: builder.groups,
        instances: builder
            .instances
            .into_iter()
            .map(|(k, v)| (k, v.0))
            .collect(),
    })
}

struct Builder<'n> {
    types: &'n Declarations,
    /// `None` for a node with an error.
    kinds: BTreeMap<ResourceKind, Option<Kind>>,
    /// Type of the first instance or pin group.
    first_instance: Option<&'n str>,
    groups: BTreeMap<String, Arc<PeripheralType>>,
    /// With the place of the name.
    instances: BTreeMap<String, (FamilyInstance, Option<Span>)>,
}

impl<'n> Builder<'n> {
    fn child(&mut self, reader: &mut Reader<'_>, node: &'n Node) {
        let name = node.name().value.as_str();
        if let Some(kind) = resource_kind(name) {
            if let Some(known) = self.kinds.get_mut(&kind) {
                reader.duplicate_node(node);
                // Which of the two counts is not known.
                *known = None;
                return;
            }
            if let Some(first) = self.first_instance {
                let headline = format!("Invalid order of {name}, expected before {first}");
                reader.node_error(node, SCHEMA, headline);
            }
            let read = resource::read(reader, node, kind);
            self.kinds.insert(kind, read);
            return;
        }
        self.first_instance.get_or_insert(name);
        let Some(declaration) = self.types.get(name) else {
            let headline = format!("Unknown peripheral type {}", nf_kdl::Shown(name));
            reader.node_error(node, REFERENCE, headline);
            return;
        };
        if node.args().next().is_none() {
            self.group(reader, node, &declaration.peripheral);
        } else {
            self.instance(reader, node, declaration);
        }
    }

    fn group(&mut self, reader: &mut Reader<'_>, node: &Node, peripheral: &Arc<PeripheralType>) {
        let name = &peripheral.name;
        reader.properties(node, &[]);
        reader.children(node, &[]);
        if self.groups.contains_key(name) {
            reader.duplicate(node.name().span, "pin group", name);
            return;
        }
        if self.has_instances(name) {
            let headline = format!("Invalid pin group of {name}, type has instances");
            reader.node_error(node, HARDWARE, headline);
        }
        match &peripheral.slots[..] {
            [slot] if slot.kind == ResourceKind::Pin => {
                if !self.kinds.contains_key(&ResourceKind::Pin) {
                    let headline = "Missing node pin".to_owned();
                    reader.node_error(node, SCHEMA, headline);
                }
            }
            _ => {
                let headline =
                    format!("Invalid pin group of {name}, expected type with one pin slot");
                reader.node_error(node, HARDWARE, headline);
                return;
            }
        }
        self.groups.insert(name.clone(), Arc::clone(peripheral));
    }

    fn has_instances(&self, peripheral: &str) -> bool {
        let mut instances = self.instances.values();
        instances.any(|(instance, _)| instance.peripheral.name == peripheral)
    }

    fn instance(
        &mut self,
        reader: &mut Reader<'_>,
        node: &'n Node,
        declaration: &peripheral::Declaration,
    ) {
        let peripheral = &declaration.peripheral;
        if self.groups.contains_key(&peripheral.name) {
            let headline = format!(
                "Invalid instance of {0}, type has pin group",
                peripheral.name
            );
            reader.node_error(node, HARDWARE, headline);
            return;
        }
        let errors = reader.error_count();
        let arguments: Vec<&Spanned<Value>> = node.args().collect();
        let Some((tag, storage)) = arguments.split_first() else {
            return;
        };
        let name = reader.identifier(tag);
        check_storage(reader, storage);
        reader.properties(node, &["variant"]);
        let variant = property(node, "variant");
        let variant_name = variant.as_ref().and_then(|value| reader.identifier(value));
        let options = self.options(reader, node, peripheral, &show(&tag.value));
        let mut timer = None;
        if let Some(numbering) = declaration.numbering
            && reader.error_count() == errors
        {
            let unit = unit_number(reader, tag, storage, numbering);
            timer = unit.filter(|_| numbering.is_shared);
        }
        let Some(name) = name else { return };
        if variant.is_some() && variant_name.is_none() {
            return;
        }
        let options = Declared {
            options,
            timer,
            span: node.name().span,
        };
        self.add(reader, node, peripheral, &name, variant_name, options);
    }

    /// Adds a declaration of the instance `name`.
    fn add(
        &mut self,
        reader: &mut Reader<'_>,
        node: &Node,
        peripheral: &Arc<PeripheralType>,
        name: &str,
        variant: Option<String>,
        options: Declared,
    ) {
        let Some((known, _)) = self.instances.get_mut(name) else {
            let options = match variant {
                None => Options::Plain(options),
                Some(variant) => Options::Variants(BTreeMap::from([(variant, options)])),
            };
            let instance = FamilyInstance {
                peripheral: Arc::clone(peripheral),
                options,
            };
            let span = node.args().next().and_then(|value| value.span);
            self.instances.insert(name.to_owned(), (instance, span));
            return;
        };
        match (&mut known.options, variant) {
            (Options::Plain(_), None) => {
                reader.duplicate(node.name().span, "instance", name);
            }
            (Options::Plain(_), Some(_)) | (Options::Variants(_), None) => {
                let headline = format!("Missing variant of {name} in one of its declarations");
                reader.node_error(node, HARDWARE, headline);
            }
            (Options::Variants(variants), Some(variant)) => {
                if known.peripheral.name != peripheral.name {
                    let headline = format!(
                        "Invalid type {} of {name}, expected {}",
                        peripheral.name, known.peripheral.name
                    );
                    reader.node_error(node, HARDWARE, headline);
                    return;
                }
                match variants.entry(variant) {
                    Entry::Vacant(entry) => drop(entry.insert(options)),
                    Entry::Occupied(entry) => {
                        let headline = format!("Duplicate variant {} of {name}", entry.key());
                        reader.node_error(node, NAME, headline);
                    }
                }
            }
        }
    }

    fn options(
        &self,
        reader: &mut Reader<'_>,
        node: &Node,
        peripheral: &PeripheralType,
        tag: &str,
    ) -> Vec<SlotOption> {
        let errors = reader.error_count();
        let mut options = Vec::new();
        // Attribute by slot and resource.
        let mut attributes = BTreeMap::new();
        for child in node.children() {
            let Some((option, attribute)) = self.option(reader, child, peripheral, tag) else {
                continue;
            };
            let key = match option.place {
                Place::None => (option.slot, None),
                Place::Member { unit, member } => (option.slot, Some((unit, member))),
            };
            // The firmware takes the first of them. A plain repeat is valid.
            if *attributes.entry(key).or_insert(attribute) != attribute {
                let resource = child.args().next().map(|value| show(&value.value));
                let slot = &child.name().value;
                let headline = format!(
                    "Conflicting option {} of {slot}",
                    resource.unwrap_or_default()
                );
                reader.error(option.span, HARDWARE, headline);
            }
            options.push(option);
        }
        let count = node.children().len();
        if count > MAX_OPTIONS {
            let headline =
                format!("Invalid instance {tag}, {count} options, expected at most {MAX_OPTIONS}");
            reader.node_error(node, HARDWARE, headline);
        }
        if reader.error_count() == errors {
            for (index, slot) in peripheral.slots.iter().enumerate() {
                // The options of a kind with an error are not read.
                let is_read = !matches!(self.kinds.get(&slot.kind), Some(None));
                if is_read && !options.iter().any(|option| option.slot == index) {
                    let headline = format!("Missing option of slot {} in {tag}", slot.name);
                    reader.node_error(node, HARDWARE, headline);
                }
            }
        }
        options
    }

    /// Reads an option with its attribute, the value that the driver gets.
    fn option(
        &self,
        reader: &mut Reader<'_>,
        node: &Node,
        peripheral: &PeripheralType,
        tag: &str,
    ) -> Option<(SlotOption, Attribute)> {
        let name = node.name().value.as_str();
        let slots = &peripheral.slots;
        let Some(slot) = slots.iter().position(|slot| slot.name == name) else {
            let headline = format!(
                "Unknown slot {} of {}",
                nf_kdl::Shown(name),
                peripheral.name
            );
            reader.node_error(node, HARDWARE, headline);
            return None;
        };
        reader.children(node, &[]);
        let [value] = reader.arguments(node)?;
        let resource = reader.text(value)?;
        let kind = slots[slot].kind;
        let Some(suffix) = resource
            .strip_prefix(kind.as_str())
            .filter(|suffix| suffix.starts_with('_'))
        else {
            let shown = show(&value.value);
            let headline = format!("Invalid resource {shown} in slot {name} of {tag}");
            reader.error(value.span, HARDWARE, headline);
            return None;
        };
        let resources = match self.kinds.get(&kind) {
            Some(Some(resources)) => Some(resources),
            // The node of the kind has an error, so its resources are not known.
            Some(None) => return None,
            None => None,
        };
        let found =
            resources.and_then(|resources| Some((resources.class, resources.find(suffix)?)));
        let Some((class, place)) = found else {
            let headline = format!("Unknown resource {}", show(&value.value));
            reader.error(value.span, REFERENCE, headline);
            return None;
        };
        let attribute = attribute(reader, node, class, place)?;
        let option = SlotOption {
            slot,
            kind,
            place,
            span: value.span,
        };
        Some((option, attribute))
    }

    /// Checks that no instance has the name of an instance of a pin group.
    fn check_group_names(&self, reader: &mut Reader<'_>) {
        let Some(Some(pins)) = self.kinds.get(&ResourceKind::Pin) else {
            return;
        };
        for (name, (_, span)) in &self.instances {
            let mut groups = self.groups.keys();
            let is_member = |group: &String| {
                let place = name
                    .strip_prefix(group)
                    .and_then(|suffix| pins.find(suffix));
                matches!(place, Some(Place::Member { .. }))
            };
            if groups.any(is_member) {
                reader.duplicate(*span, "instance", name);
            }
        }
    }
}

/// Properties of an option.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attribute {
    None,
    Pin { function: i64, complementary: bool },
    Dma { channel: i64 },
}

fn attribute(
    reader: &mut Reader<'_>,
    node: &Node,
    class: Class,
    place: Place,
) -> Option<Attribute> {
    match (place, class) {
        (Place::None, _) => {
            reader.properties(node, &[]);
            Some(Attribute::None)
        }
        (Place::Member { .. }, Class::Pin) => {
            reader.properties(node, &["af", "complementary"]);
            let complementary = match property(node, "complementary") {
                Some(value) => {
                    reader.required(node, "af");
                    reader.bool(&value)?
                }
                None => false,
            };
            // A pin without alternate function has the attribute 0 as well.
            let function = match property(node, "af") {
                Some(value) => reader.integer_within("af", &value, 0, MAX_FUNCTION)?,
                None => 0,
            };
            Some(Attribute::Pin {
                function,
                complementary,
            })
        }
        (Place::Member { .. }, Class::Dma { channels }) => {
            reader.properties(node, &["channel"]);
            let value = reader.required(node, "channel")?;
            let channel = reader.integer_within("channel", &value, 0, channels - 1)?;
            Some(Attribute::Dma { channel })
        }
    }
}

/// Checks the arguments that the driver of an instance gets.
fn check_storage(reader: &mut Reader<'_>, storage: &[&Spanned<Value>]) {
    for value in storage {
        reader.parse("storage argument", value, |value| match value {
            Value::Integer(_) => integer(value).filter(|n| *n >= 0).map(|_| ()),
            _ => identifier(value).map(|_| ()),
        });
    }
}

/// Reads the number of the hardware unit of an instance.
fn unit_number(
    reader: &mut Reader<'_>,
    tag: &Spanned<Value>,
    storage: &[&Spanned<Value>],
    numbering: peripheral::Numbering,
) -> Option<i64> {
    let name = show(&tag.value);
    let first = numbering.first;
    let Some(value) = storage.get(numbering.storage) else {
        let headline = format!(
            "Missing unit of {name}, expected storage argument {}",
            numbering.storage + 1
        );
        reader.error(tag.span, HARDWARE, headline);
        return None;
    };
    let unit = integer(&value.value).filter(|unit| *unit >= first);
    if unit.is_none() {
        let shown = show(&value.value);
        let headline = format!("Invalid unit {shown} of {name}, expected int from {first}");
        reader.error(value.span, HARDWARE, headline);
    }
    unit
}
