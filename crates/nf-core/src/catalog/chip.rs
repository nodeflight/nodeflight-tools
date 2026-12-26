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

//! Chip descriptions, `.nfchip`.

use std::collections::{BTreeMap, BTreeSet};

use nf_kdl::{Node, Span, Spanned, Value};

use super::family::{self, Family, Options, SlotOption, resource_kind};
use super::hardware::{Hardware, Instance, Resource};
use super::memory;
use super::peripheral::{Declarations, ResourceKind};
use super::resource::{Kind, Place};
use crate::diagnostic::Diagnostic;
use crate::format::Format;
use crate::reader::{HARDWARE, Location, NAME, ParsedFile, REFERENCE, Reader, show};

/// Longest name of a resource, in bytes: the buffer of the firmware.
const MAX_RESOURCE_NAME: usize = 15;
/// Resources of the kinds of a chip, together: the firmware keeps one bit for
/// each, with a 16-bit index.
const MAX_CLAIMS: u64 = 65536;

/// Family with the chips of a file.
#[derive(Debug)]
pub(super) struct ChipFile {
    family: Family,
    /// With the place of the name.
    chips: BTreeMap<String, (Location, Chip)>,
}

/// What a chip has of its family.
#[derive(Debug, Default)]
struct Chip {
    /// Units per kind, sorted.
    units: BTreeMap<ResourceKind, Vec<usize>>,
    /// Units of `pin` per type with a pin group.
    groups: BTreeMap<String, Vec<(usize, Option<Span>)>>,
    /// Names of the other instances, each with its variant.
    instances: BTreeMap<String, Option<String>>,
}

/// Reads a chip description. The peripheral types are those of the catalog.
pub(super) fn read(
    file: &ParsedFile<'_>,
    types: &Declarations,
    errors: &mut Vec<Diagnostic>,
) -> Option<ChipFile> {
    file.read(Format::Chip, errors, |reader, header, nodes| {
        let mut family_node = None;
        let mut chip_nodes = Vec::new();
        for node in nodes {
            match node.name().value.as_str() {
                "family" if family_node.is_some() => reader.duplicate_node(node),
                "family" => family_node = Some(node),
                "chip" => chip_nodes.push(node),
                _ => reader.unknown_node(node),
            }
        }
        if family_node.is_none() {
            reader.missing_node(header, "family");
        }
        let family = family_node.and_then(|node| family::read(reader, node, types));
        let mut chips = BTreeMap::new();
        for node in chip_nodes {
            let argument = reader.arguments(node).map(|[value]| value);
            let name = argument.and_then(|value| reader.identifier(value));
            reader.properties(node, &["family"]);
            let of = reader.required(node, "family");
            let name = name.filter(|name| {
                let is_new = !chips.contains_key(name);
                if !is_new {
                    reader.duplicate(node.name().span, "chip", name);
                }
                is_new
            });
            // Without the family, the content of its chips has no meaning.
            let (Some(name), Some(argument), Some(of), Some(family)) =
                (name, argument, of, &family)
            else {
                continue;
            };
            if of.value.as_text().as_deref() != Some(family.name.as_str()) {
                let headline = format!("Unknown family {}", show(&of.value));
                reader.error(of.span, REFERENCE, headline);
            }
            let chip = chip(reader, node, &name, family, types);
            chips.insert(name, (reader.location(argument), chip));
        }
        Some(ChipFile {
            family: family?,
            chips,
        })
    })
}

impl ChipFile {
    /// Returns the names of the chips with their places, sorted.
    pub(super) fn targets(&self) -> impl Iterator<Item = (&str, &Location)> {
        let chips = self.chips.iter();
        chips.map(|(name, (place, _))| (name.as_str(), place))
    }

