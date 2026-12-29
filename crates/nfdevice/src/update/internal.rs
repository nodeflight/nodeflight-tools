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

//! Files of `/int`, from a flash or over NFCP, and their check against a
//! firmware.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::catalog::{Board, Catalog, read_board};
use nf_core::diagnostic::Severity;
use nf_core::netlist::{
    DeviceDirectory, Files, Inspection, Instruction, PathMap, ReadError, SourceFile, inspect,
};
use nf_device::configuration::{self, Unreadable};
use nf_device::descriptions::parse_build_id;
use nfcp::error::Failure as Refusal;
use nfcp::file::{DevicePath, EntryName, Kind};
use nfcp::{Clock, Session, Transport};

use super::disk;
use crate::failure::Failure;

const BOARD: &str = "board.nfboard";
const BUILD_ID: &str = "modules/build.id";
const MODULES: &str = "modules";

/// Peripheral type of the serial ports over the USB port of the chip.
const USB_PORT: &str = "usb_vcp";

/// Module that serves NFCP.
const NFCP: &str = "nfcp";

/// Files of `/int` by their path below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Internal(BTreeMap<String, Vec<u8>>);

/// Serves the files as the file system of the device does, which ignores case.
impl Files for &Internal {
    fn name(&self, path: &str) -> String {
        format!("/int/{path}")
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.file(path).cloned().ok_or(ReadError::Missing)
    }
}

impl Internal {
    /// Reads the files from the region of `/int` in a flash. `None` when the
    /// region has no disk of the firmware.
    pub fn from_flash(region: &[u8]) -> Result<Option<Self>, Failure> {
        let files = disk::read(region).map_err(|disk::Damaged| {
            Failure::refused("[compatibility error]: Damaged file system of /int")
        })?;
        Ok(files.map(Self))
    }

    /// Reads the files from a device, without the module descriptions.
    pub fn from_device<T: Transport, C: Clock>(
        session: &mut Session<'_, T, C>,
    ) -> Result<Self, Failure> {
        let mut files = BTreeMap::new();
        let mut directories = vec![String::new()];
        while let Some(directory) = directories.pop() {
            let place = DevicePath::new(format!("/int/{directory}").trim_end_matches('/'))?;
            for entry in session.list(&place)? {
                // No line of a netlist can name a file whose name is cut.
                let EntryName::Whole(name) = &entry.name else {
                    continue;
                };
                let path = format!("{directory}{name}");
                match entry.attributes.kind {
                    Kind::Directory if path.eq_ignore_ascii_case(MODULES) => {}
                    Kind::Directory => directories.push(format!("{path}/")),
                    Kind::File { .. } => {
                        let bytes = session.read_file(&place.join(name)?)?;
                        files.insert(path, bytes);
                    }
                }
            }
        }
        let build_id = DevicePath::new(format!("/int/{BUILD_ID}"))?;
        match session.read_file(&build_id) {
            Ok(bytes) => {
                files.insert(BUILD_ID.to_owned(), bytes);
            }
            Err(error) if error.failure() == Some(Refusal::NotFound) => {}
            Err(error) => return Err(error.into()),
        }
        Ok(Self(files))
    }

    pub fn file(&self, path: &str) -> Option<&Vec<u8>> {
        let mut files = self.0.iter();
        let file = files.find(|(name, _)| name.eq_ignore_ascii_case(path));
        file.map(|(_, bytes)| bytes)
    }

    /// Returns the metadata of the board; `None` without a valid file.
    pub fn board(&self) -> Option<Board> {
        let file = SourceFile {
            name: format!("/int/{BOARD}"),
            bytes: self.file(BOARD)?.clone(),
        };
        read_board(&file).ok()
    }

    /// Returns the build ID of the program that the files were built with;
    /// `None` without a valid file.
    pub fn build_id(&self) -> Option<String> {
        parse_build_id(self.file(BUILD_ID)?).map(str::to_owned)
    }

