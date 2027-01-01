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

//! Runs of the native firmware. The environment variable `NF_SIM_FIRMWARE`
//! names the program; the tests are skipped without it.

#![cfg(unix)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{clock, firmware, fixture, float, level, microseconds, name, samples, stimulus, time};
use nf_core::model::BuildId;
use nf_record::Reader;
use nf_sim::{
    Batch, Clock, Configuration, End, FloatSignal, Identity, Image, Playback, Report,
    SimulatedTime, Stimulus, Stop, Window,
};
use tempfile::TempDir;

fn run(
    program: &Path,
    image: &Image,
    inputs: &[Stimulus],
    duration: SimulatedTime,
    output: &Path,
) -> Report {
    let batch = Batch {
        program,
        #[cfg(target_os = "linux")]
        launcher: None,
        image,
        duration,
        inputs,
        output,
        limit: Duration::from_secs(30),
        stop: &Stop::default(),
    };
    let running = batch.start().expect("firmware starts");
    running.wait().expect("run ends")
}

/// Returns the build ID in the note that the linker writes.
fn build_id(program: &Path) -> BuildId {
    let bytes = fs::read(program).expect("program is readable");
    // Sizes of name and content, type, name.
    let note = b"\x04\0\0\0\x14\0\0\0\x03\0\0\0GNU\0";
    let start = bytes.windows(note.len()).position(|part| part == note);
    let start = start.expect("program has a build ID") + note.len();
    let digits: Vec<_> = bytes[start..start + 20]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    BuildId::new(&digits.concat()).expect("build ID has 20 bytes")
}

/// Compiles the fixture, for a program that can be of another build than its
/// catalog.
fn configuration(program: &Path) -> Configuration {
    let configuration = Configuration::compile(fixture()).expect("fixture compiles");
    Configuration {
        identity: Identity {
            build_id: build_id(program),
            ..configuration.identity
        },
        ..configuration
    }
}

fn slow() -> Clock {
    clock(1000).decimated(4).expect("factor is valid")
}

fn step(at: f64) -> FloatSignal {
    FloatSignal::Step {
        at: time(at),
        from: level(-1.0),
        to: level(0.3),
    }
}

/// Returns stimuli for the inputs of the fixture.
fn inputs() -> [Stimulus; 3] {
    let ramp = FloatSignal::Ramp {
        window: Window::new(time(0.002), time(0.017)).expect("window is valid"),
        from: level(0.0),
        to: level(1.0),
    };
    [
        stimulus("u", clock(1000), ramp),
        stimulus("v", clock(3000), step(0.004)),
        stimulus("w", slow(), step(0.007)),
    ]
}

/// Records of a run by schedule.
fn records(end: &End) -> BTreeMap<String, PathBuf> {
    let End::Finished { records } = end else {
        panic!("{end}");
    };
    let name = |path: &PathBuf| path.file_stem().map(|name| name.display().to_string());
    records
        .iter()
        .map(|path| (name(path).expect("file has a name"), path.clone()))
        .collect()
}

#[test]
fn records_have_the_expected_runs_and_values() {
    let Some(program) = firmware("records_have_the_expected_runs_and_values") else {
        return;
    };
    let scratch = TempDir::new().expect("scratch directory");
    let configuration = configuration(&program);
    let inputs = inputs();
    let duration = microseconds(20_001);
    let runs = [0, 1].map(|index| {
        let output = scratch.path().join(format!("result {index}"));
        let report = run(&program, &configuration.image, &inputs, duration, &output);
        records(&report.end)
    });
    let names: Vec<_> = runs[0].keys().map(String::as_str).collect();
    assert_eq!(names, ["fast", "odd", "slow"]);
    for name in names {
        let [first, second] = [0, 1].map(|run: usize| fs::read(&runs[run][name]).expect("record"));
        assert!(first == second, "{name}");
    }
    let paths: Vec<_> = runs[0].values().collect();
    configuration
        .identity
        .check(&paths)
        .expect("records are of the configuration");

    let expected = [
        (
            "fast",
            clock(1000),
            1000,
            21,
            BTreeSet::from(["scaled", "u"]),
        ),
        ("odd", clock(3000), 3000, 61, BTreeSet::from(["v"])),
        ("slow", slow(), 250, 5, BTreeSet::from(["w"])),
    ];
    for ((schedule, clock, rate, count, channels), input) in expected.into_iter().zip(&inputs) {
        let record = fs::read(&runs[0][schedule]).expect("record is readable");
        let reader = Reader::new(&record[..]).expect("header is valid");
        let header = reader.header();
        assert_eq!(header.decimation, NonZeroU32::MIN);
        let period = header.period.map(|period| period.seconds());
        assert_eq!(period, Some(1.0 / rate as f32));
        let names: Vec<_> = header.channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names.iter().copied().collect::<BTreeSet<_>>(), channels);
        // The gain is 2.5 for one output and 1 for the others.
        let gains = names
            .iter()
            .map(|name| if *name == "scaled" { 2.5 } else { 1.0 });
        let gains: Vec<f32> = gains.collect();
        let numbers = reader.map(|sample| sample.expect("sample is valid").number);
        assert!(numbers.eq(0..count), "{schedule}");

        let samples = samples(&record);
        let given = input.samples(duration);
        let given: BTreeMap<u64, f32> = given.map(|(time, value)| (time, float(value))).collect();
        let times: Vec<_> = clock.run_times(duration).collect();
        assert_eq!(samples.len(), times.len(), "{schedule}");
        for ((time, values), due) in samples.iter().zip(&times) {
            assert_eq!(*time, due - times[0], "{schedule}");
            let expected: Vec<_> = gains.iter().map(|gain| gain * given[due]).collect();
            assert_eq!(*values, expected, "{schedule} at {due} us");
        }
    }
    // The steps, without the code that made the inputs.
    let first = |schedule: &str| {
        let samples = samples(&fs::read(&runs[0][schedule]).expect("record is readable"));
        samples.iter().position(|(_, values)| values[0] == 0.3)
    };
    assert_eq!((first("odd"), first("slow")), (Some(12), Some(1)));
}

