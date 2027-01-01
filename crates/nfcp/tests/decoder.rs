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

//! The decoders on damaged and random input. The seeds are fixed, so every run
//! has the same input.

mod common;

use std::num::NonZeroU16;
use std::time::Duration;

use common::examples::{Example, numbered};
use common::{content, name, path, unhex};
use nfcp::cap;
use nfcp::error::DecodeError;
use nfcp::file::{self, Directory, Existing, Mode, VolumeName};
use nfcp::frame::{self, Decoder, Dropped, MAX_PACKET, Received};
use nfcp::mgmt::{Information, Reset, SessionId, SessionReply};
use nfcp::monitor::{self, Frame, Source};
use nfcp::operation::{Operation, ReplyError};
use nfcp::packet::Packet;
use nfcp::param::{self, Value, ValueType};
use nfcp::state;

fn decode(bytes: &[u8]) -> Vec<Received> {
    let mut decoder = Decoder::new();
    bytes.iter().filter_map(|&b| decoder.push(b)).collect()
}

/// Decodes `payload` as the reply to every request.
fn decode_as_every_reply(payload: &[u8]) {
    fn run<O: Operation>(operation: O, payload: &[u8]) {
        // The result does not matter, only that there is one.
        let _ = operation.decode_reply(payload);
    }
    let path = &path("/ext/a");
    let name = &name("kp");
    let volume = &VolumeName::new("ext").unwrap();
    let (object, index) = (0, 0);
    run(SessionId(1), payload);
    run(Reset, payload);
    run(cap::GetInfo, payload);
    run(cap::GetResource { object }, payload);
    run(cap::GetPeripheral { object }, payload);
    run(cap::GetPeripheralOption { object, index }, payload);
    run(cap::GetModule { object }, payload);
    run(cap::GetModuleArgument { object, index }, payload);
    run(cap::GetModuleOutput { object, index }, payload);
    run(file::Stat { path }, payload);
    let directory = Directory::Root;
    run(file::List { index, directory }, payload);
    let mode = Mode::Read;
    run(file::Open { mode, path }, payload);
    let (offset, length) = (0, 100);
    run(file::Read { offset, length }, payload);
    run(file::Write { offset, data: b"a" }, payload);
    run(file::Close, payload);
    let (from, to, existing) = (path, path, Existing::Keep);
    run(file::Rename { from, to, existing }, payload);
    run(file::Remove { path }, payload);
    run(file::MakeDirectory { path }, payload);
    let length = 100;
    run(
        file::Checksum {
            offset,
            length,
            path,
        },
        payload,
    );
    run(file::Export { volume }, payload);
    let index = 0;
    let decimation = NonZeroU16::MIN;
    let schedule = "ctrl";
    let source = &Source::new("a.b").unwrap();
    let (channel, channels) = (0, 1);
    run(monitor::ListMonitor { index }, payload);
    run(
        monitor::OpenMonitor {
            index,
            decimation,
            schedule,
        },
        payload,
    );
    run(
        monitor::SetChannel {
            index,
            channel,
            source,
        },
        payload,
    );
    run(monitor::StartMonitor { index, channels }, payload);
    run(monitor::StopMonitor { index }, payload);
    let index = 0;
    run(state::GetIdentity, payload);
    run(state::GetLoad, payload);
    run(state::GetHealth, payload);
    run(state::GetSchedule { index }, payload);
    run(state::GetChipId, payload);
    run(param::GetDigest, payload);
    run(param::List { index }, payload);
    run(param::Get { name }, payload);
    let value = Value::Int(1);
    run(param::Set { name, value }, payload);
    for op in 0..=4 {
        let _ = Information::decode(op, payload);
    }
    if let Ok(frame) = Frame::decode(payload) {
        for channels in 0..4 {
            let types = [ValueType::Float, ValueType::Bool, ValueType::Int];
            let types = types.into_iter().take(channels);
            let samples = frame.samples(types).unwrap_or_default();
            let size = 4 + 4 * channels;
            assert!(samples.is_empty() || samples.len() * size == payload.len() - 5);
        }
    }
}

fn decode_packet(packet: &[u8]) {
    if let Ok(decoded) = Packet::decode(packet) {
        assert_eq!(decoded.encode(), packet);
        let (Packet::Request { payload, .. }
        | Packet::Response { payload, .. }
        | Packet::Information { payload, .. }) = decoded;
        decode_as_every_reply(payload);
    }
}

