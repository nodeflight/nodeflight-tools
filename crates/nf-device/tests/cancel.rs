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

//! Cancel of a deployment, and the end of its connection.

#[path = "../../nfdevice/tests/common/mod.rs"]
mod common;

use std::cell::Cell;
use std::convert::Infallible;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use common::{Device, FINAL, Held, Project};
use nf_device::cancel::{Cancel, Cancellable, Interruptible, Request, Stopped};
use nf_device::deploy::{Deployed, Event, Failed, Left, Options, deploy};
use nf_device::observer::{Observer, Reason};
use nf_device::port::Tracked;
use nf_device::{Build, Failure};
use nfcp::param::Value;
use nfcp::simulator::{Fault, SimulatedClock, Trigger};
use nfcp::{Client, Error, Transport};

const WRITE: (u8, u8) = (2, 4);
const RENAME: (u8, u8) = (2, 6);

/// Files of the build that a deployment has to write.
const DIFFERENT: usize = 3;

/// Device that runs a build, and another build with three other files.
struct Case {
    device: Device,
    old: Held,
    new: Held,
    build: Build,
    cancel: Cancel,
}

type Outcome = Result<Deployed, Box<Failed<Stopped<Infallible>>>>;
type CancelledClient<'a> = Client<Interruptible<Hooked<'a>, SimulatedClock>, SimulatedClock>;

/// Port that calls a function once a request was sent, before the answer is read.
struct Hooked<'a> {
    port: Tracked<'a, Device>,
    device: &'a Device,
    /// Operation, and the number of its requests before the call.
    at: ((u8, u8), usize),
    hook: Option<Box<dyn FnOnce() + 'a>>,
}

impl Transport for Hooked<'_> {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        self.port.read(buffer, timeout)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.port.write(bytes)?;
        let (operation, count) = self.at;
        if self
            .device
            .operations(0)
            .iter()
            .filter(|own| **own == operation)
            .count()
            == count
            && let Some(hook) = self.hook.take()
        {
            hook();
        }
        Ok(())
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.port.reopen()
    }
}

impl Case {
    fn new(name: &str) -> Self {
        let project = Project::new(name);
        let device = Device::running(&project);
        let old = project.built();
        project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
        project.edit("system.nfgraph", "frequency=1000", "frequency=500");
        let new = project.build().built();
        let pairs = old.iter().zip(&new);
        assert_eq!(pairs.filter(|(old, new)| old != new).count(), DIFFERENT);
        Self {
            device,
            old,
            new,
            build: Build::read(Path::new(&project.out())).expect("build is valid"),
            cancel: Cancel::new(),
        }
    }

    /// Opens the port with a request to `cancel` after the request `count` of an operation.
    /// The cell gets the answer.
    fn client(
        &self,
        operation: (u8, u8),
        count: usize,
        request: fn(&Cancel) -> Request,
    ) -> (CancelledClient<'_>, Rc<Cell<Option<Request>>>) {
        let answer = Rc::new(Cell::new(None));
        let (cancel, cell) = (self.cancel.clone(), answer.clone());
        let port = Hooked {
            port: Tracked::open(Path::new("sim"), &self.device).expect("port opens"),
            device: &self.device,
            at: (operation, count),
            hook: Some(Box::new(move || cell.set(Some(request(&cancel))))),
        };
        let clock = self.device.simulator().clock();
        let port = Interruptible::new(port, clock.clone(), self.cancel.clone());
        (Client::new(port, clock), answer)
    }

    fn deploy(&self, client: &mut CancelledClient<'_>, react: impl FnMut(&Event)) -> Outcome {
        let mut observer = Cancellable::new(&self.cancel, Reaction(react));
        deploy(client, &self.build, Options::default(), &mut observer)
    }

    /// Returns the number of requests to rename a file.
    fn renames(&self) -> usize {
        let operations = self.device.operations(0).into_iter();
        operations.filter(|operation| *operation == RENAME).count()
    }
}

/// Observer that never stops the work.
struct Reaction<F>(F);

impl<F: FnMut(&Event)> Observer<Event> for Reaction<F> {
    type Stop = Infallible;

    fn event(&mut self, event: Event) -> Result<(), Infallible> {
        self.0(&event);
        Ok(())
    }
}

