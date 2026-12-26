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

//! Board metadata, `.nfboard`.

use std::collections::BTreeSet;

use nf_kdl::{Node, Spanned, Value};

use crate::diagnostic::Diagnostic;
use crate::format::Format;
use crate::reader::{Location, ParsedFile, REFERENCE, Reader, SCHEMA};

/// Disk with the files of the firmware image. Every board has it.
const INTERNAL_DISK: &str = "int";

/// Description of a board with its deployment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub name: String,
    pub vendor: String,
    pub target: String,
    /// Peripheral tags of the NFCP ports.
    pub nfcp: Vec<String>,
    /// Peripheral tags of the log ports.
    pub log: Vec<String>,
    /// Names of the disks on SD cards. The disk `int` exists as well.
    pub sd_cards: BTreeSet<String>,
    /// Disks that the board offers over USB.
    pub usb_msc: Vec<String>,
    /// Device path of the netlist that the boot file includes.
    pub chain: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiskKind {
    Internal,
    SdCard,
}

const DISK_KINDS: [(&str, DiskKind); 2] =
    [("int", DiskKind::Internal), ("sdcard", DiskKind::SdCard)];

/// Reads board metadata, with the place of the target. The rules that involve
/// the boot file and the build of the deployment are not checked.
pub(super) fn read(
    file: &ParsedFile<'_>,
    errors: &mut Vec<Diagnostic>,
) -> Option<(Board, Location)> {
    file.read(Format::Board, errors, |reader, header, nodes| {
        let mut builder = Builder::default();
        for node in nodes {
            builder.node(reader, node);
        }
        builder.finish(reader, header)
    })
}

#[derive(Default)]
struct Builder<'n> {
    name: Option<&'n Spanned<Value>>,
    vendor: Option<&'n Spanned<Value>>,
    target: Option<&'n Spanned<Value>>,
    /// Single nodes that the file has, valid or not.
    seen: BTreeSet<&'n str>,
    nfcp: Vec<String>,
    log: Vec<String>,
    /// Names of the disks, valid or not.
    disks: BTreeSet<String>,
    sd_cards: BTreeSet<String>,
    usb_msc: Vec<(String, &'n Spanned<Value>)>,
    chain: Option<String>,
}

impl<'n> Builder<'n> {
    fn node(&mut self, reader: &mut Reader<'_>, node: &'n Node) {
        let name = node.name().value.as_str();
        let is_single = match name {
            "name" | "vendor" | "target" | "chain" => true,
            "nfcp" | "log" | "disk" | "usb-msc" => false,
            _ => {
                reader.unknown_node(node);
                return;
            }
        };
        if is_single && !self.seen.insert(name) {
            reader.duplicate_node(node);
        }
        reader.children(node, &[]);
        reader.properties(node, if name == "disk" { &["kind"] } else { &[] });
        let value = reader.arguments(node).map(|[value]| value);
        let text = value.and_then(|value| reader.text(value));
        if name == "disk" {
            self.disk(reader, node, value, text);
            return;
        }
        let (Some(value), Some(text)) = (value, text) else {
            return;
        };
        match name {
            "name" => self.name = Some(value),
            "vendor" => self.vendor = Some(value),
            "target" => self.target = Some(value),
            "nfcp" => self.nfcp.push(text),
            "log" => self.log.push(text),
            "usb-msc" => self.usb_msc.push((text, value)),
            _ => self.chain = Some(text),
        }
    }

    fn disk(
        &mut self,
        reader: &mut Reader<'_>,
        node: &Node,
        value: Option<&Spanned<Value>>,
        name: Option<String>,
    ) {
        let kind_value = reader.required(node, "kind");
        let kind = kind_value
            .as_ref()
            .and_then(|value| reader.keyword(value, &DISK_KINDS));
        let (Some(value), Some(name)) = (value, name) else {
            return;
        };
        if !self.disks.insert(name.clone()) {
            reader.duplicate(value.span, "disk", &name);
            return;
        }
        let is_internal = name == INTERNAL_DISK;
        match kind {
            Some(DiskKind::Internal) if !is_internal => {
                let shown = nf_kdl::Shown(&name);
                let headline = format!("Invalid kind int of disk {shown}, expected sdcard");
                reader.error(kind_value.as_ref().and_then(|v| v.span), SCHEMA, headline);
            }
            Some(DiskKind::SdCard) if is_internal => {
                let headline = "Invalid kind sdcard of disk int, expected int".to_owned();
                reader.error(kind_value.as_ref().and_then(|v| v.span), SCHEMA, headline);
            }
            Some(DiskKind::SdCard) => drop(self.sd_cards.insert(name)),
            Some(DiskKind::Internal) | None => {}
        }
    }

    fn finish(self, reader: &mut Reader<'_>, header: &Node) -> Option<(Board, Location)> {
        for name in ["name", "vendor", "target"] {
            if !self.seen.contains(name) {
                reader.missing_node(header, name);
            }
        }
        if !self.disks.contains(INTERNAL_DISK) {
            reader.missing_node(header, "disk int");
        }
        for (disk, value) in &self.usb_msc {
            if disk != INTERNAL_DISK && !self.disks.contains(disk) {
                let headline = format!("Unknown disk {}", nf_kdl::Shown(disk));
                reader.error(value.span, REFERENCE, headline);
            }
        }
        let text = |value: &Spanned<Value>| value.value.as_text().map(|t| t.into_owned());
        let board = Board {
            name: text(self.name?)?,
            vendor: text(self.vendor?)?,
            target: text(self.target?)?,
            nfcp: self.nfcp,
            log: self.log,
            sd_cards: self.sd_cards,
            usb_msc: self.usb_msc.into_iter().map(|(disk, _)| disk).collect(),
            chain: self.chain,
        };
        Some((board, reader.location(self.target?)))
    }
}