#[test]
fn a_record_of_a_run_is_an_input() {
    let Some(program) = firmware("a_record_of_a_run_is_an_input") else {
        return;
    };
    let scratch = TempDir::new().expect("scratch directory");
    let configuration = configuration(&program);
    let duration = microseconds(20_000);
    let play = |inputs: &[Stimulus], output: &str| {
        let output = scratch.path().join(output);
        let report = run(&program, &configuration.image, inputs, duration, &output);
        fs::read(&records(&report.end)["odd"]).expect("record is readable")
    };
    let [u, v, w] = inputs();
    let first = play(&[u.clone(), v, w.clone()], "first");
    let reader = Reader::new(&first[..]).expect("header is valid");
    let playback = Playback::<f32>::read(reader, &name("v"), time(0.0)).expect("channel is there");
    let v = stimulus("v", clock(3000), FloatSignal::Playback(playback));
    assert!(play(&[u, v, w], "second") == first);
}

#[test]
fn errors_of_the_firmware_have_its_message() {
    let Some(program) = firmware("errors_of_the_firmware_have_its_message") else {
        return;
    };
    let scratch = TempDir::new().expect("scratch directory");
    let output = scratch.path().join("result");
    let image = configuration(&program).image;
    let duration = microseconds(1000);
    let [u, _, w] = inputs();
    let report = run(&program, &image, &[u.clone(), w], duration, &output);
    let expected = "[config error]: Missing channel v in NODEFLIGHT_SIM_IN";
    assert_eq!(report.end.to_string(), expected);
    assert!(!output.exists());

    let other = Image::new([("other.nfnet", &b""[..])]).expect("image is valid");
    let report = run(&program, &other, &[u], duration, &output);
    let expected = "[load error]: Stop at /int/boot.nfnet:0: Cannot open, error 1";
    assert_eq!(report.end.to_string(), expected);
}

#[test]
fn a_long_simulation_ends_at_the_limit() {
    let Some(program) = firmware("a_long_simulation_ends_at_the_limit") else {
        return;
    };
    let boot = "begin sim 0.1\nsch s 1\nmod - sch_sim s 1000\nend sim\n";
    let image = Image::new([("boot.nfnet", boot.as_bytes())]).expect("image is valid");
    let scratch = TempDir::new().expect("scratch directory");
    let limit = Duration::from_millis(300);
    let batch = Batch {
        program: &program,
        #[cfg(target_os = "linux")]
        launcher: None,
        image: &image,
        duration: microseconds(u64::MAX),
        inputs: &[],
        output: &scratch.path().join("result"),
        limit,
        stop: &Stop::default(),
    };
    let running = batch.start().expect("firmware starts");
    let report = running.wait().expect("run ends");
    assert_eq!(report.end, End::LimitReached(limit));
}

#[test]
fn the_firmware_finds_every_file_of_an_image() {
    let Some(program) = firmware("the_firmware_finds_every_file_of_an_image") else {
        return;
    };
    // Each file holds one stage, and the last ones the simulation.
    let long = format!("deep/{}", "n".repeat(200));
    let paths = [
        "UPPER.NET",
        "lower.net",
        "a name with spaces.nfnet",
        "deep/er/est/boot.nfnet",
        "deep/er/est/boot.nfneu",
        "deep/BOOT~1.NFN",
        &long,
        ".hidden",
    ];
    let mut files: BTreeMap<String, String> = paths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            // Longer than some clusters.
            let text = format!("# {}\n", "comment ".repeat(20)).repeat(1 + 5 * index);
            let lines = format!("begin s{index} 0.1\nvar v{index} int {index}\nend s{index}\n");
            ((*path).to_owned(), text + &lines)
        })
        .collect();
    let includes = paths.map(|path| format!("inc \"/int/{path}\"\n")).concat();
    let simulation =
        "begin sim 0.1\nsch s 1\nmod - sch_sim s 1000\nmod - sim_out_f s x @x\nend sim\n";
    let boot = "begin log 0.1\nper c host_stdio\nmod - stdout c\nvar x float 1.5\nend log\n";
    files.insert(
        "boot.nfnet".to_owned(),
        format!("{boot}{includes}inc /int/sim.nfnet\n"),
    );
    files.insert("sim.nfnet".to_owned(), simulation.to_owned());
    let contents = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_bytes()));
    let image = Image::new(contents).expect("files fit");

    let scratch = TempDir::new().expect("scratch directory");
    let output = scratch.path().join("result");
    let report = run(&program, &image, &[], microseconds(2000), &output);
    let records = records(&report.end);
    let samples = samples(&fs::read(&records["s"]).expect("record is readable"));
    assert_eq!(samples, [(0, vec![1.5]), (1000, vec![1.5])]);
    for index in 0..paths.len() {
        let line = format!("loaded stage: s{index}");
        assert!(
            report.log.text.contains(&line),
            "{line}: {}",
            report.log.text
        );
    }
}
