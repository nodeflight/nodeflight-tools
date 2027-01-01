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

//! Operations of the client on a simulated device without faults.

mod common;

use std::num::NonZeroU32;
use std::time::Duration;

use common::{client, content, name, path, setup};
use nfcp::Clock as _;
use nfcp::cap::{
    Argument, ArgumentMode, ArgumentType, LinkType, Module, Output, Peripheral, PeripheralType,
    Resource, ResourceOption, VectorSize,
};
use nfcp::client::BootLoaderStart;
use nfcp::client::Comparison;
use nfcp::error::{DecodeError, Error, Failure, ReplaceOutcome};
use nfcp::file::{Attributes, Directory, Entry, EntryName, Existing, Kind, VolumeName};
use nfcp::identity::{BuildId, Commit, Configuration, LoadEnd};
use nfcp::mgmt::{BootLoaderRefusal, LogMessage, ResetRefusal};
use nfcp::operation::{Operation, ReplyError};
use nfcp::param::{Value, ValueType};
use nfcp::simulator::{Port, Setup, Simulator, Volume};
use nfcp::state::{GetHealth, Load, LoadStatus, ResetCause, Schedule, Spans, Timing};

const SECOND: Duration = Duration::from_secs(1);

fn tick(number: u32) -> LogMessage {
    LogMessage::Task {
        task: "timer".to_owned(),
        text: format!("tick {number}"),
    }
}

#[test]
fn state() {
    let spans = |last, max| Spans {
        last: Duration::from_micros(last),
        max: Duration::from_micros(max),
    };
    let schedule = |name: &str, timing| Schedule {
        name: name.to_owned(),
        timing,
    };
    let schedules = vec![
        schedule("idle", Timing::NotRun),
        schedule(
            "once",
            Timing::RunOnce {
                execution: spans(5, 5),
            },
        ),
        schedule(
            "ctrl",
            Timing::Running {
                runs: 2,
                period: spans(1000, 1001),
                execution: spans(5, 6),
            },
        ),
    ];
    let commit = Commit {
        hash: [7; 20],
        modified: true,
    };
    let simulator = Simulator::new(Setup {
        schedules: schedules.clone(),
        chip_id: vec![1, 2, 0xab],
        build_id: BuildId::new(&[9, 8]).unwrap(),
        commit: Some(commit),
        ..setup()
    });
    simulator.advance(3 * SECOND);
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let identity = session.identity().unwrap();
    assert_eq!(session.information().identity, identity);
    assert_eq!(identity.build_id.as_bytes(), [9, 8]);
    assert_eq!(identity.commit, Some(commit));
    let summary = session.parameter_summary().unwrap();
    let Configuration::Loaded {
        end, param_digest, ..
    } = identity.configuration
    else {
        panic!("Configuration not loaded");
    };
    assert_eq!(end, LoadEnd::Complete);
    assert_eq!(param_digest, Some(summary.digest));
    assert_eq!(session.load_status().unwrap(), LoadStatus::Complete);
    let health = session.health().unwrap();
    assert!((3 * SECOND..4 * SECOND).contains(&health.uptime));
    assert_eq!((health.heap_size, health.heap_used), (65536, 1024));
    assert_eq!(health.reset_cause, ResetCause::PowerOn);
    assert_eq!(session.schedules().unwrap(), schedules);
    let chip_id = session.chip_id().unwrap().unwrap();
    assert_eq!(chip_id.to_string(), "AB0201");
    simulator.configure(|setup| setup.chip_id.clear());
    assert_eq!(session.chip_id().unwrap(), None);
    session.close().unwrap();
}