#[test]
fn random_streams() {
    let mut random = fastrand::Rng::with_seed(1);
    for _ in 0..2000 {
        let length = random.usize(..300);
        let bytes: Vec<u8> = (0..length)
            .map(|_| match random.u8(..8) {
                0 => 0x7e,
                1 => 0x7d,
                _ => random.u8(..),
            })
            .collect();
        for received in decode(&bytes) {
            if let Received::Packet(packet) = received {
                decode_packet(&packet);
            }
        }
    }
}

#[test]
fn random_payloads() {
    let mut random = fastrand::Rng::with_seed(2);
    for _ in 0..20_000 {
        let length = random.usize(..140);
        let mut payload: Vec<u8> = (0..length).map(|_| random.u8(..)).collect();
        // Most replies need the status OK and small numbers to get further.
        for byte in payload.iter_mut().take(random.usize(..8)) {
            *byte = random.u8(..4);
        }
        decode_as_every_reply(&payload);
        decode_packet(&payload);
    }
}

#[test]
fn mutated_frames() {
    let mut random = fastrand::Rng::with_seed(3);
    let examples: Vec<&Example> = numbered().map(|(_, example)| example).collect();
    for _ in 0..5000 {
        let example = random.choice(&examples).unwrap();
        let packet = unhex(example.packet);
        let mut bytes = vec![0x7e];
        bytes.extend(unhex(example.frame));
        let place = random.usize(1..bytes.len() - 1);
        let bit = 1 << random.u8(..8);
        bytes[place] ^= bit;
        // One wrong bit changes the packet, its end or its escapes. A packet
        // that passes the CRC then differs in length.
        for received in decode(&bytes) {
            if let Received::Packet(damaged) = received {
                assert_ne!(damaged, packet, "{bytes:02x?}");
                decode_packet(&damaged);
            }
        }

        // Damage with a matching CRC reaches the decoders of the payloads.
        let mut packet = packet;
        match random.u8(..3) {
            0 => packet.truncate(random.usize(..packet.len())),
            1 => packet.push(random.u8(..)),
            _ => {
                let place = random.usize(..packet.len());
                packet[place] = random.u8(..);
            }
        }
        decode_packet(&packet);
    }
}

#[test]
fn drops_with_reason() {
    let dropped = Received::Dropped;
    let good = frame::encode(&[2, 0, 1]);
    let packet = Received::Packet(vec![2, 0, 1]);
    let cases: [(Vec<u8>, Vec<Received>); 8] = [
        // The bytes before the first boundary, even of a whole frame.
        (good.clone(), vec![dropped(Dropped::Unsynchronized)]),
        (
            [&b"noise\x7d\x7e"[..], &good].concat(),
            vec![dropped(Dropped::Unsynchronized), packet.clone()],
        ),
        (
            [&[0x7e][..], &good[..3], &frame::ABORT, &good].concat(),
            vec![
                dropped(Dropped::Unsynchronized),
                dropped(Dropped::Aborted),
                packet.clone(),
            ],
        ),
        (
            [&[0x7e, 0x7e, 0x7e][..], &good].concat(),
            vec![dropped(Dropped::Unsynchronized), packet.clone()],
        ),
        // A frame without its boundary, then another one.
        (
            [&[0x7e][..], &good[..good.len() - 1], &good, &good].concat(),
            vec![
                dropped(Dropped::Unsynchronized),
                dropped(Dropped::Checksum),
                packet.clone(),
            ],
        ),
        // A break of the line before a frame.
        (
            [&[0x7e, 0x00, 0x00][..], &good, &good].concat(),
            vec![
                dropped(Dropped::Unsynchronized),
                dropped(Dropped::Checksum),
                packet.clone(),
            ],
        ),
        (
            vec![0x7e, 0x01, 0x7e],
            vec![dropped(Dropped::Unsynchronized), dropped(Dropped::Short)],
        ),
        (
            vec![0x7e, 0x01, 0x02, 0x03, 0x7e],
            vec![dropped(Dropped::Unsynchronized), dropped(Dropped::Checksum)],
        ),
    ];
    for (bytes, expected) in cases {
        assert_eq!(decode(&bytes), expected, "{bytes:02x?}");
    }
}

