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

//! `nfdevice reset`, and the restart that a deployment ends with.

use std::time::Duration;

use nfcp::mgmt::LogMessage;
use nfcp::state::LoadStatus;
use nfcp::{Clock, Error, Session, Transport};

use crate::connect::{Connector, Port};
use crate::console::Console;
use crate::failure::Failure;
use crate::{Status, show};

/// Time for a restart with the load of the configuration.
const RESTART_TIMEOUT: Duration = Duration::from_secs(30);

/// Time for a load that is not finished when the session opens. The device
/// refuses to restart before.
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);

/// End of a restart.
pub struct Restarted {
    pub load: LoadStatus,
    /// Log lines since the device took the new session.
    pub logs: Vec<LogMessage>,
}

/// Waits for the end of a load in progress. A load without an end is no error.
pub fn wait_loaded<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
) -> Result<LoadStatus, Error> {
    match session.wait_loaded(LOAD_TIMEOUT) {
        Err(Error::LoadTimeout) => Ok(LoadStatus::Loading),
        result => result,
    }
}

/// Restarts the device and waits for the end of the load.
pub fn restart<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
) -> Result<Restarted, Error> {
    session.take_logs();
    let load = session.restart(RESTART_TIMEOUT)?;
    // A request receives the lines that are on their way.
    session.load_status()?;
    let logs = session.take_logs();
    Ok(Restarted { load, logs })
}

pub fn run<C: Connector>(port: &Port<'_, C>, console: &mut Console<'_>) -> Result<Status, Failure> {
    port.session(|session| {
        wait_loaded(session)?;
        let restarted = restart(session)?;
        console.line(format!("load: {}", show::load(&restarted.load)))?;
        if restarted.load == LoadStatus::Complete {
            return Ok(Status::Success);
        }
        for message in &restarted.logs {
            console.line(format!("log: {}", show::log(message)))?;
        }
        Ok(Status::Findings)
    })
}