#[test]
fn capabilities() {
    let argument = |mode, kind, name: &str| Argument {
        mode,
        kind,
        name: name.to_owned(),
    };
    let unknown = ArgumentType::Unknown {
        kind: 9,
        subtype: 1,
    };
    let vector = |size| LinkType::Floats(VectorSize::new(size).unwrap());
    let resources = vec![Resource {
        kind: 1,
        count: 2,
        name: "pin_c10".to_owned(),
    }];
    let option = |slot, resource: &str| ResourceOption {
        slot,
        resource: resource.to_owned(),
    };
    let peripherals = vec![
        Peripheral {
            kind: PeripheralType::Serial,
            slots: 2,
            name: "uart3".to_owned(),
            options: vec![option(0, "pin_c10"), option(1, "pin_c11")],
        },
        Peripheral {
            kind: PeripheralType::Unknown(77),
            slots: 0,
            name: "can1".to_owned(),
            options: Vec::new(),
        },
    ];
    let list = |name: &str, mode| Module {
        name: name.to_owned(),
        arguments: vec![
            argument(ArgumentMode::Required, ArgumentType::ScheduleInput, "run"),
            argument(mode, ArgumentType::Link(ValueType::Bool.into()), "in"),
        ],
        outputs: Vec::new(),
    };
    let all = Module {
        name: "all".to_owned(),
        arguments: vec![
            argument(
                ArgumentMode::Required,
                ArgumentType::Peripheral(PeripheralType::Spi),
                "spi",
            ),
            argument(ArgumentMode::Required, ArgumentType::ScheduleInput, "run"),
            argument(
                ArgumentMode::Optional,
                ArgumentType::ScheduleOutput,
                "trigger",
            ),
            argument(
                ArgumentMode::Optional,
                ArgumentType::Link(ValueType::Bool.into()),
                "enable",
            ),
            argument(
                ArgumentMode::Required,
                ArgumentType::Link(LinkType::Arming),
                "permit",
            ),
            argument(
                ArgumentMode::Required,
                ArgumentType::Link(LinkType::Heartbeat),
                "beat",
            ),
            argument(
                ArgumentMode::Optional,
                ArgumentType::Link(vector(16)),
                "coef",
            ),
            argument(ArgumentMode::Required, ArgumentType::String, "text"),
            argument(
                ArgumentMode::Required,
                ArgumentType::Constant(ValueType::Int),
                "n",
            ),
            argument(ArgumentMode::Required, unknown, "later"),
        ],
        outputs: vec![
            Output {
                kind: ValueType::Float.into(),
                name: "out".to_owned(),
            },
            Output {
                kind: LinkType::Arming,
                name: "armed".to_owned(),
            },
            Output {
                kind: LinkType::Heartbeat,
                name: "alive".to_owned(),
            },
            Output {
                kind: vector(2),
                name: "pair".to_owned(),
            },
        ],
    };
    let modules = vec![
        all,
        list("list", ArgumentMode::List),
        list("non_empty", ArgumentMode::NonEmptyList),
    ];
    let simulator = Simulator::new(Setup {
        resources: resources.clone(),
        peripherals: peripherals.clone(),
        modules: modules.clone(),
        ..setup()
    });
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let info = session.capabilities().unwrap();
    assert_eq!((info.cpu_mhz, info.modules), (216, 3));
    assert_eq!(session.resources().unwrap(), resources);
    assert_eq!(session.peripherals().unwrap(), peripherals);
    assert_eq!(session.modules().unwrap(), modules);
}

#[test]
fn load_states() {
    let reason = || "Unknown".to_owned();
    let path = || "/ext/nf/main.nfnet".to_owned();
    let states = [
        LoadStatus::Complete,
        LoadStatus::StoppedAtFile {
            path: path(),
            reason: reason(),
        },
        LoadStatus::StoppedAtLine {
            path: path(),
            line: NonZeroU32::MIN,
            reason: reason(),
        },
        LoadStatus::StoppedAtLink { reason: reason() },
        LoadStatus::StoppedAtSchedule { reason: reason() },
    ];
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    for (stages, state) in (0..).zip(states) {
        simulator.configure(|setup| {
            setup.load = state.clone();
            setup.stages = stages;
        });
        let mut session = client.open().unwrap();
        assert_eq!(session.restart(10 * SECOND).unwrap(), state);
        let status = state;
        assert_eq!(session.load().unwrap(), Load { status, stages });
    }
}

