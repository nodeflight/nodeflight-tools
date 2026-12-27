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

//! Resources of a chip family: the `pin` and `dma` nodes of `.nfchip` files.

use nf_kdl::{Node, Spanned, Value};

use super::hardware::Resource;
use super::peripheral::ResourceKind;
use crate::reader::{HARDWARE, NAME, REFERENCE, Reader, integer, property, show};

/// Members of a kind: the firmware numbers them with 16 bits and keeps one
/// number for no resource.
const MAX_MEMBERS: i64 = 65534;

/// Request channels of a DMA controller without `channels`: the values of the
/// 4-bit channel field of an STM32 stream.
const DEFAULT_CHANNELS: i64 = 16;
/// Limit of `channels` in the firmware build.
const MAX_CHANNELS: i64 = 256;

/// Characters between unit and member in a name. Braces, quotes and the
/// backslash would need escapes in the tables of the firmware.
const SEPARATORS: &str = "!#$%&()*+,-./:;<=>?@[]^_`|~";

/// Resource kind of a family. A resource is a member of a unit: a pin of a
/// port, a stream of a DMA controller.
#[derive(Debug)]
pub(super) struct Kind {
    pub(super) class: Class,
    template: Template,
    pub(super) units: Vec<Unit>,
}

/// [`ResourceKind`] with the data that only its nodes have.
#[derive(Debug, Clone, Copy)]
pub(super) enum Class {
    Pin,
    /// With the number of request channels of the controllers.
    Dma {
        channels: i64,
    },
}

impl Class {
    fn kind(self) -> ResourceKind {
        match self {
            Self::Pin => ResourceKind::Pin,
            Self::Dma { .. } => ResourceKind::Dma,
        }
    }
}

/// Unit of a [`Kind`].
#[derive(Debug)]
pub(super) struct Unit {
    /// One letter or digit; empty for the only unit of a kind whose names
    /// have none.
    pub(super) name: String,
    pub(super) members: u32,
}

/// Form of the resource names: `pin_{unit}{member:02}`.
#[derive(Debug)]
struct Template {
    unit: TemplateUnit,
    /// Least number of digits of the member.
    digits: usize,
}

#[derive(Debug)]
enum TemplateUnit {
    Absent,
    /// With the separator after the unit; may be empty.
    Named(String),
}

/// Resource by its position in the family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    None,
    Member { unit: usize, member: u32 },
}

impl Kind {
    /// Returns the name of a member without the prefix, from the `_` on.
    pub(super) fn suffix(&self, unit: usize, member: u32) -> String {
        let digits = self.template.digits;
        format!("{}{member:0digits$}", self.head(unit))
    }

    /// Returns the name of a member.
    pub(super) fn name(&self, unit: usize, member: u32) -> String {
        self.class.kind().as_str().to_owned() + &self.suffix(unit, member)
    }

    /// Returns the part of a name between the prefix and the member.
    fn head(&self, unit: usize) -> String {
        let separator = match &self.template.unit {
            TemplateUnit::Absent => "",
            TemplateUnit::Named(separator) => separator,
        };
        format!("_{}{separator}", self.units[unit].name)
    }

    /// Finds the resource with the name `<kind><suffix>`.
    pub(super) fn find(&self, suffix: &str) -> Option<Place> {
        if suffix == "_none" {
            return Some(Place::None);
        }
        (0..self.units.len()).find_map(|unit| {
            let member: u32 = suffix.strip_prefix(&self.head(unit))?.parse().ok()?;
            let is_member = member < self.units[unit].members;
            // The number of digits is part of the name.
            (is_member && self.suffix(unit, member) == suffix)
                .then_some(Place::Member { unit, member })
        })
    }

    /// Returns the resource at a place.
    pub(super) fn resource(&self, place: Place) -> Resource {
        match place {
            Place::None => Resource::None(self.class.kind()),
            Place::Member { unit, member } => Resource::Claimed(self.name(unit, member)),
        }
    }

    /// Returns the number of resources of the family.
    pub(super) fn members(&self) -> u64 {
        self.units.iter().map(|unit| u64::from(unit.members)).sum()
    }

    /// Returns the first two neighbours among the resources of `units`, which
    /// are sorted, whose names are not in ascending order.
    ///
    /// The firmware numbers the resources unit by unit, and hosts take the
    /// numbers for the order of the names.
    pub(super) fn disorder(&self, units: &[usize]) -> Option<(String, String)> {
        let mut last: Option<String> = None;
        for unit in units {
            let first = self.name(*unit, 0);
            if let Some(last) = last.filter(|last| *last >= first) {
                return Some((last, first));
            }
            let members = self.units[*unit].members;
            // Names of one length are in order; a longer one is not after
            // the last of the shorter ones.
            let limit = u32::try_from(self.template.digits).map_or(u32::MAX, |digits| {
                10_u32.checked_pow(digits).unwrap_or(u32::MAX)
            });
            if members > limit {
                return Some((self.name(*unit, limit - 1), self.name(*unit, limit)));
            }
            last = Some(self.name(*unit, members - 1));
        }
        let none = Resource::None(self.class.kind()).to_string();
        last.filter(|last| *last >= none).map(|last| (last, none))
    }

