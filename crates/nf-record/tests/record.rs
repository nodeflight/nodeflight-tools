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

//! Records as bytes.

mod common;

use std::io::{self, Read, Write};

use common::{Random, assert_same, channels, example, name, read, write};
use nf_record::{
    BuildId, Channel, Channels, ChannelsError, Digest, Header, Name, Period, ReadError, Reader,
    Sample, SequenceError, Type, Value, WriteError, Writer, missing,
};

/// Example of the specification.
const EXAMPLE: &str = "
89 4e 46 52 45 43 0d 0a 00 01 00 81 14 10 11 12
13 14 15 16 17 18 19 1a 1b 1c 1d 1e 1f 20 21 22
23 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0
c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0 c0
c0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0
d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0 d0
d0 39 03 12 6f 00 00 00 02 03 04 66 61 73 74 01
06 67 79 72 6f 2e 78 02 05 61 72 6d 65 64 03 01
6e 00 00 00 00 00 00 00 00 3f c0 00 00 00 00 00
01 ff ff ff f9 00 00 00 03 00 00 02 ef bf 00 00
00 00 00 00 00 00 00 00 08";

const HEADER_BYTES: usize = 129;
const SAMPLE_BYTES: usize = 20;

fn example_bytes() -> Vec<u8> {
    let bytes = EXAMPLE.split_whitespace();
    let bytes = bytes.map(|byte| u8::from_str_radix(byte, 16).expect("byte is hexadecimal"));
    bytes.collect()
}

#[test]
fn the_example_of_the_specification_is_read_and_written() {
    let (header, samples) = example();
    assert_eq!(write(&header, &samples), example_bytes());
    assert_eq!(
        read(&example_bytes()).expect("example is valid"),
        (header, samples)
    );
}

#[test]
fn what_is_missing_is_no_value() {
    let header = Header::new(channels(&[("a", Type::Float)]));
    let bytes = write(&header, &[]);
    assert_eq!(bytes.len(), 107 + 3);
    // Build ID, digests and period are 0, the decimation is 1, one channel, and
    // no schedule.
    assert!(bytes[12..101].iter().all(|byte| *byte == 0));
    assert_eq!(bytes[101..], [0, 0, 0, 1, 1, 0, 1, 1, b'a']);
    assert_eq!(read(&bytes).expect("record is valid"), (header, Vec::new()));
    // Such values cannot be written by mistake.
    assert_eq!(Digest::new([0; 32]), None);
    assert_eq!(BuildId::new(&[]), None);
    assert_eq!(BuildId::new(&[1; 21]), None);
    for seconds in [0.0, -0.0, -1.0, f32::INFINITY, f32::NAN] {
        assert_eq!(Period::from_seconds(seconds), None);
    }
    for text in ["", "a\0b", &"é".repeat(33)] {
        assert_eq!(Name::new(text), None);
    }
}

#[test]
fn channels_have_limits() {
    let list = |count: usize| {
        let channel = |index| Channel {
            name: name(&format!("{index:064}")),
            value_type: Type::Int,
        };
        Channels::new((0..count).map(channel).collect())
    };
    assert_eq!(list(0), Err(ChannelsError::Count(0)));
    assert_eq!(list(256), Err(ChannelsError::Count(256)));
    let twice = vec![list(1).expect("channels are valid")[0].clone(); 2];
    assert_eq!(
        Channels::new(twice),
        Err(ChannelsError::Duplicate(name(&"0".repeat(64))))
    );
    // The largest header.
    let mut header = Header::new(list(255).expect("channels are valid"));
    header.schedule = Some(name(&"s".repeat(64)));
    let bytes = write(&header, &[]);
    assert_eq!(bytes.len(), 107 + 64 + 255 * 66);
    assert_eq!(read(&bytes).expect("record is valid").0, header);
}

