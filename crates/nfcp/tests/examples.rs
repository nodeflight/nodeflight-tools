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

//! The example packets of the specification: framing, requests, replies, and the
//! answers of the simulator.

mod common;

use std::num::{NonZeroU16, NonZeroU32};
use std::time::Duration;

use common::examples::numbered;
use common::{exchange, name, path, unhex};
use nfcp::cap::{
    self, Argument, ArgumentMode, ArgumentType, GetModuleArgument, Module, PeripheralType,
};
use nfcp::error::Failure;
use nfcp::file::{
    Checksum, Covered, Existing, Export, Mode, Open, Read, Rename, VolumeName, Write,
};
use nfcp::frame::{self, Decoder, Received};
use nfcp::identity::{BuildId, Commit, Configuration, Digest, FirmwareVersion, Identity, LoadEnd};
use nfcp::mgmt::{
    BootLoader, BootLoaderRefusal, Information, LogMessage, Rejection, RejectionKind, Reset,
    ResetRefusal, SessionId, SessionInformation, SessionReply,
};
use nfcp::monitor::{
    Frame, ListMonitor, Monitor, MonitorReply, MonitorState, OpenMonitor, Sample, SetChannel,
    Source, StartMonitor, StopMonitor,
};
use nfcp::operation::{Operation, ReplyError};
use nfcp::packet::{Call, Class, Packet};
use nfcp::param::{Set, Setting, Value, ValueType};
use nfcp::simulator::{MonitorSetup, Setup, Signal, SignalOutput, Simulator};
use nfcp::state::{GetLoad, GetSchedule, Load, LoadStatus, Schedule, ScheduleReply, Spans, Timing};

const BOOT: &[u8] =
    b"per ser_usb usb_vcp\nvar nfcp_lock bool false\nmod - nfcp ser_usb @nfcp_lock\n";

/// Returns the packet of the example `E<number>`.
fn packet(number: usize) -> Vec<u8> {
    let example = numbered().find(|&(candidate, _)| candidate == number);
    let (_, example) = example.expect("example exists");
    unhex(example.packet)
}

/// Decodes the example `number` as the reply to `operation`.
fn reply<O: Operation>(number: usize, operation: &O) -> Result<O::Reply, ReplyError> {
    let bytes = packet(number);
    let Ok(Packet::Response { call, payload }) = Packet::decode(&bytes) else {
        panic!("E{number} is no response");
    };
    assert_eq!(call, operation.call(bytes[2]), "E{number}");
    operation.decode_reply(payload)
}

fn information(number: usize) -> Information {
    let bytes = packet(number);
    let Ok(Packet::Information { class, op, payload }) = Packet::decode(&bytes) else {
        panic!("E{number} is no information packet");
    };
    assert_eq!(class, Class::MGMT);
    Information::decode(op, payload).unwrap()
}

/// Identity of the first reply E2.
fn identity() -> Identity {
    let bytes = |text: &str| unhex(text);
    let build_id: Vec<u8> = (0x10..=0x23).collect();
    Identity {
        version: FirmwareVersion { major: 0, minor: 1 },
        build_id: BuildId::new(&build_id).unwrap(),
        commit: Some(Commit {
            hash: bytes("e9 b8 b8 85 3e 57 8b bf 59 37 cb 75 c4 83 d0 57 89 c3 15 a1")
                .try_into()
                .unwrap(),
            modified: false,
        }),
        configuration: Configuration::Loaded {
            end: LoadEnd::Complete,
            config_digest: Digest(
                bytes(
                    "6b b4 0b ca 02 25 c9 a3 8b a6 ab c1 9e 3a be 1b \
                     f9 94 36 1b f2 de a0 45 f8 af 24 c9 cd 62 1a 0f",
                )
                .try_into()
                .unwrap(),
            ),
            param_digest: Some(Digest(
                bytes(
                    "e3 b0 c4 42 98 fc 1c 14 9a fb f4 c8 99 6f b9 24 \
                     27 ae 41 e4 64 9b 93 4c a4 95 99 1b 78 52 b8 55",
                )
                .try_into()
                .unwrap(),
            )),
        },
    }
}

fn schedule() -> Schedule {
    let spans = |last, max| Spans {
        last: Duration::from_micros(last),
        max: Duration::from_micros(max),
    };
    Schedule {
        name: "ctrl".to_owned(),
        timing: Timing::Running {
            runs: 4000,
            period: spans(1000, 1012),
            execution: spans(37, 52),
        },
    }
}

fn stopped() -> Load {
    Load {
        status: LoadStatus::StoppedAtLine {
            path: "/ext/nf/main.nfnet".to_owned(),
            line: NonZeroU32::new(12).unwrap(),
            reason: "Unknown type foo".to_owned(),
        },
        stages: 1,
    }
}