    /// Checks that a firmware loads the boot file with the files that it
    /// includes from `/int`, and that the device then has NFCP on its USB port.
    /// Files of other disks do not count. The error has whole messages.
    pub fn check(&self, catalog: &Catalog) -> Result<(), Vec<String>> {
        let mut map = PathMap::default();
        map.insert(DeviceDirectory::internal(), self);
        let Some(inspection) = self.inspect(&map, catalog) else {
            let boot = configuration::BOOT;
            return Err(vec![format!("[compatibility error]: Missing {boot}")]);
        };
        let errors = inspection.diagnostics.iter();
        let errors = errors.filter(|found| found.severity == Severity::Error);
        let errors: Vec<String> = errors.map(ToString::to_string).collect();
        if !errors.is_empty() {
            return Err(errors);
        }
        if has_nfcp_on_usb(&inspection, catalog) {
            Ok(())
        } else {
            Err(vec![
                "[compatibility error]: Missing module nfcp on USB port in /int".to_owned(),
            ])
        }
    }

    fn inspect(&self, map: &PathMap<'_>, catalog: &Catalog) -> Option<Inspection> {
        let start = SourceFile {
            name: configuration::BOOT.to_owned(),
            bytes: self.file("boot.nfnet")?.clone(),
        };
        Some(inspect(start, map, Some(catalog)))
    }

    /// Checks the files of the other disks of a device, such as its card, that
    /// these files include. Returns the errors, or the first file that the device
    /// cannot read, such as without a card.
    pub fn check_disks<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
        catalog: &Catalog,
    ) -> Result<Result<Vec<String>, Unreadable>, Failure> {
        let inspection =
            match configuration::with_disks(session, self, |map| self.inspect(map, catalog))? {
                Ok(inspection) => inspection,
                Err(unreadable) => return Ok(Err(unreadable)),
            };
        let diagnostics = inspection.map(|inspection| inspection.diagnostics);
        let diagnostics = diagnostics.unwrap_or_default().into_iter();
        // `check` covers those of `/int`. A missing file is one of them.
        let errors = diagnostics
            .filter(|found| found.severity == Severity::Error && !found.path.starts_with("/int/"));
        Ok(Ok(errors.map(|found| found.to_string()).collect()))
    }

    /// Compares the files, without the module descriptions, with those of
    /// another build. Returns whole messages.
    pub fn differences(&self, other: &Self) -> Vec<String> {
        let paths: BTreeSet<&String> = self.0.keys().chain(other.0.keys()).collect();
        let modules = format!("{MODULES}/");
        let is_module = |path: &str| {
            let head = path.get(..modules.len());
            head.is_some_and(|head| head.eq_ignore_ascii_case(&modules))
        };
        let paths = paths.into_iter().filter(|path| !is_module(path));
        let message = |path: &String| match (self.file(path), other.file(path)) {
            (Some(own), Some(other)) if own == other => None,
            (Some(_), Some(_)) => Some(format!("Kept /int/{path}, other content in deployment")),
            (Some(_), None) => Some(format!("Kept /int/{path}, missing in deployment")),
            (None, _) => Some(format!("Missing /int/{path} on device, new in deployment")),
        };
        paths
            .filter_map(message)
            .map(|text| format!("[update info]: {text}"))
            .collect()
    }
}

/// Reports whether a `mod` line gives a USB port to the module of NFCP.
fn has_nfcp_on_usb(inspection: &Inspection, catalog: &Catalog) -> bool {
    let is_usb = |peripheral: &str| {
        let instance = catalog
            .hardware()
            .and_then(|chip| chip.instance(peripheral));
        instance.is_some_and(|instance| instance.peripheral_type().name == USB_PORT)
    };
    let mut ports: BTreeMap<&str, bool> = BTreeMap::new();
    let files = inspection.files.iter();
    for statement in files.flat_map(|file| file.netlist.statements()) {
        match statement.instruction() {
            // A later line with the tag replaces the peripheral.
            Ok(Instruction::Per {
                tag, peripheral, ..
            }) => {
                ports.insert(&tag.value, is_usb(&peripheral.value));
            }
            Ok(Instruction::Mod {
                module, arguments, ..
            }) if module.value == NFCP => {
                let is_port = |word: &&str| ports.get(word) == Some(&true);
                if arguments
                    .iter()
                    .map(|word| word.value.as_str())
                    .any(|word| is_port(&word))
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}
