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

//! The client on a simulated device with injected faults.

mod common;

use std::time::Duration;

use common::{client, content, name, path, setup};
use nfcp::client::{BootLoaderStart, Logged};
use nfcp::error::{DecodeError, Error, Failure, ReplaceOutcome};
use nfcp::file::{DevicePath, Existing};
use nfcp::mgmt::{LogMessage, RejectionKind};
use nfcp::param::Value;
use nfcp::simulator::{Fault, Port, Setup, Simulator, Trigger};
use nfcp::state::LoadStatus;

const SECOND: Duration = Duration::from_secs(1);

const SESSION_ID: (u8, u8) = (0, 0);
const RESET: (u8, u8) = (0, 4);
const BOOTLOADER: (u8, u8) = (0, 5);
const OPEN: (u8, u8) = (2, 2);
const READ: (u8, u8) = (2, 3);
const WRITE: (u8, u8) = (2, 4);
const CLOSE: (u8, u8) = (2, 5);
const RENAME: (u8, u8) = (2, 6);
const MKDIR: (u8, u8) = (2, 8);
const CHECKSUM: (u8, u8) = (2, 9);
const IDENTITY: (u8, u8) = (4, 0);
const SET: (u8, u8) = (5, 3);

fn on((class, op): (u8, u8)) -> Trigger {
    Trigger::on(class, op)
}

/// Returns how often an operation arrived and how often it was executed.
fn counts(simulator: &Simulator, (class, op): (u8, u8)) -> (usize, usize) {
    let requests: Vec<_> = simulator
        .requests()
        .into_iter()
        .filter(|request| request.packet[0] >> 2 == class && request.packet[1] == op)
        .collect();
    let executed = requests.iter().filter(|request| request.executed).count();
    (requests.len(), executed)
}

#[test]
fn lost_and_damaged_requests_are_repeated() {
    for fault in [Fault::LoseRequest, Fault::CorruptRequest] {
        let simulator = Simulator::new(setup());
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        simulator.inject(fault, on(SET).times(2));
        let start = simulator.requests()[0].at;
        let value = Value::Int(4);
        assert_eq!(session.set_parameter(&name("count"), value).unwrap(), value);
        assert_eq!(counts(&simulator, SET), (1, 1));
        // Two timeouts of 1 s precede the third attempt.
        let waited = simulator.requests().last().unwrap().at - start;
        assert!((2 * SECOND..3 * SECOND).contains(&waited), "{waited:?}");
    }
}

#[test]
fn lost_and_damaged_replies_execute_once() {
    for fault in [Fault::LoseReply, Fault::CorruptReply] {
        let simulator = Simulator::new(setup());
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        simulator.inject(fault.clone(), on(MKDIR).times(2));
        session.make_directory(&path("/ext/nf")).unwrap();
        assert_eq!(counts(&simulator, MKDIR), (3, 1));
        simulator.inject(fault, on(SET));
        session
            .set_parameter(&name("count"), Value::Int(4))
            .unwrap();
        assert_eq!(session.parameter_summary().unwrap().changes, 1);
        // The attempts are the same bytes.
        let repeated: Vec<_> = simulator
            .requests()
            .into_iter()
            .filter(|request| request.packet.starts_with(&[0x0a, 8]))
            .map(|request| request.packet)
            .collect();
        assert!(repeated.windows(2).all(|pair| pair[0] == pair[1]));
    }
}

#[test]
fn request_is_given_up_after_three_attempts() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.inject(Fault::LoseReply, on(IDENTITY).times(10));
    let error = session.identity().unwrap_err();
    let operation = "STATE GET_IDENTITY";
    assert!(matches!(error, Error::NoReply { operation: o } if o == operation));
    assert_eq!(counts(&simulator, IDENTITY).0, 3);
    // The session is still open.
    session.load_status().unwrap();
}

#[test]
fn a_silent_device_does_not_open() {
    let simulator = Simulator::new(setup());
    simulator.inject(Fault::LoseRequest, on(SESSION_ID).times(10));
    let error = client(&simulator).open().unwrap_err();
    assert!(matches!(error, Error::NotOpened), "{error:?}");
    assert_eq!(
        error.to_string(),
        "[timeout error]: No reply to MGMT SESSION_ID: other protocol version possible, \
         try tool of firmware release"
    );
}