    /// Finds the unit that a value names, and reports a value that names none
    /// as a unit of `owner`.
    pub(super) fn unit(
        &self,
        reader: &mut Reader<'_>,
        value: &Spanned<Value>,
        owner: &str,
    ) -> Option<usize> {
        let name = unit_name(&value.value);
        let found = self
            .units
            .iter()
            .position(|u| Some(&u.name) == name.as_ref());
        if found.is_none() {
            let shown = show(&value.value);
            let headline = format!("Unknown unit {shown} of {owner}");
            reader.error(value.span, REFERENCE, headline);
        }
        found
    }
}

/// Reads a `pin` or `dma` node of a family.
pub(super) fn read(reader: &mut Reader<'_>, node: &Node, kind: ResourceKind) -> Option<Kind> {
    let errors = reader.error_count();
    let prefix = kind.as_str();
    reader.arguments::<0>(node);
    let allowed: &[&str] = match kind {
        ResourceKind::Pin => &["name"],
        ResourceKind::Dma => &["name", "channels"],
    };
    reader.properties(node, allowed);
    reader.children(node, &["units"]);
    let name = reader.required(node, "name");
    let template = name.and_then(|value| {
        reader.parse("name template", &value, |value| {
            Template::parse(prefix, &value.as_text()?)
        })
    });
    let class = match kind {
        ResourceKind::Pin => Some(Class::Pin),
        ResourceKind::Dma => channels(reader, node).map(|channels| Class::Dma { channels }),
    };
    if node.children().is_empty() {
        reader.missing_node(node, "units");
    }
    let mut units: Vec<Unit> = Vec::new();
    for child in node.children() {
        if child.name().value.as_str() == "units" {
            read_units(reader, child, prefix, &mut units);
        }
    }
    if reader.error_count() > errors {
        return None;
    }
    let kind = Kind {
        class: class?,
        template: template?,
        units,
    };
    match kind.template.unit {
        TemplateUnit::Absent if !matches!(&kind.units[..], [unit] if unit.name.is_empty()) => {
            let headline = format!(
                "Invalid units of {prefix}, expected one unit \"\" for name without {{unit}}"
            );
            reader.node_error(node, HARDWARE, headline);
        }
        TemplateUnit::Named(_) if kind.units.iter().any(|unit| unit.name.is_empty()) => {
            let headline = format!("Invalid unit \"\" of {prefix} for name with {{unit}}");
            reader.node_error(node, HARDWARE, headline);
        }
        _ => {}
    }
    let members = kind.members();
    if members > MAX_MEMBERS.unsigned_abs() {
        let headline =
            format!("Invalid units of {prefix}, {members} members, expected at most {MAX_MEMBERS}");
        reader.node_error(node, HARDWARE, headline);
    }
    (reader.error_count() == errors).then_some(kind)
}

/// Reads the number of request channels of a `dma` node.
fn channels(reader: &mut Reader<'_>, node: &Node) -> Option<i64> {
    match property(node, "channels") {
        Some(value) => reader.integer_within("channels", &value, 1, MAX_CHANNELS),
        None => Some(DEFAULT_CHANNELS),
    }
}

fn read_units(reader: &mut Reader<'_>, node: &Node, kind: &str, units: &mut Vec<Unit>) {
    reader.properties(node, &["members"]);
    reader.children(node, &[]);
    let members = reader.required(node, "members");
    let members =
        members.and_then(|value| reader.integer_within("members", &value, 1, MAX_MEMBERS));
    let members = members.and_then(|members| u32::try_from(members).ok());
    for value in reader.argument_list(node) {
        let Some(name) = reader.parse("unit", value, unit_name) else {
            continue;
        };
        if units.iter().any(|unit| unit.name == name) {
            let shown = show(&value.value);
            reader.error(
                value.span,
                NAME,
                format!("Duplicate unit {shown} of {kind}"),
            );
        }
        // An invalid count is an error, so the number is not used.
        let members = members.unwrap_or(1);
        units.push(Unit { name, members });
    }
}

/// Returns the name of a unit: one lowercase letter or digit, or an empty
/// string. A digit may be written as a number.
fn unit_name(value: &Value) -> Option<String> {
    if let Some(number) = integer(value) {
        return (0..=9).contains(&number).then(|| number.to_string());
    }
    let text = value.as_text()?;
    matches!(text.as_bytes(), [] | [b'a'..=b'z' | b'0'..=b'9']).then(|| text.into_owned())
}

impl Template {
    /// Parses `<prefix>_{unit}<separator>{member}` or `<prefix>_{member}`,
    /// with the member also as `{member:0<digits>}`.
    fn parse(prefix: &str, text: &str) -> Option<Self> {
        let rest = text.strip_prefix(prefix)?.strip_prefix('_')?;
        let (head, member) = rest.split_once("{member")?;
        let digits = match member.strip_suffix('}')? {
            "" => 1,
            digits => match digits.strip_prefix(":0")?.as_bytes() {
                [digit @ b'1'..=b'9'] => usize::from(digit - b'0'),
                _ => return None,
            },
        };
        let unit = match head.strip_prefix("{unit}") {
            None if head.is_empty() => TemplateUnit::Absent,
            None => return None,
            Some(separator) => {
                let mut characters = separator.chars();
                let valid = characters.next().is_none_or(|c| SEPARATORS.contains(c))
                    && characters.next().is_none();
                valid.then(|| TemplateUnit::Named(separator.to_owned()))?
            }
        };
        Some(Self { unit, digits })
    }
}