    /// Returns the peripherals of the chip `target`.
    pub(super) fn hardware(&self, target: &str) -> Option<Hardware> {
        let (_, chip) = self.chips.get(target)?;
        let mut instances = BTreeMap::new();
        for (name, variant) in &chip.instances {
            let declared = &self.family.instances[name];
            let mut accepted = vec![Vec::new(); declared.peripheral.slots.len()];
            for option in declared.options.pick(variant.as_deref())? {
                let resource = self.family.kinds[&option.kind].resource(option.place);
                accepted[option.slot].push(resource);
            }
            let instance = Instance::new(declared.peripheral.clone(), accepted);
            instances.insert(name.clone(), instance);
        }
        for (name, units) in &chip.groups {
            let peripheral = &self.family.groups[name];
            let pins = &self.family.kinds[&ResourceKind::Pin];
            for (unit, _) in units {
                for member in 0..pins.units[*unit].members {
                    let pin = Resource::Claimed(pins.name(*unit, member));
                    let instance = Instance::new(peripheral.clone(), vec![vec![pin]]);
                    instances.insert(name.clone() + &pins.suffix(*unit, member), instance);
                }
            }
        }
        Some(Hardware {
            target: target.to_owned(),
            instances,
        })
    }
}

impl Options {
    /// Returns the declaration of a variant, or the only one for `None`.
    fn pick(&self, variant: Option<&str>) -> Option<&[SlotOption]> {
        match (self, variant) {
            (Self::Plain(options), None) => Some(options),
            (Self::Variants(variants), Some(variant)) => variants.get(variant).map(Vec::as_slice),
            _ => None,
        }
    }
}

/// Reads the content of a chip.
fn chip(
    reader: &mut Reader<'_>,
    node: &Node,
    name: &str,
    family: &Family,
    types: &Declarations,
) -> Chip {
    let errors = reader.error_count();
    reader.children(node, &["with", "flash", "ram"]);
    let mut chip = Chip::default();
    for child in node.children() {
        if child.name().value.as_str() == "with" {
            chip.with(reader, child, family, types);
        }
    }
    for units in chip.units.values_mut() {
        units.sort_unstable();
    }
    // A unit or an instance that is missing by an error has no further ones.
    if reader.error_count() == errors {
        chip.check(reader, node, name, family);
    }
    memory::check(reader, node, name, family.memory);
    chip
}

impl Chip {
    fn with(
        &mut self,
        reader: &mut Reader<'_>,
        node: &Node,
        family: &Family,
        types: &Declarations,
    ) {
        reader.children(node, &[]);
        let arguments = reader.argument_list(node);
        let Some((what, values)) = arguments.split_first() else {
            return;
        };
        let shown = show(&what.value);
        let Some(word) = what.value.as_text() else {
            reader.invalid("name", what);
            return;
        };
        if let Some(kind) = resource_kind(&word) {
            reader.properties(node, &[]);
            let Some(units) = family.kinds.get(&kind) else {
                let headline = format!("Unknown resource kind {word}");
                reader.error(what.span, REFERENCE, headline);
                return;
            };
            let selected = self.units.entry(kind).or_default();
            for value in values {
                if let Some(unit) = select(reader, units, value, |u| selected.contains(&u), &word) {
                    selected.push(unit);
                }
            }
        } else if !types.contains_key(&*word) {
            let headline = format!("Unknown peripheral type {shown}");
            reader.error(what.span, REFERENCE, headline);
        } else if family.groups.contains_key(&*word) {
            reader.properties(node, &[]);
            let pins = &family.kinds[&ResourceKind::Pin];
            let selected = self.groups.entry(word.into_owned()).or_default();
            for value in values {
                let is_selected = |unit| selected.iter().any(|(u, _)| *u == unit);
                if let Some(unit) = select(reader, pins, value, is_selected, &shown) {
                    selected.push((unit, value.span));
                }
            }
        } else {
            for value in values {
                let name = value.value.as_text();
                let Some(name) = name else {
                    reader.invalid("name", value);
                    continue;
                };
                self.instance(reader, family, &word, &name, value.span, None);
            }
            for (key, value) in node.props() {
                let name = key.value.as_str();
                self.instance(reader, family, &word, name, key.span, Some(value));
            }
        }
    }

