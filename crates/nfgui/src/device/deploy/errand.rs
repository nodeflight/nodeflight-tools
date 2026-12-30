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

//! Work of a deployment or a restart in the open session of the thread.

use std::sync::Arc;

use nf_device::Failure;
use nf_device::deploy;
use nf_device::parameters::Listing;
use nf_device::restart::wait_loaded;
use nfcp::state::LoadStatus;
use nfcp::{Clock, Error, Session, Transport};

use super::super::worker::{Answer, Run, Ticket};
use super::{Fault, Purpose, Seen, Source, Subject};

/// Request for one [`Answer`]. It fails in any other run than its own.
#[derive(Debug)]
pub enum Errand {
    /// Looks at the device. Changes nothing.
    Look {
        ticket: Ticket,
        run: Run,
        purpose: Purpose,
    },
    /// Restarts the device that the user has seen.
    Restart {
        ticket: Ticket,
        run: Run,
        seen: Arc<Seen>,
    },
}

/// Device as a look has found it.
#[derive(Debug)]
pub struct Looked {
    pub subject: Subject,
    /// Writes of parameters since the start; `None` when the device does not tell.
    pub writes: Option<u32>,
}

impl Errand {
    pub fn run(&self) -> &Run {
        match self {
            Self::Look { run, .. } | Self::Restart { run, .. } => run,
        }
    }

    /// Returns the answer for an errand that has asked nothing of the device.
    pub fn refuse(self, reason: &str) -> Answer {
        let reasons = vec![reason.to_owned()];
        match self {
            Self::Look { ticket, .. } => Answer::Looked {
                ticket,
                result: Err(reasons),
            },
            Self::Restart { ticket, .. } => Answer::Restarted {
                ticket,
                result: Err(Fault::Failed(reasons)),
            },
        }
    }
}

/// Looks at the device. No file is open on it.
pub fn look<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    purpose: Purpose,
) -> Result<Looked, Failure> {
    let subject = match purpose {
        Purpose::Deployment(source) => {
            let Source { build, catalog } = &source;
            let look = Arc::new(deploy::look(session, build, Some(catalog))?);
            Subject::Deployment { source, look }
        }
        Purpose::Restart(project) => {
            let start = session.sample_uptime()?;
            // The device refuses to tell its parameters before.
            if wait_loaded(session)? == LoadStatus::Loading {
                return Err(Error::LoadTimeout.into());
            }
            let seen = Arc::new(Seen {
                chip: session.chip_id()?,
                parameters: Listing::read(session)?,
            });
            // The answers from before and after a restart are no state of the device.
            if start.is_before_restart(&session.sample_uptime()?) {
                return Err(Error::SessionRestarted.into());
            }
            Subject::Restart { project, seen }
        }
    };
    let writes = match session.parameter_summary() {
        Ok(summary) => Some(summary.changes),
        Err(Error::Failure { .. } | Error::Rejected { .. }) => None,
        Err(error) => return Err(error.into()),
    };
    Ok(Looked { subject, writes })
}
