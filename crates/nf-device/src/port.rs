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

//! Identity of a port, and the search for its device after a restart.

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use nfcp::Transport;
use nfcp::frame::{Decoder, Received};

use crate::connect::{ConnectError, Connector, PortInfo, PortKind, UsbDevice};

/// Port as it is known over restarts of its device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortIdentity {
    /// Port of a USB device with a serial number, at any path.
    Usb {
        serial: String,
        /// Tells the ports of the device apart, where the operating system gives it.
        interface: Option<u8>,
        /// Last path, which can be a link.
        path: PathBuf,
    },
    /// Whatever is at the path, except for a USB device with a serial number: such a
    /// device would have had another identity.
    Path(PathBuf),
}

impl PortIdentity {
    /// Returns the identity of a port of the host.
    pub fn of(port: &PortInfo) -> Self {
        let path = port.path.clone();
        match &port.kind {
            PortKind::Usb(UsbDevice {
                serial: Some(serial),
                interface,
                ..
            }) => Self::Usb {
                serial: serial.clone(),
                interface: *interface,
                path,
            },
            PortKind::Usb(_) | PortKind::Other => Self::Path(path),
        }
    }

    /// Returns the identity of the port that `path` leads to now, and keeps `path` as the
    /// last one. A port that the host does not list has its path only.
    pub fn at<C: Connector>(path: &Path, connector: &C) -> Self {
        let target = connector.resolve(path);
        let mut ports = connector.ports().unwrap_or_default().into_iter();
        match ports.find(|port| connector.resolve(&port.path) == target) {
            Some(PortInfo { kind, .. }) => Self::of(&PortInfo {
                path: path.to_owned(),
                kind,
            }),
            None => Self::Path(path.to_owned()),
        }
    }

    /// Returns the last path.
    pub fn path(&self) -> &Path {
        match self {
            Self::Usb { path, .. } | Self::Path(path) => path,
        }
    }

    /// Returns the ports that the device can be at, the last path first. There are several
    /// when the operating system gives no interfaces.
    pub fn candidates<'a>(&self, ports: &'a [PortInfo]) -> Vec<&'a PortInfo> {
        let is_own = |port: &&PortInfo| match (self, &port.kind) {
            (
                Self::Usb {
                    serial, interface, ..
                },
                PortKind::Usb(device),
            ) => {
                let interfaces = interface.zip(device.interface);
                device.serial.as_ref() == Some(serial) && interfaces.is_none_or(|(a, b)| a == b)
            }
            (Self::Usb { .. }, PortKind::Other) => false,
            // Another device can have the path by now.
            (Self::Path(path), _) => port.path == *path && port.usb_serial().is_none(),
        };
        let mut found: Vec<_> = ports.iter().filter(is_own).collect();
        found.sort_by_key(|port| port.path != self.path());
        found
    }

    /// Returns the paths that lead to the device now, at least one. The last path is the first
    /// one while it leads there, also when it is a link. Opens no port.
    pub fn paths<C: Connector>(&self, connector: &C) -> Result<Vec<PathBuf>, ConnectError> {
        let Self::Usb { path: last, .. } = self else {
            let path = self.path();
            return match Self::at(path, connector) {
                Self::Path(path) => Ok(vec![path]),
                Self::Usb { serial, .. } => Err(ConnectError::new(format!(
                    "Other device at {}, USB serial number {serial}",
                    path.display()
                ))),
            };
        };
        let ports = connector.ports()?;
        let found = self.candidates(&ports).into_iter();
        let mut paths: Vec<PathBuf> = found.map(|port| port.path.clone()).collect();
        let target = connector.resolve(last);
        if let Some(at) = paths.iter().position(|p| connector.resolve(p) == target) {
            paths.remove(at);
            paths.insert(0, last.clone());
        }
        if paths.is_empty() {
            return Err(self.missing());
        }
        Ok(paths)
    }

    /// Returns the error for a device that is at no port.
    pub fn missing(&self) -> ConnectError {
        ConnectError::new(match self {
            Self::Usb {
                serial, interface, ..
            } => {
                let interface = interface.map(|number| format!(", interface {number}"));
                let interface = interface.unwrap_or_default();
                format!("Missing port with USB serial number {serial}{interface}")
            }
            Self::Path(path) => format!("Missing port {}", path.display()),
        })
    }

    fn set_path(&mut self, new: PathBuf) {
        match self {
            Self::Usb { path, .. } | Self::Path(path) => *path = new,
        }
    }
}

/// Transport that looks for its device when it opens again. A restarted USB device can
/// get another path, and its old one can belong to another device.
///
/// Each [`reopen`](Transport::reopen) opens one port. Of several ports of the device, a
/// port without an answer gives way to the next one.
pub struct Tracked<'a, C: Connector> {
    connector: &'a C,
    /// Has the path at which the device answered last.
    identity: PortIdentity,
    /// `None` after a reopening that failed.
    port: Option<C::Transport>,
    search: Search,
}

