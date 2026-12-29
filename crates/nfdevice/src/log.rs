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

//! `nfdevice log`.

use std::time::Duration;

use nf_device::connect::{Connector, Port};
use nfcp::{Clock, Error};

use crate::cli::LogArgs;
use crate::console::Console;
use crate::failure::Failure;
use crate::{Status, show};

/// Time for a device to return after a restart or a removed port.
const RECONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Prints the log until `--for` ends. A restart of the device interrupts the
/// log and does not end it.
pub fn run<C: Connector>(
    arguments: &LogArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let clock = port.clock();
    let start = clock.now();
    let end = arguments
        .duration
        .map_or(Duration::MAX, |d| start.saturating_add(d));
    let mut client = port.client()?;
    let mut session = client.open()?;
    // An error here comes again in the loop, or leaves the chip unknown.
    let chip = session.chip_id().ok().flatten();
    loop {
        match session.wait_log(end.saturating_sub(clock.now())) {
            Ok(Some(message)) => console.line(show::log(&message))?,
            Ok(None) => break,
            Err(Error::SessionRestarted) => {
                console.message("[session warning]: Session opened anew, log lines missed");
            }
            Err(error @ (Error::Transport(_) | Error::LinkLost)) => {
                console.message(&error);
                session = client.reconnect(RECONNECT_TIMEOUT)?;
                session.check_chip(chip.as_ref())?;
                console.message("[session warning]: Session opened anew, log lines missed");
            }
            Err(error) => return Err(error.into()),
        }
        if clock.now() >= end {
            break;
        }
    }
    let rest = session.take_logs();
    // The device ends the session by its timeout when this fails.
    let _ = session.close();
    for message in rest.iter().chain(&client.take_logs()) {
        console.line(show::log(message))?;
    }
    Ok(Status::Success)
}
