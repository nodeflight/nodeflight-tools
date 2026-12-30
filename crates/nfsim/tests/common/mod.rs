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

//! Scenarios in a directory of their own, and programs that run them. The tests of `nfgui`
//! compile the module as well.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use nf_core::compile::bench::build;
use nf_core::compile::scenario::resolve;
use nf_core::model::LoadedScenario;
use nf_record::{BuildId, Channel, Channels, Digest, Header, Name, Reader, Sample, Value, Writer};
use nf_sim::{Clock, Configuration, SimulatedTime};
use tempfile::TempDir;

/// Names the native firmware.
pub const FIRMWARE: &str = "NF_SIM_FIRMWARE";
/// Makes a missing variable an error, whatever its value.
const REQUIRED: &str = "NF_SIM_REQUIRE_PROGRAMS";

/// Exit code, stdout and stderr of a program.
pub type Ended = (Option<i32>, String, String);

/// Directory with the project `sim` of the fixtures, and a stand-in for the
/// firmware.
pub struct Bench {
    scratch: TempDir,
}

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

/// Returns the path in an environment variable. Without it, the test `test` is to
/// be skipped.
pub fn named(variable: &str, test: &str) -> Option<PathBuf> {
    let path = env::var_os(variable).map(PathBuf::from);
    if path.is_none() {
        assert!(env::var_os(REQUIRED).is_none(), "missing {variable}");
        let _ = writeln!(io::stderr(), "skipped {test}: missing {variable}");
    }
    path
}

/// Copies the examples `bench` and `loop-sim`, with the library and a catalog of
/// the native firmware in their places.
pub fn examples(catalog: &Path) -> TempDir {
    let scratch = TempDir::new().expect("scratch directory");
    let root = scratch.path();
    let examples = fixtures().join("examples");
    for (from, to) in [
        (examples.join("bench"), "examples/bench"),
        (examples.join("loop-sim"), "examples/loop-sim"),
        (examples.join("nf-wave"), "examples/loop-sim/lib/nf-wave"),
        (catalog.to_owned(), "examples/loop-sim/catalog"),
        (catalog.to_owned(), "sim/catalog"),
    ] {
        copy_directory(&from, &root.join(to));
    }
    scratch
}

/// Returns the values of a channel of a record.
pub fn values(record: &Path, channel: &str) -> Vec<f32> {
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

/// Compiles the stand-in once per run of the tests, and returns its path.
fn stand_in() -> &'static Path {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    PROGRAM.get_or_init(|| {
        let program = Path::new(env!("CARGO_TARGET_TMPDIR")).join("nfsim-stand-in");
        let source = "../nf-sim/tests/programs/stand_in.rs";
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(source);
        let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let status = Command::new(compiler)
            .args(["--edition", "2024", "-D", "warnings", "-o"])
            .arg(&program)
            .arg(source)
            .status();
        assert!(status.expect("compiler starts").success());
        program
    })
}

pub fn copy_directory(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("directory is created");
    for entry in fs::read_dir(from).expect("directory is readable") {
        let path = entry.expect("entry is readable").path();
        let target = to.join(path.file_name().expect("entry has a name"));
        if path.is_dir() {
            copy_directory(&path, &target);
        } else {
            fs::copy(&path, &target).expect("file is copied");
        }
    }
}

impl Bench {
    /// Creates the directory with `s.nfscen` below `scenarios`. The nodes follow
    /// those for the project and the catalog.
    pub fn new(nodes: &str) -> Self {
        let bench = Self {
            // On the file system of the stand-in.
            scratch: TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("scratch directory"),
        };
        copy_directory(&fixtures().join("sim"), &bench.path("project"));
        fs::create_dir(bench.path("project/scenarios")).expect("directory is created");
        fs::create_dir(bench.path("received")).expect("directory is created");
        bench.write(
            "project/scenarios/s.nfscen",
            &format!(
                "nodeflight-scenario version=1\nproject \"../sim.nfproj\"\ncatalog \"../catalog\"\n{nodes}"
            ),
        );
        // A copy would be open for writing while another test starts a process,
        // which then keeps it open, and an open file does not start.
        fs::hard_link(stand_in(), bench.path("firmware")).expect("program is linked");
        bench
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.scratch.path().join(name)
    }

