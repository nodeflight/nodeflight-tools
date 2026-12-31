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

//! Deployments to their end, and what stops them.

use nf_device::cancel::Stopped as StoppedWork;
use nf_device::observer::Reason as Ended;
use nfcp::state::LoadStatus;

use super::*;
use crate::device::DeviceFile;

fn is_cancelled(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Unfinished {
        unfinished: Unfinished::Failed(failed),
        ..
    } if matches!(failed.reason, Ended::Stopped(StoppedWork::Cancelled)))
}

#[test]
fn a_deployment_brings_the_build_and_the_connection_back() {
    let mut window = Window::new("whole");
    window.simulator().log_every(Duration::from_millis(40));
    window.pass();
    window.ask();
    assert!(matches!(window.question().cause(), Cause::User));
    let mark = window.mark();
    window.pass();
    window.assert_untouched(mark);

    let Link::Connected { contents, .. } = &mut window.device.link else {
        unreachable!()
    };
    let file = DeviceFile::Unreadable("mark".to_owned());
    contents.digests.insert("mark".to_owned(), file);
    let run = window.run();
    window.begin();
    window.assert_deployed();
    let Outcome::Deployed { events, .. } = window.outcome() else {
        unreachable!()
    };
    assert_eq!(events.last(), Some(&Event::Verified));
    window.until_back();
    assert_eq!(window.simulator().restarts(), 1 + restarts_of_start());
    let present = window.run();
    assert_eq!(present.losses, run.losses + 1);
    assert_eq!(present.restarts, run.restarts + 1);
    assert_eq!(window.connected().0.state().load, LoadStatus::Complete);
    let error = "[device error]: Connection interrupted since display of value";
    assert_eq!(present.change_since(&run), Some(error));
    assert!(!window.connected().1.digests.contains_key("mark"));

    // One mark for the restart, before its lines.
    window.pass();
    let texts: Vec<String> = window.device.log.texts().collect();
    let place = |text: &str| texts.iter().position(|own| own == text).unwrap();
    let places = [CONNECTED, DEPLOYMENT, RESTARTED, RECONNECTED].map(place);
    assert!(places.is_sorted(), "{places:?}");
    assert!(places[1] > places[0] + 1, "lines before the deployment");
    assert!(places[3] > places[2] + 1, "lines of the restart");
    assert_eq!(window.gaps().len(), places.len());
    let times: Vec<Duration> = window.device.log.times().collect();
    assert!(times.is_sorted());

    // A further restart has its own.
    window.site.device.restart();
    window.until("restart", |device| match &device.link {
        Link::Connected { board, .. } => board.run.restarts == present.restarts + 1,
        _ => false,
    });
    let gaps = window.gaps();
    let marks = gaps.iter().filter(|own| *own == RESTARTED);
    assert_eq!(marks.count(), 2, "{gaps:?}");
}

/// Restarts of the simulation before the first connection: the start, and the one with files.
fn restarts_of_start() -> u32 {
    2
}

/// The state after the deployment tells of the restart.
#[test]
fn a_restart_without_log_lines_has_one_mark() {
    let mut window = Window::new("silent");
    window.ask();
    window.begin();
    window.assert_deployed();
    window.pass();
    assert_eq!(
        window.gaps(),
        [CONNECTED, DEPLOYMENT, RECONNECTED, RESTARTED]
    );
    assert_eq!(window.run().restarts, 1);
}

/// The files of the window can be other ones although the device has not restarted.
#[test]
fn a_deployment_without_a_restart_forgets_the_contents() {
    let mut window = Window::new("already");
    window.source.build = {
        let project = &window.project;
        project.edit("variables.nfvars", "lp_gain 20.0", "lp_gain 10.0");
        project.edit("system.nfgraph", "frequency=500", "frequency=1000");
        project.build();
        source(project).build
    };
    window.ask();
    let mark = window.mark();
    let Link::Connected { contents, .. } = &mut window.device.link else {
        unreachable!()
    };
    let file = DeviceFile::Unreadable("mark".to_owned());
    contents.digests.insert("mark".to_owned(), file);
    window.begin();
    let outcome = window.finish();
    assert!(
        matches!(outcome, Outcome::Deployed { deployed, .. }
            if *deployed == Deployed::AlreadyRunning),
        "{outcome:?}"
    );
    window.pass();
    window.assert_untouched(mark);
    assert!(!window.connected().1.digests.contains_key("mark"));
    assert_eq!(window.gaps(), [CONNECTED, DEPLOYMENT, RECONNECTED]);
}

