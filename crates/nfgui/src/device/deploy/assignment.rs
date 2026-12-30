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

//! Deployment on its way to the thread with the port, and what that thread reports back.

use std::cell::Cell;
use std::convert::Infallible;
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Duration;

use nf_device::Failure;
use nf_device::cancel::{Cancel, Cancellable, Interruptible, Stopped};
use nf_device::connect::Connector;
use nf_device::deploy::{
    Basis, Changed, Deployed, Event, Failed as FailedWork, Left, Look, Options, deploy,
};
use nf_device::observer::Observer;
use nf_device::port::Tracked;
use nf_device::restart::Unrestarted;
use nfcp::{Client, Clock};

use super::super::worker::{Change, Run};
use super::Source;
use crate::host::Wake;

/// Time after the end of the connection from which the port of a deployment gives no answer. An
/// [`Interruptible`] works for the first 300 ms.
const CLOSED: Duration = Duration::from_millis(600);
/// Time that a wait counts for after [`CLOSED`], at least the timeout of the questions that
/// follow a failure.
const SKIP: Duration = Duration::from_secs(30);

/// Line for a restart whose end is not known.
pub const RESTART_POSSIBLE: &str = "Device can have restarted";

/// Deployment that the user has confirmed.
#[derive(Debug)]
pub struct Deployment {
    pub source: Source,
    /// Device as the user has seen it.
    pub look: Arc<Look>,
    /// Run of the device at the look.
    pub run: Run,
}

/// End of a deployment that the library has begun and that did not succeed.
pub type Failed = FailedWork<Stopped<Infallible>>;

/// Why a deployment or a restart has failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The device is not as the user has seen it.
    Changed(Changed),
    /// Lines with the reason.
    Failed(Vec<String>),
}

impl Fault {
    pub fn of(failure: &Failure) -> Self {
        match failure {
            Failure::Changed(changed) => Self::Changed(Changed::clone(changed)),
            failure => Self::Failed(failure.messages()),
        }
    }

    /// Returns the reason for a restart.
    pub fn of_restart(unrestarted: &Unrestarted) -> Self {
        match (Self::of(unrestarted.failure()), unrestarted) {
            (Self::Failed(mut messages), Unrestarted::Unknown(_)) => {
                messages.push(RESTART_POSSIBLE.to_owned());
                Self::Failed(messages)
            }
            (fault, _) => fault,
        }
    }

    /// Returns the lines for the user.
    pub fn messages(&self) -> Vec<String> {
        match self {
            Self::Changed(changed) => Failure::from(changed.clone()).messages(),
            Self::Failed(messages) => messages.clone(),
        }
    }
}

/// Message of the thread about its deployment. `Ended` is the last one.
#[derive(Debug)]
pub enum Report {
    Event(Event),
    /// The deployment has failed. The thread still asks the device what it has, which can take
    /// minutes.
    Failed(Fault),
    Ended(Result<Deployed, Unfinished>),
}

/// Deployment without the build on the device, or without a sign of it.
#[derive(Debug)]
pub enum Unfinished {
    /// The device was not asked for anything.
    Unstarted(Unstarted),
    Failed(Box<Failed>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unstarted {
    Cancelled,
    /// The link was lost, or the connection has ended, before the thread had the deployment.
    Link,
    /// The device has restarted since the look.
    Restarted,
}

impl Unstarted {
    /// Returns the message; `None` for a cancel.
    pub fn message(self) -> Option<&'static str> {
        match self {
            Self::Cancelled => None,
            Self::Link => Some("[deploy error]: Link to device lost before start of deployment"),
            Self::Restarted => Some("[deploy error]: Device restarted before start of deployment"),
        }
    }
}

/// Deployment with the way for its reports. One that no thread begins ends with a report of
/// that, whoever drops it.
pub struct Assignment {
    deployment: Deployment,
    /// The one of the connection.
    cancel: Cancel,
    reports: Sender<Report>,
    wake: Wake,
    /// The thread has begun it, or has refused it with a report.
    is_taken: bool,
}

impl Assignment {
    pub fn new(
        deployment: Deployment,
        cancel: Cancel,
        reports: Sender<Report>,
        wake: Wake,
    ) -> Self {
        Self {
            deployment,
            cancel,
            reports,
            wake,
            is_taken: false,
        }
    }

