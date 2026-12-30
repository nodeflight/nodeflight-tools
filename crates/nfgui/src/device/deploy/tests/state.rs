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

//! Phases of a deployment for the reports of the thread, without a device.

use nf_device::Failure;
use nf_device::cancel::Cancel;
use nf_device::restart::Unrestarted;

use super::*;
use crate::device::deploy::{Failed, Fault, Purpose, Report};

struct Case {
    deployments: Deployments,
    source: Source,
    cancel: Cancel,
    thread: Option<Sender<Report>>,
}

fn run(losses: usize) -> Run {
    Run {
        chip: None,
        restarts: 0,
        losses,
    }
}

impl Case {
    /// Begins a deployment.
    fn new(name: &str) -> Self {
        let project = Project::new(&format!("gui_deploy_state_{name}"));
        project.build();
        let source = source(&project);
        let (thread, reports) = channel();
        let cancel = Cancel::new();
        let mut deployments = Deployments::default();
        deployments.work(source.clone(), run(0), cancel.clone(), reports);
        Self {
            deployments,
            source,
            cancel,
            thread: Some(thread),
        }
    }

    fn tell(&mut self, report: Report) {
        self.thread.as_ref().unwrap().send(report).unwrap();
        self.deployments.poll();
    }

    /// Ends the deployment with a device that is not as the user has seen it.
    fn change(&mut self) {
        let failure = Failure::from(Changed::Parameters);
        self.tell(Report::Failed(Fault::of(&failure)));
        self.tell(Report::Ended(Err(Unfinished::Failed(Box::new(Failed {
            reason: failure.into(),
            left: Left::Unchanged,
        })))));
    }

    #[track_caller]
    fn outcome(&self) -> &Outcome {
        match self.deployments.phase() {
            Phase::Ended(end) => {
                let build = end.purpose().build().unwrap();
                assert!(Arc::ptr_eq(build, &self.source.build));
                end.outcome()
            }
            _ => panic!("no end"),
        }
    }
}

#[test]
fn a_thread_that_ends_without_a_report_ends_the_deployment() {
    let mut case = Case::new("lost");
    case.tell(Report::Event(Event::Verified));
    let Phase::Working(working) = case.deployments.phase() else {
        panic!("deployment runs");
    };
    assert_eq!(working.events(), [Event::Verified]);
    assert!(Arc::ptr_eq(&working.source().build, &case.source.build));
    case.thread = None;
    case.deployments.poll();
    assert!(matches!(case.outcome(), Outcome::Lost(events) if *events == [Event::Verified]));
    assert!(!case.deployments.is_working());
}

#[test]
fn a_failure_keeps_the_events_until_the_state_of_the_device() {
    let mut case = Case::new("failing");
    case.tell(Report::Event(Event::Verified));
    let fault = Fault::Failed(vec!["[device error]: Broken".to_owned()]);
    case.tell(Report::Failed(fault.clone()));
    let Phase::Failing(failing) = case.deployments.phase() else {
        panic!("thread looks at the device");
    };
    assert_eq!(*failing.fault(), fault);
    assert_eq!(failing.events(), [Event::Verified]);
    assert!(Arc::ptr_eq(&failing.source().build, &case.source.build));
    assert!(case.deployments.is_working());
}

#[test]
fn a_changed_device_waits_for_its_next_run() {
    let mut case = Case::new("changed");
    case.change();
    let Phase::Returning(returning) = case.deployments.phase() else {
        panic!("device comes back");
    };
    assert_eq!(*returning.changed(), Changed::Parameters);
    assert!(matches!(returning.left(), Left::Unchanged));
    // The last session has the same run.
    assert!(case.deployments.take_returned(&run(0)).is_none());
    let (purpose, cause) = case.deployments.take_returned(&run(1)).unwrap();
    assert!(matches!(purpose, Purpose::Deployment(_)));
    assert!(matches!(cause, Cause::Changed { .. }));
}

/// No device comes back after the end of the connection.
#[test]
fn a_changed_device_without_a_connection_is_an_end() {
    for is_before in [true, false] {
        let mut case = Case::new(&format!("ended_{is_before}"));
        if is_before {
            case.cancel.end();
        }
        case.change();
        case.deployments.end_connection();
        let outcome = case.outcome();
        assert!(matches!(outcome, Outcome::Unfinished { .. }), "{outcome:?}");
    }
}

#[test]
fn only_a_restart_that_was_possibly_requested_can_have_happened() {
    let lines = |unrestarted| Fault::of_restart(&unrestarted).messages();
    let failure = || Failure::Device(nfcp::Error::LoadTimeout);
    let reason = failure().messages();
    assert_eq!(lines(Unrestarted::Refused(failure())), reason);
    let expected = [reason, vec!["Device can have restarted".to_owned()]].concat();
    assert_eq!(lines(Unrestarted::Unknown(failure())), expected);
}