#[test]
fn malformed_records_are_errors_at_a_position() {
    let nan = f32::NAN.to_be_bytes();
    let infinity = f32::INFINITY.to_be_bytes();
    // Offset of the change, new bytes, and the error.
    let cases: &[(usize, &[u8], &str)] = &[
        (0, b"\x88", "Invalid magic, byte 0"),
        (6, b"\n\n", "Invalid magic, byte 0"),
        (8, &[0, 2], "Unknown version 2, expected 1, byte 8"),
        (
            10,
            &[0, 0],
            "Invalid header size 0, end within header, byte 10",
        ),
        (
            10,
            &[0, 106],
            "Invalid header size 106, end within header, byte 10",
        ),
        // Within the schedule, the entry of a channel and its name.
        (
            10,
            &[0, 110],
            "Invalid header size 110, end within header, byte 10",
        ),
        (
            10,
            &[0, 112],
            "Invalid header size 112, end within header, byte 10",
        ),
        (
            10,
            &[0, 128],
            "Invalid header size 128, end within header, byte 10",
        ),
        (
            12,
            &[21],
            "Invalid build ID length 21, range 0 to 20, byte 12",
        ),
        (
            97,
            &nan,
            "Invalid period NaN, expected finite number from 0, byte 97",
        ),
        (
            97,
            &infinity,
            "Invalid period inf, expected finite number from 0, byte 97",
        ),
        (
            97,
            &[0xbf, 0x80, 0, 0],
            "Invalid period -1, expected finite number from 0, byte 97",
        ),
        (
            101,
            &[0; 4],
            "Invalid decimation 0, expected at least 1, byte 101",
        ),
        (
            105,
            &[0],
            "Invalid channel count 0, range 1 to 255, byte 105",
        ),
        (
            106,
            &[65],
            "Invalid schedule name length 65, range 0 to 64, byte 106",
        ),
        (108, &[0], "Invalid name, 0x00 inside, byte 107"),
        (108, &[0xff], "Invalid name, expected UTF-8, byte 107"),
        (111, &[0], "Unknown channel type 0, byte 111"),
        (119, &[4], "Unknown channel type 4, byte 119"),
        (
            112,
            &[0],
            "Invalid channel name length 0, range 1 to 64, byte 112",
        ),
        (
            112,
            &[65],
            "Invalid channel name length 65, range 1 to 64, byte 112",
        ),
        (114, &[0], "Invalid name, 0x00 inside, byte 113"),
        (114, &[0xff], "Invalid name, expected UTF-8, byte 113"),
        (
            133,
            &[0, 0, 0, 1],
            "Invalid time 1 of first sample, expected 0, byte 133",
        ),
        (
            141,
            &[0, 0, 0, 2],
            "Invalid bool 2, expected 0 or 1, byte 141",
        ),
        (
            149,
            &[0, 0, 0, 0],
            "Invalid sample number 0 after 0, byte 149",
        ),
        (
            149,
            &[0x80, 0, 0, 0],
            "Invalid sample number 2147483648 after 0, byte 149",
        ),
        (
            149,
            &[0xff; 4],
            "Invalid sample number 4294967295 after 0, byte 149",
        ),
        (
            161,
            &[1, 0, 0, 0],
            "Invalid bool 16777216, expected 0 or 1, byte 161",
        ),
    ];
    for (offset, new, expected) in cases {
        let mut bytes = example_bytes();
        bytes[*offset..*offset + new.len()].copy_from_slice(new);
        let error = read(&bytes).expect_err(expected);
        assert_eq!(error.to_string(), format!("[format error]: {expected}"));
    }

    // Two channels of one name.
    let header = Header::new(channels(&[("ab", Type::Float), ("ac", Type::Int)]));
    let mut bytes = write(&header, &[]);
    bytes[114] = b'b';
    let error = read(&bytes).expect_err("names are equal");
    assert_eq!(
        error.to_string(),
        "[format error]: Duplicate channel ab, byte 113"
    );
}

#[test]
fn samples_before_an_error_are_read() {
    let mut bytes = example_bytes();
    bytes[HEADER_BYTES + SAMPLE_BYTES + 3] = 0;
    let mut reader = Reader::new(&bytes[..]).expect("header is valid");
    assert!(matches!(reader.next(), Some(Ok(sample)) if sample.number == 0));
    assert!(matches!(
        reader.next(),
        Some(Err(ReadError::Format { offset: 149, .. }))
    ));
    assert!(reader.next().is_none());
}

