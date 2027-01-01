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

//! Job on its way to the thread with the port.

use std::fmt;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use nf_device::cancel::Cancel;
use nf_device::connect::Connector;
use nf_device::update::{Event, Left};

use super::job::{Board, Ended, Job, Report, Unfinished, Unstarted, run};
use crate::host::Wake;

/// Job with the way for its reports. An update that no thread begins ends with a report of
/// that.
pub struct Assignment {
    job: Job,
    cancel: Cancel,
    reports: Sender<Report>,
    wake: Wake,
    is_begun: bool,
}

/// What a thread does with its connection after a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Aftermath {
    /// The device of the connection can be back at any of its paths.
    Search,
    /// The device of the connection has answered at this port.
    Answered(PathBuf),
    /// The device of the connection has no firmware that runs.
    BootLoader,
}

impl Assignment {
    pub fn new(job: Job, cancel: Cancel, reports: Sender<Report>, wake: Wake) -> Self {
        Self {
            job,
            cancel,
            reports,
            wake,
            is_begun: false,
        }
    }

    /// Does the job. The caller has closed the port of the device.
    pub fn run<C: Connector>(mut self, connector: &C) -> Aftermath {
        self.is_begun = true;
        // A board from the boot loader can be another one than the device of a connection.
        let is_own =
            matches!(&self.job, Job::Update(job) if matches!(job.board, Board::Connected(_)));
        let mut aftermath = Aftermath::Search;
        run(connector, &self.job, &self.cancel, &mut |report| {
            if is_own {
                match &report {
                    Report::Event(Event::Answered { port, .. }) => {
                        aftermath = Aftermath::Answered(port.clone());
                    }
                    Report::Ended(Ended::Update(Err(Unfinished::Failed(failed))))
                        if is_in_boot_loader(&failed.left) =>
                    {
                        aftermath = Aftermath::BootLoader;
                    }
                    _ => {}
                }
            }
            self.send(report);
        });
        aftermath
    }

    fn send(&self, report: Report) {
        // The program can be at its end.
        if self.reports.send(report).is_ok() {
            (self.wake)();
        }
    }
}

impl Drop for Assignment {
    fn drop(&mut self) {
        if !self.is_begun && matches!(self.job, Job::Update(_)) {
            let unstarted = Unfinished::Unstarted(Unstarted::Link);
            self.send(Report::Ended(Ended::Update(Err(unstarted))));
        }
    }
}

impl fmt::Debug for Assignment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("Assignment");
        debug.field("job", &self.job).finish_non_exhaustive()
    }
}

fn is_in_boot_loader(left: &Left) -> bool {
    match left {
        Left::Requested { .. }
        | Left::BootLoader { .. }
        | Left::Unanswered { .. }
        | Left::Changing { .. }
        | Left::Complete => true,
        Left::Absent
        | Left::Silent
        | Left::Running
        | Left::Refused { .. }
        | Left::Restarted
        | Left::Mute(_)
        | Left::Started(_) => false,
    }
}