    /// Adds the instance `name` of the type `peripheral`.
    fn instance(
        &mut self,
        reader: &mut Reader<'_>,
        family: &Family,
        peripheral: &str,
        name: &str,
        span: Option<Span>,
        variant: Option<&Spanned<Value>>,
    ) {
        let declared = family.instances.get(name);
        let Some(declared) = declared.filter(|i| i.peripheral.name == peripheral) else {
            let headline = format!("Unknown instance {} of {peripheral}", nf_kdl::Shown(name));
            reader.error(span, REFERENCE, headline);
            return;
        };
        if self.instances.contains_key(name) {
            reader.duplicate(span, "instance", name);
            return;
        }
        let picked = match (&declared.options, variant) {
            (Options::Plain(_), None) => None,
            (Options::Plain(_), Some(value)) => {
                let shown = show(&value.value);
                let headline = format!("Unexpected variant {shown} of {name}");
                reader.error(span, HARDWARE, headline);
                return;
            }
            (Options::Variants(_), None) => {
                reader.error(span, HARDWARE, format!("Missing variant of {name}"));
                return;
            }
            (Options::Variants(variants), Some(value)) => {
                let variant = value.value.as_text().map(|text| text.into_owned());
                let Some(variant) = variant.filter(|v| variants.contains_key(v)) else {
                    let shown = show(&value.value);
                    let headline = format!("Unknown variant {shown} of {name}");
                    reader.error(span, REFERENCE, headline);
                    return;
                };
                Some(variant)
            }
        };
        self.instances.insert(name.to_owned(), picked);
    }

    /// Checks that the chip has every resource of its instances, and the
    /// limits of the firmware.
    fn check(&self, reader: &mut Reader<'_>, node: &Node, name: &str, family: &Family) {
        let has = |kind, unit| {
            let units: Option<&Vec<usize>> = self.units.get(&kind);
            units.is_some_and(|units| units.contains(&unit))
        };
        for (group, units) in &self.groups {
            for (unit, span) in units {
                if !has(ResourceKind::Pin, *unit) {
                    let unit = &family.kinds[&ResourceKind::Pin].units[*unit].name;
                    let shown = if unit.is_empty() { "\"\"" } else { unit };
                    let headline = format!("Unknown unit {shown} of {group} on chip {name}");
                    reader.error(*span, HARDWARE, headline);
                }
            }
        }
        // One error per unit, or for a kind of which the chip has nothing.
        let mut reported = BTreeSet::new();
        for (instance, variant) in &self.instances {
            let options = family.instances[instance].options.pick(variant.as_deref());
            for option in options.unwrap_or_default() {
                let missing = match option.place {
                    _ if !self.units.contains_key(&option.kind) => (option.kind, None),
                    Place::Member { unit, .. } if !has(option.kind, unit) => {
                        (option.kind, Some(unit))
                    }
                    Place::None | Place::Member { .. } => continue,
                };
                let resource = family.kinds[&option.kind].resource(option.place);
                if reported.insert(missing) {
                    let headline =
                        format!("Unknown resource {resource} of {instance} on chip {name}");
                    reader.error(option.span, HARDWARE, headline);
                }
            }
        }
        self.check_limits(reader, node, name, family);
    }

    fn check_limits(&self, reader: &mut Reader<'_>, node: &Node, name: &str, family: &Family) {
        let mut claims = 0;
        for (kind, units) in &self.units {
            let kind = &family.kinds[kind];
            claims += kind.members();
            if let Some((first, second)) = kind.disorder(units) {
                let headline =
                    format!("Invalid resource order of chip {name}, {first} before {second}");
                reader.node_error(node, HARDWARE, headline);
            }
            let last = units
                .iter()
                .map(|u| kind.name(*u, kind.units[*u].members - 1));
            for resource in last.filter(|name| name.len() > MAX_RESOURCE_NAME) {
                let headline = format!(
                    "Invalid resource name {resource}, expected at most {MAX_RESOURCE_NAME} bytes"
                );
                reader.node_error(node, HARDWARE, headline);
            }
        }
        if claims > MAX_CLAIMS {
            let headline = format!(
                "Invalid resources of chip {name}, {claims} claims, expected at most {MAX_CLAIMS}"
            );
            reader.node_error(node, HARDWARE, headline);
        }
    }
}

/// Finds the unit that a `with` node names, and reports a repeated one.
fn select(
    reader: &mut Reader<'_>,
    kind: &Kind,
    value: &Spanned<Value>,
    is_selected: impl Fn(usize) -> bool,
    owner: &str,
) -> Option<usize> {
    let unit = kind.unit(reader, value, owner)?;
    if is_selected(unit) {
        let headline = format!("Duplicate unit {} of {owner}", show(&value.value));
        reader.error(value.span, NAME, headline);
        return None;
    }
    Some(unit)
}
