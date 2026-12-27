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

//! `nfsim run` of several scenarios, with a stand-in for the firmware.

#![cfg(target_os = "linux")]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{Bench, Ended, nfsim};

const SCENARIO: &str = "duration 0.02
stimulus u { constant 1; }
stimulus v { constant 1; }
stimulus w { constant 1; }
check \"scaled.out\" { range min=0.0 max=2.5; }
";

/// Creates a bench with `s.nfscen` in three directories: one that passes, one
/// that fails, and one with an unknown signal.
fn bench() -> Bench {
    let bench = Bench::new(SCENARIO);
    bench.prepare(|_, _| 1.0, |_| {});
    let text = bench.read("project/scenarios/s.nfscen");
    for (directory, from, to) in [
        ("tight", "max=2.5", "max=0.5"),
        ("wrong", "scaled.out", "missing.out"),
    ] {
        let changed = text.replace(from, to);
        assert_ne!(changed, text);
        fs::create_dir(bench.path(&format!("project/{directory}"))).expect("directory is created");
        bench.write(&format!("project/{directory}/s.nfscen"), &changed);
    }
    bench
}

const PASSES: &str = "scenarios";
const FAILS: &str = "tight";
const ERROR: &str = "wrong";

/// Runs the scenarios of the directories into the directory `out`.
fn run(bench: &Bench, directories: &[&str], out: &str, options: &[&str]) -> Ended {
    let scenarios = directories
        .iter()
        .map(|directory| bench.path(&format!("project/{directory}/s.nfscen")));
    let paths = scenarios.chain([bench.path("firmware"), bench.path(out)]);
    let paths: Vec<_> = paths.map(|path| path.display().to_string()).collect();
    let mut arguments = vec!["run"];
    let (scenarios, others) = paths.split_at(directories.len());
    arguments.extend(scenarios.iter().map(String::as_str));
    arguments.extend(["--firmware", &others[0], "--out", &others[1]]);
    arguments.extend(options);
    nfsim(&arguments)
}

/// Returns the files below a directory by their path in it.
fn files(directory: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(directory).expect("directory is readable") {
        let path = entry.expect("entry is readable").path();
        let name = path.file_name().expect("entry has a name");
        let name = name.to_str().expect("name is UTF-8").to_owned();
        if path.is_dir() {
            let inner = files(&path).into_iter();
            found.extend(inner.map(|(path, bytes)| (format!("{name}/{path}"), bytes)));
        } else {
            found.insert(name, fs::read(&path).expect("file is readable"));
        }
    }
    found
}

/// Checks that no process of the stand-in of the bench runs.
fn check_no_process(bench: &Bench) {
    let program = bench.path("firmware");
    for entry in fs::read_dir("/proc").expect("processes are listed") {
        let path = entry.expect("entry is readable").path();
        // Not every entry is a process, and one can end meanwhile.
        let running = fs::read_link(path.join("exe"));
        assert!(running.map_or(true, |running| running != program));
    }
}

#[test]
fn each_scenario_has_a_directory_and_a_result() {
    let bench = bench();
    let directories = [FAILS, ERROR, PASSES];
    let (code, out, err) = run(&bench, &directories, "out", &[]);
    assert_eq!(code, Some(2));
    assert_eq!(
        err,
        "2-s:\ns.nfscen:8:7: error: [reference error]: Unknown signal missing.out\n"
    );
    let files = files(&bench.path("out"));
    let text = |name: &str| String::from_utf8(files[name].clone()).expect("file is UTF-8");
    assert_eq!(
        files.keys().collect::<Vec<_>>(),
        [
            "1-s/fast.nfrec",
            "1-s/report.json",
            "1-s/report.txt",
            "3-s/fast.nfrec",
            "3-s/report.json",
            "3-s/report.txt",
            "summary.json",
            "summary.txt",
        ]
    );
    let summary =
        "summary: 1 passed, 1 failed, 1 error\n  1-s: failed\n  2-s: error\n  3-s: passed\n";
    assert_eq!(text("summary.txt"), summary);
    assert_eq!(
        text("summary.json"),
        r#"{
  "version": 1,
  "result": "error",
  "scenarios": [
    {
      "name": "1-s",
      "scenario": "s.nfscen",
      "result": "failed"
    },
    {
      "name": "2-s",
      "scenario": "s.nfscen",
      "result": "error"
    },
    {
      "name": "3-s",
      "scenario": "s.nfscen",
      "result": "passed"
    }
  ]
}
"#
    );
    let reports = ["1-s", "3-s"].map(|name| text(&format!("{name}/report.txt")));
    assert_eq!(
        out,
        format!("1-s:\n{}\n3-s:\n{}\n{summary}", reports[0], reports[1])
    );
    // The files of a scenario are those of a run by itself.
    let (code, report, _) = run(&bench, &[FAILS], "single", &[]);
    assert_eq!((code, report), (Some(1), reports[0].clone()));
    for (name, bytes) in self::files(&bench.path("single")) {
        assert!(files[&format!("1-s/{name}")] == bytes, "{name}");
    }
    let scratch = bench.path("").display().to_string();
    let scratch = scratch.trim_end_matches('/').as_bytes();
    for (name, bytes) in &files {
        let mut parts = bytes.windows(scratch.len());
        assert!(!parts.any(|part| part == scratch), "{name}");
    }
}