#[test]
fn another_chip_gets_nothing() {
    let mut window = Window::new("chip");
    window.ask();
    let mark = window.mark();
    let stopped = window.site.stop_at(None, 1);
    stopped.wait();
    window.begin();
    let simulator = window.simulator();
    simulator.configure(|setup| setup.chip_id = vec![9]);
    stopped.release();
    window.until("end of connection", |device| {
        matches!(
            device.link,
            Link::Disconnected(Reason::Ended(Closed::OtherChip { .. }))
        )
    });
    let outcome = window.finish();
    let Outcome::Unfinished {
        unfinished: Unfinished::Failed(failed),
        ..
    } = outcome
    else {
        panic!("{outcome:?}");
    };
    assert!(matches!(failed.left, Left::Unchanged));
    assert!(
        matches!(&failed.reason, Ended::Failed(nf_device::Failure::Changed(changed))
            if matches!(**changed, Changed::Chip { .. }))
    );
    window.assert_untouched(mark);
    assert_eq!(window.start(), Confirmed::Refused("No question"));
}

#[test]
fn another_value_since_the_look_leads_to_another_question() {
    let mut window = Window::new("value");
    window.ask();
    window.set(3.0);
    let mark = window.mark();
    window.begin();
    window.until("failure", |device| !device.deployments().is_working());
    window.until_question();
    let left = window.assert_changed(&Changed::Parameters);
    assert!(matches!(left, Left::Unchanged));
    // Nothing starts by itself.
    window.pass();
    window.question();
    window.assert_untouched(mark);
    window.begin();
    window.assert_deployed();
}

#[test]
fn another_value_before_the_restart_leads_to_another_question() {
    let mut window = Window::new("value_late");
    window.ask();
    let device = window.site.device.clone();
    window.site.at(Some(RENAME), DIFFERENT, move || {
        let simulator = device.simulator();
        simulator.set_parameter("gen_amp", Value::Float(3.0));
    });
    let (_, restarts) = window.mark();
    window.begin();
    window.until("failure", |device| !device.deployments().is_working());
    window.until_question();
    let left = window.assert_changed(&Changed::Parameters);
    assert!(matches!(left, Left::Known(known) if !known.restarted));
    window.pass();
    window.question();
    assert!(window.has_new());
    assert_eq!(window.simulator().restarts(), restarts);
    assert_eq!(window.count(0, RESET), 0);
    window.begin();
    window.assert_deployed();
    assert_eq!(window.simulator().restarts(), restarts + 1);
}

#[test]
fn a_question_for_another_build_starts_nothing() {
    let mut window = Window::new("build");
    window.ask();
    let mark = window.mark();
    // The project has errors, or the compiler runs.
    let refused = window.device.start_deployment(None);
    assert_eq!(refused, Confirmed::Refused("No build of project"));
    window.question();

    window.source = source(&window.project);
    assert_eq!(window.start(), Confirmed::LooksAgain);
    assert!(!window.device.deployments().is_working());
    window.until_question();
    assert!(matches!(window.question().cause(), Cause::Outdated));
    window.pass();
    window.assert_untouched(mark);
    window.begin();
    window.assert_deployed();
}

#[test]
fn a_question_for_another_run_starts_nothing() {
    let mut window = Window::new("run");
    window.ask();
    window.site.device.restart();
    window.until("restart", |device| match &device.link {
        Link::Connected { board, .. } => board.run.restarts == 1,
        _ => false,
    });
    let mark = window.mark();
    assert_eq!(window.start(), Confirmed::LooksAgain);
    window.until_question();
    assert!(matches!(window.question().cause(), Cause::Outdated));
    window.pass();
    window.assert_untouched(mark);
}

/// The runs of the next connection count from the start again.
#[test]
fn a_question_ends_with_its_connection() {
    let mut window = Window::new("connection");
    window.ask();
    let (mark, run) = (window.mark(), window.run());
    window.device.disconnect();
    let expected = ["[device error]: Connection ended since look"];
    assert!(
        matches!(window.outcome(), Outcome::NoQuestion { reasons, .. } if *reasons == expected)
    );
    window.connect();
    assert_eq!(window.run(), run);
    assert_eq!(window.start(), Confirmed::Refused("No question"));
    window.pass();
    window.assert_untouched(mark);
    window
        .device
        .open_deployment(window.source.clone())
        .unwrap();
    window.until_question();
}