fn serial_argument() -> Argument {
    Argument {
        mode: ArgumentMode::Required,
        kind: ArgumentType::Peripheral(PeripheralType::Serial),
        name: "serial".to_owned(),
    }
}

#[test]
fn frames_of_all_examples() {
    let mut decoder = Decoder::new();
    decoder.push(0x7e);
    for (number, example) in numbered() {
        let packet = unhex(example.packet);
        let expected = unhex(example.frame);
        assert_eq!(frame::crc16(&packet), example.crc, "E{number}");
        assert_eq!(frame::encode(&packet), expected, "E{number}");
        let received: Vec<Received> = expected.iter().filter_map(|&b| decoder.push(b)).collect();
        assert_eq!(received, [Received::Packet(packet)], "E{number}");
    }
}

#[test]
fn headers_of_all_examples() {
    for (number, _) in numbered() {
        let bytes = packet(number);
        assert_eq!(Packet::decode(&bytes).unwrap().encode(), bytes, "E{number}");
    }
}

#[test]
fn worked_crc() {
    assert_eq!(frame::crc16(b"123456789"), 0x29b1);
    let bytes = [0x04, 0x7d, 0x7e, 0x03, 0x17, 0x19, 0x08];
    let after = [0xa174, 0x7ef1, 0xf100, 0xcf5d, 0x1775, 0x94ce, 0x8c35];
    for (end, crc) in after.into_iter().enumerate() {
        assert_eq!(frame::crc16(&bytes[..=end]), crc);
    }
}

#[test]
fn worked_stuffing() {
    let expected = unhex("04 7d 5d 7d 5e 03 7d 37 7d 39 08 8c 35 7e");
    let bytes = [0x04, 0x7d, 0x7e, 0x03, 0x17, 0x19, 0x08];
    assert_eq!(frame::encode(&bytes), expected);
}

#[test]
fn requests() {
    let boot = path("/int/boot.nfnet");
    let length = 65536;
    let open = |mode| Open { mode, path: &boot };
    let checks = [
        (1, SessionId(0x1234_abcd).encode(1)),
        (3, SessionId(0x1234_abcd).encode(2)),
        (5, SessionId(0).encode(3)),
        (10, cap::GetInfo.encode(5)),
        (
            12,
            GetModuleArgument {
                object: 2,
                index: 0,
            }
            .encode(6),
        ),
        (14, GetLoad.encode(7)),
        (16, GetSchedule { index: 0 }.encode(8)),
        (18, open(Mode::Read).encode(9)),
        (
            20,
            Read {
                offset: 0,
                length: 112,
            }
            .encode(10),
        ),
        (
            22,
            Write {
                offset: 0,
                data: b"sch ctrl 1\n",
            }
            .encode(11),
        ),
        (
            24,
            Rename {
                from: &path("/ext/nf/main.tmp"),
                to: &path("/ext/nf/main.nfnet"),
                existing: Existing::Replace,
            }
            .encode(12),
        ),
        (25, open(Mode::Write).encode(13)),
        (
            27,
            Set {
                name: &name("kp"),
                value: Value::Float(1.5),
            }
            .encode(14),
        ),
        (
            29,
            Set {
                name: &name("count"),
                value: Value::Int(-7),
            }
            .encode(15),
        ),
        (31, Reset.encode(16)),
        (
            34,
            Checksum {
                offset: 0,
                length,
                path: &boot,
            }
            .encode(17),
        ),
        (
            36,
            Export {
                volume: &VolumeName::new("ext").unwrap(),
            }
            .encode(18),
        ),
        (56, BootLoader.encode(28)),
    ];
    for (number, encoded) in checks {
        assert_eq!(encoded, packet(number), "E{number}");
    }
    let unknown = Call {
        class: Class::new(63).unwrap(),
        op: 0,
        seq: 4,
    };
    assert_eq!(unknown.request_header()[..], packet(8));
}

