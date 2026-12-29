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

//! Module descriptions on a device, and the program that they belong to.

use std::fmt;

use nf_core::netlist::SourceFile;
use nfcp::error::Failure as Refusal;
use nfcp::file::{DevicePath, EntryName, Kind};
use nfcp::identity::BuildId;
use nfcp::{Clock, Session, Transport};

use crate::failure::Failure;

/// Directory of the module descriptions on a device.
const DIRECTORY: &str = "/int/modules";

/// File with the build ID of the program that the descriptions belong to.
const BUILD_ID: &str = "/int/modules/build.id";

/// Module descriptions of the running program of a device.
///
/// The program and `/int` are written separately, so the files on a device can
/// describe the modules of another program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleFiles {
    /// The files on the device, with their quantities.
    Running(Vec<SourceFile>),
    /// The device has none that are known to be those of the program.
    Unknown(Cause),
}

/// Reason why a device has no descriptions of its running program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cause {
    /// The device has no directory of descriptions.
    MissingDirectory,
    /// The directory has no file with the build ID.
    MissingBuildId,
    /// The file with the build ID has another form than [`parse_build_id`] takes.
    DamagedBuildId,
    /// The build ID of the program that the files belong to.
    OtherBuild(String),
}

/// Writes the headline of an error.
impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDirectory => write!(f, "Missing {DIRECTORY} on device"),
            Self::MissingBuildId => write!(f, "Missing {BUILD_ID} on device"),
            Self::DamagedBuildId => write!(f, "Damaged {BUILD_ID} on device"),
            Self::OtherBuild(found) => {
                write!(f, "Other firmware {found:.8} in {BUILD_ID} of device")
            }
        }
    }
}

impl ModuleFiles {
    /// Reads the files of a device that runs the program `running`. Reads no
    /// description of another program.
    pub fn read<T: Transport, C: Clock>(
        session: &mut Session<'_, T, C>,
        running: &BuildId,
    ) -> Result<Self, Failure> {
        let directory = DevicePath::new(DIRECTORY)?;
        let content = match session.read_file(&DevicePath::new(BUILD_ID)?) {
            Ok(content) => content,
            Err(error) if error.failure() == Some(Refusal::NotFound) => {
                // The device gives the same answer without the directory.
                return match session.list(&directory) {
                    Ok(_) => Ok(Self::Unknown(Cause::MissingBuildId)),
                    Err(error) if error.failure() == Some(Refusal::NotFound) => {
                        Ok(Self::Unknown(Cause::MissingDirectory))
                    }
                    Err(error) => Err(error.into()),
                };
            }
            Err(error) => return Err(error.into()),
        };
        let Some(found) = parse_build_id(&content) else {
            return Ok(Self::Unknown(Cause::DamagedBuildId));
        };
        if found != running.to_string() {
            return Ok(Self::Unknown(Cause::OtherBuild(found.to_owned())));
        }
        let mut files = Vec::new();
        for entry in session.list(&directory)? {
            let EntryName::Whole(name) = &entry.name else {
                continue;
            };
            let is_file = matches!(entry.attributes.kind, Kind::File { .. });
            if is_file && (name.ends_with(".nfmod") || name.ends_with(".nfunits")) {
                let path = directory.join(name)?;
                files.push(SourceFile {
                    bytes: session.read_file(&path)?,
                    name: path.to_string(),
                });
            }
        }
        Ok(Self::Running(files))
    }
}

/// Returns the build ID in the content of a `build.id` file: exactly 40
/// lowercase hexadecimal digits and a newline. `None` for any other content,
/// such as a file that is cut.
pub fn parse_build_id(content: &[u8]) -> Option<&str> {
    let id = std::str::from_utf8(content).ok()?.strip_suffix('\n')?;
    let digit = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    (id.len() == 40 && id.bytes().all(digit)).then_some(id)
}
