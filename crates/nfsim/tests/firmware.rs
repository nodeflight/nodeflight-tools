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

//! `nfsim run` with the native firmware. The environment variable
//! `NF_SIM_FIRMWARE` names the program; the tests are skipped without it.

#![cfg(target_os = "linux")]

mod common;

use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use common::{Bench, copy_directory, fixtures, nfsim};
use nf_record::{Reader, Value};
use tempfile::TempDir;

/// Names the native firmware.
const FIRMWARE: &str = "NF_SIM_FIRMWARE";
/// Makes a missing program an error, whatever its value.
const REQUIRED: &str = "NF_SIM_REQUIRE_PROGRAMS";

/// Returns the program that `FIRMWARE` names. Without the variable, the test
/// `test` is to be skipped.
fn firmware(test: &str) -> Option<PathBuf> {
    let program = env::var_os(FIRMWARE).map(PathBuf::from);
    match &program {
        Some(program) => assert!(program.is_file(), "{FIRMWARE} names no file: {program:?}"),
        None => {
            assert!(env::var_os(REQUIRED).is_none(), "missing {FIRMWARE}");
            let _ = writeln!(io::stderr(), "skipped {test}: missing {FIRMWARE}");
        }
    }
    program
}

/// Gives a catalog the build ID in the note of the program, which can be of
/// another build than the catalog of the fixtures.
fn adapt_catalog(catalog: &Path, program: &Path) {
    let bytes = fs::read(program).expect("program is readable");
    // Sizes of name and content, type, name.
    let note = b"\x04\0\0\0\x14\0\0\0\x03\0\0\0GNU\0";
    let start = bytes.windows(note.len()).position(|part| part == note);
    let start = start.expect("program has a build ID") + note.len();
    let digits = bytes[start..start + 20].iter();
    let digits: String = digits.map(|byte| format!("{byte:02x}")).collect();
    let index = catalog.join("catalog.nfcat");
    let text = fs::read_to_string(&index).expect("index is readable");
    let (before, rest) = text
        .split_once("build-id=\"")
        .expect("index has a build ID");
    let (_, after) = rest.split_once('"').expect("build ID has an end");
    fs::write(&index, format!("{before}build-id=\"{digits}\"{after}")).expect("index is written");
}

/// Returns the values of a channel of a record.
fn values(record: &Path, channel: &str) -> Vec<f32> {
    let reader = Reader::new(File::open(record).expect("record is there")).expect("header");
    let mut channels = reader.header().channels.iter();
    let index = channels.position(|found| found.name.as_str() == channel);
    let index = index.expect("record has the channel");
    let values = reader.map(
        |sample| match sample.expect("sample is valid").values[index] {
            Value::Float(value) => value,
            value => panic!("{value:?} is no float"),
        },
    );
    values.collect()
}

#[test]
fn inputs_reach_the_outputs_of_every_schedule() {
    let Some(program) = firmware("inputs_reach_the_outputs_of_every_schedule") else {
        return;
    };
    let bench = Bench::new(
        r#"duration 0.02
param gain 2.5
stimulus u { ramp at=0.002 until=0.012 to=1.0; }
stimulus v { step at=0.004 from=-1.0 to=0.3; }
stimulus w { step at=0.007 from=-1.0 to=0.3; }
record "scaled.out" u v
check w {
    range min=0.3 after=0.007
    range max=-1.0 until=0.0069
}
"#,
    );
    adapt_catalog(&bench.path("project/catalog"), &program);
    let ended = bench.run_with(&program, "out", &[]);
    assert_eq!((ended.0, ended.2.as_str()), (Some(0), ""), "{}", ended.1);
    // The run of `slow` at 7 ms has the step, the one before does not.
    let slow = values(&bench.path("out/slow.nfrec"), "w_2");
    assert_eq!(slow, [-1.0, 0.3, 0.3, 0.3, 0.3]);
    let fast = bench.path("out/fast.nfrec");
    let (u, scaled) = (values(&fast, "u_2"), values(&fast, "scaled.out"));
    assert_eq!((u[1], u[7], u[12]), (0.0, 0.5, 1.0));
    let expected: Vec<_> = u.iter().map(|value| value * 2.5).collect();
    assert_eq!(scaled, expected);
    assert_eq!(bench.run_with(&program, "again", &[]), ended);
    for name in bench.names("out") {
        let read = |directory| fs::read(bench.path(directory).join(&name)).expect("file");
        assert!(read("out") == read("again"), "{name}");
    }
}

