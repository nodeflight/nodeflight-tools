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

//! Port of the command line, and the session of a command.

use std::path::Path;

use nf_device::connect::{Connector, Port, SessionOf};
use nfcp::{Clock, Session, Transport};

use crate::failure::Failure;

/// Returns the port of the command line, not yet open.
pub fn port<'a, C: Connector>(
    path: Option<&'a Path>,
    connector: &'a C,
) -> Result<Port<'a, C>, Failure> {
    let path = path.ok_or_else(|| Failure::Usage("Missing argument `--port <PORT>`".into()))?;
    Ok(Port::new(path, connector))
}

/// Opens the port and a session, runs `command`, and ends the session.
pub fn session<C: Connector, R>(
    port: &Port<'_, C>,
    command: impl FnOnce(&mut SessionOf<'_, '_, C>) -> Result<R, Failure>,
) -> Result<R, Failure> {
    let mut client = port.client()?;
    let mut session = client.open()?;
    let result = command(&mut session);
    close(session, &result);
    result
}

/// Ends the session after a command with `result`.
pub fn close<T: Transport, C: Clock, R>(session: Session<'_, T, C>, result: &Result<R, Failure>) {
    let error = match result {
        Err(Failure::Library(failure)) => failure.device_error(),
        _ => None,
    };
    nf_device::connect::close(session, error);
}
