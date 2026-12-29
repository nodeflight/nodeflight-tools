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

//! Reasons why an update refuses a device or a deployment.

use std::path::PathBuf;
use std::time::Duration;

use nf_dfu::{Layout, Port as UsbPort, Refusal};
use nfcp::state::ChipId;

use super::internal::Unusable;

/// Reason why an update does not go on with a device, or why the device does
/// not run the new firmware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// The device at the port is not the one that the caller means.
    OtherChip(OtherChip),
    /// The content is for another target.
    Target {
        found: String,
        expected: String,
        source: Source,
    },
    /// The deployment is for a board with another name.
    Board { found: String, expected: String },
    /// The device has no name of its board.
    MissingBoard,
    /// The deployment has no name of its board.
    MissingBoardInDeployment,
    /// The backup is of another chip.
    Chip { found: String, expected: String },
    /// The port is not known as the USB port of the device, where the boot loader
    /// appears.
    Port(PathBuf),
    /// The `/int` that stays does not work with the new firmware.
    KeptInternal(Unusable),
    /// The flash region of `/int` has a disk whose files cannot be read.
    DamagedInternal,
    /// The flash has no `/int` to keep.
    MissingDisk {
        /// Target of the deployment.
        target: String,
    },
    /// The `/int` of the device has another target than the caller names.
    OtherTarget { found: String, given: String },
    /// Neither the `/int` of the device nor the caller names a target.
    MissingTarget,
    /// The chip in the boot loader has other sectors than the target.
    Layout { expected: Layout, found: Layout },
    /// The flash has another program than the device that was asked over NFCP.
    OtherDevice { expected: String },
    /// The board in the boot loader is not the one that is meant.
    OtherBoard(OtherBoard),
    /// The boot loader refused the read of the chip ID, which works on other
    /// boards with the target.
    ChipUnreadable { cause: Refusal },
    /// The system does not tell the USB port, and nothing else identifies the
    /// board.
    UnknownUsbPort,
    /// The firmware does not know the request for the boot loader.
    UnknownRequest,
    /// The firmware still runs after the request.
    RequestWithoutEffect,
    /// A device was in the boot loader before the request.
    BootLoaderBefore,
    /// More than one device is in the boot loader.
    SeveralBootLoaders,
    /// No device is in the boot loader.
    MissingBootLoader,
    /// The device did not come back to its USB port after a USB reset.
    LostInReset,
    /// The flash has another content than was written, from this address on.
    FlashDiffers { address: u32 },
    /// Another program runs after the start of the new content.
    OtherBuild { expected: String, found: String },
    /// The new firmware did not answer.
    NoAnswer { within: Duration },
}

/// Difference between the device at a port and the one that the caller means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherChip {
    /// Both have a chip ID.
    OtherId { found: ChipId, expected: ChipId },
    /// The device at the port has no chip ID.
    MissingId { expected: ChipId },
    /// The device that the caller means has no chip ID.
    UnexpectedId { found: ChipId },
}

/// Difference between the board in the boot loader and the one that is meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherBoard {
    /// The chip has another ID.
    Chip { found: ChipId, expected: ChipId },
    /// The board is at another USB port, and its boot loader tells no chip ID.
    UsbPort { found: UsbPort, expected: UsbPort },
    /// The flash has changed since the look at the board.
    ChangedFlash,
    /// The flash has content that the failed update cannot have left.
    ForeignFlash,
}

/// Kind of the content that an update writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Deployment,
    Backup,
}