#[test]
fn another_build_is_an_error() {
    let Some(program) = firmware("another_build_is_an_error") else {
        return;
    };
    let bench = Bench::new(
        "duration 0.01\nstimulus u { constant 0; }\nstimulus v { constant 0; }\nstimulus w { constant 0; }\n",
    );
    adapt_catalog(&bench.path("project/catalog"), &program);
    let index = bench.path("project/catalog/catalog.nfcat");
    let text = fs::read_to_string(&index).expect("index is readable");
    let (before, after) = text
        .split_once("build-id=\"")
        .expect("index has a build ID");
    let text = format!("{before}build-id=\"{}{}", "0".repeat(8), &after[8..]);
    fs::write(&index, text).expect("index is written");
    let (code, out, err) = bench.run_with(&program, "out", &[]);
    assert_eq!((code, out.as_str()), (Some(2), ""));
    assert!(
        err.starts_with("[identity error]: Expected build ID 00000000"),
        "{err}"
    );
    assert!(!bench.path("out").exists());
}

/// Copies the examples, with library and catalogs in their places.
fn examples(program: &Path) -> TempDir {
    let scratch = TempDir::new().expect("scratch directory");
    let root = scratch.path();
    for name in ["bench", "loop-sim"] {
        copy_directory(
            &fixtures().join("examples").join(name),
            &root.join("examples").join(name),
        );
    }
    let project = root.join("examples/loop-sim");
    copy_directory(
        &fixtures().join("examples/nf-wave"),
        &project.join("lib/nf-wave"),
    );
    for catalog in [project.join("catalog"), root.join("sim/catalog")] {
        copy_directory(&fixtures().join("sim/catalog"), &catalog);
        adapt_catalog(&catalog, program);
    }
    scratch
}

/// Runs a scenario of the examples into a new directory, and returns the report.
fn run(program: &Path, scenario: &Path, out: &Path) -> String {
    let paths = [scenario, program, out].map(|path| path.display().to_string());
    let [scenario, program, out] = &paths;
    let (code, text, err) = nfsim(&["run", scenario, "--firmware", program, "--out", out]);
    assert_eq!(code, Some(0), "{text}{err}");
    text
}

#[test]
fn the_scenarios_of_the_examples_pass() {
    let Some(program) = firmware("the_scenarios_of_the_examples_pass") else {
        return;
    };
    let scratch = examples(&program);
    let root = scratch.path();
    let scenario = root.join("examples/loop-sim/scenarios/loop.nfscen");
    run(&program, &scenario, &root.join("loop"));
    // The zero of the controller cancels the pole of the plant, so the loop is of
    // first order with 20/s. The step is at sample 100, the integrators advance
    // by 1 ms.
    let output = values(&root.join("loop/loop.nfrec"), "y");
    assert_eq!(output[99], 0.0);
    for index in [150, 200, 400] {
        let expected = 1.0 - (-20.0 * (index - 100) as f64 / 1000.0).exp();
        let found = f64::from(output[index]);
        assert!(
            (found - expected).abs() < 0.02,
            "{index}: {found} {expected}"
        );
    }

    // Signals of instances have their values, and change no other.
    let text = fs::read_to_string(&scenario).expect("scenario is readable");
    let more = text.replace(
        "record \"ctrl.u\"",
        "record \"ctrl.u\" \"plant/int.out\" \"ctrl/i.out\"",
    );
    assert_ne!(text, more);
    fs::write(&scenario, more).expect("scenario is written");
    run(&program, &scenario, &root.join("more"));
    let record = root.join("more/loop.nfrec");
    assert_eq!(values(&record, "y"), output);
    assert_eq!(values(&record, "plant/int.out"), output);
    // The integrator of the controller holds the command at the end: 1.
    let last = values(&record, "ctrl/i.out")
        .pop()
        .expect("record has samples");
    assert!((last - 1.0).abs() < 0.01, "{last}");

    let scenario = root.join("examples/bench/scenarios/lowpass.nfscen");
    let report = run(&program, &scenario, &root.join("lowpass"));
    assert!(report.starts_with("lowpass.nfscen: passed\n"), "{report}");
    // A step at 100 ms into a low-pass of 20/s.
    let output = values(&root.join("lowpass/fast.nfrec"), "lp.out");
    let expected = 1.0 - (-20.0_f64 * 0.1).exp();
    assert!(
        (f64::from(output[200]) - expected).abs() < 0.03,
        "{}",
        output[200]
    );
}