#[test]
fn late_replies_are_dropped() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let (kp, count) = (name("kp"), name("count"));
    // The three replies arrive during the requests after the one given up.
    let late = Fault::DelayReply(Duration::from_millis(3002));
    simulator.inject(late, on((5, 2)).times(3));
    let error = session.parameter(&kp).unwrap_err();
    assert!(matches!(error, Error::NoReply { .. }), "{error}");
    for _ in 0..3000 {
        assert_eq!(session.parameter(&count).unwrap(), Value::Int(3));
    }
}

#[test]
fn sequence_numbers_increase_and_wrap() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    for _ in 0..600 {
        session.identity().unwrap();
    }
    let requests = simulator.requests();
    for pair in requests.windows(2) {
        assert_eq!(pair[1].packet[2], pair[0].packet[2].wrapping_add(1));
    }
}

#[test]
fn duplicates_have_no_effect() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.inject(Fault::DuplicateRequest, Trigger::any().times(1000));
    simulator.inject(Fault::DuplicateReply, Trigger::any().times(1000));
    let (a, b) = (path("/ext/a"), path("/ext/b"));
    let data = content(3000);
    session.write_file(&a, &data).unwrap();
    session.rename(&a, &b, Existing::Keep).unwrap();
    assert_eq!(session.read_file(&b).unwrap(), data);
}

#[test]
fn noise_before_the_first_frame() {
    let mut random = fastrand::Rng::with_seed(4);
    for _ in 0..100 {
        let simulator = Simulator::new(setup());
        let noise: Vec<u8> = (0..random.usize(..200)).map(|_| random.u8(..)).collect();
        simulator.send_raw(&noise);
        client(&simulator).open().unwrap().identity().unwrap();
    }
}

#[test]
fn noise_at_the_device_before_the_first_request() {
    use nfcp::Transport;
    let simulator = Simulator::new(setup());
    simulator.transport().write(b"noise").unwrap();
    client(&simulator).open().unwrap();
    // The abort sequence saves the first attempt, sent at time 0.
    assert_eq!(simulator.requests()[0].at, Duration::ZERO);
}

#[test]
fn lost_reply_to_the_opening() {
    for stored_reply in [true, false] {
        let simulator = Simulator::new(Setup {
            stored_reply,
            ..setup()
        });
        simulator.inject(Fault::LoseReply, on(SESSION_ID));
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        assert_eq!(session.information().max_packet, 128);
        // Without the stored reply, a second session ID gets the information.
        let sent = if stored_reply { 2 } else { 3 };
        assert_eq!(counts(&simulator, SESSION_ID).0, sent);
        session.identity().unwrap();
    }
}

#[test]
fn rejections_fail_the_request() {
    for (fault, kind) in [
        (Fault::RejectClass, RejectionKind::Class),
        (Fault::RejectOperation, RejectionKind::Operation),
    ] {
        let simulator = Simulator::new(setup());
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        simulator.inject(fault, on(IDENTITY));
        let error = session.identity().unwrap_err();
        assert!(matches!(error, Error::Rejected { kind: k, .. } if k == kind));
        assert_eq!(counts(&simulator, IDENTITY).0, 1);
        session.identity().unwrap();
    }
}

#[test]
fn rejection_of_another_request_is_ignored() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    // INVALID_CLASS for class 63, as E9.
    simulator.send_raw(&[0x00, 0x02, 0xfe, 0x00, 0x04, 0x44, 0xb3, 0x7e]);
    session.identity().unwrap();
}

#[test]
fn monitor_and_unknown_packets_are_dropped() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    for packet in [
        &[0x0c, 2, 1, 2, 3][..],
        &[0x18, 0],
        &[0x00, 9],
        &[0x01, 0, 0],
        &[],
    ] {
        simulator.send_raw(&nfcp::frame::encode(packet));
    }
    session.identity().unwrap();
    assert_eq!(session.take_logs(), []);
}

#[test]
fn lost_link() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.inject(Fault::LoseRequest, Trigger::any().times(6));
    let error = session.wait_log(10 * SECOND).unwrap_err();
    assert!(matches!(error, Error::LinkLost), "{error}");
    let error = session.identity().unwrap_err();
    assert!(matches!(error, Error::LinkLost), "{error}");
    let error = session.identity().unwrap_err();
    assert!(matches!(error, Error::SessionRestarted), "{error}");
    session.identity().unwrap();
}

#[test]
fn removed_port() {
    let simulator = Simulator::new(Setup {
        port: Port::UsbCdc,
        ..setup()
    });
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.restart();
    let error = session.identity().unwrap_err();
    assert!(matches!(error, Error::Transport(_)), "{error}");
    let mut session = client.reconnect(10 * SECOND).unwrap();
    session.wait_loaded(SECOND).unwrap();
}