#[test]
fn parameters() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    assert_eq!(session.parameters().unwrap(), common::parameters());
    let kp = name("kp");
    let before = session.parameter_summary().unwrap();
    let value = Value::Float(2.5);
    assert_eq!(session.set_parameter(&kp, value).unwrap(), value);
    assert_eq!(session.parameter(&kp).unwrap(), value);
    let after = session.parameter_summary().unwrap();
    assert_eq!((before.changes, after.changes), (0, 1));
    assert_ne!(before.digest, after.digest);
    let armed = Value::Bool(true);
    assert_eq!(session.set_parameter(&name("armed"), armed).unwrap(), armed);

    let mut fails = |text, value, failure| {
        let error = session.set_parameter(&name(text), value).unwrap_err();
        assert_eq!(error.failure(), Some(failure), "{text}");
    };
    fails("kp", Value::Float(10.5), Failure::Range);
    fails("kp", Value::Float(f32::NAN), Failure::Range);
    fails("kp", Value::Int(1), Failure::Type);
    fails("ki", Value::Int(1), Failure::NotFound);
    simulator.set_prohibit_write(true);
    fails("kp", Value::Float(1.0), Failure::Blocked);
}

#[test]
fn files_of_every_size() {
    for max_packet in [128, 129, 1024, 65535] {
        let simulator = Simulator::new(Setup {
            max_packet,
            latency: Duration::ZERO,
            ..setup()
        });
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        let file = path("/ext/data.bin");
        let write = usize::from(max_packet - 11);
        let read = usize::from(max_packet - 8);
        let mut sizes = vec![0, 1, 65535, 65536, 65537, 131072];
        for chunk in [write, read, 4096] {
            sizes.extend([chunk - 1, chunk, chunk + 1]);
        }
        for size in sizes {
            let data = content(size);
            session.write_file(&file, &data).unwrap();
            assert_eq!(simulator.file("/ext/data.bin"), Some(data.clone()));
            assert_eq!(session.read_file(&file).unwrap(), data, "{size}");
            session.replace_file(&file, &data).unwrap();
            assert_eq!(simulator.file("/ext/data.bin"), Some(data), "{size}");
        }
        for request in simulator.requests() {
            assert!(request.packet.len() <= max_packet.into());
        }
    }
}

#[test]
fn comparison_finds_every_difference() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let file = path("/ext/a");
    let data = content(3 * 65536);
    simulator.put("/ext/a", &data);
    let mut compare = |data: &[u8]| session.compare_file(&file, data).unwrap();
    assert_eq!(compare(&data), Comparison::Same);
    let differs = |offset| Comparison::Differs { offset };
    // The local data ends at the end of a range, and the file goes on.
    assert_eq!(compare(&data[..65536]), differs(65536));
    assert_eq!(compare(&data[..0]), differs(0));
    assert_eq!(compare(&data[..70000]), differs(65536));
    assert_eq!(compare(&[&data[..], &[0]].concat()), differs(3 * 65536));
    let mut changed = data;
    changed[65536] ^= 1;
    assert_eq!(compare(&changed), differs(65536));
}

#[test]
fn directories() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let names = |entries: Vec<Entry>| -> Vec<EntryName> {
        entries.into_iter().map(|entry| entry.name).collect()
    };
    let whole = |text: &str| EntryName::Whole(text.to_owned());
    let volumes = session.list(Directory::Root).unwrap();
    assert_eq!(names(volumes), [whole("int"), whole("ext")]);
    let boot = Attributes {
        kind: Kind::File { size: 75 },
        read_only: true,
    };
    let entry = Entry {
        name: whole("boot.nfnet"),
        attributes: boot,
    };
    assert_eq!(session.list(&path("/int")).unwrap(), [entry]);
    assert_eq!(session.stat(&path("/int/boot.nfnet")).unwrap(), boot);

    let directory = path("/ext/nf");
    session.make_directory(&directory).unwrap();
    let error = session.make_directory(&directory).unwrap_err();
    assert_eq!(error.failure(), Some(Failure::Exists));
    assert_eq!(session.stat(&directory).unwrap().kind, Kind::Directory);
    let (a, b) = (directory.join("a").unwrap(), directory.join("b").unwrap());
    session.write_file(&a, b"1").unwrap();
    session.write_file(&b, b"2").unwrap();
    let error = session.rename(&a, &b, Existing::Keep).unwrap_err();
    assert_eq!(error.failure(), Some(Failure::Exists));
    session.rename(&a, &b, Existing::Replace).unwrap();
    assert_eq!(simulator.file("/ext/nf/b"), Some(b"1".to_vec()));
    let error = session.remove(&directory).unwrap_err();
    assert_eq!(error.failure(), Some(Failure::Denied));
    session.remove(&b).unwrap();
    session.remove(&directory).unwrap();
    assert_eq!(session.list(&path("/ext")).unwrap(), []);
    let error = session.list(&directory).unwrap_err();
    assert_eq!(error.failure(), Some(Failure::NotFound));
}

