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

//! Errors of the client.

use std::fmt;

use crate::transport::UsbError;

/// Failure of an operation of the [`Client`](crate::Client).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Usb(UsbError),
    /// The chip refuses access to its flash.
    ReadProtected,
    /// The boot loader reported a failure.
    Status(Status),
    /// The boot loader answered with a state that the request does not lead to.
    State(u8),
    /// The boot loader answered with a wrong number of bytes.
    Length,
    /// The boot loader did not end an operation in time.
    Unfinished,
    /// The device has no memory `Internal Flash`.
    MissingFlash,
    /// The device describes its flash in an unknown form.
    Description(String),
    /// The device has a transfer size that does not fit its sectors.
    TransferSize(u16),
}

/// `bStatus` of DFU 1.1, section 6.1.2, other than `OK`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status(pub u8);

impl Status {
    /// Address that the boot loader does not support.
    pub const TARGET: Self = Self(0x01);
    pub const WRITE: Self = Self(0x03);
    pub const ERASE: Self = Self(0x04);
    /// Read protection (section 5.1).
    pub const VENDOR: Self = Self(0x0b);
    /// Command that the boot loader does not know.
    pub const STALLED: Self = Self(0x0f);
}

/// Answer of the boot loader to a read that it does not do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The request was refused without a status.
    Stall,
    /// The boot loader reported this status.
    Status(Status),
}

/// Writes the headline of an error, without its code.
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stall => f.write_str("Request refused by device"),
            Self::Status(status) => status.fmt(f),
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self.0 {
            0x01 => "Address not supported",
            0x02 => "File check failed",
            0x03 => "Write failed",
            0x04 => "Erase failed",
            0x05 => "Erase check failed",
            0x06 => "Program failed",
            0x07 => "Program check failed",
            0x08 => "Address out of range",
            0x09 => "Unexpected end of data",
            0x0a => "Corrupt firmware",
            0x0b => "Read protection active",
            0x0c => "Unexpected USB reset",
            0x0d => "Unexpected power on reset",
            0x0f => "Request not supported",
            _ => return write!(f, "Unknown failure {}", self.0),
        };
        f.write_str(text)
    }
}

impl From<UsbError> for Error {
    fn from(error: UsbError) -> Self {
        Self::Usb(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Self::Usb(error) = self {
            return error.fmt(f);
        }
        f.write_str("[boot loader error]: ")?;
        match self {
            Self::Usb(_) => Ok(()),
            Self::ReadProtected => f.write_str("Read protection active"),
            Self::Status(status) => status.fmt(f),
            Self::State(state) => write!(f, "Unexpected state {state}"),
            Self::Length => f.write_str("Unexpected length of answer"),
            Self::Unfinished => f.write_str("Operation not finished in time"),
            Self::MissingFlash => f.write_str("Missing internal flash"),
            Self::Description(text) => write!(f, "Unknown flash description `{text}`"),
            Self::TransferSize(size) => write!(f, "Unsupported transfer size {size}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Usb(error) => Some(error),
            _ => None,
        }
    }
}
