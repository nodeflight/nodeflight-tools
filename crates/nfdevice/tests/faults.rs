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

//! `nfdevice deploy` with a fault at every request in turn.

mod common;

use std::time::Duration;

use common::{Device, FINAL, Held, Output, Project};
use nfcp::simulator::{Fault, Port, Trigger};

/// Old and new build. The project of the old one has another name, so every
/// file differs, one is missing and one is of no use afterwards.
struct Case {
    old: Project,
    new: Project,
}

impl Case {
    fn new(name: &str) -> Self {
        let old = Project::new(&format!("faults_{name}_old"));
        old.edit("bench.nfproj", "name bench", "name bench0")
            .edit("variables.nfvars", "gen_amp 1.0", "gen_amp 2.0")
            .build();
        let new = Project::new(&format!("faults_{name}_new"));
        Self { old, new }
    }

    /// Returns the files that the old build leaves on the card.
    fn old_files(&self) -> Held {
        let mut files = self.old.built();
        for (path, bytes) in &mut files {
            if path.ends_with("/bench.nfnet") {
                *path = "/ext/nf/bench0.nfnet".to_owned();
                *bytes = self.old.read("build/bench0.nfnet").into_bytes();
            }
        }
        files
    }

    fn device(&self, port: Port, stored_reply: bool, has_old: bool) -> Device {
        let device = Device::with_port(&self.new.root.join("catalog"), port, stored_reply);
        if has_old {
            device.hold(&self.old_files());
        }
        device
    }
}

/// Setup of a device for a run.
#[derive(Debug, Clone, Copy)]
struct Start {
    port: Port,
    stored_reply: bool,
    has_old: bool,
}

const STARTS: [Start; 4] = [
    Start {
        port: Port::UsbCdc,
        stored_reply: false,
        has_old: true,
    },
    Start {
        port: Port::Uart,
        stored_reply: false,
        has_old: true,
    },
    Start {
        port: Port::Uart,
        stored_reply: true,
        has_old: false,
    },
    Start {
        port: Port::UsbCdc,
        stored_reply: true,
        has_old: false,
    },
];

fn content(files: &Held, path: &str) -> Option<Vec<u8>> {
    let file = files.iter().find(|(name, _)| name == path);
    file.map(|(_, bytes)| bytes.clone())
}

/// Reports whether some netlists are new and some are not. No file of the old
/// build equals the one of the new.
fn is_mixture(card: &Held, new: &Held) -> bool {
    let is_new = |path: &&str| content(card, path) == content(new, path);
    let mut netlists = FINAL.iter().filter(|path| path.ends_with(".nfnet"));
    netlists.clone().any(is_new) && !netlists.all(is_new)
}

/// Compares the messages of a failed deployment with the files and the
/// restarts of the simulator.
fn check_report(output: &Output, old: &Held, new: &Held, card: &Held, restarts: u32, at: &str) {
    let err = &output.err;
    if err.contains("device: no file written\n") {
        assert_eq!(card, old, "{at}: {err}");
        return;
    }
    let reaches = !err.contains("device: out of reach");
    for path in FINAL {
        let held = content(card, path);
        let prefix = format!("device: {path}: ");
        let state = err.lines().find_map(|line| line.strip_prefix(&prefix));
        match state {
            Some("new") => assert_eq!(held, content(new, path), "{at}: {err}"),
            Some("unchanged") => {
                assert_eq!(held, content(new, path), "{at}: {err}");
                assert_eq!(held, content(old, path), "{at}: {err}");
            }
            Some("old") => {
                assert_eq!(held, content(old, path), "{at}: {err}");
                assert!(held.is_some(), "{at}: {err}");
            }
            Some("missing") => assert_eq!(held, None, "{at}: {err}"),
            Some("unknown") => assert!(!reaches, "{at}: {err}"),
            _ => panic!("{at}: no state of {path}: {err}"),
        }
    }
    for (path, _) in card.iter().filter(|(path, _)| !path.ends_with(".nfnet")) {
        if !path.ends_with(".nfman") {
            let named = err.contains(&format!("device: {path}: temporary file "));
            assert!(named, "{at}: {path} left: {err}");
        }
    }
    if !reaches && restarts > 0 {
        let told = err.contains("device: restart possibly requested, end unknown\n");
        assert!(told, "{at}: {err}");
    }
    if reaches {
        let is_mixture = is_mixture(card, new);
        let told = err.contains("device: mixture of old and new files, loaded at every restart\n");
        assert_eq!(told, is_mixture, "{at}: {err}");
        assert_eq!(
            err.contains("device: restarted since start of deployment\n"),
            restarts > 0,
            "{at}: {err}"
        );
        for line in err
            .lines()
            .filter(|line| line.ends_with(": temporary file left"))
        {
            let path = line.split(": ").nth(1).unwrap();
            assert!(content(card, path).is_some(), "{at}: {err}");
        }
    }
}