#[test]
fn long_names_are_cut() {
    let simulator = Simulator::new(setup());
    let long = "é".repeat(100);
    simulator.put(&format!("/ext/{long}"), b"");
    let mut client = client(&simulator);
    let entries = client.open().unwrap().list(&path("/ext")).unwrap();
    assert_eq!(entries[0].name, EntryName::Cut("é".repeat(59)));
}

#[test]
fn paths_of_largest_size() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let largest = path(&format!("/ext/{}", "a".repeat(55)));
    let other = path(&format!("/ext/{}", "b".repeat(55)));
    session.replace_file(&largest, b"data").unwrap();
    assert_eq!(session.read_file(&largest).unwrap(), b"data");
    session.rename(&largest, &other, Existing::Keep).unwrap();
    assert_eq!(simulator.files(), ["/int/boot.nfnet", other.as_str()]);

    // The type of the client refuses 61 bytes, and so does the device.
    let mut packet = vec![0x0a, 0x00, 0x01];
    packet.extend(format!("/ext/{}", "a".repeat(56)).into_bytes());
    let answer = common::exchange(&simulator, &mut simulator.transport(), &packet);
    assert_eq!(answer, [[0x0b, 0x00, 0x01, 0x01]]);
}

#[test]
fn export() {
    let simulator = Simulator::new(setup());
    simulator.put("/ext/a", b"a");
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let ext = VolumeName::new("ext").unwrap();
    session.export(&ext).unwrap();
    session.export(&ext).unwrap();
    let error = session.read_file(&path("/ext/a")).unwrap_err();
    assert_eq!(error.failure(), Some(Failure::Busy));
    simulator.eject("ext");
    assert_eq!(session.read_file(&path("/ext/a")).unwrap(), b"a");
    let error = session.export(&VolumeName::new("int").unwrap());
    assert_eq!(error.unwrap_err().failure(), Some(Failure::NotFound));
}

#[test]
fn reading_in_parts() {
    let simulator = Simulator::new(setup());
    let data = content(20_000);
    simulator.put("/ext/a", &data);
    simulator.put("/ext/b", b"");
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let mut file = session.open_file(&path("/ext/a")).unwrap();
    assert_eq!((file.size(), file.position()), (20_000, 0));
    let mut read = Vec::new();
    while !file.is_complete() {
        // Requests that leave the file open.
        session.identity().unwrap();
        session.list(Directory::Root).unwrap();
        session.compare_file(&path("/ext/a"), &data).unwrap();
        let part = session.read_part(&mut file).unwrap();
        assert!(!part.is_empty());
        read.extend(part);
        assert_eq!(file.position() as usize, read.len());
    }
    assert_eq!(read, data);
    assert_eq!(session.read_part(&mut file).unwrap(), b"");
    // An open file refuses the removal, and a closed one does not.
    let error = session.remove(&path("/ext/a")).unwrap_err();
    assert_eq!(error.failure(), Some(Failure::Busy));
    session.close_file(file).unwrap();
    session.remove(&path("/ext/a")).unwrap();

    let file = session.open_file(&path("/ext/b")).unwrap();
    assert!(file.is_complete());
    session.close_file(file).unwrap();
}

#[test]
fn log_messages_have_the_time_of_their_arrival() {
    let simulator = Simulator::new(setup());
    let clock = simulator.clock();
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let start = clock.now();
    simulator.log_every(SECOND);
    session.pause(3 * SECOND + SECOND / 2).unwrap();
    let logs = session.take_timed_logs();
    let messages: Vec<LogMessage> = logs.iter().map(|log| log.message.clone()).collect();
    assert_eq!(messages, [tick(0), tick(1), tick(2)]);
    for (log, number) in logs.iter().zip(1..) {
        let late = log.at - (start + number * SECOND);
        assert!(late < Duration::from_millis(20), "{late:?}");
    }
    assert_eq!(session.take_timed_logs(), []);
    session.identity().unwrap();
}