    pub fn write(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).expect("file is written");
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).expect("file is readable")
    }

    /// Returns the names in a directory, sorted.
    pub fn names(&self, directory: &str) -> Vec<String> {
        let entries = fs::read_dir(self.path(directory)).expect("directory is readable");
        let names = entries.map(|entry| entry.expect("entry is readable").file_name());
        let mut names: Vec<_> = names
            .map(|name| name.into_string().expect("name is UTF-8"))
            .collect();
        names.sort();
        names
    }

    /// Prepares the records of the stand-in: `value` gives the value of a channel
    /// at a time in microseconds, and `change` edits each header.
    pub fn prepare(&self, value: impl Fn(&str, u64) -> f32, change: impl Fn(&mut Header)) {
        self.prepare_values(|name, time| Value::Float(value(name, time)), change);
    }

    /// Prepares records as [`Self::prepare`], with values of any type. A channel
    /// has the type of its value at time 0.
    pub fn prepare_values(&self, value: impl Fn(&str, u64) -> Value, change: impl Fn(&mut Header)) {
        let path = self.path("project/scenarios/s.nfscen");
        let loaded = LoadedScenario::open(&path).expect("scenario loads");
        let resolved = resolve(&loaded).expect("scenario is valid");
        let bench = build(&loaded, &resolved).expect("scenario has a bench");
        let configuration = Configuration::compile(bench.project.clone()).expect("bench compiles");
        let identity = configuration.identity;
        let duration = loaded.scenario().content().duration.value.exact();
        let duration = SimulatedTime::from_seconds(duration).expect("duration is valid");
        let bytes = |hexadecimal: String| -> Vec<u8> {
            let digits = hexadecimal.as_bytes().chunks(2);
            let bytes = digits.map(|pair| {
                let pair = std::str::from_utf8(pair).expect("digits are ASCII");
                u8::from_str_radix(pair, 16).expect("digits are hexadecimal")
            });
            bytes.collect()
        };
        let digest = |text: String| {
            let bytes = bytes(text).try_into().expect("digest has 32 bytes");
            Digest::new(bytes)
        };
        fs::create_dir_all(self.path("records")).expect("directory is created");
        for schedule in &bench.schedules {
            let outputs = bench.outputs.iter();
            let outputs = outputs.filter(|output| output.schedule == schedule.name);
            let channels: Vec<_> = outputs
                .map(|output| Channel {
                    name: Name::new(output.channel.as_str()).expect("channel has a name"),
                    value_type: value(&output.channel, 0).value_type(),
                })
                .collect();
            if channels.is_empty() {
                continue;
            }
            let names: Vec<_> = channels
                .iter()
                .map(|c| c.name.as_str().to_owned())
                .collect();
            let mut header = Header {
                build_id: BuildId::new(&bytes(identity.build_id.to_string())),
                config_digest: digest(identity.config_digest.to_string()),
                parameter_digest: digest(identity.parameter_digest.to_string()),
                ..Header::new(Channels::new(channels).expect("channels are valid"))
            };
            change(&mut header);
            let path = self.path(&format!("records/{}.nfrec", schedule.name));
            let file = File::create(path).expect("record is created");
            let mut writer = Writer::new(file, &header).expect("record is written");
            let clock = Clock::of_schedule(&schedule.clock).expect("clock is valid");
            let mut last = None;
            for (number, time) in (0..).zip(clock.run_times(duration)) {
                let step = time - last.unwrap_or(time);
                let values = names.iter().map(|name| value(name, time));
                let sample = Sample {
                    number,
                    time_us: step.try_into().expect("step is short"),
                    values: values.collect(),
                };
                writer.write(&sample).expect("sample is written");
                last = Some(time);
            }
            writer.finish().expect("record is written");
        }
    }

    /// Runs the scenario with the stand-in into the directory `out`.
    pub fn run(&self, out: &str) -> Ended {
        self.run_with(&self.path("firmware"), out, &[])
    }

    pub fn run_with(&self, firmware: &Path, out: &str, options: &[&str]) -> Ended {
        let scenario = self.path("project/scenarios/s.nfscen");
        let (scenario, out) = (scenario.display().to_string(), self.path(out));
        let (firmware, out) = (firmware.display().to_string(), out.display().to_string());
        let arguments = ["run", &scenario, "--firmware", &firmware, "--out", &out];
        nfsim(&[&arguments, options].concat())
    }
}

pub fn nfsim(arguments: &[&str]) -> Ended {
    // The tests of another package have no path of the program.
    let program = option_env!("CARGO_BIN_EXE_nfsim");
    let output = Command::new(program.expect("program is of this package"))
        .args(arguments)
        .output()
        .expect("program starts");
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).expect("output is UTF-8");
    (
        output.status.code(),
        text(output.stdout),
        text(output.stderr),
    )
}