#[test]
fn restart_during_a_transfer_is_reported() {
    for (operation, fault) in [
        (OPEN, Fault::RestartAfter),
        (READ, Fault::RestartBefore),
        (READ, Fault::RestartAfter),
        (CLOSE, Fault::RestartBefore),
    ] {
        let simulator = Simulator::new(setup());
        simulator.put("/ext/a", &content(1000));
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        let skip = if operation == READ { 3 } else { 0 };
        simulator.inject(fault, on(operation).after(skip));
        // The data of a read is complete before the CLOSE.
        let result = session.read_file(&path("/ext/a"));
        if operation != CLOSE {
            let error = result.unwrap_err();
            assert!(matches!(error, Error::SessionRestarted), "{error}");
        }
    }
}

#[test]
fn restart_during_a_write_is_reported() {
    for (operation, fault) in [
        (OPEN, Fault::RestartAfter),
        (WRITE, Fault::RestartBefore),
        (WRITE, Fault::RestartAfter),
        (CLOSE, Fault::RestartBefore),
    ] {
        let simulator = Simulator::new(setup());
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        simulator.inject(fault.clone(), on(operation));
        let result = session.write_file(&path("/ext/a"), &content(1000));
        let error = result.unwrap_err();
        // CLOSE succeeds on the restarted device; the comparison fails then.
        let lost = matches!(
            error,
            Error::SessionRestarted | Error::ContentDiffers { offset: 0 }
        );
        assert!(lost, "{operation:?} {fault:?} {error}");
    }
}

/// Runs a replacement of the file `/ext/a.txt` with a fault. Returns the
/// outcome of the failure, and the files besides the target.
fn replace(
    setup: Setup,
    fault: Fault,
    trigger: Trigger,
) -> (Simulator, Result<(), nfcp::ReplaceError>, Vec<String>) {
    let simulator = Simulator::new(setup);
    simulator.put("/ext/a.txt", b"old");
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.inject(fault, trigger);
    let result = session.replace_file(&path("/ext/a.txt"), &content(1000));
    let known = ["/int/boot.nfnet", "/ext/a.txt"];
    let mut files = simulator.files();
    files.retain(|file| !known.contains(&file.as_str()));
    (simulator, result, files)
}

const UNCHANGED: ReplaceOutcome = ReplaceOutcome::Unchanged { leftover: None };

#[test]
fn restart_during_a_replacement_keeps_the_target() {
    let cases = [
        (OPEN, 0),
        (WRITE, 0),
        (WRITE, 4),
        (CLOSE, 0),
        (CHECKSUM, 0),
        ((2, 0), 0),
        (RENAME, 0),
    ];
    for (operation, skip) in cases {
        let trigger = on(operation).after(skip);
        let (simulator, result, files) = replace(setup(), Fault::RestartBefore, trigger);
        // A device that restarts before STAT or CHECKSUM answers them after
        // the restart, unless the session is refreshed first.
        if let Err(error) = result {
            assert_eq!(error.outcome, UNCHANGED, "{operation:?}");
            assert_eq!(simulator.file("/ext/a.txt"), Some(b"old".to_vec()));
        } else {
            assert_eq!(simulator.file("/ext/a.txt"), Some(content(1000)));
        }
        assert_eq!(files, [""; 0], "{operation:?}");
        assert_eq!(simulator.restarts(), 1);
    }
}

#[test]
fn restart_on_usb_during_a_replacement() {
    let usb = Setup {
        port: Port::UsbCdc,
        ..setup()
    };
    let (simulator, result, files) = replace(usb, Fault::RestartBefore, on(WRITE).after(4));
    let error = result.unwrap_err();
    assert!(matches!(error.cause, Error::Transport(_)));
    // The port is gone, so the temporary file stays.
    let leftover = Some(path("/ext/a.tmp"));
    assert_eq!(error.outcome, ReplaceOutcome::Unchanged { leftover });
    assert_eq!(files, ["/ext/a.tmp"]);
    assert_eq!(simulator.file("/ext/a.txt"), Some(b"old".to_vec()));
}