#[test]
fn log_messages_during_transfers() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.log_every(Duration::from_millis(7));
    let data = content(20_000);
    session.write_file(&path("/ext/a"), &data).unwrap();
    assert_eq!(session.read_file(&path("/ext/a")).unwrap(), data);
    session.close().unwrap();
    let logs = client.take_logs();
    let sent = simulator.logs_sent();
    assert!(sent > 40, "{sent}");
    // A line can be on its way when the session ends.
    assert!(sent - logs.len() <= 1, "{sent} {}", logs.len());
    let expected: Vec<LogMessage> = (0..logs.len() as u32).map(tick).collect();
    assert_eq!(logs, expected);
    assert_eq!(client.take_logs(), []);
}

#[test]
fn waiting_for_log_messages() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.log_every(20 * SECOND);
    let waited = session.wait_log(15 * SECOND).unwrap();
    assert_eq!(waited, None);
    assert!(simulator.requests().len() > 14);
    assert_eq!(session.wait_log(Duration::MAX).unwrap(), Some(tick(0)));
    session.identity().unwrap();
    assert_refreshed(&simulator);
}

/// Checks that session IDs arrive at least every 1 s.
fn assert_refreshed(simulator: &Simulator) {
    let times: Vec<Duration> = simulator
        .requests()
        .into_iter()
        .filter(|request| request.packet.starts_with(&[0x02, 0x00]))
        .map(|request| request.at)
        .collect();
    assert!(times.len() > 5);
    for pair in times.windows(2) {
        assert!(pair[1] - pair[0] <= SECOND, "{pair:?}");
    }
}

#[test]
fn session_stays_alive_during_transfer() {
    let simulator = Simulator::new(Setup {
        latency: Duration::from_millis(400),
        ..setup()
    });
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let start = simulator.requests()[0].at;
    session.write_file(&path("/ext/a"), &content(5000)).unwrap();
    assert!(simulator.requests().last().unwrap().at - start > 15 * SECOND);
    assert_refreshed(&simulator);
}

#[test]
fn pause_of_four_seconds_keeps_the_session() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.advance(4 * SECOND);
    session.identity().unwrap();
    simulator.advance(6 * SECOND);
    let error = session.identity().unwrap_err();
    assert!(matches!(error, Error::SessionRestarted), "{error}");
    // The new session works.
    session.read_file(&path("/int/boot.nfnet")).unwrap();
}

#[test]
fn end_of_session_stops_the_log() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    client.open().unwrap().close().unwrap();
    let last = simulator.requests().pop().unwrap();
    assert_eq!(last.packet[3..], [0; 4]);
    simulator.log("main", "unheard");
    assert_eq!(simulator.logs_sent(), 0);
}

#[test]
fn messages_of_an_earlier_session_are_dropped() {
    let simulator = Simulator::new(setup());
    // The host of the session does not read its messages.
    let packet = [0x02, 0x00, 0x01, 0, 0, 0, 1];
    common::exchange(&simulator, &mut simulator.transport(), &packet);
    simulator.send_raw(&[0x7e]);
    simulator.log("main", "old");
    simulator.advance(Duration::from_millis(10));
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    simulator.log("main", "new");
    let message = session.wait_log(SECOND).unwrap();
    let text = "new".to_owned();
    let task = "main".to_owned();
    assert_eq!(message, Some(LogMessage::Task { task, text }));
}

#[test]
fn other_version_is_refused() {
    let simulator = Simulator::new(Setup {
        protocol_version: 2,
        ..setup()
    });
    let error = client(&simulator).open().unwrap_err();
    assert!(matches!(error, Error::Version(2)), "{error}");
}

