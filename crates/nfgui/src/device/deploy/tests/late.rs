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

//! A deployment that the thread cannot begin at once never starts.

use std::sync::mpsc::channel;

use super::*;
use crate::device::deploy::{Assignment, Deployment, Report, Subject};
use crate::device::job;
use crate::device::worker::Request;

/// Lets the device be back for some time, and checks that nothing has happened to it.
#[track_caller]
fn assert_never_starts(window: &mut Window, mark: (usize, u32)) {
    window.plug();
    window.pass();
    window.assert_untouched(mark);
    window.assert_unstarted(Unstarted::Link);
    let message = Unstarted::Link.message();
    let expected = "[deploy error]: Link to device lost before start of deployment";
    assert_eq!(message, Some(expected));
}

/// Returns the deployment that the question asks for.
fn confirmed(window: &Window) -> Deployment {
    let Subject::Deployment { source, look } = window.question().subject().clone() else {
        panic!("question is about a restart");
    };
    let run = window.question().run().clone();
    Deployment { source, look, run }
}

/// Gives a deployment to the thread without the checks of the window, as one that was on its
/// way.
fn give(window: &Window, deployment: Deployment) -> Receiver<Report> {
    let worker = window.device.link.worker().expect("connection goes on");
    let (sender, reports) = channel();
    let assignment = Assignment::new(deployment, worker.cancel(), sender, Arc::new(|| {}));
    let assignment = job::Assignment::Deployment(Box::new(assignment));
    worker.ask(Request::Job(assignment));
    reports
}

#[track_caller]
fn assert_unstarted(reports: &Receiver<Report>, expected: Unstarted) {
    let report = reports.recv_timeout(PATIENCE).expect("report comes");
    let is_expected = matches!(&report, Report::Ended(Err(Unfinished::Unstarted(own)))
        if *own == expected);
    assert!(is_expected, "{report:?}");
    assert!(reports.recv_timeout(PATIENCE).is_err(), "last report");
}

/// The thread waits for an answer while the deployment waits in its queue.
#[test]
fn a_link_that_is_lost_before_the_thread_takes_the_deployment() {
    let mut window = Window::new("late_queue");
    window.ask();
    let mark = window.mark();
    let stopped = window.site.stop_at(None, 1);
    stopped.wait();
    window.begin();
    window.unplug();
    stopped.release();
    window.assert_unstarted(Unstarted::Link);
    assert_never_starts(&mut window, mark);
}

/// The window has not learned yet that the link is lost.
#[test]
fn a_deployment_that_comes_while_the_link_is_lost() {
    let mut window = Window::new("late_lost");
    window.ask();
    let mark = window.mark();
    window.unplug();
    window.until("loss", |device| matches!(device.link, Link::Lost { .. }));
    let reports = give(&window, confirmed(&window));
    assert_unstarted(&reports, Unstarted::Link);
    window.plug();
    window.pass();
    window.assert_untouched(mark);
}

/// The deployment comes after the last look at the queue without a session, and before the
/// first one in the next session.
#[test]
fn a_deployment_that_comes_during_the_next_start_of_a_session() {
    let mut window = Window::new("late_session");
    window.ask();
    let mark = window.mark();
    window.unplug();
    window.until("loss", |device| matches!(device.link, Link::Lost { .. }));
    let stopped = window.site.stop_at(None, 1);
    window.plug();
    stopped.wait();
    let reports = give(&window, confirmed(&window));
    stopped.release();
    assert_unstarted(&reports, Unstarted::Link);
    window.pass();
    window.assert_untouched(mark);
}

#[test]
fn a_deployment_for_a_run_before_a_restart() {
    let mut window = Window::new("late_restart");
    window.ask();
    let deployment = confirmed(&window);
    // The link goes on over this one.
    window.ask_restart();
    window.begin();
    window.finish();
    window.until("restart", |device| match &device.link {
        Link::Connected { board, .. } => board.run.restarts == 1,
        _ => false,
    });
    assert_eq!(window.run().losses, 0);
    let mark = window.mark();
    let reports = give(&window, deployment);
    assert_unstarted(&reports, Unstarted::Restarted);
    window.pass();
    window.assert_untouched(mark);
}

#[test]
fn a_deployment_in_the_queue_at_the_end_of_the_connection() {
    let mut window = Window::new("late_disconnect");
    window.ask();
    let mark = window.mark();
    let stopped = window.site.stop_at(None, 1);
    stopped.wait();
    window.begin();
    window.device.disconnect();
    stopped.release();
    let outcome = window.finish();
    let is_unstarted = matches!(
        outcome,
        Outcome::Unfinished {
            unfinished: Unfinished::Unstarted(_),
            ..
        }
    );
    assert!(is_unstarted, "{outcome:?}");
    window.connect();
    window.pass();
    window.assert_untouched(mark);
}

/// An update that waits over the loss begins, and the deployment beside it does not.
#[test]
fn an_update_still_begins_after_a_loss() {
    let mut window = Window::new("late_update");
    window.ask();
    let mark = window.mark();
    window.unplug();
    window.until("loss", |device| matches!(device.link, Link::Lost { .. }));
    let reports = give(&window, confirmed(&window));
    // The bus of the simulation has no board in the boot loader.
    window.device.update(crate::device::UpdateAct::Look);
    assert_unstarted(&reports, Unstarted::Link);
    window.until("end of look", |device| !device.updates().is_working());
    assert!(window.gaps().contains(&"-- Firmware update --".to_owned()));
    window.plug();
    window.pass();
    window.assert_untouched(mark);
}
