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

//! Serial ports of the host.

use std::path::Path;

use nfcp::{SystemClock, Transport};
use nfdevice::{ConnectError, Connector};

/// Serial ports. This build has no driver for them, so every port fails.
pub struct SerialPorts;

impl Connector for SerialPorts {
    type Transport = Box<dyn Transport>;
    type Clock = SystemClock;

    fn open(&self, _port: &Path) -> Result<Self::Transport, ConnectError> {
        Err(ConnectError::new("Missing serial port support in nfdevice"))
    }

    fn clock(&self) -> SystemClock {
        SystemClock::new()
    }
}