#[test]
fn a_cancel_before_the_renames_leaves_the_old_files() {
    let mut window = Window::new("cancel");
    window.ask();
    let restarts = window.simulator().restarts();
    let stopped = window.site.stop_at(Some(WRITE), 1);
    window.begin();
    stopped.wait();
    window.until("upload", |device| match device.deployments().phase() {
        Phase::Working(working) => {
            let mut events = working.events().iter();
            events.any(|event| matches!(event, Event::Uploading { .. }))
        }
        _ => false,
    });
    let Phase::Working(working) = window.device.deployments().phase() else {
        unreachable!()
    };
    assert!(working.can_cancel());
    assert!(matches!(window.device.link, Link::Working { .. }));
    assert_eq!(window.device.cancel_deployment(), Some(InTime::InTime));
    let Phase::Working(working) = window.device.deployments().phase() else {
        unreachable!()
    };
    assert!(working.is_cancelling() && !working.can_cancel());
    stopped.release();
    let outcome = window.finish();
    assert!(is_cancelled(outcome), "{outcome:?}");
    assert!(window.has_old());
    assert_eq!(window.count(0, RENAME), 0);
    assert_eq!(window.simulator().restarts(), restarts);

    // The connection goes on, and the request is not one for the next deployment.
    window.until_back();
    window
        .device
        .open_deployment(window.source.clone())
        .unwrap();
    window.until_question();
    window.begin();
    window.assert_deployed();
}

#[test]
fn an_end_of_the_connection_within_the_renames_completes_them() {
    for count in 1..=DIFFERENT {
        let mut window = Window::new(&format!("renames_{count}"));
        window.ask();
        let restarts = window.simulator().restarts();
        let stopped = window.site.stop_at(Some(RENAME), count);
        window.begin();
        stopped.wait();
        window.until("renames", |device| device.deployments().is_replacing());
        assert_eq!(window.device.cancel_deployment(), Some(InTime::TooLate));
        window.device.disconnect();
        assert!(matches!(window.device.link, Link::Disconnected(_)));
        assert!(window.device.is_private());
        assert!(window.device.job().is_some());
        let start = window.simulator().clock().now();
        stopped.release();
        // The window has the reports without the connection.
        let outcome = window.finish();
        let Outcome::Unfinished { events, .. } = outcome else {
            panic!("{outcome:?}");
        };
        let mut events = events.iter();
        assert!(events.any(|event| matches!(event, Event::Stored(_))));
        assert!(!events.any(|event| *event == Event::Restarting));
        assert!(window.has_new(), "end after rename {count}");
        assert_eq!(window.count(0, RENAME), DIFFERENT);
        assert_eq!(window.simulator().restarts(), restarts);
        // The next connection waits for the thread.
        let taken = window.simulator().clock().now() - start;
        assert!(taken < Duration::from_secs(10), "{taken:?}");
        window.connect();
        window.pass();
        assert_eq!(window.simulator().restarts(), restarts);
    }
}

/// The wait is longer than the one for a thread without renames.
#[test]
fn the_end_of_the_program_waits_for_the_renames() {
    let mut window = Window::new("end");
    window.ask();
    let stopped = window.site.stop_at(Some(RENAME), 1);
    window.begin();
    stopped.wait();
    // The thread of a further connection waits for the renames as well.
    window.device.connect(PortInfo {
        path: "sim".into(),
        kind: PortKind::Other,
    });
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(1500));
        stopped.release();
    });
    window.device.finish();
    assert!(window.has_new());
    release.join().unwrap();
}

#[test]
fn an_end_of_the_connection_before_the_renames_leaves_the_old_files() {
    let mut window = Window::new("disconnect");
    window.ask();
    let restarts = window.simulator().restarts();
    let stopped = window.site.stop_at(Some(WRITE), 1);
    window.begin();
    stopped.wait();
    window.device.disconnect();
    stopped.release();
    let outcome = window.finish();
    assert!(matches!(outcome, Outcome::Unfinished { .. }), "{outcome:?}");
    assert!(window.has_old());
    assert_eq!(window.count(0, RENAME), 0);
    assert_eq!(window.simulator().restarts(), restarts);
}