#[test]
fn a_record_is_readable_from_the_end_of_its_header() {
    let bytes = example_bytes();
    let (_, samples) = example();
    for length in 0..=bytes.len() {
        let result = read(&bytes[..length]);
        if length < HEADER_BYTES {
            let error = result.expect_err("header is cut");
            let expected = format!("[format error]: Truncated header, byte {length}");
            assert_eq!(error.to_string(), expected);
        } else {
            let complete = (length - HEADER_BYTES) / SAMPLE_BYTES;
            let (_, found) = result.expect("header is complete");
            assert_eq!(found, samples[..complete], "{length} bytes");
        }
    }
}

#[test]
fn fields_after_the_channels_are_skipped() {
    let mut bytes = example_bytes();
    bytes.splice(HEADER_BYTES..HEADER_BYTES, [0xaa; 300]);
    let size = u16::try_from(HEADER_BYTES + 300).expect("header is small");
    bytes[10..12].copy_from_slice(&size.to_be_bytes());
    assert_eq!(read(&bytes).expect("record is valid"), example());
    let error = read(&bytes[..HEADER_BYTES + 299]).expect_err("header is cut");
    assert_eq!(
        error.to_string(),
        "[format error]: Truncated header, byte 428"
    );
}

fn sample(number: u32, time_us: u32) -> Sample {
    Sample {
        number,
        time_us,
        values: vec![Value::Int(1)],
    }
}

#[test]
fn numbers_wrap() {
    assert_eq!(missing(4, 5), Some(0));
    assert_eq!(missing(4, 7), Some(2));
    assert_eq!(missing(u32::MAX, 0), Some(0));
    assert_eq!(missing(u32::MAX - 1, 2), Some(3));
    assert_eq!(missing(5, 5), None);
    assert_eq!(missing(5, 4), None);
    assert_eq!(missing(7, 7 + 0x7fff_ffff), Some(0x7fff_fffe));
    assert_eq!(missing(7, 7 + 0x8000_0000), None);
    assert_eq!(missing(0, u32::MAX), None);

    let header = Header::new(channels(&[("a", Type::Int)]));
    let samples = [
        sample(u32::MAX - 1, 0),
        sample(u32::MAX, 5),
        sample(0, 5),
        sample(2, 10),
    ];
    let bytes = write(&header, &samples);
    assert_eq!(read(&bytes).expect("record is valid").1, samples);
}

#[test]
fn a_writer_refuses_what_is_no_record() {
    let header = Header::new(channels(&[("a", Type::Int)]));
    let mut writer = Writer::new(Vec::new(), &header).expect("header is written");
    let first = writer.write(&sample(9, 1)).expect_err("time is not 0");
    assert!(matches!(
        first,
        WriteError::Sequence(SequenceError::FirstTime(1))
    ));
    writer.write(&sample(9, 0)).expect("sample is valid");
    for number in [9, 8, 9 + 0x8000_0000] {
        let error = writer
            .write(&sample(number, 1))
            .expect_err("number is wrong");
        assert_eq!(
            error.to_string(),
            format!("[sample error]: Invalid sample number {number} after 9")
        );
    }
    for values in [
        vec![],
        vec![Value::Float(1.0)],
        vec![Value::Int(1), Value::Int(2)],
    ] {
        let sample = Sample {
            number: 10,
            time_us: 1,
            values,
        };
        assert!(matches!(writer.write(&sample), Err(WriteError::Values)));
    }
    // What is refused leaves no bytes.
    writer.write(&sample(10, 1)).expect("sample is valid");
    let bytes = writer.finish().expect("record is flushed");
    assert_eq!(bytes, write(&header, &[sample(9, 0), sample(10, 1)]));
}

/// Output that takes a number of bytes and fails once.
struct Full {
    bytes: Vec<u8>,
    room: usize,
}