#[test]
fn length_is_bounded() {
    let largest = content(MAX_PACKET);
    let mut decoder = Decoder::new();
    decoder.push(0x7e);
    let mut push = |packet: &[u8]| {
        let frame = frame::encode(packet);
        let received: Vec<Received> = frame.iter().filter_map(|&b| decoder.push(b)).collect();
        received
    };
    assert_eq!(push(&largest), [Received::Packet(largest.clone())]);
    let oversized = [Received::Dropped(Dropped::Oversized)];
    assert_eq!(push(&content(MAX_PACKET + 1)), oversized);
    assert_eq!(push(&content(3 * MAX_PACKET)), oversized);
    assert_eq!(push(&largest), [Received::Packet(largest.clone())]);
}

/// Payload of the first reply E2.
fn session_information() -> Vec<u8> {
    unhex(numbered().nth(1).unwrap().1.packet)[3..].to_vec()
}

#[test]
fn session_information_tolerates_later_fields() {
    let mut payload = session_information();
    let expected = SessionId(1).decode_reply(&payload);
    assert!(matches!(expected, Ok(SessionReply::Opened(_))));
    payload.extend([1, 2, 3]);
    assert_eq!(SessionId(1).decode_reply(&payload), expected);
}

#[test]
fn session_information_of_other_version() {
    // Another version is known by its first byte alone.
    let other = Ok(SessionReply::OtherVersion(2));
    assert_eq!(SessionId(1).decode_reply(&[2]), other);
    let mut payload = session_information();
    payload[0] = 2;
    assert_eq!(SessionId(1).decode_reply(&payload), other);
}

#[test]
fn unknown_numbers_are_kept() {
    let failure = |code| param::GetDigest.decode_reply(&[code]).unwrap_err();
    for code in 1..=255 {
        let ReplyError::Failure(failure) = failure(code) else {
            panic!("Status {code} is no failure");
        };
        let unknown = nfcp::Failure::Unknown(code);
        assert_eq!(failure == unknown, code >= 15, "{code}");
    }
    let refusal = nfcp::mgmt::ResetRefusal::Unknown(3);
    assert_eq!(Reset.decode_reply(&[3]), Ok(Err(refusal)));
    let error = ReplyError::Decode(DecodeError::UnknownValue {
        field: "load state",
        value: 5,
    });
    assert_eq!(
        state::GetLoad.decode_reply(&[0, 5, 0, 0, 0, 0, 0, 0]),
        Err(error)
    );
}

#[test]
fn log_messages_of_every_form() {
    use nfcp::mgmt::LogMessage;
    let decode = |payload: &[u8]| Information::decode(1, payload);
    let ok = |message| Ok(Information::Log(message));
    let task = LogMessage::Task {
        task: "main".to_owned(),
        text: "a\tb".to_owned(),
    };
    assert_eq!(decode(b"\0main\ta\tb"), ok(task));
    let text = LogMessage::Text("main".to_owned());
    assert_eq!(decode(b"\0main"), ok(text));
    let unknown = LogMessage::Unknown {
        context: 7,
        data: b"main".to_vec(),
    };
    assert_eq!(decode(b"\x07main"), ok(unknown));
    assert_eq!(decode(b""), Err(DecodeError::TooShort));
}

#[test]
fn missing_object_has_reference_only() {
    let request = cap::GetResource { object: 0x0102 };
    assert_eq!(request.decode_reply(&[1, 2, 0, 0, 0]), Ok(None));
    let other = Err(ReplyError::Decode(DecodeError::OtherObject));
    assert_eq!(request.decode_reply(&[1, 3, 0, 0, 0]), other);
}

#[test]
fn paths_follow_the_rules() {
    use nfcp::file::{DevicePath, PathError};
    let sized = |length: usize| format!("/ext/{}", "a".repeat(length - 5));
    assert!(DevicePath::new(sized(60)).is_ok());
    let too_long = PathError::TooLong {
        length: 61,
        max: 60,
    };
    assert_eq!(DevicePath::new(sized(61)), Err(too_long));
    for (text, error) in [
        ("", PathError::NotAbsolute),
        ("ext/a", PathError::NotAbsolute),
        ("/", PathError::Root),
        ("/ext/", PathError::Component),
        ("/ext//a", PathError::Component),
        ("/ext/../a", PathError::Component),
        ("/ext/a\\b", PathError::Character),
        ("/ext/a\0b", PathError::Character),
    ] {
        assert_eq!(DevicePath::new(text), Err(error), "{text}");
    }
}

