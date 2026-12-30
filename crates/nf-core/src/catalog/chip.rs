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

use super::family::{self, Declared, Family, Options, resource_kind};
use super::hardware::{Hardware, Instance, Resource, Shared};
use super::memory::{self, Flash};
use super::peripheral::{Declarations, Edges, ResourceKind};
use super::resource::{self, Members, Place};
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
    /// Members per unit of a kind, by the index of the unit in the family.
    units: BTreeMap<ResourceKind, BTreeMap<usize, Members>>,
    /// Units of `pin` per type with a pin group.
    groups: BTreeMap<String, Vec<(usize, Option<Span>)>>,
    /// Names of the other instances, each with its variant.
    instances: BTreeMap<String, Option<String>>,
    flash: Option<Flash>,
}

/// Relation of a resource of the family to a chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    Present,
    /// The chip has the unit with fewer members.
    Beyond,
    /// The chip lacks the unit, or for `None` the kind.
    Missing(Option<usize>),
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
            let options = declared.options.pick(variant.as_deref())?;
            for option in &options.options {
                let presence = chip.presence(&self.family, option.kind, option.place);
                if presence == Presence::Present {
                    let resource = self.family.kinds[&option.kind].resource(option.place);
                    accepted[option.slot].push(resource);
                }
            }
            let shared = match (options.timer, declared.peripheral.edges) {
                (Some(timer), _) => Shared::Timer(timer),
                (None, Edges::AtMost(count)) => Shared::EdgeInterrupts(count),
                // Only the pin of a group is known.
                (None, Edges::PerMember | Edges::Free) => Shared::None,
            };
            let instance = Instance::new(declared.peripheral.clone(), accepted, shared);
            instances.insert(name.clone(), instance);
        }
        for (name, units) in &chip.groups {
            let peripheral = &self.family.groups[name];
            let pins = &self.family.kinds[&ResourceKind::Pin];
            for (unit, _) in units {
                let members = chip.units.get(&ResourceKind::Pin)?.get(unit)?;
                for member in 0..members.count(&pins.units[*unit]) {
                    let pin = Resource::Claimed(pins.name(*unit, member));
                    let shared = match peripheral.edges {
                        Edges::Free => Shared::None,
                        Edges::PerMember => Shared::EdgeInterrupt(member),
                        Edges::AtMost(count) => Shared::EdgeInterrupts(count),
                    };
                    let instance = Instance::new(peripheral.clone(), vec![vec![pin]], shared);
                    instances.insert(name.clone() + &pins.suffix(*unit, member), instance);
                }
            }
        }
        Some(Hardware {
            target: target.to_owned(),
            instances,
            flash: chip.flash.clone(),
        })
    }
}

impl Options {
    /// Returns the declaration of a variant, or the only one for `None`.
    fn pick(&self, variant: Option<&str>) -> Option<&Declared> {
        match (self, variant) {
            (Self::Plain(options), None) => Some(options),
            (Self::Variants(variants), Some(variant)) => variants.get(variant),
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
    // A unit or an instance that is missing by an error has no further ones.
    if reader.error_count() == errors {
        chip.check(reader, node, name, family);
    }
    chip.flash = memory::read(reader, node, name, family.memory);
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
            reader.properties(node, &["members"]);
            let Some(resources) = family.kinds.get(&kind) else {
                let headline = format!("Unknown resource kind {word}");
                reader.error(what.span, REFERENCE, headline);
                return;
            };
            let units = values.iter();
            let units: Vec<Option<usize>> = units
                .map(|value| resources.unit(reader, value, &word))
                .collect();
            let members = resource::read_members(reader, node, resources, &units);
            // Without a valid count the chip has an error, so the number is
            // not used.
            let members = members.unwrap_or(Members::All);
            let selected = self.units.entry(kind).or_default();
            for (value, unit) in values.iter().zip(units) {
                let Some(unit) = unit else { continue };
                if selected.insert(unit, members).is_some() {
                    duplicate_unit(reader, value, &word);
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
                let Some(unit) = pins.unit(reader, value, &shown) else {
                    continue;
                };
                if selected.iter().any(|(known, _)| *known == unit) {
                    duplicate_unit(reader, value, &shown);
                } else {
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

    /// Returns whether the chip has the resource of `kind` at `place`.
    fn presence(&self, family: &Family, kind: ResourceKind, place: Place) -> Presence {
        let Some(units) = self.units.get(&kind) else {
            return Presence::Missing(None);
        };
        let Place::Member { unit, member } = place else {
            return Presence::Present;
        };
        match units.get(&unit) {
            None => Presence::Missing(Some(unit)),
            Some(members) if member < members.count(&family.kinds[&kind].units[unit]) => {
                Presence::Present
            }
            Some(_) => Presence::Beyond,
        }
    }

    /// Checks that the chip has the units of its instances and a resource for
    /// each of their slots, and the limits of the firmware.
    fn check(&self, reader: &mut Reader<'_>, node: &Node, name: &str, family: &Family) {
        let pins = self.units.get(&ResourceKind::Pin);
        for (group, units) in &self.groups {
            for (unit, span) in units {
                if !pins.is_some_and(|pins| pins.contains_key(unit)) {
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
            let of_family = &family.instances[instance];
            let Some(declared) = of_family.options.pick(variant.as_deref()) else {
                continue;
            };
            // Every slot has an option in the family, so one that stays set has
            // only options beyond the members.
            let mut beyond = vec![true; of_family.peripheral.slots.len()];
            for option in &declared.options {
                let presence = self.presence(family, option.kind, option.place);
                beyond[option.slot] &= presence == Presence::Beyond;
                let Presence::Missing(unit) = presence else {
                    continue;
                };
                let resource = family.kinds[&option.kind].resource(option.place);
                if reported.insert((option.kind, unit)) {
                    let headline =
                        format!("Unknown resource {resource} of {instance} on chip {name}");
                    reader.error(option.span, HARDWARE, headline);
                }
            }
            let slots = of_family.peripheral.slots.iter().zip(beyond);
            for (slot, _) in slots.filter(|(_, is_beyond)| *is_beyond) {
                let headline = format!(
                    "Missing option of arg {} in {instance} on chip {name}: every {} beyond members",
                    slot.name,
                    slot.kind.as_str()
                );
                reader.error(declared.span, HARDWARE, headline);
            }
        }
        self.check_limits(reader, node, name, family);
    }

    fn check_limits(&self, reader: &mut Reader<'_>, node: &Node, name: &str, family: &Family) {
        let mut claims = 0;
        for (kind, units) in &self.units {
            let kind = &family.kinds[kind];
            // The firmware keeps the bits of the members beyond a limit.
            claims += kind.members();
            if let Some((first, second)) = kind.disorder(units) {
                let headline =
                    format!("Invalid resource order of chip {name}, {first} before {second}");
                reader.node_error(node, HARDWARE, headline);
            }
            let last = units
                .iter()
                .map(|(unit, members)| kind.name(*unit, members.count(&kind.units[*unit]) - 1));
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

/// Reports a unit that `with` nodes name twice.
fn duplicate_unit(reader: &mut Reader<'_>, value: &Spanned<Value>, owner: &str) {
    let headline = format!("Duplicate unit {} of {owner}", show(&value.value));
    reader.error(value.span, NAME, headline);
}