impl Write for Full {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.room == 0 {
            self.room = usize::MAX;
            return Err(io::Error::other("full"));
        }
        let count = bytes.len().min(self.room);
        self.room -= count;
        self.bytes.extend(&bytes[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_record_ends_at_a_failed_write() {
    let (header, samples) = example();
    let output = Full {
        bytes: Vec::new(),
        room: HEADER_BYTES + 5,
    };
    let mut writer = Writer::new(output, &header).expect("header is written");
    let error = writer.write(&samples[0]).expect_err("output is full");
    assert_eq!(error.to_string(), "[io error]: Cannot write record: full");
    // A sample after a part of one would shift all that follows.
    assert!(matches!(
        writer.write(&samples[0]),
        Err(WriteError::Stopped)
    ));
    let output = writer.finish().expect("record is flushed");
    let (_, found) = read(&output.bytes).expect("record is valid");
    assert_eq!(found, []);
}

/// Input that gives one byte at a time and is interrupted before each.
struct Slow<'a> {
    bytes: &'a [u8],
    is_interrupted: bool,
}

impl Read for Slow<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.is_interrupted = !self.is_interrupted;
        if self.is_interrupted {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let count = buffer.len().min(1);
        self.bytes.read(&mut buffer[..count])
    }
}

#[test]
fn the_parts_of_the_input_do_not_matter() {
    let bytes = example_bytes();
    let input = Slow {
        bytes: &bytes,
        is_interrupted: false,
    };
    let reader = Reader::new(input).expect("header is valid");
    let samples: Result<Vec<_>, _> = reader.collect();
    assert_eq!(samples.expect("samples are valid"), example().1);
}

/// Input that ends with an error.
struct Broken<'a>(&'a [u8]);

impl Read for Broken<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buffer)? {
            0 => Err(io::Error::other("broken")),
            count => Ok(count),
        }
    }
}

#[test]
fn an_error_of_the_input_is_no_end_of_the_record() {
    let bytes = example_bytes();
    for length in [0, 50, HEADER_BYTES, HEADER_BYTES + 30] {
        let result = Reader::new(Broken(&bytes[..length]));
        let error = match result {
            Err(error) => error,
            Ok(reader) => reader
                .collect::<Result<Vec<_>, _>>()
                .expect_err("input is broken"),
        };
        assert_eq!(error.to_string(), "[io error]: Cannot read record: broken");
    }
}

#[test]
fn random_records_come_back() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..500 {
        let (header, samples) = random.record();
        let bytes = write(&header, &samples);
        let (found_header, found) = read(&bytes).expect("record is valid");
        assert_eq!(found_header, header);
        assert_same(&found, &samples);
    }
}

#[test]
fn changed_records_give_an_error_or_a_record() {
    let mut random = Random(0x1234_5678_9abc_def1);
    let mut valid = 0;
    for _ in 0..5000 {
        let (header, samples) = random.record();
        let mut bytes = write(&header, &samples);
        let length = u32::try_from(bytes.len()).expect("record is small");
        for _ in 0..=random.below(3) {
            let at = random.below(length) as usize;
            bytes[at] = random.bits().to_be_bytes()[0];
        }
        if let Ok((header, samples)) = read(&bytes) {
            // What is read can be written.
            let (again, found) = read(&write(&header, &samples)).expect("record is valid");
            assert_eq!(again, header);
            assert_same(&found, &samples);
            valid += 1;
        }
    }
    assert!((500..4500).contains(&valid), "{valid} valid records");
}

#[test]
fn a_cut_sample_is_left_out() {
    let bytes = example_bytes();
    let count = example().1.len();
    let ends = |bytes: &[u8]| {
        let mut reader = Reader::new(bytes).expect("header is valid");
        let samples = reader.by_ref().map(|own| own.expect("sample is valid"));
        (samples.count(), reader.is_cut())
    };
    assert_eq!(ends(&bytes), (count, false));
    assert_eq!(ends(&bytes[..bytes.len() - 1]), (count - 1, true));
}
