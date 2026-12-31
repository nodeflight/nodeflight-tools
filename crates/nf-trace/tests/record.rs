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

//! Records of a trace.

mod common;

use std::io::{self, Read};
use std::num::NonZeroU32;
use std::time::Duration;

use common::{ALL, after, columns, device, float, floats, header, limit, ms, numbers, push};
use nf_record::{Problem, ReadError, Reader, Type, Value, WriteError, Writer};
use nf_trace::{Cause, Ending, File, Gap, History, Live, Reason, Sample};

fn write(history: &History, start: Duration, end: Duration) -> Vec<u8> {
    let run = history.runs().next().expect("history has a run");
    let mut bytes = Vec::new();
    run.write(start..=end, &mut bytes)
        .expect("record is written");
    bytes
}

fn records(bytes: &[u8]) -> Vec<nf_record::Sample> {
    let reader = Reader::new(bytes).expect("header is valid");
    reader
        .map(|sample| sample.expect("sample is valid"))
        .collect()
}

fn read(bytes: impl Read, most: usize) -> File {
    File::read("a.nfrec", bytes, limit(most)).expect("header is valid")
}

/// Returns a record of samples with the numbers, 1 ms apart.
fn record(numbers: &[u32]) -> Vec<u8> {
    let header = header(&[("a", Type::Float)]);
    let mut writer = Writer::new(Vec::new(), &header).expect("header is written");
    for (index, number) in numbers.iter().enumerate() {
        let sample = nf_record::Sample {
            number: *number,
            time_us: if index == 0 { 0 } else { 1000 },
            values: vec![Value::Float(1.0)],
        };
        writer.write(&sample).expect("sample is written");
    }
    writer.finish().expect("record is flushed")
}

#[test]
fn a_range_is_written_and_read_back() {
    let mut live = Live::new(limit(5000));
    let types = [("a", Type::Float), ("b", Type::Bool), ("c", Type::Int)];
    live.begin(header(&types), ms(100));
    // A third of a microsecond more than 333 µs: the rounding must not add up.
    let time = |index: u32| Duration::from_nanos(u64::from(index) * 1_000_000 / 3);
    for index in 0..4000 {
        let sample = Sample {
            time: time(index),
            values: vec![
                Value::Float(f32::from(u16::try_from(index).expect("small"))),
                Value::Bool(index % 2 == 0),
                Value::Int(-index.cast_signed()),
            ],
            gap: device(if index == 2000 { 7 } else { 0 }),
        };
        push(&mut live, &[sample]);
    }
    let (start, end) = (ms(100) + time(1000), ms(100) + time(3000));
    let bytes = write(live.history(), start, end);
    let samples = records(&bytes);
    assert_eq!(samples.len(), 2001);
    assert_eq!((samples[0].number, samples[0].time_us), (1000, 0));
    let sum: u32 = samples.iter().map(|sample| sample.time_us).sum();
    assert_eq!(sum, 666_667);

    let file = read(&bytes[..], 5000);
    assert_eq!(file.name(), "a.nfrec");
    assert!(matches!(file.ending(), Ending::Complete));
    let run = live.history().runs().next().expect("trace has a run");
    let read = file.history().runs().next().expect("file has a run");
    assert_eq!(read.header(), run.header());
    let expected: Vec<_> = run.samples(start..=end).collect();
    let found: Vec<_> = read.samples(ALL).collect();
    assert_eq!(found.len(), expected.len());
    for (found, expected) in found.iter().zip(&expected) {
        assert_eq!(found.number(), expected.number());
        assert!(found.values().eq(expected.values()));
        let time = expected.time() - start;
        assert!(found.time().abs_diff(time) <= Duration::from_nanos(501));
    }
    // A second time gives the same bytes.
    assert_eq!(write(file.history(), ms(0), ms(1000)), bytes);
    let gaps: Vec<_> = file.history().gaps(ALL).collect();
    let missing = NonZeroU32::new(7).expect("number is not 0");
    let cause = Cause::Unknown;
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].reason, Reason::Gap(Gap { missing, cause }));
}