#[test]
fn restart_within_the_rename() {
    // The repeated request reaches the device while it loads.
    let slow = Setup {
        load_time: 5 * SECOND,
        ..setup()
    };
    let (simulator, result, files) = replace(slow, Fault::RestartWithinRename, on(RENAME));
    let error = result.unwrap_err();
    let temporary = path("/ext/a.tmp");
    let missing = ReplaceOutcome::TargetMissing { temporary };
    assert_eq!(error.outcome, missing);
    assert_eq!(files, ["/ext/a.tmp"]);
    assert_eq!(simulator.file("/ext/a.txt"), None);
    assert_eq!(simulator.file("/ext/a.tmp"), Some(content(1000)));

    // The repeated request reaches the device after its load, and completes the
    // rename.
    let (simulator, result, files) = replace(setup(), Fault::RestartWithinRename, on(RENAME));
    result.unwrap();
    assert_eq!(files, [""; 0]);
    assert_eq!(simulator.file("/ext/a.txt"), Some(content(1000)));
}

#[test]
fn restart_after_the_rename() {
    let (simulator, result, files) = replace(setup(), Fault::RestartAfter, on(RENAME));
    assert_eq!(result.unwrap_err().outcome, ReplaceOutcome::Replaced);
    assert_eq!(files, [""; 0]);
    assert_eq!(simulator.file("/ext/a.txt"), Some(content(1000)));
}

#[test]
fn rename_without_stored_reply() {
    let device = Setup {
        stored_reply: false,
        ..setup()
    };
    let (simulator, result, _) = replace(device, Fault::LoseReply, on(RENAME));
    // The device executed the repeated request and did not find the file.
    let error = result.unwrap_err();
    assert_eq!(error.cause.failure(), Some(Failure::NotFound));
    assert_eq!(error.outcome, ReplaceOutcome::Replaced);
    assert_eq!(simulator.file("/ext/a.txt"), Some(content(1000)));
}

#[test]
fn failures_during_a_replacement_keep_the_target() {
    const IO: u8 = 11;
    let cases = [
        (Fault::Fail(IO), OPEN),
        (Fault::Fail(IO), WRITE),
        (Fault::Fail(IO), CLOSE),
        (Fault::Fail(IO), CHECKSUM),
        (Fault::Fail(IO), RENAME),
        (Fault::AlterRequest, WRITE),
        (Fault::DamageFile, CLOSE),
    ];
    for (fault, operation) in cases {
        let (simulator, result, files) = replace(setup(), fault.clone(), on(operation));
        let error = result.unwrap_err();
        assert_eq!(error.outcome, UNCHANGED, "{fault:?} {operation:?}");
        assert_eq!(files, [""; 0], "{fault:?} {operation:?}");
        assert_eq!(simulator.file("/ext/a.txt"), Some(b"old".to_vec()));
        match fault {
            Fault::Fail(_) => assert_eq!(error.cause.failure(), Some(Failure::Io)),
            Fault::AlterRequest => {
                assert_eq!(error.cause.failure(), Some(Failure::Checksum));
            }
            _ => assert!(matches!(error.cause, Error::ContentDiffers { offset: 0 })),
        }
    }
}

#[test]
fn lost_link_during_a_replacement() {
    let trigger = Trigger::any().after(3).times(1000);
    let (simulator, result, files) = replace(setup(), Fault::LoseRequest, trigger);
    let error = result.unwrap_err();
    let leftover = Some(path("/ext/a.tmp"));
    assert_eq!(error.outcome, ReplaceOutcome::Unchanged { leftover });
    assert_eq!(files, ["/ext/a.tmp"]);
    assert_eq!(simulator.file("/ext/a.txt"), Some(b"old".to_vec()));
}

#[test]
fn damaged_chunk_of_a_read() {
    let simulator = Simulator::new(setup());
    simulator.put("/ext/a", &content(1000));
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.inject(Fault::AlterReply, on(READ).after(2));
    let error = session.read_file(&path("/ext/a")).unwrap_err();
    let checksum = DecodeError::ChunkChecksum;
    assert!(matches!(error, Error::Decode { error: e, .. } if e == checksum));
    // The file is closed again.
    session.remove(&path("/ext/a")).unwrap();
}

#[test]
fn reset_with_lost_reply_restarts_once() {
    for port in [Port::Uart, Port::UsbCdc] {
        for fault in [Fault::LoseReply, Fault::CorruptReply] {
            let simulator = Simulator::new(Setup { port, ..setup() });
            let mut client = client(&simulator);
            let mut session = client.open().unwrap();
            simulator.inject(fault, on(RESET));
            let status = session.restart(20 * SECOND).unwrap();
            assert_eq!(status, LoadStatus::Complete);
            assert_eq!(simulator.restarts(), 1);
        }
    }
}