/// Runs a deployment with a fault, and checks its report, the files and a
/// second deployment. Returns the exit code of the first.
fn deploy_with(case: &Case, start: Start, at: &str, fault: impl FnOnce(&Device)) -> u8 {
    let device = case.device(start.port, start.stored_reply, start.has_old);
    let (old, new) = (device.card(), case.new.built());
    let (restarts, loads) = (device.simulator().restarts(), device.cards().len());
    fault(&device);
    let output = device.run(&["deploy", &case.new.out()]);
    let (card, restarts) = (device.card(), device.simulator().restarts() - restarts);
    for path in FINAL {
        let held = content(&card, path);
        let is_whole = held.is_none()
            || [&old, &new]
                .iter()
                .any(|files| content(files, path) == held);
        assert!(is_whole, "{at}: part of {path}");
    }
    if output.code == 0 {
        assert!(device.holds(&new), "{at}");
        let mut cards = device.cards().into_iter().skip(loads);
        if cards.any(|card| is_mixture(&card, &new)) {
            let warning = "[deploy warning]: Device restarted during deployment\n";
            assert!(output.err.contains(warning), "{at}: {}", output.err);
        }
    } else {
        check_report(&output, &old, &new, &card, restarts, at);
    }

    device.unplug(None);
    // The port is back once the device has started.
    device.simulator().advance(Duration::from_secs(1));
    if output.code != 0 && !output.err.contains("device: out of reach") {
        let runs = device.run(&["info", &case.new.out()]).code == 0;
        let told = output.err.contains("device: runs configuration of build\n");
        assert_eq!(told, runs, "{at}: {}", output.err);
    }
    let second = device.run(&["deploy", &case.new.out()]);
    assert_eq!(
        second.code, 0,
        "{at}: first:\n{}\nsecond:\n{}",
        output.err, second.err
    );
    assert!(device.holds(&new), "{at}");
    let is_temporary =
        |(path, _): &(String, Vec<u8>)| path.ends_with(".tmp") || path.ends_with(".new");
    assert!(
        !device.card().iter().any(is_temporary),
        "{at}: {:?}",
        device.simulator().files()
    );
    let info = device.run(&["info", &case.new.out()]);
    assert_eq!(info.code, 0, "{at}: {}", info.out);
    output.code
}

/// Returns the number of requests of a deployment without faults.
fn requests(case: &Case, start: Start) -> u32 {
    let device = case.device(start.port, start.stored_reply, start.has_old);
    let before = device.simulator().requests().len();
    device.run(&["deploy", &case.new.out()]).expect(0);
    u32::try_from(device.simulator().requests().len() - before).unwrap()
}

/// Deploys with the fault at every request in turn. Returns the number of
/// deployments that failed.
fn at_every_request(name: &str, fault: Fault) -> usize {
    let case = Case::new(name);
    let mut failures = 0;
    for start in STARTS {
        for index in 0..requests(&case, start) {
            let at = format!("{fault:?} at request {index} of {start:?}");
            let code = deploy_with(&case, start, &at, |device| {
                device
                    .simulator()
                    .inject(fault.clone(), Trigger::any().after(index));
            });
            failures += usize::from(code != 0);
        }
    }
    failures
}

#[test]
fn lost_requests() {
    assert_eq!(at_every_request("lose_request", Fault::LoseRequest), 0);
}

#[test]
fn lost_replies() {
    at_every_request("lose_reply", Fault::LoseReply);
}

#[test]
fn an_unconfirmed_rename_does_not_end_the_renames() {
    // Without a stored reply, the repeated rename finds no temporary file.
    let case = Case::new("unconfirmed");
    let device = case.device(Port::UsbCdc, false, true);
    let rename = Trigger::on(2, 6).after(1);
    device.simulator().inject(Fault::LoseReply, rename);
    let output = device.run(&["deploy", &case.new.out()]).expect(0);
    let warning = "[deploy warning]: Unconfirmed rename to /ext/nf/vars.nfnet, content as build\n";
    assert!(output.err.contains(warning), "{}", output.err);
}

#[test]
fn a_restart_between_the_renames_is_told() {
    let case = Case::new("told");
    let device = case.device(Port::Uart, false, true);
    let rename = Trigger::on(2, 6).after(1);
    device.simulator().inject(Fault::RestartAfter, rename);
    let output = device.run(&["deploy", &case.new.out()]).expect(0);
    let warning = "[deploy warning]: Device restarted during deployment\n";
    assert!(output.err.contains(warning), "{}", output.err);
}

#[test]
fn corrupted_requests() {
    assert_eq!(
        at_every_request("corrupt_request", Fault::CorruptRequest),
        0
    );
}

#[test]
fn corrupted_replies() {
    at_every_request("corrupt_reply", Fault::CorruptReply);
}

#[test]
fn restart_before_every_request() {
    assert!(at_every_request("restart_before", Fault::RestartBefore) > 0);
}

#[test]
fn restart_after_every_request() {
    assert!(at_every_request("restart_after", Fault::RestartAfter) > 0);
}

#[test]
fn restart_within_every_request() {
    // The fault leaves a rename half done, and is a restart elsewhere.
    assert!(at_every_request("restart_within", Fault::RestartWithinRename) > 0);
}

#[test]
fn removed_port_at_every_request() {
    let case = Case::new("unplug");
    for start in STARTS {
        for index in 0..requests(&case, start) {
            let at = format!("removed port at packet {index} of {start:?}");
            let code = deploy_with(&case, start, &at, |device| device.unplug(Some(index)));
            // The device runs the build when only the end of the session fails.
            assert!(code == 2 || (code == 0 && index > 40), "{at}: {code}");
        }
    }
}

#[test]
fn damaged_uploads_keep_every_name() {
    let case = Case::new("damage");
    let mut failures = 0;
    for start in STARTS {
        for index in 0..4 {
            let at = format!("damaged upload {index} of {start:?}");
            let code = deploy_with(&case, start, &at, |device| {
                // FILE CLOSE. Reads close their files as well.
                let trigger = Trigger::on(2, 5).after(index);
                device.simulator().inject(Fault::DamageFile, trigger);
            });
            failures += usize::from(code != 0);
        }
    }
    assert!(failures > 0);
}