#[test]
fn a_range_without_samples_gives_a_record_without_samples() {
    let live = floats(10, &[float(ms(0), 0.0), float(ms(10), 0.0)]);
    let bytes = write(live.history(), ms(3), ms(5));
    assert!(records(&bytes).is_empty());
    let file = read(&bytes[..], 10);
    assert!(file.history().is_empty());
    assert!(matches!(file.ending(), Ending::Complete));
}

#[test]
fn a_time_too_long_for_a_record_is_shortened() {
    let end = Duration::from_secs(5000);
    let live = floats(10, &[float(ms(0), 0.0), float(end, 0.0)]);
    let samples = records(&write(live.history(), ms(0), end));
    assert_eq!(samples[1].time_us, u32::MAX);
}

#[test]
fn a_gap_too_large_for_a_record_is_an_error() {
    let samples = [
        float(ms(0), 0.0),
        after(device(u32::MAX / 2), float(ms(1), 0.0)),
    ];
    let live = floats(10, &samples);
    let run = live.history().runs().next().expect("history has a run");
    let error = run.write(ALL, io::sink()).expect_err("step is too large");
    assert!(matches!(error, WriteError::Sequence(_)));
}

#[test]
fn a_record_starts_at_any_number() {
    let file = read(&record(&[u32::MAX, 0, 3])[..], 10);
    assert_eq!(numbers(file.history()), [u32::MAX, 0, 3]);
    let gaps: Vec<_> = file.history().gaps(ALL).collect();
    assert_eq!(gaps.len(), 1);
    assert_eq!(gaps[0].range, ms(1)..=ms(2));
}

#[test]
fn reading_stops_at_the_limit() {
    let numbers_of = |count| (0..count).collect::<Vec<u32>>();
    let bytes = record(&numbers_of(3000));
    let file = read(&bytes[..], 2500);
    assert!(matches!(file.ending(), Ending::Limit));
    assert_eq!(numbers(file.history()), numbers_of(2500));
    let file = read(&bytes[..], 3000);
    assert!(matches!(file.ending(), Ending::Complete));
    assert_eq!(file.history().len(), 3000);
}

#[test]
fn a_file_that_ends_within_a_sample_keeps_those_before_it() {
    let bytes = record(&[4, 5, 6]);
    let file = read(&bytes[..bytes.len() - 5], 10);
    assert_eq!(numbers(file.history()), [4, 5]);
    assert!(matches!(file.ending(), Ending::Cut));
}

#[test]
fn damage_keeps_the_samples_before_it() {
    // The number of the last sample is not above the one before it.
    let mut bytes = record(&[4, 5, 6]);
    let last = bytes.len() - 12;
    bytes[last + 3] = 5;
    let file = read(&bytes[..], 10);
    assert_eq!(numbers(file.history()), [4, 5]);
    let Ending::Damaged(ReadError::Format { offset, problem }) = file.ending() else {
        panic!("the file is damaged");
    };
    assert_eq!(*offset, u64::try_from(last).expect("file is small"));
    assert!(matches!(problem, Problem::Sequence(_)));
    assert_eq!(file.history().outline("a", ALL, columns(10)).len(), 1);

    let error = File::read("a", &b"text"[..], limit(10)).expect_err("header is invalid");
    assert!(matches!(error, ReadError::Format { offset: 0, .. }));
}

#[test]
fn a_file_begins_at_its_place() {
    let bytes = record(&[4, 5, 6]);
    let file = read(&bytes[..], 5000).begin_at(ms(3));
    let run = file.history().runs().next().expect("file has a run");
    let times: Vec<_> = run.samples(ALL).map(|sample| sample.time()).collect();
    assert_eq!(times, [3, 4, 5].map(ms));
    // A record counts from its first sample again.
    assert_eq!(write(file.history(), ms(0), ms(10)), bytes);
}