impl Refused {
    pub(crate) fn messages(&self) -> Vec<String> {
        let mut messages = Vec::new();
        let message = match self {
            Self::OtherChip(OtherChip::OtherId { found, expected }) => {
                format!("[compatibility error]: Other chip {found}, expected {expected}")
            }
            Self::OtherChip(OtherChip::MissingId { expected }) => {
                format!("[compatibility error]: Other chip without ID, expected {expected}")
            }
            Self::OtherChip(OtherChip::UnexpectedId { found }) => {
                format!("[compatibility error]: Other chip {found}, expected one without ID")
            }
            Self::Target {
                found,
                expected,
                source,
            } => {
                let source = match source {
                    Source::Deployment => "deployment",
                    Source::Backup => "backup",
                };
                format!("[compatibility error]: Target {found} of device, {source} for {expected}")
            }
            Self::Board { found, expected } => format!(
                "[compatibility error]: Board `{found}` of device, deployment for `{expected}`"
            ),
            Self::MissingBoard => "[compatibility error]: Missing board name on device".to_owned(),
            Self::MissingBoardInDeployment => {
                "[compatibility error]: Missing board name in deployment".to_owned()
            }
            Self::Chip { found, expected } => {
                format!("[compatibility error]: Chip ID {found} of device, backup of {expected}")
            }
            Self::Port(port) => format!(
                "[port error]: Port {} not known as USB port of device, \
                 boot loader needs that one",
                port.display()
            ),
            Self::KeptInternal(unusable) => {
                messages = unusable.messages();
                "[compatibility error]: Unusable /int of device with new firmware".to_owned()
            }
            Self::DamagedInternal => {
                "[compatibility error]: Damaged file system of /int".to_owned()
            }
            Self::MissingDisk { .. } => {
                "[compatibility error]: Missing disk of NodeFlight in flash".to_owned()
            }
            Self::OtherTarget { found, given } => format!(
                "[compatibility error]: Target {found} in /int of device, other than given {given}"
            ),
            Self::MissingTarget => {
                "[compatibility error]: Missing target in /int of device".to_owned()
            }
            Self::Layout { expected, found } => format!(
                "[compatibility error]: Expected flash {expected}, found {found} in boot loader"
            ),
            Self::OtherDevice { expected } => format!(
                "[compatibility error]: Expected build ID {expected} in flash, \
                 boot loader of another device"
            ),
            Self::OtherBoard(OtherBoard::Chip { found, expected }) => {
                format!(
                    "[compatibility error]: Chip ID {found} in boot loader, expected {expected}"
                )
            }
            Self::OtherBoard(OtherBoard::UsbPort { found, expected }) => format!(
                "[usb error]: Board in boot loader at USB port {found}, needs port {expected} \
                 from before"
            ),
            Self::OtherBoard(OtherBoard::ChangedFlash) => {
                "[compatibility error]: Other content of flash than at look, other board possible"
                    .to_owned()
            }
            Self::OtherBoard(OtherBoard::ForeignFlash) => {
                "[compatibility error]: Content of flash not from failed update, other board \
                 possible"
                    .to_owned()
            }
            Self::ChipUnreadable { cause } => {
                format!("[boot loader error]: Cannot read chip ID: {cause}")
            }
            Self::UnknownUsbPort => {
                "[usb error]: Unknown USB port of board in boot loader, no comparison possible"
                    .to_owned()
            }
            Self::UnknownRequest => {
                "[boot loader error]: Unknown request, firmware of device too old".to_owned()
            }
            Self::RequestWithoutEffect => {
                "[boot loader error]: Request without effect, firmware still runs".to_owned()
            }
            Self::BootLoaderBefore => {
                "[usb error]: Unexpected device in boot loader, 0483:df11, before the update"
                    .to_owned()
            }
            Self::SeveralBootLoaders => {
                "[usb error]: Several devices in boot loader, 0483:df11, expected one".to_owned()
            }
            Self::MissingBootLoader => {
                "[usb error]: Missing device in boot loader, 0483:df11".to_owned()
            }
            Self::LostInReset => {
                "[usb error]: Missing device at same USB port after USB reset, 0483:df11".to_owned()
            }
            Self::FlashDiffers { address } => format!(
                "[flash error]: Other content than written at 0x{address:08x}, \
                 write protection possible"
            ),
            Self::OtherBuild { expected, found } => {
                format!("[update error]: Expected build ID {expected}, found {found} after start")
            }
            Self::NoAnswer { within } => format!(
                "[update error]: No answer over NFCP within {} s after start",
                within.as_secs()
            ),
        };
        messages.push(message);
        messages
    }
}

/// Reason why a directory is no usable deployment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeploymentError {
    /// `flash.hex` is damaged.
    Hex {
        path: PathBuf,
        /// What is wrong, with the number of the line.
        headline: String,
    },
    /// The chip of the target has no USB boot loader.
    WithoutBootLoader { target: String },
    /// The catalog describes a flash that the boot loader cannot have.
    InvalidFlash { target: String },
    /// `flash.hex` has data outside of the flash.
    OutsideFlash { path: PathBuf, address: u32 },
    /// `flash.hex` has two values for an address.
    RepeatedData { path: PathBuf, address: u32 },
    /// `flash.hex` has no `/int`.
    MissingInternal { path: PathBuf },
    /// The parts of the deployment are of different builds.
    Inconsistent(Vec<Inconsistency>),
    /// The firmware does not work with the `/int` of the deployment.
    UnusableInternal(Unusable),
}

/// Part of a deployment that does not belong to its catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inconsistency {
    /// The program in this file has no stack pointer or no reset vector.
    MissingStart { path: PathBuf },
    /// The part has no build ID.
    MissingBuildId(Part),
    /// The part has another build ID than the catalog.
    OtherBuildId {
        part: Part,
        expected: String,
        found: String,
    },
    /// A netlist of `/int`, by its name in the catalog, differs or is missing.
    Netlist(String),
    /// The metadata of the board in `/int` differ or are missing.
    Board,
}

/// Part of the flash of a deployment that has a build ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Program,
    /// The module descriptions of `/int`.
    Modules,
}

impl Part {
    fn text(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::Modules => "/int/modules/build.id",
        }
    }
}

impl Inconsistency {
    fn headline(&self) -> String {
        match self {
            Self::MissingStart { path } => {
                format!("Missing start of program in {}", path.display())
            }
            Self::MissingBuildId(part) => format!("Missing build ID in {}", part.text()),
            Self::OtherBuildId {
                part,
                expected,
                found,
            } => format!(
                "Expected build ID {expected} of catalog, found {found} in {}",
                part.text()
            ),
            Self::Netlist(name) => format!("Expected /int/{name} as in catalog"),
            Self::Board => "Expected /int/board.nfboard as in catalog".to_owned(),
        }
    }
}

impl DeploymentError {
    pub(crate) fn messages(&self) -> Vec<String> {
        let mut messages = Vec::new();
        let headline = match self {
            Self::Hex { path, headline } => format!("{headline} of {}", path.display()),
            Self::WithoutBootLoader { target } => {
                format!("Target {target} without USB boot loader")
            }
            Self::InvalidFlash { target } => format!("Invalid flash of target {target}"),
            Self::OutsideFlash { path, address } => format!(
                "Data at 0x{address:08x} outside of flash in {}",
                path.display()
            ),
            Self::RepeatedData { path, address } => {
                format!("Repeated data at 0x{address:08x} in {}", path.display())
            }
            Self::MissingInternal { path } => format!("Missing /int in {}", path.display()),
            Self::Inconsistent(parts) => {
                let message =
                    |part: &Inconsistency| format!("[deployment error]: {}", part.headline());
                return parts.iter().map(message).collect();
            }
            Self::UnusableInternal(unusable) => {
                messages = unusable.messages();
                "Unusable /int in deployment".to_owned()
            }
        };
        messages.push(format!("[deployment error]: {headline}"));
        messages
    }
}