#[test]
fn replies() {
    let boot = path("/int/boot.nfnet");
    let kp = name("kp");
    let count = name("count");
    let session = SessionId(0x1234_abcd);
    let opened = SessionReply::Opened(SessionInformation {
        max_packet: 128,
        identity: identity(),
    });
    assert_eq!(reply(2, &session), Ok(opened));
    assert_eq!(reply(4, &session), Ok(SessionReply::Confirmed));
    assert_eq!(reply(6, &SessionId(0)), Ok(SessionReply::Confirmed));
    let log = LogMessage::Task {
        task: "main".to_owned(),
        text: "load: complete".to_owned(),
    };
    assert_eq!(information(7), Information::Log(log));
    let rejection = Rejection {
        kind: RejectionKind::Class,
        header: [0xfe, 0, 4],
    };
    assert_eq!(information(9), Information::Rejection(rejection));
    let info = cap::Info {
        resources: 162,
        peripherals: 191,
        modules: 15,
        cpu_mhz: 216,
        target: "nodeflight-stm32f722xe".to_owned(),
    };
    assert_eq!(reply(11, &cap::GetInfo), Ok(info));
    let argument = GetModuleArgument {
        object: 2,
        index: 0,
    };
    assert_eq!(reply(13, &argument), Ok(Some(serial_argument())));
    assert_eq!(reply(15, &GetLoad), Ok(stopped()));
    let timing = ScheduleReply {
        count: 1,
        schedule: schedule(),
    };
    assert_eq!(reply(17, &GetSchedule { index: 0 }), Ok(timing));
    let open = |mode| Open { mode, path: &boot };
    assert_eq!(reply(19, &open(Mode::Read)), Ok(75));
    let read = Read {
        offset: 0,
        length: 112,
    };
    assert_eq!(reply(21, &read), Ok(BOOT.to_vec()));
    let write = Write {
        offset: 0,
        data: b"sch ctrl 1\n",
    };
    assert_eq!(reply(23, &write), Ok(()));
    let failure = |failure| ReplyError::Failure(failure);
    assert_eq!(
        reply(26, &open(Mode::Write)),
        Err(failure(Failure::ReadOnly))
    );
    let set = |name, value| Set { name, value };
    let float = Value::Float(1.5);
    assert_eq!(reply(28, &set(&kp, float)), Ok(float));
    assert_eq!(
        reply(30, &set(&count, Value::Int(-7))),
        Err(failure(Failure::Range))
    );
    assert_eq!(reply(32, &Reset), Ok(Ok(())));
    assert_eq!(reply(33, &Reset), Ok(Err(ResetRefusal::NoSession)));
    let checksum = Checksum {
        offset: 0,
        length: 65536,
        path: &boot,
    };
    let covered = Covered {
        length: 75,
        crc32: 0x92ff_9233,
    };
    assert_eq!(reply(35, &checksum), Ok(covered));
    let volume = VolumeName::new("ext").unwrap();
    assert_eq!(reply(37, &Export { volume: &volume }), Ok(()));
    assert_eq!(reply(57, &BootLoader), Ok(Ok(())));
    let unsupported = BootLoaderRefusal::Unsupported;
    assert_eq!(reply(58, &BootLoader), Ok(Err(unsupported)));
    let rejection = Rejection {
        kind: RejectionKind::Operation,
        header: [0x02, 5, 28],
    };
    assert_eq!(information(59), Information::Rejection(rejection));
}

/// Setup of the device of the examples.
fn example_setup() -> Setup {
    let identity = identity();
    let Configuration::Loaded { config_digest, .. } = identity.configuration else {
        unreachable!("the example has a loaded configuration");
    };
    let module = |name: &str, arguments| Module {
        name: name.to_owned(),
        arguments,
        outputs: Vec::new(),
    };
    let mut setup = Setup {
        build_id: identity.build_id,
        commit: identity.commit,
        version: identity.version,
        config_digest,
        schedules: vec![schedule()],
        modules: vec![
            module("a", Vec::new()),
            module("b", Vec::new()),
            module("fport", vec![serial_argument()]),
        ],
        ..common::setup()
    };
    for parameter in &mut setup.parameters {
        if let Setting::Int { max, .. } = &mut parameter.setting {
            *max = 5;
        }
    }
    setup
}

/// Checks that the simulator answers the example `request` with `response`.
fn check_answer(simulator: &Simulator, request: usize, response: usize) {
    let answer = exchange(simulator, &mut simulator.transport(), &packet(request));
    assert_eq!(answer, [packet(response)], "E{request}, E{response}");
}

#[test]
fn simulator_answers() {
    // The digest of E2 is that of a device without parameters.
    let simulator = Simulator::new(Setup {
        parameters: Vec::new(),
        ..example_setup()
    });
    check_answer(&simulator, 1, 2);
    let simulator = Simulator::new(example_setup());
    simulator.put("/ext/nf/main.tmp", b"");
    check_answer(&simulator, 31, 33);
    exchange(&simulator, &mut simulator.transport(), &packet(1));
    for (request, response) in [
        (3, 4),
        (8, 9),
        (12, 13),
        (16, 17),
        (18, 19),
        (20, 21),
        (25, 26),
        (27, 28),
        (29, 30),
        (34, 35),
        (36, 37),
    ] {
        check_answer(&simulator, request, response);
    }
    simulator.eject("ext");
    check_answer(&simulator, 5, 6);

    // E11 has the numbers of a whole firmware; compare the layout alone.
    let answer = exchange(&simulator, &mut simulator.transport(), &packet(10));
    let expected = unhex("07 00 05 00 00 00 00 00 03 00 d8");
    assert_eq!(answer[0][..11], expected);

    let Load { status, stages } = stopped();
    simulator.configure(|setup| {
        setup.load = status;
        setup.stages = stages;
    });
    simulator.restart();
    simulator.advance(Duration::from_secs(1));
    check_answer(&simulator, 14, 15);
    exchange(&simulator, &mut simulator.transport(), &packet(1));
    check_answer(&simulator, 31, 32);
}

