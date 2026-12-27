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

//! `nfutil record`.

mod common;

use std::fs;
use std::path::Path;

use common::{run, scratch, text};

/// Table of the example record.
const TABLE: &str = "number,time_us,gyro.x,armed,n\n0,0,1.5,1,-7\n3,751,-0.5,0,8\n";

const OPTIONS: [&str; 10] = [
    "--type",
    "armed=bool",
    "--type",
    "n=int",
    "--schedule",
    "fast",
    "--period",
    "0.000125",
    "--decimation",
    "2",
];

/// Description of the example record.
const INFO: &str = "schedule:   fast
period:     0.000125 s
decimation: 2
build:      -
config:     0000000000000000000000000000000000000000000000000000000000000000
parameters: 0000000000000000000000000000000000000000000000000000000000000000
channel 0:  gyro.x float
channel 1:  armed bool
channel 2:  n int
samples:    2 over 751 us, 2 missing in 1 gaps
";

fn silent() -> (Option<i32>, String, String) {
    (Some(0), String::new(), String::new())
}

/// Runs `nfutil record`.
fn record(arguments: &[&str], input: &str) -> (Option<i32>, String, String) {
    run(&[&["record"], arguments].concat(), input)
}

/// Writes a table and converts it with `options`.
fn from_csv(root: &Path, table: &str, options: &[&str]) -> (Option<i32>, String, String) {
    let path = root.join("a.csv");
    fs::write(&path, table).expect("table is written");
    let target = root.join("a.nfrec");
    let files = [text(&path), text(&target)];
    record(&[&["from-csv"], options, &files].concat(), "")
}

#[test]
fn a_table_gives_a_record_and_the_record_the_table() {
    let root = scratch("record-convert");
    assert_eq!(from_csv(&root, TABLE, &OPTIONS), silent());
    let file = root.join("a.nfrec");
    let bytes = fs::read(&file).expect("record is written");
    // The header has 107 bytes, the schedule and three channels.
    assert_eq!(bytes.len(), 129 + 2 * 20);
    assert_eq!(
        record(&["info", text(&file)], ""),
        (Some(0), INFO.to_owned(), String::new())
    );
    assert_eq!(
        record(&["to-csv", text(&file)], ""),
        (Some(0), TABLE.to_owned(), String::new())
    );
    let table = root.join("b.csv");
    assert_eq!(record(&["to-csv", text(&file), text(&table)], ""), silent());
    assert_eq!(fs::read_to_string(&table).expect("table is written"), TABLE);

    // The table on stdin, onto a record that exists, gives the same bytes.
    let arguments = [&["from-csv"], &OPTIONS[..], &["-", text(&file)]].concat();
    fs::write(&file, &bytes[..140]).expect("record is written");
    assert_eq!(record(&arguments, TABLE), silent());
    assert_eq!(fs::read(&file).expect("record is written"), bytes);
    assert_eq!(fs::read_dir(&root).expect("directory").count(), 3);
}

#[test]
fn a_table_without_options_has_floats() {
    let root = scratch("record-plain");
    let table = "time,setpoint\n0,0\n0.1,1\n1.5,-1\n";
    assert_eq!(from_csv(&root, table, &[]), silent());
    let (code, out, _) = record(&["info", text(&root.join("a.nfrec"))], "");
    assert_eq!(code, Some(0));
    assert!(out.starts_with("schedule:   -\nperiod:     0 s\ndecimation: 1\n"));
    let end = "channel 0:  setpoint float\nsamples:    3 over 1500000 us, 0 missing in 0 gaps\n";
    assert!(out.ends_with(end), "{out}");
}

