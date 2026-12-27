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

//! Records as tables.

mod common;

use common::{Random, assert_same, channels, example, read, write};
use nf_record::csv::{TableError, TableReader, TableWriter};
use nf_record::{Channels, Header, Sample, Type, Value};

fn table(channels: &Channels, samples: &[Sample]) -> String {
    let mut writer = TableWriter::new(Vec::new(), channels).expect("columns are written");
    for sample in samples {
        writer.write(sample).expect("sample is written");
    }
    let bytes = writer.finish().expect("table is flushed");
    String::from_utf8(bytes).expect("table is UTF-8")
}

/// Reads a table with the channels `b` of type bool and `i` of type int.
fn parse(text: &[u8]) -> Result<(Channels, Vec<Sample>), TableError> {
    let reader = TableReader::new(text, |name| match name {
        "b" => Type::Bool,
        "i" => Type::Int,
        _ => Type::Float,
    })?;
    let channels = reader.channels().clone();
    let samples = reader.collect::<Result<_, _>>()?;
    Ok((channels, samples))
}

#[test]
fn a_table_has_a_line_per_sample() {
    let (header, samples) = example();
    let text = table(&header.channels, &samples);
    assert_eq!(
        text,
        "number,time_us,gyro.x,armed,n\n0,0,1.5,1,-7\n3,751,-0.5,0,8\n"
    );
    let quoted = channels(&[("a,b", Type::Int), ("c\"d", Type::Int), ("e f", Type::Int)]);
    assert_eq!(
        table(&quoted, &[]),
        "number,time_us,\"a,b\",\"c\"\"d\",e f\n"
    );
}

#[test]
fn a_table_may_have_times_in_seconds() {
    // The example of the specification.
    let text = b"time,setpoint\n0,0\n0.1,1\n1.5,-1\n";
    let (found, samples) = parse(text).expect("table is valid");
    assert_eq!(found, channels(&[("setpoint", Type::Float)]));
    let sample = |number, time_us, value| Sample {
        number,
        time_us,
        values: vec![Value::Float(value)],
    };
    let expected = [
        sample(0, 0, 0.0),
        sample(1, 100_000, 1.0),
        sample(2, 1_400_000, -1.0),
    ];
    assert_eq!(samples, expected);
}

#[test]
fn a_table_gives_types_and_numbers() {
    let text = "number,time_us,f,b,i\r\n\r\n 4294967295 ,0,1e1,0,-7\r\n2,+9,nan, 1 ,\"8\"\r\n";
    let (found, samples) = parse(text.as_bytes()).expect("table is valid");
    let types = [("f", Type::Float), ("b", Type::Bool), ("i", Type::Int)];
    assert_eq!(found, channels(&types));
    let expected = [
        Sample {
            number: u32::MAX,
            time_us: 0,
            values: vec![Value::Float(10.0), Value::Bool(false), Value::Int(-7)],
        },
        Sample {
            number: 2,
            time_us: 9,
            values: vec![Value::Float(f32::NAN), Value::Bool(true), Value::Int(8)],
        },
    ];
    assert_same(&samples, &expected);
    // Without samples, and with a channel that is named as the first column.
    let (found, samples) = parse(b"time,number").expect("table is valid");
    assert_eq!((&*found[0].name.to_string(), samples.len()), ("number", 0));
}

#[test]
fn malformed_tables_are_errors_at_a_position() {
    let columns = "Invalid columns, expected number (optional), time_us or time, and channels, line 1, column 1";
    let many: String = (0..256).map(|index| format!(",c{index}")).collect();
    for (text, expected) in [
        ("", columns),
        ("\ntime,a\n", columns),
        ("a,b\n", columns),
        ("time\n", columns),
        ("number,time\n", columns),
        (
            "time,number,time\n0,0\n",
            "Expected 3 fields, found 2, line 2, column 1",
        ),
        ("number,number,time\n", columns),
        (
            "time,a\0\n",
            "Invalid channel name a\\u{0}, expected 1 to 64 bytes without 0x00, line 1, column 6",
        ),
        ("time,a,\n", "Missing channel name, line 1, column 8"),
        ("time,a,b,a\n", "Duplicate channel a, line 1, column 1"),
        (
            &format!("time{many}"),
            "Invalid channel count 256, range 1 to 255, line 1, column 1",
        ),
        (
            "time,a\n0\n",
            "Expected 2 fields, found 1, line 2, column 1",
        ),
        (
            "time,a\n0,1\n\n1,2,3\n",
            "Expected 2 fields, found 3, line 4, column 1",
        ),
        (
            "time,a\n1e-6,1\n",
            "Invalid time of first sample, expected 0, line 2, column 1",
        ),
        (
            "time,a\nx\u{7},1\n",
            "Invalid time x\\u{7}, line 2, column 1",
        ),
        ("time_us,a\n0.5,1\n", "Invalid time 0.5, line 2, column 1"),
        ("time_us,a\n-1,1\n", "Invalid time -1, line 2, column 1"),
        (
            "number,time_us,a\n0,0,1\n1,5,1\n2,4,1\n",
            "Invalid time, before that of previous sample, line 4, column 3",
        ),
        (
            "time_us,a\n0,1\n4294967296,1\n",
            "Invalid time, 4294967296 us after previous sample, expected at most 4294967295, line 3, column 1",
        ),
        (
            "number,time,a\nx,0,1\n",
            "Invalid sample number x, line 2, column 1",
        ),
        (
            "number,time,a\n4294967296,0,1\n",
            "Invalid sample number 4294967296, line 2, column 1",
        ),
        (
            "number,time,a\n5,0,1\n5,1,1\n",
            "Invalid sample number 5 after 5, line 3, column 1",
        ),
        ("time,a\n0,x\n", "Invalid float x, line 2, column 3"),
        ("time,a\n0,1e39\n", "Invalid float 1e39, line 2, column 3"),
        ("time,b\n0,2\n", "Invalid bool 2, line 2, column 3"),
        ("time,i\n0,1.0\n", "Invalid int 1.0, line 2, column 3"),
        (
            "time,i\n0,2147483648\n",
            "Invalid int 2147483648, line 2, column 3",
        ),
    ] {
        let error = parse(text.as_bytes()).expect_err(expected);
        assert_eq!(error.to_string(), format!("[format error]: {expected}"));
    }
    let error = parse(b"time,a\n0,\xff\n").expect_err("text is not UTF-8");
    assert_eq!(
        error.to_string(),
        "[format error]: Invalid text, expected UTF-8, line 2, column 3"
    );
}

#[test]
fn random_records_come_back_from_tables() {
    let mut random = Random(0x0f1e_2d3c_4b5a_6978);
    for _ in 0..500 {
        let (header, mut samples) = random.record();
        for sample in &mut samples {
            for value in &mut sample.values {
                // A table keeps no payload of a NaN.
                if matches!(value, Value::Float(number) if number.is_nan()) {
                    *value = Value::Float(f32::NAN);
                }
            }
        }
        let text = table(&header.channels, &samples);
        let types = |name: &str| {
            let mut channels = header.channels.iter();
            let channel = channels.find(|channel| channel.name.as_str() == name);
            channel.expect("channel exists").value_type
        };
        let reader = TableReader::new(text.as_bytes(), types).expect("columns are valid");
        assert_eq!(reader.channels(), &header.channels);
        let found: Result<Vec<_>, _> = reader.collect();
        let found = found.expect("table is valid");
        assert_same(&found, &samples);
        // A record takes every sample of a table.
        let bytes = write(&Header::new(header.channels.clone()), &found);
        assert_same(&read(&bytes).expect("record is valid").1, &samples);
    }
}