#[test]
fn restart_on_both_ports() {
    for port in [Port::Uart, Port::UsbCdc] {
        let simulator = Simulator::new(Setup { port, ..setup() });
        simulator.advance(SECOND);
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        let kp = name("kp");
        session.set_parameter(&kp, Value::Float(2.0)).unwrap();
        assert_eq!(
            session.restart(10 * SECOND).unwrap(),
            LoadStatus::Complete,
            "{port:?}"
        );
        assert_eq!(simulator.restarts(), 1);
        assert_eq!(session.parameter(&kp).unwrap(), Value::Float(1.5));
        let health = session.health().unwrap();
        assert!(health.uptime < 5 * SECOND);
        assert_eq!(health.reset_cause, ResetCause::Software);
    }
}

#[test]
fn reset_causes() {
    let mut payload = vec![0, 0, 0, 0x30, 0x39, 0, 1, 0, 0, 0, 0, 4, 0];
    // The answer of a firmware without the cause.
    let old = ReplyError::Decode(DecodeError::OldFirmware);
    assert_eq!(GetHealth.decode_reply(&payload), Err(old));
    for length in 1..payload.len() {
        let short = ReplyError::Decode(DecodeError::TooShort);
        assert_eq!(GetHealth.decode_reply(&payload[..length]), Err(short));
    }
    payload.push(0);
    for (code, name) in [
        (0, "unknown"),
        (1, "power-on"),
        (2, "brown-out"),
        (3, "pin"),
        (4, "software"),
        (5, "watchdog"),
        (6, "unknown"),
        (255, "unknown"),
    ] {
        payload[13] = code;
        let health = GetHealth.decode_reply(&payload).unwrap();
        assert_eq!(health.uptime, Duration::from_millis(12345));
        assert_eq!(health.reset_cause.to_string(), name);
    }
}

#[test]
fn an_old_firmware_is_named() {
    let simulator = Simulator::new(Setup {
        reports_reset_cause: false,
        ..setup()
    });
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let text = "[protocol error]: Firmware too old for this program";
    assert_eq!(session.health().unwrap_err().to_string(), text);
    assert_eq!(session.sample_uptime().unwrap_err().to_string(), text);
    assert_eq!(session.restart(SECOND).unwrap_err().to_string(), text);
    assert_eq!(simulator.restarts(), 0);
}

#[test]
fn restart_refused() {
    let simulator = Simulator::new(setup());
    simulator.set_prohibit_write(true);
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let error = session.restart(SECOND).unwrap_err();
    assert!(
        matches!(error, Error::Reset(ResetRefusal::Blocked)),
        "{error}"
    );
    assert_eq!(simulator.restarts(), 0);
    session.identity().unwrap();
}

#[test]
fn boot_loader_starts() {
    // The port of a USB device disappears before the host reads the reply.
    for (port, start) in [
        (Port::Uart, BootLoaderStart::Confirmed),
        (Port::UsbCdc, BootLoaderStart::Unconfirmed),
    ] {
        let simulator = Simulator::new(Setup { port, ..setup() });
        simulator.advance(SECOND);
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        assert_eq!(session.start_boot_loader().unwrap(), start);
        assert!(simulator.boot_loader_since().is_some());
        simulator.advance(20 * SECOND);
        client.open().unwrap_err();
        simulator.restart();
        assert_eq!(simulator.boot_loader_since(), None);
        simulator.advance(SECOND);
        client.reconnect(SECOND).unwrap();
    }
}

#[test]
fn boot_loader_refused() {
    for (has_boot_loader, prohibited, refusal) in [
        (true, true, BootLoaderRefusal::Blocked),
        (false, true, BootLoaderRefusal::Unsupported),
        (false, false, BootLoaderRefusal::Unsupported),
    ] {
        let simulator = Simulator::new(Setup {
            has_boot_loader,
            ..setup()
        });
        simulator.advance(SECOND);
        simulator.set_prohibit_write(prohibited);
        let mut client = client(&simulator);
        let mut session = client.open().unwrap();
        let error = session.start_boot_loader().unwrap_err();
        assert!(
            matches!(error, Error::BootLoader(found) if found == refusal),
            "{error}"
        );
        assert_eq!(simulator.boot_loader_since(), None);
        session.identity().unwrap();
    }
}

#[test]
fn restart_with_long_load() {
    let simulator = Simulator::new(Setup {
        load_time: 20 * SECOND,
        ..setup()
    });
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let error = session.restart(5 * SECOND).unwrap_err();
    assert!(matches!(error, Error::LoadTimeout), "{error}");
    let status = session.wait_loaded(30 * SECOND).unwrap();
    assert_eq!(status, LoadStatus::Complete);
}