#[test]
fn temporary_paths_differ_and_fit() {
    let temporary = |text: &str| path(text).temporary().map(|path| path.to_string());
    let ok = |text: &str| Ok(text.to_owned());
    assert_eq!(temporary("/ext/nf/main.nfnet"), ok("/ext/nf/main.tmp"));
    assert_eq!(temporary("/ext/nf.d/main"), ok("/ext/nf.d/main.tmp"));
    assert_eq!(temporary("/ext/main.TMP"), ok("/ext/main.new"));
    let long = format!("/ext/{}", "é".repeat(27));
    let cut = temporary(&long).unwrap();
    assert!(cut.len() <= 60 && cut.ends_with("é.tmp"), "{cut}");
    let deep = format!("/ext/{}/a", "b".repeat(53));
    assert!(temporary(&deep).is_err());
}

#[test]
fn suffixes_are_replaced_and_fit() {
    let with_new = |text: &str| path(text).with_suffix(".new").map(|path| path.to_string());
    let ok = |text: &str| Ok(text.to_owned());
    assert_eq!(with_new("/ext/nf/main.nfman"), ok("/ext/nf/main.new"));
    assert_eq!(with_new("/ext/nf.d/main"), ok("/ext/nf.d/main.new"));
    let long = format!("/ext/{}", "a".repeat(55));
    assert_eq!(with_new(&long), Ok(format!("/ext/{}.new", "a".repeat(51))));
}

#[test]
fn monitor_replies() {
    let unknown = |field, value| {
        Err(ReplyError::Decode(DecodeError::UnknownValue {
            field,
            value,
        }))
    };
    let open = monitor::OpenMonitor {
        index: 0,
        decimation: NonZeroU16::MIN,
        schedule: "ctrl",
    };
    let period = |seconds: f32| open.decode_reply(&[&[0][..], &seconds.to_be_bytes()].concat());
    assert_eq!(period(0.0), Ok(None));
    assert_eq!(period(0.5), Ok(Some(Duration::from_millis(500))));
    for seconds in [-1.0, 1e-12, f32::MAX, f32::INFINITY, f32::NAN] {
        let expected = unknown("period with bits", seconds.to_bits());
        assert_eq!(period(seconds), expected.map(|()| None), "{seconds}");
    }
    let list = monitor::ListMonitor { index: 0 };
    let reply = list.decode_reply(&[0, 1, 4, 0, 0, 1, 0, 3]);
    assert_eq!(reply.map(|_| ()), unknown("monitor state", 3));
}

#[test]
fn frames_hold_whole_samples() {
    let samples = |bytes: &[u8], types: &[ValueType]| {
        let payload = [&[1, 0, 0, 0, 9][..], bytes].concat();
        let frame = Frame::decode(&payload).unwrap();
        assert_eq!((frame.index, frame.number), (1, 9));
        frame
            .samples(types.iter().copied())
            .map(|samples| samples.len())
    };
    let types = [ValueType::Bool];
    assert_eq!(Frame::decode(&[1, 0, 0, 0]), Err(DecodeError::TooShort));
    assert_eq!(samples(&[], &types), Err(DecodeError::TooShort));
    assert_eq!(samples(&[0; 7], &types), Err(DecodeError::TooShort));
    assert_eq!(samples(&[0; 8], &types), Ok(1));
    assert_eq!(samples(&[0; 12], &types), Err(DecodeError::TooShort));
    assert_eq!(samples(&[0; 16], &types), Ok(2));
    let error = DecodeError::UnknownValue {
        field: "bool value",
        value: 2,
    };
    assert_eq!(samples(&[0, 0, 0, 0, 0, 0, 0, 2], &types), Err(error));
}

#[test]
fn sources_have_a_shape() {
    let longest = format!("a.{}", "b".repeat(Source::MAX - 2));
    for text in ["gyro.x", "a/b.c.d", "@kp", "@a.b", "é.ü", &longest] {
        assert_eq!(Source::new(text).unwrap().as_str(), text);
    }
    let too_long = format!("{longest}b");
    for text in ["", "@", "gyro", ".x", "gyro.", "a.b\0", "a\n.b", &too_long] {
        assert!(Source::new(text).is_err(), "{text:?}");
    }
}
