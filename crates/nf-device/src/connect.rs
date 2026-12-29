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

//! Ports and sessions.

use std::fmt;
use std::path::{Path, PathBuf};

use nfcp::{Client, Clock, Error, Session, Transport};

use crate::failure::is_silent;
use crate::port::{PortIdentity, Tracked};

/// Opens the ports of devices.
pub trait Connector {
    type Transport: Transport;
    type Clock: Clock;
    type Bus: nf_dfu::Bus;

    /// Opens the port at `port`.
    fn open(&self, port: &Path) -> Result<Self::Transport, ConnectError>;

    /// Returns the ports of the host. Opens none of them.
    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError>;

    /// Returns the clock for the timeouts of the transport.
    fn clock(&self) -> Self::Clock;

    /// Returns the USB devices that are in the boot loader.
    fn bus(&self) -> Self::Bus;

    /// Returns the serial number of the USB device that a port belongs to;
    /// `None` for a port of another kind.
    fn usb_serial(&self, port: &Path) -> Option<String>;

    /// Returns the ports of the USB devices with a serial number.
    fn ports_of(&self, serial: &str) -> Vec<PathBuf>;

    /// Returns the path without links, such as those of `/dev/serial/by-id`; the path itself
    /// when nothing is there.
    fn resolve(&self, path: &Path) -> PathBuf {
        path.canonicalize().unwrap_or_else(|_| path.to_owned())
    }
}

/// Port of the host, as the operating system describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    /// Path that opens the port.
    pub path: PathBuf,
    pub kind: PortKind,
}

/// Hardware behind a port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortKind {
    Usb(UsbDevice),
    /// UART of the computer, a Bluetooth port, or one that the system does not describe.
    Other,
}

/// USB device of a port, by its descriptors. A device can have several ports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbDevice {
    pub vendor_id: u16,
    pub product_id: u16,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial: Option<String>,
    /// Number of the interface that the port belongs to, which tells the ports of a device
    /// apart. `None` when the operating system does not give it.
    pub interface: Option<u8>,
}

impl PortInfo {
    /// Returns the serial number of the USB device; `None` for a port of another kind.
    pub fn usb_serial(&self) -> Option<&str> {
        match &self.kind {
            PortKind::Usb(device) => device.serial.as_deref(),
            PortKind::Other => None,
        }
    }

    /// Returns whether both are ports of one USB device, by its serial number.
    pub fn is_sibling(&self, other: &Self) -> bool {
        let is_same_device = self.usb_serial().is_some() && self.usb_serial() == other.usb_serial();
        is_same_device && self.path != other.path
    }
}

/// Writes manufacturer, product and serial number, or the USB IDs of a device without
/// names.
impl fmt::Display for UsbDevice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = [&self.manufacturer, &self.product].into_iter().flatten();
        let names: Vec<&str> = names.map(String::as_str).collect();
        if names.is_empty() {
            write!(f, "USB {:04x}:{:04x}", self.vendor_id, self.product_id)?;
        } else {
            f.write_str(&names.join(" "))?;
        }
        match &self.serial {
            Some(serial) => write!(f, ", serial {serial}"),
            None => Ok(()),
        }
    }
}

/// Reason why a port cannot be opened, or the ports cannot be listed. `Display` writes
/// `[port error]: <headline>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectError(String);

impl ConnectError {
    /// Creates an error from its headline, without the error code.
    pub fn new(headline: impl Into<String>) -> Self {
        Self(headline.into())
    }

    /// Returns the text without the error code.
    pub(crate) fn headline(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[port error]: {}", self.0)
    }
}

impl std::error::Error for ConnectError {}

/// Client of a [`Port`].
pub type ClientOf<'a, C> = Client<Tracked<'a, C>, <C as Connector>::Clock>;

/// Session of a [`ClientOf`].
pub type SessionOf<'s, 'a, C> = Session<'s, Tracked<'a, C>, <C as Connector>::Clock>;

/// Port of a device, not yet open. A caller checks its local files before it
/// opens the port.
pub struct Port<'a, C> {
    path: &'a Path,
    connector: &'a C,
}

impl<'a, C: Connector> Port<'a, C> {
    /// Names the port at `path`. Opens nothing.
    pub fn new(path: &'a Path, connector: &'a C) -> Self {
        Self { path, connector }
    }

    /// Returns the path of the port.
    pub fn path(&self) -> &'a Path {
        self.path
    }

    /// Returns what the port is known by when its device comes back at another path.
    pub fn identity(&self) -> PortIdentity {
        PortIdentity::at(self.path, self.connector)
    }

    /// Opens the port. Sends nothing. The client finds the device again after a restart, see
    /// [`Tracked`].
    pub fn client(&self) -> Result<ClientOf<'a, C>, ConnectError> {
        let transport = Tracked::open(self.path, self.connector)?;
        Ok(Client::new(transport, self.connector.clock()))
    }

    /// Returns a clock of its own origin.
    pub fn clock(&self) -> C::Clock {
        self.connector.clock()
    }
}

/// Ends the session, so that the next host need not wait for its timeout.
/// `error` is the one that ended the work in the session: a device that did not
/// answer gets no further request.
///
/// The device ends the session by its timeout when that fails, so the error does
/// not matter.
pub fn close<T: Transport, C: Clock>(session: Session<'_, T, C>, error: Option<&Error>) {
    if !error.is_some_and(is_silent) {
        let _ = session.close();
    }
}
