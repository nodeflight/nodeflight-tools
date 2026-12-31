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

//! Links that are lost during the work, and what else ends it.

use nf_device::Failure;
use nf_device::observer::Reason as Ended;

use super::*;
use crate::device::UpdateAct;

/// Starts a deployment that loses its link after a request.
#[track_caller]
fn lose_at(window: &mut Window, operation: (u8, u8), count: usize) {
    window.ask();
    let device = window.site.device.clone();
    window.site.at(Some(operation), count, move || {
        device.unplug(Some(0));
    });
    window.begin();
    window.until("failure", |device| {
        matches!(device.deployments().phase(), Phase::Failing(_))
    });
}

#[track_caller]
fn left(window: &mut Window) -> &Left {
    let outcome = window.finish();
    let Outcome::Unfinished {
        unfinished: Unfinished::Failed(failed),
        ..
    } = outcome
    else {
        panic!("{outcome:?}");
    };
    assert!(matches!(
        failed.reason,
        Ended::Failed(Failure::Device(_) | Failure::Replace(_))
    ));
    &failed.left
}

#[test]
fn a_link_that_is_lost_during_the_look() {
    let mut window = Window::new("lost_look");
    let mark = window.mark();
    let device = window.site.device.clone();
    window.site.at(Some(CHECKSUM), 1, move || {
        device.unplug(Some(0));
    });
    window
        .device
        .open_deployment(window.source.clone())
        .unwrap();
    let outcome = window.finish();
    assert!(matches!(outcome, Outcome::NoQuestion { .. }), "{outcome:?}");
    window.plug();
    window.pass();
    window.assert_untouched(mark);
}

#[test]
fn a_link_that_is_lost_during_the_question() {
    let mut window = Window::new("lost_question");
    window.ask();
    let mark = window.mark();
    window.unplug();
    window.until("loss", |device| matches!(device.link, Link::Lost { .. }));
    assert_eq!(window.start(), Confirmed::Refused("No connected device"));
    window.plug();
    window.pass();
    window.assert_untouched(mark);
    assert_eq!(window.start(), Confirmed::LooksAgain);
    window.until_question();
}

/// The failure comes before the state of the device.
#[test]
fn a_link_that_is_lost_during_the_uploads() {
    let mut window = Window::new("lost_upload");
    let restarts = window.simulator().restarts();
    lose_at(&mut window, WRITE, 1);
    assert!(window.device.deployments().is_working());
    let Phase::Failing(failing) = window.device.deployments().phase() else {
        unreachable!()
    };
    assert!(!failing.fault().messages().is_empty());
    window.plug();
    let left = left(&mut window);
    assert!(
        matches!(left, Left::Known(known) if !known.restarted),
        "{left:?}"
    );
    window.pass();
    assert!(window.has_old());
    assert_eq!(window.simulator().restarts(), restarts);
}

#[test]
fn a_link_that_is_lost_during_the_renames() {
    let mut window = Window::new("lost_renames");
    let restarts = window.simulator().restarts();
    lose_at(&mut window, RENAME, 2);
    let left = left(&mut window);
    let Left::Unreachable(left) = left else {
        panic!("{left:?}");
    };
    assert!(!left.restart_possibly_requested);
    window.plug();
    window.pass();
    assert_eq!(window.simulator().restarts(), restarts);
}

#[test]
fn a_link_that_is_lost_at_the_restart() {
    let mut window = Window::new("lost_restart");
    lose_at(&mut window, RESET, 1);
    window.plug();
    let left = left(&mut window);
    assert!(
        matches!(left, Left::Known(known) if known.restarted),
        "{left:?}"
    );
    window.pass();
    assert!(window.has_new());
    let marks = window.gaps().into_iter().filter(|own| own == RESTARTED);
    assert_eq!(marks.count(), 1);
}

#[test]
fn a_failure_can_be_closed_before_the_state_of_the_device() {
    let mut window = Window::new("lost_closed");
    lose_at(&mut window, WRITE, 1);
    window.device.close_deployment();
    assert!(matches!(
        window.device.deployments().phase(),
        Phase::Leaving(_)
    ));
    assert!(window.device.deployments().is_working());
    assert!(
        window
            .device
            .open_deployment(window.source.clone())
            .is_err()
    );
    window.until("end", |device| device.deployments().is_idle());
    window.plug();
    window.pass();
    assert!(window.device.deployments().is_idle());
}

#[test]
fn a_deployment_and_an_update_exclude_each_other() {
    let mut window = Window::new("exclusion");
    window.ask();
    let stopped = window.site.stop_at(None, 1);
    stopped.wait();
    window.device.update(UpdateAct::Look);
    assert!(window.device.updates().is_working());
    let barrier = "Firmware update runs";
    assert_eq!(window.start(), Confirmed::Refused(barrier));
    let opened = window.device.open_deployment(window.source.clone());
    assert_eq!(opened, Err(barrier));
    let opened = window.device.open_restart(None);
    assert_eq!(opened, Err(barrier));
    stopped.release();
    window.until("end of look", |device| !device.updates().is_working());
    window.device.update(UpdateAct::Close);
    window.pass();
    assert!(window.has_old());

    window.ask();
    let stopped = window.site.stop_at(Some(WRITE), 1);
    window.begin();
    stopped.wait();
    window.device.update(UpdateAct::Look);
    assert!(!window.device.updates().is_working());
    stopped.release();
    window.assert_deployed();
    assert!(!window.gaps()[3..].contains(&"-- Firmware update --".to_owned()));
}