#[track_caller]
fn assert_cancelled(outcome: Outcome) -> Left {
    let failed = *outcome.unwrap_err();
    assert!(
        matches!(failed.reason, Reason::Stopped(Stopped::Cancelled)),
        "{:?}",
        failed.reason
    );
    failed.left
}

/// Checks that the port fails once the time for the farewell is over.
#[track_caller]
fn assert_closed(case: &Case, client: &mut CancelledClient<'_>) {
    case.device.simulator().advance(Duration::from_secs(1));
    let start = case.device.simulator().requests().len();
    assert!(client.open().is_err());
    assert_eq!(case.device.simulator().requests().len(), start);
}

#[test]
fn a_cancel_before_the_renames_changes_no_file() {
    let case = Case::new("cancel_early");
    let (mut client, answer) = case.client(WRITE, 1, Cancel::cancel);
    let restarts = case.device.simulator().restarts();
    let left = assert_cancelled(case.deploy(&mut client, |_| {}));
    assert_eq!(answer.get(), Some(Request::InTime));
    assert!(matches!(left, Left::Known(known) if !known.restarted && !known.is_mixture()));
    assert_eq!(case.renames(), 0);
    // The temporary files are gone as well.
    assert_eq!(case.device.card().len(), FINAL.len());
    assert!(case.device.holds(&case.old));
    assert_eq!(case.device.simulator().restarts(), restarts);

    // The request counts until the next work is prepared. The connection goes on.
    assert_cancelled(case.deploy(&mut client, |_| {}));
    case.cancel.renew();
    let deployed = case.deploy(&mut client, |_| {}).unwrap();
    assert_eq!(deployed, Deployed::Restarted);
    assert!(case.device.holds(&case.new));
}

/// The inner observer has no event of renames that do not begin.
#[test]
fn a_cancel_after_the_last_upload_is_in_time() {
    let case = Case::new("cancel_last_upload");
    let (mut client, _) = case.client(WRITE, usize::MAX, Cancel::cancel);
    let (mut uploads, mut answer, mut is_renaming) = (0, None, false);
    let outcome = case.deploy(&mut client, |event| {
        uploads += usize::from(matches!(event, Event::Uploading { .. }));
        if uploads == DIFFERENT && answer.is_none() {
            answer = Some(case.cancel.cancel());
        }
        is_renaming |= matches!(event, Event::Renaming { .. });
    });
    assert_cancelled(outcome);
    assert_eq!((answer, is_renaming), (Some(Request::InTime), false));
    assert!(case.device.holds(&case.old));
}

#[test]
fn a_cancel_at_the_renames_is_too_late() {
    for count in 0..=DIFFERENT {
        let case = Case::new(&format!("cancel_late_{count}"));
        let (mut client, answer) = case.client(RENAME, count.max(1), Cancel::cancel);
        let outcome = case.deploy(&mut client, |event| {
            if count == 0 && matches!(event, Event::Renaming { .. }) {
                assert_eq!(case.cancel.cancel(), Request::TooLate);
            }
        });
        assert_eq!(outcome.unwrap(), Deployed::Restarted);
        assert_eq!(answer.get(), Some(Request::TooLate));
        assert!(case.device.holds(&case.new));
    }
}

#[test]
fn a_cancel_at_the_restart_is_too_late_without_a_file_to_write() {
    let case = Case::new("cancel_restart");
    case.device.hold(&case.new);
    case.device
        .simulator()
        .set_parameter("gen_amp", Value::Float(2.0));
    let (mut client, _) = case.client(RENAME, 1, Cancel::cancel);
    let mut answer = None;
    let outcome = case.deploy(&mut client, |event| {
        if *event == Event::Restarting {
            answer = Some(case.cancel.cancel());
        }
    });
    assert_eq!(outcome.unwrap(), Deployed::Restarted);
    assert_eq!((answer, case.renames()), (Some(Request::TooLate), 0));
}

