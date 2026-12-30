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
use nf_core::diagnostic::{Diagnostic, Severity};
use nf_core::netlist::{
    DeviceDirectory, Files, Inspection, Instruction, PathMap, ReadError, SourceFile, inspect,
};
use nfcp::error::Failure as Refusal;
use nfcp::file::{DevicePath, Directory, EntryName, Kind, List, PathError};
use nfcp::{Clock, Error, Session, Transport};

use super::disk;
use super::refused::Refused;
use crate::configuration::{self, Unreadable};
use crate::descriptions::parse_build_id;
use crate::failure::Failure;
use crate::partial::{PartialFile, Progress};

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

/// Files of `/int` that are read from a device with one request at a time, without the module
/// descriptions.
#[derive(Debug)]
pub struct PartialInternal {
    files: BTreeMap<String, Vec<u8>>,
    /// Work that is left. The last entry comes first.
    due: Vec<Due>,
}

#[derive(Debug)]
enum Due {
    /// Entries of a directory from an index on. Its path is one below `/int`, empty or with
    /// a separator at its end.
    List { directory: String, index: u16 },
    /// File with its path below `/int`.
    Read { name: String, file: PartialFile },
}

/// Reason why a firmware does not work with the files of a `/int`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unusable {
    /// The boot file is missing.
    MissingBoot,
    /// The firmware does not load the boot file with its includes.
    Errors(Vec<Diagnostic>),
    /// The device has no NFCP on its USB port, which the next update needs.
    MissingNfcp,
}

impl PartialInternal {
    /// Prepares the read, and sends nothing.
    pub fn new() -> Result<Self, PathError> {
        let build_id = Due::Read {
            name: BUILD_ID.to_owned(),
            file: PartialFile::new(DevicePath::new(format!("/int/{BUILD_ID}"))?),
        };
        let top = Due::List {
            directory: String::new(),
            index: 0,
        };
        Ok(Self {
            files: BTreeMap::new(),
            due: vec![build_id, top],
        })
    }

    /// Returns whether a file is open on the device.
    pub fn has_open_file(&self) -> bool {
        matches!(self.due.last(), Some(Due::Read { file, .. }) if file.is_open())
    }

    /// Sends the next request.
    pub fn advance<T: Transport, C: Clock>(
        mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<Progress<Self, Internal>, Failure> {
        match self.due.pop() {
            None => {}
            Some(Due::List { directory, index }) => self.list(session, directory, index)?,
            Some(Due::Read { name, file }) => match file.advance(session) {
                Ok(Progress::Partial(file)) => self.due.push(Due::Read { name, file }),
                Ok(Progress::Complete(bytes)) => {
                    self.files.insert(name, bytes);
                }
                // Not every firmware has the file, which no list has named.
                Err(error) if name == BUILD_ID && error.failure() == Some(Refusal::NotFound) => {}
                Err(error) => return Err(error.into()),
            },
        }
        Ok(if self.due.is_empty() {
            Progress::Complete(Internal(self.files))
        } else {
            Progress::Partial(self)
        })
    }

    fn list<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        directory: String,
        index: u16,
    ) -> Result<(), Failure> {
        let place = DevicePath::new(format!("/int/{directory}").trim_end_matches('/'))?;
        let list = List {
            index,
            directory: Directory::from(&place),
        };
        let Some(entry) = session.call(&list)? else {
            return Ok(());
        };
        let index = index.checked_add(1).ok_or(Error::DirectoryTooLong)?;
        self.due.push(Due::List {
            directory: directory.clone(),
            index,
        });
        // No line of a netlist can name a file whose name is cut.
        let EntryName::Whole(name) = &entry.name else {
            return Ok(());
        };
        let path = format!("{directory}{name}");
        match entry.attributes.kind {
            Kind::Directory if path.eq_ignore_ascii_case(MODULES) => {}
            Kind::Directory => self.due.push(Due::List {
                directory: format!("{path}/"),
                index: 0,
            }),
            Kind::File { .. } => self.due.push(Due::Read {
                name: path,
                file: PartialFile::new(place.join(name)?),
            }),
        }
        Ok(())
    }
}

impl Unusable {
    pub(super) fn messages(&self) -> Vec<String> {
        match self {
            Self::MissingBoot => {
                let boot = configuration::BOOT;
                vec![format!("[compatibility error]: Missing {boot}")]
            }
            Self::Errors(errors) => errors.iter().map(ToString::to_string).collect(),
            Self::MissingNfcp => {
                let message = "[compatibility error]: Missing module nfcp on USB port in /int";
                vec![message.to_owned()]
            }
        }
    }
}

/// File of `/int` on a device that differs from the one of a deployment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    /// Path below `/int`.
    pub path: String,
    pub kind: DifferenceKind,
}

/// How a file of a device differs from the one of a deployment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DifferenceKind {
    /// Both have the file, with another content.
    OtherContent,
    /// The deployment does not have the file.
    MissingInDeployment,
    /// The device does not have the file.
    MissingOnDevice,
}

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
    pub fn from_flash(region: &[u8]) -> Result<Option<Self>, Refused> {
        let files = disk::read(region).map_err(|disk::Damaged| Refused::DamagedInternal)?;
        Ok(files.map(Self))
    }

    /// Reads the files from a device, as [`PartialInternal`] does.
    pub fn from_device<T: Transport, C: Clock>(
        session: &mut Session<'_, T, C>,
    ) -> Result<Self, Failure> {
        let mut partial = PartialInternal::new()?;
        loop {
            match partial.advance(session)? {
                Progress::Partial(next) => partial = next,
                Progress::Complete(all) => return Ok(all),
            }
        }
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
    /// Files of other disks do not count.
    pub fn check(&self, catalog: &Catalog) -> Result<(), Unusable> {
        let mut map = PathMap::default();
        map.insert(DeviceDirectory::internal(), self);
        let Some(inspection) = self.inspect(&map, catalog) else {
            return Err(Unusable::MissingBoot);
        };
        let errors = inspection.diagnostics.iter();
        let errors = errors.filter(|found| found.severity == Severity::Error);
        let errors: Vec<Diagnostic> = errors.cloned().collect();
        if !errors.is_empty() {
            return Err(Unusable::Errors(errors));
        }
        if has_nfcp_on_usb(&inspection, catalog) {
            Ok(())
        } else {
            Err(Unusable::MissingNfcp)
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
    ) -> Result<Result<Vec<Diagnostic>, Unreadable>, Failure> {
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
        Ok(Ok(errors.collect()))
    }

    /// Compares the files, without the module descriptions, with those of
    /// a deployment, `other`.
    pub fn differences(&self, other: &Self) -> Vec<Difference> {
        let paths: BTreeSet<&String> = self.0.keys().chain(other.0.keys()).collect();
        let modules = format!("{MODULES}/");
        let is_module = |path: &str| {
            let head = path.get(..modules.len());
            head.is_some_and(|head| head.eq_ignore_ascii_case(&modules))
        };
        let paths = paths.into_iter().filter(|path| !is_module(path));
        let difference = |path: &String| {
            let kind = match (self.file(path), other.file(path)) {
                (Some(own), Some(other)) if own == other => return None,
                (Some(_), Some(_)) => DifferenceKind::OtherContent,
                (Some(_), None) => DifferenceKind::MissingInDeployment,
                (None, _) => DifferenceKind::MissingOnDevice,
            };
            let path = path.clone();
            Some(Difference { path, kind })
        };
        paths.filter_map(difference).collect()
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