#[test]
fn the_exit_code_is_that_of_the_worst_result() {
    let bench = bench();
    for (directories, expected) in [
        ([PASSES, PASSES], 0),
        ([FAILS, PASSES], 1),
        ([ERROR, FAILS], 2),
    ] {
        let out = directories.concat();
        let (code, ..) = run(&bench, &directories, &out, &[]);
        assert_eq!(code, Some(expected), "{directories:?}");
    }
    // The summary is there without a result too.
    let (code, ..) = run(&bench, &[ERROR, ERROR], "none", &[]);
    assert_eq!(code, Some(2));
    assert_eq!(bench.names("none"), ["summary.json", "summary.txt"]);
}

#[test]
fn the_number_at_once_does_not_change_the_output() {
    let bench = bench();
    let directories = [
        PASSES, ERROR, FAILS, PASSES, FAILS, PASSES, ERROR, PASSES, PASSES, FAILS,
    ];
    let expected = run(&bench, &directories, "one", &["--jobs", "1"]);
    let files_of_one = files(&bench.path("one"));
    assert!(files_of_one.contains_key("01-s/report.txt"));
    assert!(files_of_one.contains_key("10-s/report.txt"));
    for (out, options) in [("four", &["--jobs", "4"][..]), ("default", &[])] {
        let found = run(&bench, &directories, out, options);
        assert_eq!(found, expected, "{out}");
        assert!(files(&bench.path(out)) == files_of_one, "{out}");
    }
}

#[test]
fn as_many_scenarios_run_at_once_as_the_option_tells() {
    let bench = bench();
    fs::create_dir(bench.path("together")).expect("directory is created");
    let (code, _, err) = run(&bench, &[PASSES; 2], "two", &["--jobs", "2"]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    fs::remove_dir_all(bench.path("together")).expect("directory is removed");
    fs::create_dir(bench.path("alone")).expect("directory is created");
    let (code, _, err) = run(&bench, &[PASSES; 4], "one", &["--jobs", "1"]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
}

#[test]
fn a_run_that_hangs_ends_alone_and_keeps_its_place() {
    let bench = bench();
    let path = "project/scenarios/s.nfscen";
    let long = bench.read(path).replace("duration 0.02", "duration 0.03");
    fs::create_dir(bench.path("project/long")).expect("directory is created");
    bench.write("project/long/s.nfscen", &long);
    bench.write("records/hang", "30000");
    let options = ["--jobs", "2", "--time-limit", "5"];
    let (code, out, err) = run(&bench, &["long", PASSES, FAILS], "out", &options);
    assert_eq!(code, Some(2));
    assert_eq!(err, "1-s:\n[run error]: Firmware not finished within 5 s\n");
    assert!(out.starts_with("2-s:\n"), "{out}");
    assert!(
        out.ends_with("\n  1-s: error\n  2-s: passed\n  3-s: failed\n"),
        "{out}"
    );
    assert!(!bench.path("out/1-s").exists());
    check_no_process(&bench);
}

#[test]
fn a_directory_with_files_stays_as_it_is() {
    let bench = bench();
    fs::create_dir(bench.path("out")).expect("directory is created");
    bench.write("out/mine", "mine");
    let (code, out, err) = run(&bench, &[PASSES, PASSES], "out", &[]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    let expected = "[output error]: Expected empty directory, found files in ";
    assert!(err.starts_with(expected), "{err}");
    assert_eq!(bench.names("out"), ["mine"]);
    assert_eq!(bench.names("received"), [""; 0]);
}
