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

//! Restarts in the open session.

use nfcp::state::LoadStatus;

use super::*;
use crate::device::DeviceFile;
use crate::device::deploy::{Errand, Subject};
use crate::device::worker::{Request, Ticket};

fn mark_contents(window: &mut Window) {
    let Link::Connected { contents, .. } = &mut window.device.link else {
        panic!("no connected device");
    };
    let file = DeviceFile::Unreadable("mark".to_owned());
    contents.digests.insert("mark".to_owned(), file);
}

#[test]
fn a_restart_has_one_mark_and_forgets_the_contents() {
    let mut window = Window::new("restart");
    window.set(3.0);
    window.pass();
    for number in 1..=2 {
        window.ask_restart();
        mark_contents(&mut window);
        let restarts = window.simulator().restarts();
        window.begin();
        assert!(window.device.job().is_none());
        let outcome = window.finish();
        assert!(
            matches!(outcome, Outcome::Restarted(LoadStatus::Complete)),
            "{outcome:?}"
        );
        assert_eq!(window.simulator().restarts(), restarts + 1);
        window.until("state", |device| match &device.link {
            Link::Connected { board, .. } => board.run.restarts == number,
            _ => false,
        });
        assert!(!window.connected().1.digests.contains_key("mark"));
        window.pass();
        let gaps = window.gaps();
        assert_eq!(gaps.len(), 1 + number, "{gaps:?}");
        assert_eq!(gaps[number], RESTARTED);
        assert_eq!(window.run().losses, 0);
    }
    assert!(window.has_old());
    let value = window.simulator().parameter("gen_amp");
    assert_eq!(value, Some(Value::Float(1.0)));

    // The device restarts by itself.
    window.site.device.restart();
    window.until("restart", |device| match &device.link {
        Link::Connected { board, .. } => board.run.restarts == 3,
        _ => false,
    });
    let marks = window.gaps().into_iter().filter(|own| own == RESTARTED);
    assert_eq!(marks.count(), 3);
}

#[test]
fn another_value_refuses_the_restart_and_leads_to_another_question() {
    let mut window = Window::new("restart_value");
    window.ask_restart();
    window.set(3.0);
    let mark = window.mark();
    window.begin();
    window.until("answer", |device| !device.deployments().is_working());
    window.until_question();
    window.assert_changed(&Changed::Parameters);
    window.pass();
    window.question();
    window.assert_untouched(mark);
    window.begin();
    let outcome = window.finish();
    assert!(matches!(outcome, Outcome::Restarted(_)), "{outcome:?}");
}

#[test]
fn another_chip_does_not_restart() {
    let mut window = Window::new("restart_chip");
    window.ask_restart();
    let mark = window.mark();
    let simulator = window.simulator();
    simulator.configure(|setup| setup.chip_id = vec![9]);
    window.begin();
    window.until("end of connection", |device| {
        matches!(
            device.link,
            Link::Disconnected(Reason::Ended(Closed::OtherChip { .. }))
        )
    });
    let outcome = window.finish();
    assert!(matches!(outcome, Outcome::NoQuestion { .. }), "{outcome:?}");
    window.assert_untouched(mark);
}

#[test]
fn a_restart_that_waits_over_a_loss_is_not_requested() {
    let mut window = Window::new("restart_late");
    window.ask_restart();
    let mark = window.mark();
    let stopped = window.site.stop_at(None, 1);
    stopped.wait();
    window.begin();
    window.unplug();
    stopped.release();
    let outcome = window.finish();
    let expected = ["[device error]: Connection interrupted since request"];
    assert!(
        matches!(outcome, Outcome::NotRestarted(lines) if *lines == expected),
        "{outcome:?}"
    );
    window.plug();
    window.pass();
    window.assert_untouched(mark);
}

/// The window has not learned of the loss, and the restart comes in the next session.
#[test]
fn a_restart_for_a_run_before_a_loss_is_not_requested() {
    let mut window = Window::new("restart_session");
    window.ask_restart();
    let mark = window.mark();
    let Subject::Restart { seen, .. } = window.question().subject().clone() else {
        panic!("question is about a deployment");
    };
    let run = window.question().run().clone();
    window.unplug();
    window.until("loss", |device| matches!(device.link, Link::Lost { .. }));
    let stopped = window.site.stop_at(None, 1);
    window.plug();
    stopped.wait();
    let ticket = Ticket(1_000_000);
    let restart = Errand::Restart { ticket, run, seen };
    let worker = window.device.link.worker().expect("connection goes on");
    worker.ask(Request::Errand(restart));
    stopped.release();
    window.pass();
    window.assert_untouched(mark);
}

#[test]
fn a_link_that_is_lost_during_a_restart_leaves_its_end_open() {
    let mut window = Window::new("restart_lost");
    window.ask_restart();
    let device = window.site.device.clone();
    window.site.at(Some(RESET), 1, move || {
        device.unplug(Some(0));
    });
    window.begin();
    let outcome = window.finish();
    let Outcome::NotRestarted(lines) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(lines.last().unwrap(), "Device can have restarted");
    window.plug();
    window.pass();
    let marks = window.gaps().into_iter().filter(|own| own == RESTARTED);
    assert_eq!(marks.count(), 1);
}

#[test]
fn a_disconnect_during_a_restart_leaves_its_end_open() {
    let mut window = Window::new("restart_end");
    window.ask_restart();
    let stopped = window.site.stop_at(Some(RESET), 1);
    window.begin();
    stopped.wait();
    window.device.disconnect();
    let expected = [
        "[device error]: Connection ended before end of restart",
        "Device can have restarted",
    ];
    assert!(matches!(window.outcome(), Outcome::NotRestarted(lines) if *lines == expected));
    stopped.release();
    window.connect();
}