    /// Returns the assignment for the run of the device that the user has seen. Refuses it in
    /// any other one: the device and its surroundings can have changed since the click.
    pub fn admit(self, present: &Run) -> Option<Self> {
        match present.change(&self.deployment.run) {
            None => return Some(self),
            Some(Change::Restarted) => self.refuse(Unstarted::Restarted),
            Some(Change::Chip | Change::Interrupted) => self.refuse(Unstarted::Link),
        }
        None
    }

    /// Ends the deployment before its start.
    pub fn refuse(mut self, reason: Unstarted) {
        self.is_taken = true;
        self.send(Report::Ended(Err(Unfinished::Unstarted(reason))));
    }

    /// Deploys the build to the device at a path. The caller has closed the port. `watch` gets
    /// each event before the window, with times of `clock`.
    pub fn run<C: Connector, K: Clock + Clone>(
        mut self,
        connector: &C,
        path: &Path,
        clock: K,
        watch: impl FnMut(&Event),
    ) {
        if self.cancel.is_due() {
            return self.refuse(Unstarted::Cancelled);
        }
        self.is_taken = true;
        let result = self.deploy(connector, path, clock, watch);
        self.send(Report::Ended(result.map_err(Unfinished::Failed)));
    }

    /// The observer, which can keep the connection, ends with this function. Its owner prepares
    /// the next work after the last report.
    fn deploy<C: Connector, K: Clock + Clone>(
        &self,
        connector: &C,
        path: &Path,
        clock: K,
        watch: impl FnMut(&Event),
    ) -> Result<Deployed, Box<Failed>> {
        let Deployment { source, look, .. } = &self.deployment;
        let port = Tracked::open(path, connector).map_err(|error| {
            Box::new(Failed {
                reason: Failure::from(error).into(),
                left: Left::Unchanged,
            })
        })?;
        let port = Interruptible::new(port, clock.clone(), self.cancel.clone());
        let mut client = Client::new(port, Hurried::new(clock, self.cancel.clone()));
        let options = Options {
            catalog: Some(&source.catalog),
            basis: Basis::Seen(look),
        };
        let reporter = Reporter {
            assignment: self,
            watch,
        };
        let mut observer = Cancellable::new(&self.cancel, reporter);
        deploy(&mut client, &source.build, options, &mut observer)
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
        if !self.is_taken {
            let unstarted = Unfinished::Unstarted(Unstarted::Link);
            self.send(Report::Ended(Err(unstarted)));
        }
    }
}

impl fmt::Debug for Assignment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = formatter.debug_struct("Assignment");
        debug
            .field("deployment", &self.deployment)
            .finish_non_exhaustive()
    }
}

struct Reporter<'a, F> {
    assignment: &'a Assignment,
    watch: F,
}

impl<F: FnMut(&Event)> Observer<Event> for Reporter<'_, F> {
    type Stop = Infallible;

    fn event(&mut self, event: Event) -> Result<(), Infallible> {
        (self.watch)(&event);
        self.assignment.send(Report::Event(event));
        Ok(())
    }

    fn failed(&mut self, failure: &Failure) {
        self.assignment.send(Report::Failed(Fault::of(failure)));
    }
}

/// Clock of the client of a deployment, whose waits count for more after the end of the
/// connection.
///
/// After a failure, the library asks the device for some 90 s what it has. The port gives no
/// answer after the end of the connection, and the next connection waits for this thread.
struct Hurried<K> {
    clock: K,
    cancel: Cancel,
    /// Time of the first wait after the end of the connection.
    ended: Cell<Option<Duration>>,
    skipped: Cell<Duration>,
}

impl<K: Clock> Hurried<K> {
    fn new(clock: K, cancel: Cancel) -> Self {
        Self {
            clock,
            cancel,
            ended: Cell::default(),
            skipped: Cell::default(),
        }
    }
}

impl<K: Clock> Clock for Hurried<K> {
    fn now(&self) -> Duration {
        self.clock.now() + self.skipped.get()
    }

    fn sleep(&self, duration: Duration) {
        self.clock.sleep(duration);
        if !self.cancel.is_ended() {
            return;
        }
        let now = self.clock.now();
        let ended = self.ended.get().unwrap_or(now);
        self.ended.set(Some(ended));
        // An answer after a skip would look like one after a restart.
        if now >= ended + CLOSED {
            self.skipped.set(self.skipped.get() + SKIP);
        }
    }
}