#[test]
fn an_end_of_the_connection_before_the_renames_leaves_the_old_files() {
    let case = Case::new("end_early");
    let (mut client, answer) = case.client(WRITE, 1, Cancel::end);
    let restarts = case.device.simulator().restarts();
    case.deploy(&mut client, |_| {}).unwrap_err();
    assert_eq!(answer.get(), Some(Request::InTime));
    assert_eq!(case.renames(), 0);
    assert!(case.device.holds(&case.old));
    assert_eq!(case.device.simulator().restarts(), restarts);
}

#[test]
fn an_end_of_the_connection_within_the_renames_waits_for_the_last_one() {
    for count in 1..=DIFFERENT {
        let case = Case::new(&format!("end_renames_{count}"));
        let (mut client, answer) = case.client(RENAME, count, Cancel::end);
        let restarts = case.device.simulator().restarts();
        let mut is_ended_at_stored = None;
        let outcome = case.deploy(&mut client, |event| {
            assert!(!matches!(event, Event::Restarting), "connection goes on");
            if matches!(event, Event::Stored(_)) {
                is_ended_at_stored = Some(case.cancel.is_ended());
            }
        });
        assert_eq!(answer.get(), Some(Request::TooLate));
        assert!(case.device.holds(&case.new), "end after rename {count}");
        assert_eq!(case.renames(), DIFFERENT);
        let reason = outcome.unwrap_err().reason;
        assert!(
            matches!(reason, Reason::Failed(Failure::Device(Error::Transport(_)))),
            "{reason:?}"
        );
        assert_eq!(is_ended_at_stored, Some(true));
        assert_eq!(case.device.simulator().restarts(), restarts);
        assert_closed(&case, &mut client);
    }
}

/// Requests the end within the renames, and notes whether it has taken effect at the failure.
struct Failing<'a> {
    cancel: &'a Cancel,
    is_ended: &'a Cell<Option<bool>>,
}

impl Observer<Event> for Failing<'_> {
    type Stop = Infallible;

    fn event(&mut self, _: Event) -> Result<(), Infallible> {
        Ok(())
    }

    fn failed(&mut self, _: &Failure) {
        self.is_ended.set(Some(self.cancel.is_ended()));
    }
}

#[test]
fn an_end_of_the_connection_takes_effect_after_a_failed_rename() {
    let case = Case::new("end_failed");
    let (mut client, answer) = case.client(RENAME, 1, Cancel::end);
    // The status of an input or output error.
    let second = Trigger::on(RENAME.0, RENAME.1).after(1);
    case.device.simulator().inject(Fault::Fail(11), second);
    let is_ended = Cell::new(None);
    let failing = Failing {
        cancel: &case.cancel,
        is_ended: &is_ended,
    };
    let mut observer = Cancellable::new(&case.cancel, failing);
    let outcome = deploy(&mut client, &case.build, Options::default(), &mut observer);
    drop(observer);
    let reason = outcome.unwrap_err().reason;
    // The answer of the device, and not of a port that has ended.
    assert!(
        matches!(&reason, Reason::Failed(Failure::Replace(error))
            if !matches!(error.cause, Error::Transport(_))),
        "{reason:?}"
    );
    assert_eq!(answer.get(), Some(Request::TooLate));
    assert_eq!(is_ended.get(), Some(true));
    assert_closed(&case, &mut client);
}

/// The work has no event after its last rename when the observer has stopped it there.
#[test]
fn a_stop_of_the_observer_within_the_renames_does_not_keep_the_connection() {
    let case = Case::new("end_stopped");
    let (mut client, answer) = case.client(RENAME, 2, Cancel::end);
    let rename = Trigger::on(RENAME.0, RENAME.1).times(3);
    case.device.simulator().inject(Fault::LoseReply, rename);
    let stop = |event| match event {
        Event::RenameUnconfirmed(_) => Err("stop"),
        _ => Ok(()),
    };
    let mut observer = Cancellable::new(&case.cancel, stop);
    let outcome = deploy(&mut client, &case.build, Options::default(), &mut observer);
    drop(observer);
    assert_eq!(answer.get(), Some(Request::TooLate));
    let reason = outcome.unwrap_err().reason;
    assert!(
        matches!(reason, Reason::Stopped(Stopped::Observer("stop"))),
        "{reason:?}"
    );
    assert!(case.device.holds(&case.new));
    assert!(case.cancel.is_ended());
}