enum Search {
    /// The device is at the path of the identity.
    Found,
    /// No packet has arrived since the last reopening. A port with other data, such as a
    /// log, has none.
    Running {
        decoder: Decoder,
        /// Paths since the last packet, the present one last.
        tried: Vec<PathBuf>,
    },
}

impl<'a, C: Connector> Tracked<'a, C> {
    /// Opens the port at `path`.
    pub fn open(path: &Path, connector: &'a C) -> Result<Self, ConnectError> {
        // The host does not describe the port any more once the device is gone.
        let identity = PortIdentity::at(path, connector);
        Ok(Self {
            connector,
            identity,
            port: Some(connector.open(path)?),
            search: Search::Found,
        })
    }

    fn port(&mut self) -> io::Result<&mut C::Transport> {
        self.port
            .as_mut()
            .ok_or_else(|| ErrorKind::NotConnected.into())
    }

    /// Ends the search with the first packet.
    fn look_at(&mut self, bytes: &[u8]) {
        let Search::Running { decoder, tried } = &mut self.search else {
            return;
        };
        let mut received = bytes.iter().filter_map(|&byte| decoder.push(byte));
        if received.any(|received| matches!(received, Received::Packet(_))) {
            if let Some(path) = tried.pop() {
                self.identity.set_path(path);
            }
            self.search = Search::Found;
        }
    }
}

impl<C: Connector> Transport for Tracked<'_, C> {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let count = self.port()?.read(buffer, timeout)?;
        self.look_at(&buffer[..count]);
        Ok(count)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.port()?.write(bytes)
    }

    fn reopen(&mut self) -> io::Result<()> {
        // A port is exclusive, and the host gives the path of an open port to no device that
        // comes back.
        self.port = None;
        let failed = |error: ConnectError| io::Error::other(error.headline().to_owned());
        let paths = self.identity.paths(self.connector).map_err(failed)?;
        let mut tried = match &mut self.search {
            Search::Found => Vec::new(),
            Search::Running { tried, .. } => std::mem::take(tried),
        };
        if paths.iter().all(|path| tried.contains(path)) {
            tried.clear();
        }
        let next = paths.into_iter().find(|path| !tried.contains(path));
        let path = next.ok_or(ErrorKind::NotFound)?;
        tried.push(path.clone());
        self.search = Search::Running {
            decoder: Decoder::new(),
            tried,
        };
        self.port = Some(self.connector.open(&path).map_err(failed)?);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(path: &str, serial: Option<&str>, interface: Option<u8>) -> PortInfo {
        PortInfo {
            path: path.into(),
            kind: serial.map_or(PortKind::Other, |serial| {
                PortKind::Usb(UsbDevice {
                    vendor_id: 1,
                    product_id: 2,
                    manufacturer: None,
                    product: None,
                    serial: Some(serial.to_owned()),
                    interface,
                })
            }),
        }
    }

    #[track_caller]
    fn check(last: &PortInfo, ports: &[PortInfo], expected: &[&str]) {
        let found = PortIdentity::of(last);
        let found = found.candidates(ports).into_iter();
        let paths: Vec<&Path> = found.map(|port| port.path.as_path()).collect();
        assert_eq!(paths, expected.iter().map(Path::new).collect::<Vec<_>>());
    }

    #[test]
    fn a_usb_port_is_known_by_serial_number_and_interface() {
        let board = port("/dev/a", Some("1"), None);
        check(&board, &[port("/dev/b", Some("1"), None)], &["/dev/b"]);
        check(&board, &[port("/dev/a", Some("2"), None)], &[]);
        check(&board, &[port("/dev/a", None, None)], &[]);
        let both = [
            port("/dev/0", Some("1"), None),
            port("/dev/a", Some("1"), None),
        ];
        check(&board, &both, &["/dev/a", "/dev/0"]);
        let zero = port("/dev/a", Some("1"), Some(0));
        let swapped = [
            port("/dev/a", Some("1"), Some(2)),
            port("/dev/b", Some("1"), Some(0)),
        ];
        check(&zero, &swapped, &["/dev/b"]);
        check(&zero, &both, &["/dev/a", "/dev/0"]);
    }

    #[test]
    fn a_port_without_a_serial_number_is_known_by_its_path() {
        let uart = port("/dev/s", None, None);
        check(&uart, &[port("/dev/t", None, None)], &[]);
        check(&uart, &[port("/dev/s", Some("1"), None)], &[]);
        check(&uart, std::slice::from_ref(&uart), &["/dev/s"]);
    }
}