#[test]
fn read_only_target_stays() {
    let simulator = Simulator::new(setup());
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let error = session
        .replace_file(&path("/int/boot.nfnet"), b"new")
        .unwrap_err();
    assert_eq!(error.cause.failure(), Some(Failure::ReadOnly));
    let unchanged = ReplaceOutcome::Unchanged { leftover: None };
    assert_eq!(error.outcome, unchanged);
    assert_eq!(
        error.to_string(),
        "[device error]: FILE OPEN: Read-only volume or file, target unchanged"
    );
}

#[test]
fn full_volume_keeps_the_target() {
    let mut setup = setup();
    setup.volumes[1] = Volume::writable("ext")
        .with_file("a.txt", b"old")
        .with_capacity(1000);
    let simulator = Simulator::new(setup);
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let error = session
        .replace_file(&path("/ext/a.txt"), &content(2000))
        .unwrap_err();
    assert_eq!(error.cause.failure(), Some(Failure::Full));
    assert_eq!(simulator.files(), ["/int/boot.nfnet", "/ext/a.txt"]);
    assert_eq!(simulator.file("/ext/a.txt"), Some(b"old".to_vec()));
}

#[test]
fn staged_files_leave_the_targets_until_the_commit() {
    let simulator = Simulator::new(setup());
    simulator.put("/ext/a.nfnet", b"old");
    // The rest of an earlier attempt is overwritten.
    simulator.put("/ext/a.tmp", &content(3000));
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let mut stage = |target: &str, temporary: &str, size| {
        let (target, temporary) = (path(target), path(temporary));
        session
            .stage_file(&target, temporary, &content(size))
            .unwrap()
    };
    let first = stage("/ext/a.nfnet", "/ext/a.tmp", 1000);
    let second = stage("/ext/a.nfman", "/ext/a.new", 500);
    assert_eq!(
        (first.target(), first.temporary()),
        (&path("/ext/a.nfnet"), &path("/ext/a.tmp"))
    );
    assert_eq!(simulator.file("/ext/a.nfnet"), Some(b"old".to_vec()));
    assert_eq!(simulator.file("/ext/a.nfman"), None);
    assert_eq!(simulator.file("/ext/a.tmp"), Some(content(1000)));

    let before = simulator.requests().len();
    session.commit_file(first).unwrap();
    session.commit_file(second).unwrap();
    assert_eq!(simulator.requests().len(), before + 2);
    assert_eq!(simulator.file("/ext/a.nfnet"), Some(content(1000)));
    assert_eq!(simulator.file("/ext/a.nfman"), Some(content(500)));
    let files = simulator.files();
    assert!(
        !files
            .iter()
            .any(|file| file.ends_with(".tmp") || file.ends_with(".new"))
    );
}

#[test]
fn a_commit_without_its_staged_file_keeps_the_target() {
    let simulator = Simulator::new(setup());
    simulator.put("/ext/a", b"old");
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let staged = session
        .stage_file(&path("/ext/a"), path("/ext/a.tmp"), b"new")
        .unwrap();
    session.remove(staged.temporary()).unwrap();
    let error = session.commit_file(staged).unwrap_err();
    assert_eq!(error.cause.failure(), Some(Failure::NotFound));
    assert_eq!(simulator.file("/ext/a"), Some(b"old".to_vec()));
}

#[test]
fn uptime_samples_show_a_restart() {
    let simulator = Simulator::new(setup());
    simulator.advance(20 * SECOND);
    let mut client = client(&simulator);
    let mut session = client.open().unwrap();
    let first = session.sample_uptime().unwrap();
    simulator.advance(3 * SECOND);
    let second = session.sample_uptime().unwrap();
    assert!(!first.is_before_restart(&second));
    simulator.restart();
    simulator.advance(2 * SECOND);
    let mut session = client.reconnect(10 * SECOND).unwrap();
    let third = session.sample_uptime().unwrap();
    assert!(first.is_before_restart(&third) && second.is_before_restart(&third));
}
