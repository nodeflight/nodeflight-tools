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

use nfcp::{Client, Clock, Session, Transport};

use crate::failure::Failure;

/// Opens the ports of devices.
pub trait Connector {
    type Transport: Transport;
    type Clock: Clock;
    type Bus: nf_dfu::Bus;

    /// Opens the port at `port`.
    fn open(&self, port: &Path) -> Result<Self::Transport, ConnectError>;

    /// Returns the clock for the timeouts of the transport.
    fn clock(&self) -> Self::Clock;

    /// Returns the USB devices that are in the boot loader.
    fn bus(&self) -> Self::Bus;

    /// Returns the serial number of the USB device that a port belongs to;
    /// `None` for a port of another kind.
    fn usb_serial(&self, port: &Path) -> Option<String>;

    /// Returns the ports of the USB devices with a serial number.
    fn ports_of(&self, serial: &str) -> Vec<PathBuf>;
}

/// Reason why a port cannot be opened. `Display` writes
/// `[port error]: <headline>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectError(String);

impl ConnectError {
    /// Creates an error from its headline, without the error code.
    pub fn new(headline: impl Into<String>) -> Self {
        Self(headline.into())
    }
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[port error]: {}", self.0)
    }
}

impl std::error::Error for ConnectError {}

/// Client of the transport and the clock of a connector.
pub type ClientOf<C> = Client<<C as Connector>::Transport, <C as Connector>::Clock>;

/// Session of the transport and the clock of a connector.
pub type SessionOf<'a, C> = Session<'a, <C as Connector>::Transport, <C as Connector>::Clock>;

/// Port of the command line, not yet open. A command checks its local files
/// before it opens the port.
pub struct Port<'a, C> {
    path: &'a Path,
    connector: &'a C,
}

impl<'a, C: Connector> Port<'a, C> {
    pub fn new(path: Option<&'a Path>, connector: &'a C) -> Result<Self, Failure> {
        let path = path.ok_or_else(|| Failure::Usage("Missing argument `--port <PORT>`".into()))?;
        Ok(Self { path, connector })
    }

    pub fn path(&self) -> &'a Path {
        self.path
    }

    /// Opens the port. Sends nothing.
    pub fn client(&self) -> Result<ClientOf<C>, Failure> {
        let transport = self.connector.open(self.path)?;
        Ok(Client::new(transport, self.connector.clock()))
    }

    /// Returns a clock of its own origin.
    pub fn clock(&self) -> C::Clock {
        self.connector.clock()
    }

    /// Opens the port and a session, runs `command`, and ends the session, so
    /// that the next host need not wait for its timeout.
    pub fn session<R>(
        &self,
        command: impl FnOnce(&mut SessionOf<'_, C>) -> Result<R, Failure>,
    ) -> Result<R, Failure> {
        let mut client = self.client()?;
        let mut session = client.open()?;
        let result = command(&mut session);
        close(session, &result);
        result
    }
}

/// Ends the session after a command with `result`. The device ends it by its
/// timeout when that fails, so the error does not matter.
pub fn close<T: Transport, C: Clock, R>(session: Session<'_, T, C>, result: &Result<R, Failure>) {
    if !matches!(result, Err(Failure::Device(error)) if crate::failure::is_silent(error)) {
        let _ = session.close();
    }
}