#[test]
fn reset_that_never_arrives() {
    let simulator = Simulator::new(setup());
    simulator.advance(60 * SECOND);
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.inject(Fault::LoseRequest, on(RESET).times(3));
    let error = session.restart(10 * SECOND).unwrap_err();
    assert!(matches!(error, Error::RestartTimeout), "{error}");
    assert_eq!(simulator.restarts(), 0);
}

#[test]
fn boot_loader_request_is_sent_once() {
    for fault in [
        Fault::LoseRequest,
        Fault::CorruptRequest,
        Fault::LoseReply,
        Fault::CorruptReply,
    ] {
        let simulator = Simulator::new(setup());
        simulator.advance(Duration::from_secs(1));
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        // A second request would get through.
        simulator.inject(fault.clone(), on(BOOTLOADER));
        let start = session.start_boot_loader().unwrap();
        assert_eq!(start, BootLoaderStart::Unconfirmed, "{fault:?}");
        let arrived = !matches!(fault, Fault::LoseRequest | Fault::CorruptRequest);
        assert_eq!(counts(&simulator, BOOTLOADER).0, usize::from(arrived));
        assert_eq!(simulator.boot_loader_since().is_some(), arrived);
    }
}

#[test]
fn log_messages_survive_a_restart() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.log("main", "before");
    session.restart(10 * SECOND).unwrap();
    simulator.log("main", "after");
    session.identity().unwrap();
    let texts: Vec<String> = session
        .take_logs()
        .into_iter()
        .map(|message| match message {
            LogMessage::Task { text, .. } => text,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(texts, ["before", "after"]);
}

/// The port stays, so lines of both sessions arrive before the client knows of the restart.
#[test]
fn log_messages_of_an_ended_session() {
    let text = |logs: Vec<Logged>| {
        let texts = logs.into_iter().map(|log| match log.message {
            LogMessage::Task { text, .. } => text,
            other => panic!("{other:?}"),
        });
        texts.collect::<Vec<_>>()
    };
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    assert_eq!(session.take_ended_logs(), []);
    simulator.log("main", "before");
    simulator.restart();
    let error = session.pause(10 * SECOND).unwrap_err();
    assert!(matches!(error, Error::SessionRestarted), "{error}");
    simulator.log("main", "after");
    session.identity().unwrap();
    assert_eq!(text(session.take_ended_logs()), ["before"]);
    assert_eq!(session.take_ended_logs(), []);
    assert_eq!(text(session.take_timed_logs()), ["after"]);
}

/// A transfer over a link with random faults succeeds with the right content or
/// fails and leaves the target.
#[test]
fn random_faults() {
    let faults = [
        Fault::LoseRequest,
        Fault::CorruptRequest,
        Fault::DuplicateRequest,
        Fault::LoseReply,
        Fault::CorruptReply,
        Fault::DuplicateReply,
        Fault::DelayReply(Duration::from_millis(1500)),
        Fault::DelayReply(Duration::from_millis(3500)),
        Fault::RestartBefore,
        Fault::RestartAfter,
    ];
    let target: DevicePath = path("/ext/a.txt");
    let mut random = fastrand::Rng::with_seed(5);
    let (mut good, mut bad) = (0, 0);
    for round in 0..300 {
        let simulator = Simulator::new(Setup {
            stored_reply: random.bool(),
            ..setup()
        });
        simulator.put("/ext/a.txt", b"old");
        simulator.log_every(Duration::from_millis(50));
        let mut client = client(&simulator);
        let Ok(mut session) = client.open() else {
            panic!("Round {round}: no session");
        };
        for _ in 0..random.u32(1..6) {
            let fault = faults[random.usize(..faults.len())].clone();
            let trigger = Trigger::any().after(random.u32(..20));
            simulator.inject(fault, trigger.times(random.u32(1..3)));
        }
        let new = content(1000);
        let result = session.replace_file(&target, &new);
        let stored = simulator.file("/ext/a.txt");
        match result.map_err(|error| error.outcome) {
            Ok(()) | Err(ReplaceOutcome::Replaced) => {
                good += 1;
                assert_eq!(stored, Some(new), "Round {round}");
            }
            Err(ReplaceOutcome::Unchanged { .. }) => {
                bad += 1;
                assert_eq!(stored, Some(b"old".to_vec()), "Round {round}");
            }
            Err(outcome) => panic!("Round {round}: {outcome:?}"),
        }
    }
    assert!(good > 50 && bad > 50, "{good} {bad}");
}
