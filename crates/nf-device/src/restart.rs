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

//! Restart of a device, and the end of its load.

use std::time::Duration;

use nfcp::client::Logged;
use nfcp::state::{ChipId, LoadStatus};
use nfcp::{Clock, Error, Session, Transport};

use crate::deploy::Changed;
use crate::failure::Failure;
use crate::parameters::Listing;

/// Time for a restart with the load of the configuration.
const RESTART_TIMEOUT: Duration = Duration::from_secs(30);

/// Time for a load that is not finished when the session opens. The device
/// refuses to restart before.
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);

/// End of a restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restarted {
    /// End of the load.
    pub load: LoadStatus,
    /// Log lines since the device took the new session, with the times of their arrival.
    pub logs: Vec<Logged>,
}

/// Restart that has not succeeded.
#[derive(Debug)]
pub enum Unrestarted {
    /// The device was not asked, or has refused.
    Refused(Failure),
    /// The request was possibly sent. The end is not known.
    Unknown(Failure),
}

impl Unrestarted {
    pub fn failure(&self) -> &Failure {
        match self {
            Self::Refused(failure) | Self::Unknown(failure) => failure,
        }
    }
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

/// Restarts the device and waits for the end of the load. Drops the log lines
/// from before.
pub fn restart<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
) -> Result<Restarted, Error> {
    session.take_logs();
    let load = session.restart(RESTART_TIMEOUT)?;
    // A request receives the lines that are on their way.
    session.load_status()?;
    let logs = session.take_timed_logs();
    Ok(Restarted { load, logs })
}

/// Restarts the device that the user has seen, as [`restart`] does. `chip` is its chip ID and
/// `parameters` its answer from then, whose values the restart drops.
///
/// Waits up to 10 s for the end of a load in progress. Another chip or another answer is
/// [`Failure::Changed`], and the device is not asked. The protocol has no restart with a
/// condition: a write between the comparison and the restart is lost.
pub fn restart_seen<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    chip: Option<&ChipId>,
    parameters: &Listing,
) -> Result<Restarted, Unrestarted> {
    check_seen(session, chip, parameters).map_err(Unrestarted::Refused)?;
    restart(session).map_err(|error| match error {
        Error::Reset(_) => Unrestarted::Refused(error.into()),
        error => Unrestarted::Unknown(error.into()),
    })
}

/// Fails unless the device is as the user has seen it and can restart.
fn check_seen<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    chip: Option<&ChipId>,
    parameters: &Listing,
) -> Result<(), Failure> {
    Changed::check_chip(chip, session.chip_id()?.as_ref())?;
    // The device refuses to tell its parameters and to restart before.
    if wait_loaded(session)? == LoadStatus::Loading {
        return Err(Error::LoadTimeout.into());
    }
    parameters.check(session)?;
    Ok(())
}