#[test]
fn simulator_logs_as_example() {
    let simulator = Simulator::new(example_setup());
    let mut transport = simulator.transport();
    exchange(&simulator, &mut transport, &packet(1));
    simulator.log("main", "load: complete");
    let received = exchange(&simulator, &mut transport, &packet(3));
    assert_eq!(received, [packet(7), packet(4)]);
}

#[test]
fn parameter_digest_as_example() {
    let simulator = Simulator::new(common::setup());
    let mut client = common::client(&simulator);
    let summary = client.open().unwrap().parameter_summary().unwrap();
    assert_eq!(
        summary.digest.to_string(),
        "e5e9f8ebae8be7563acab214e4591eb48e4381c646f8253764198a8274f3585b"
    );
}

const OPEN_FAST: OpenMonitor<'_> = OpenMonitor {
    index: 0,
    decimation: NonZeroU16::new(2).unwrap(),
    schedule: "fast",
};

const START_TWO: StartMonitor = StartMonitor {
    index: 0,
    channels: 2,
};

#[test]
fn monitor_packets() {
    let list = ListMonitor { index: 0 };
    let source = &Source::new("gyro.gyro_x").unwrap();
    let set = SetChannel {
        index: 0,
        channel: 0,
        source,
    };
    let stop = StopMonitor { index: 0 };
    for (number, encoded) in [
        (38, list.encode(19)),
        (40, OPEN_FAST.encode(20)),
        (42, set.encode(21)),
        (44, START_TWO.encode(23)),
        (47, stop.encode(24)),
    ] {
        assert_eq!(encoded, packet(number), "E{number}");
    }
    let monitor = Monitor {
        index: 0,
        name: "mon_fast".to_owned(),
        channels: 16,
        buffer: 8192,
        state: MonitorState::Free,
    };
    assert_eq!(reply(39, &list), Ok(MonitorReply { count: 2, monitor }));
    let period = Duration::from_micros(125);
    assert_eq!(reply(41, &OPEN_FAST), Ok(Some(period)));
    assert_eq!(reply(43, &set), Ok(ValueType::Float));
    assert_eq!(reply(45, &START_TWO), Ok(()));
    assert_eq!(reply(48, &stop), Ok(()));
}

#[test]
fn monitor_frame() {
    let bytes = packet(46);
    let Ok(Packet::Information { class, op, payload }) = Packet::decode(&bytes) else {
        panic!("E46 is no information packet");
    };
    assert_eq!((class, op), (Class::MONITOR, Frame::OP));
    let frame = Frame::decode(payload).unwrap();
    assert_eq!((frame.index, frame.number), (0, 1000));
    let sample = |elapsed, float, bool| Sample {
        elapsed: Duration::from_micros(elapsed),
        values: vec![Value::Float(float), Value::Bool(bool)],
    };
    let expected = vec![sample(250, 1.5, true), sample(251, -0.5, false)];
    let types = [ValueType::Float, ValueType::Bool];
    assert_eq!(frame.samples(types), Ok(expected));
}

#[test]
fn simulator_answers_monitor_requests() {
    let monitor = |name: &str| MonitorSetup {
        name: name.to_owned(),
        channels: 16,
        buffer: 8192,
    };
    let spans = Spans {
        last: Duration::from_micros(125),
        max: Duration::from_micros(125),
    };
    let simulator = Simulator::new(Setup {
        schedules: vec![Schedule {
            name: "fast".to_owned(),
            timing: Timing::Running {
                runs: 2,
                period: spans,
                execution: spans,
            },
        }],
        monitors: vec![monitor("mon_fast"), monitor("mon_slow")],
        signals: vec![Signal {
            source: "gyro.gyro_x".to_owned(),
            output: SignalOutput::Float(|_| 1.5),
        }],
        ..common::setup()
    });
    check_answer(&simulator, 38, 39);
    exchange(&simulator, &mut simulator.transport(), &packet(1));
    check_answer(&simulator, 40, 41);
    check_answer(&simulator, 42, 43);
    let source = &Source::new("@armed").unwrap();
    let second = SetChannel {
        index: 0,
        channel: 1,
        source,
    };
    exchange(&simulator, &mut simulator.transport(), &second.encode(22));
    // The frames of the stream follow the first reply.
    simulator.stall_frames(Duration::from_secs(1));
    check_answer(&simulator, 44, 45);
    check_answer(&simulator, 47, 48);
}
