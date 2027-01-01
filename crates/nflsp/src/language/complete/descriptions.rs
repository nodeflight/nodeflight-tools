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

//! Nodes and properties of the description files of the firmware.

use nf_core::catalog::{DisplayUnit, LinkType, Quantity, ResourceKind, ValueType};
use nf_core::format::Format;

use super::place::OpenNode;

/// Property with the words that it can have.
pub type Property = (&'static str, &'static [&'static str]);

const BOOL: &[&str] = &["#true", "#false"];
const INTERFACES: &[&str] = &["gpio", "serial", "pwm", "spi"];

/// Returns the nodes that a parent can have, `is_repeated` for those that it
/// can have more than once. `types` holds the names of the peripheral types.
pub fn nodes(format: Format, parents: &[&str], types: &[String]) -> Vec<(String, bool)> {
    const ONCE: bool = false;
    const REPEATED: bool = true;
    let fixed: &[(&str, bool)] = match (format, parents) {
        (Format::Modules, []) => &[("module", REPEATED)],
        (Format::Modules, ["module"]) => &[
            ("doc", ONCE),
            ("class", ONCE),
            ("warning", ONCE),
            ("symbol", REPEATED),
            ("arg", REPEATED),
            ("output", REPEATED),
        ],
        (Format::Symbols, []) => &[("symbol", REPEATED)],
        (Format::Symbols, ["symbol"]) => &[
            ("circle", REPEATED),
            ("rectangle", REPEATED),
            ("polygon", REPEATED),
            ("path", ONCE),
            ("bubble", ONCE),
            ("origin", ONCE),
            ("line", REPEATED),
            ("curve", REPEATED),
            ("text", REPEATED),
            ("param-name", ONCE),
            ("port", REPEATED),
        ],
        (Format::Symbols, ["symbol", "path"]) => &[("line", REPEATED), ("curve", REPEATED)],
        (Format::Units, []) => &[("unit", REPEATED)],
        (Format::Peripherals, []) => &[("peripheral", REPEATED)],
        (Format::Peripherals, ["peripheral"]) => &[
            ("doc", ONCE),
            ("unit", ONCE),
            ("edge", ONCE),
            ("arg", REPEATED),
        ],
        (Format::Modules, ["module", "arg" | "output"])
        | (Format::Units, ["unit"])
        | (Format::Peripherals, ["peripheral", "arg"]) => &[("doc", ONCE)],
        (Format::Chip, []) => &[("family", ONCE), ("chip", REPEATED)],
        (Format::Chip, ["family"]) => &[("pin", ONCE), ("dma", ONCE)],
        (Format::Chip, ["family", "pin" | "dma"]) => &[("units", REPEATED)],
        (Format::Chip, ["chip"]) => &[("with", REPEATED), ("flash", ONCE), ("ram", REPEATED)],
        (Format::Board, []) => &[
            ("name", ONCE),
            ("vendor", ONCE),
            ("target", ONCE),
            ("nfcp", REPEATED),
            ("log", REPEATED),
            ("disk", REPEATED),
            ("usb-msc", REPEATED),
            ("chain", ONCE),
        ],
        _ => &[],
    };
    let mut nodes: Vec<(String, bool)> = fixed
        .iter()
        .map(|(name, is_repeated)| ((*name).to_owned(), *is_repeated))
        .collect();
    if (format, parents) == (Format::Chip, &["family"]) {
        nodes.extend(types.iter().map(|name| (name.clone(), REPEATED)));
    }
    nodes
}

/// Returns the properties that a node can have.
pub fn properties(format: Format, parents: &[&str], node: &OpenNode) -> Vec<Property> {
    let name = node.name.as_str();
    let link_type = node.property("type").and_then(LinkType::parse);
    let is_bool = link_type == Some(LinkType::Value(ValueType::Bool));
    // An incomplete node without a type can become a number.
    let is_number = !is_bool && !matches!(link_type, Some(LinkType::Arming | LinkType::Heartbeat));
    // A vector has no limits and no `downsample`, so either excludes the other.
    let is_vector = node.property("size").is_some();
    let is_limited = ["min", "max", "downsample"]
        .iter()
        .any(|key| node.property(key).is_some());
    let can_have_size =
        !is_limited && matches!(link_type, None | Some(LinkType::Value(ValueType::Float)));
    // An incomplete node without a quantity can get the one that has units.
    let quantity = node.property("quantity").map(Quantity::parse);
    let can_have_unit = matches!(link_type, None | Some(LinkType::Value(ValueType::Float)))
        && quantity.is_none_or(|own| own.is_some_and(|own| DisplayUnit::fits(&own)));
    let mut properties: Vec<Property> = match (format, parents, name) {
        (Format::Modules, ["module"], "arg") => match node.property("kind") {
            Some("peripheral") => {
                let mut all: Vec<Property> = vec![
                    ("kind", KINDS),
                    ("type", &["gpio", "serial", "pwm", "spi", "any"]),
                ];
                match node.property("type") {
                    Some("pwm") => {
                        all.extend([("rate", &[][..]), ("factor", &[]), ("mode", &["capture"])]);
                    }
                    Some("gpio") => all.push(("edge", BOOL)),
                    _ => {}
                }
                all.push(("optional", BOOL));
                all
            }
            Some("scheduler") => {
                let mut all: Vec<Property> = vec![("kind", KINDS), ("dir", &["in", "out"])];
                // An incomplete node without a direction can become a source.
                if node.property("dir") != Some("in") {
                    all.push(("rate", &[]));
                }
                if node.property("dir") != Some("out") {
                    all.push(("any_stage", BOOL));
                }
                all.push(("optional", BOOL));
                all
            }
            Some("string") => {
                let mut all: Vec<Property> = vec![("kind", KINDS), ("instance", &[])];
                if node.property("instance").is_none() {
                    all.push(("optional", BOOL));
                }
                all
            }
            kind => {
                let is_const = kind == Some("const");
                let types: &[&str] = if is_const {
                    &ValueType::WORDS
                } else {
                    &LinkType::WORDS
                };
                let mut all = vec![("kind", KINDS), ("type", types)];
                all.extend(NUMBER);
                if is_const {
                    all.push(("default", if is_bool { BOOL } else { &[] }));
                }
                if kind == Some("link") {
                    all.push(("downsample", BOOL));
                    all.push(("size", &[]));
                    all.push(("list", &["0", "1"]));
                }
                all.push(("optional", BOOL));
                all
            }
        },
        (Format::Modules, ["module"], "output") => {
            let mut all: Vec<Property> = vec![("type", &LinkType::WORDS)];
            all.extend(NUMBER);
            all.push(("size", &[]));
            all
        }
        (Format::Modules, ["module"], "symbol") => vec![("when", &["param"])],
        (Format::Symbols, [], "symbol") => {
            vec![("width", &[]), ("height", &[]), ("stretch", BOOL)]
        }
        (Format::Symbols, ["symbol"], "circle" | "rectangle" | "bubble") => vec![("radius", &[])],
        (Format::Symbols, ["symbol"], "port") => {
            vec![("text", &[]), ("side", &["left", "top", "right", "bottom"])]
        }
        (Format::Units, [], "unit") => vec![("symbol", &[])],
        (Format::Peripherals, [], "peripheral") => vec![("type", INTERFACES)],
        (Format::Peripherals, ["peripheral"], "unit") => {
            vec![("storage", &[]), ("first", &[]), ("shared", BOOL)]
        }
        (Format::Peripherals, ["peripheral"], "edge") => {
            vec![("shared", &["member"]), ("max", &[])]
        }
        (Format::Peripherals, ["peripheral"], "arg") => vec![("kind", &["pin", "dma"])],
        (Format::Chip, [], "family") => vec![("memory", &["flash", "host"])],
        (Format::Chip, [], "chip") => vec![("family", &[])],
        (Format::Chip, ["family"], "pin") => vec![("name", &[])],
        (Format::Chip, ["family"], "dma") => vec![("name", &[]), ("channels", &[])],
        (Format::Chip, ["family", "pin" | "dma"], "units") => vec![("members", &[])],
        (Format::Chip, ["family"], _) => vec![("variant", &[])],
        (Format::Chip, ["family", _], slot) if slot.starts_with(ResourceKind::Pin.as_str()) => {
            vec![("af", &[]), ("complementary", BOOL)]
        }
        (Format::Chip, ["family", _], _) => vec![("channel", &[])],
        // Only a node with units takes `members`.
        (Format::Chip, ["chip"], "with") => match &node.arguments[..] {
            [kind, _, ..] if matches!(kind.as_str(), "pin" | "dma") => vec![("members", &[])],
            _ => Vec::new(),
        },
        (Format::Chip, ["chip"], "flash") => {
            vec![
                ("origin", &[]),
                ("size", &[]),
                ("sectors", &[]),
                ("l1conf", &[]),
            ]
        }
        (Format::Chip, ["chip"], "ram") => vec![("origin", &[]), ("size", &[])],
        (Format::Board, [], "disk") => vec![("kind", &["int", "sdcard"])],
        _ => Vec::new(),
    };
    if !is_number {
        properties.retain(|(key, _)| !matches!(*key, "quantity" | "min" | "max"));
    }
    if format == Format::Modules {
        properties.retain(|(key, _)| match *key {
            "size" => can_have_size,
            "unit" => can_have_unit,
            "min" | "max" | "downsample" => !is_vector,
            "list" => node.property("optional").is_none(),
            "optional" => node.property("list").is_none(),
            _ => true,
        });
    }
    properties
}

const KINDS: &[&str] = &["peripheral", "scheduler", "link", "const", "string"];
const NUMBER: [Property; 4] = [
    ("quantity", &[]),
    ("unit", &["Hz", "rpm"]),
    ("min", &[]),
    ("max", &[]),
];