#[test]
fn malformed_files_are_errors_and_leave_nothing() {
    let root = scratch("record-malformed");
    let (code, out, err) = from_csv(&root, "time,a\n0,1\n1,x\n", &[]);
    let table = root.join("a.csv");
    let expected = format!(
        "{}:3:3: error: [format error]: Invalid float x\n",
        text(&table)
    );
    assert_eq!((code, out, err), (Some(1), String::new(), expected));
    assert_eq!(fs::read_dir(&root).expect("directory").count(), 1);

    // The second sample has the number of the first one.
    assert_eq!(from_csv(&root, TABLE, &OPTIONS), silent());
    let file = root.join("a.nfrec");
    let mut bytes = fs::read(&file).expect("record is written");
    bytes[152] = 0;
    fs::write(&file, &bytes).expect("record is written");
    let expected = format!(
        "[format error]: Invalid sample number 0 after 0 in {}, byte 149\n",
        text(&file)
    );
    let error = (Some(1), String::new(), expected.clone());
    assert_eq!(record(&["info", text(&file)], ""), error);
    let old = fs::read(&table).expect("table is readable");
    let convert = ["to-csv", text(&file), text(&table)];
    assert_eq!(record(&convert, ""), error);
    assert_eq!(fs::read(&table).expect("table is readable"), old);
    // Stdout has the samples before the error.
    let (code, out, err) = record(&["to-csv", text(&file)], "");
    assert_eq!((code, err), (Some(1), expected));
    assert_eq!(out, TABLE[..TABLE.len() - "3,751,-0.5,0,8\n".len()]);
    assert_eq!(fs::read_dir(&root).expect("directory").count(), 2);

    assert_eq!(
        record(&["info", "-"], "text"),
        (
            Some(1),
            String::new(),
            "[format error]: Invalid magic in -, byte 0\n".to_owned()
        )
    );
}

#[test]
fn files_that_cannot_be_read_are_errors() {
    let root = scratch("record-unreadable");
    let missing = root.join("none");
    // A directory opens as a file does.
    for path in [text(&missing), text(&root)] {
        let expected = format!("{path}:1:1: error: [io error]: Cannot read {path}\n");
        let target = root.join("b");
        for arguments in [
            &["info", path][..],
            &["to-csv", path, text(&target)],
            &["from-csv", path, text(&target)],
        ] {
            let error = (Some(1), String::new(), expected.clone());
            assert_eq!(record(arguments, ""), error);
        }
    }
    assert_eq!(fs::read_dir(&root).expect("directory").count(), 0);
}

#[test]
fn other_files_are_not_replaced() {
    let root = scratch("record-other");
    assert_eq!(from_csv(&root, TABLE, &OPTIONS), silent());
    let (table, file) = (root.join("a.csv"), root.join("a.nfrec"));
    let (table, file) = (text(&table), text(&file));
    let bytes = fs::read(file).expect("record is written");
    let error = |expected: &str, path: &str| {
        let line = format!("[output error]: Expected {expected} or no file at {path}\n");
        (Some(2), String::new(), line)
    };
    assert_eq!(
        record(&["from-csv", table, table], ""),
        error("record", table)
    );
    assert_eq!(record(&["to-csv", file, file], ""), error("table", file));
    assert_eq!(fs::read_to_string(table).expect("table"), TABLE);
    assert_eq!(fs::read(file).expect("record"), bytes);

    // An empty file, and a place that is no file.
    let empty = root.join("empty");
    fs::write(&empty, "").expect("file is written");
    assert_eq!(record(&["from-csv", table, text(&empty)], ""), silent());
    assert_eq!(record(&["to-csv", file, text(&root)], "").0, Some(2));
    if Path::new("/dev/null").exists() {
        assert_eq!(record(&["to-csv", file, "/dev/null"], ""), silent());
    }
}

#[test]
fn wrong_options_are_usage_errors() {
    let root = scratch("record-usage");
    for (options, expected) in [
        (
            ["--type", "n"],
            "Invalid value `n` of `--type <CHANNEL=TYPE>`, expected <channel>=<type>",
        ),
        (
            ["--type", "n=double"],
            "Invalid value `n=double` of `--type <CHANNEL=TYPE>`, expected type float, bool or int",
        ),
        (["--type", "m=int"], "Unknown channel m of `--type`"),
        (
            ["--schedule", ""],
            "Invalid value `` of `--schedule <NAME>`, expected 1 to 64 bytes",
        ),
        (
            ["--period", "0"],
            "Invalid value `0` of `--period <SECONDS>`, expected finite number above 0",
        ),
        (
            ["--decimation", "0"],
            "Invalid value `0` of `--decimation <RUNS>`, expected integer from 1 to 4294967295",
        ),
    ] {
        let (code, out, err) = from_csv(&root, TABLE, &options);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        let line = err.lines().next().unwrap_or_default();
        assert_eq!(line, format!("[usage error]: {expected}"));
    }
    assert!(!root.join("a.nfrec").exists());
}
