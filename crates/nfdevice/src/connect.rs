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
use std::time::Duration;

use nf_device::connect::{Connector, Port, SessionOf};
use nfcp::{Clock, Session, Transport};

use crate::cli::{Cli, Command};
use crate::failure::Failure;

/// Time between two attempts to open a port.
const RETRY_INTERVAL: Duration = Duration::from_millis(100);

/// Returns the port of the command line, not yet open.
pub fn port<'a, C: Connector>(
    path: Option<&'a Path>,
    connector: &'a C,
) -> Result<Port<'a, C>, Failure> {
    let path = path.ok_or_else(|| Failure::Usage("Missing argument `--port <PORT>`".into()))?;
    Ok(Port::new(path, connector))
}

/// Waits for the port as `--wait` tells, before the command opens it.
///
/// The port opens and closes once here. A command reads the USB serial number of its port
/// before it opens it, which needs a port that is there.
pub fn wait<C: Connector>(cli: &Cli, connector: &C) -> Result<(), Failure> {
    let Some(limit) = cli.wait else {
        return Ok(());
    };
    match (&cli.command, cli.port.as_deref()) {
        (Command::Update(arguments), None) if arguments.dfu => Err(Failure::Usage(
            "Unexpected argument `--wait <SECONDS>` without `--port <PORT>`".into(),
        )),
        // The port is there after the update only, which waits for it by itself.
        (Command::Update(arguments), Some(_)) if arguments.dfu => Ok(()),
        (_, Some(path)) => wait_for(path, limit, connector),
        // The command reports the missing argument.
        (_, None) => Ok(()),
    }
}

/// Every error counts as one that can pass: the system can refuse the access to a new port
/// for a moment.
fn wait_for<C: Connector>(path: &Path, limit: Duration, connector: &C) -> Result<(), Failure> {
    let clock = connector.clock();
    let end = clock.now().saturating_add(limit);
    while let Err(error) = connector.open(path) {
        let rest = end.saturating_sub(clock.now());
        if rest.is_zero() {
            return Err(error.into());
        }
        clock.sleep(rest.min(RETRY_INTERVAL));
    }
    Ok(())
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
