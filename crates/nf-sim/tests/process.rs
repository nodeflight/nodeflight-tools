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

//! Process of the firmware, with a stand-in for the program.

#![cfg(unix)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use common::{clock, level, microseconds, samples, stimulus};
use nf_sim::{
    Batch, End, FloatSignal, Image, MAX_CAPTURED_BYTES, Report, RunError, Running, Stimulus, Stop,
};
use tempfile::TempDir;

const LONG: Duration = Duration::from_secs(60);

/// Compiles the stand-in once per run of the tests, and returns its path.
fn stand_in() -> &'static Path {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    PROGRAM.get_or_init(|| {
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR"));
        let program = directory.join("stand-in");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/stand_in.rs");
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

struct Bench {
    scratch: TempDir,
    image: Image,
    inputs: Vec<Stimulus>,
}

impl Bench {
    fn new(act: &str) -> Self {
        let boot = format!("# act:{act}\n");
        Self {
            scratch: tempfile::tempdir().expect("scratch directory"),
            image: Image::new([("boot.nfnet", boot.as_bytes())]).expect("image is valid"),
            inputs: Vec::new(),
        }
    }

    fn output(&self) -> PathBuf {
        self.scratch.path().join("result")
    }

    fn start(&self, limit: Duration) -> Result<Running, RunError> {
        let batch = Batch {
            program: stand_in(),
            #[cfg(target_os = "linux")]
            launcher: None,
            image: &self.image,
            duration: microseconds(2500),
            inputs: &self.inputs,
            output: &self.output(),
            limit,
            stop: &Stop::default(),
        };
        batch.start()
    }

    fn run(&self, limit: Duration) -> Report {
        let running = self.start(limit).expect("program starts");
        running.wait().expect("run ends")
    }
}

fn names(directory: &Path) -> Vec<String> {
    let entries = fs::read_dir(directory).expect("directory is readable");
    let name = |entry: fs::DirEntry| entry.file_name().into_string().expect("name is UTF-8");
    let mut names: Vec<_> = entries.map(|entry| name(entry.expect("entry"))).collect();
    names.sort();
    names
}

/// Returns the working directory of a process, the temporary directory of its
/// run.
#[cfg(target_os = "linux")]
fn directory_of(running: &Running) -> PathBuf {
    fs::read_link(format!("/proc/{}/cwd", running.id())).expect("process runs")
}

#[test]
fn a_finished_run_returns_its_records() {
    let mut bench = Bench::new("finish");
    bench.inputs = [("a", 1.0), ("b/c d", 2.0)]
        .map(|(name, value)| stimulus(name, clock(1000), FloatSignal::Constant(level(value))))
        .to_vec();
    let report = bench.run(LONG);
    let records = ["0.nfrec", "1.nfrec"].map(|name| bench.output().join(name));
    let end = End::Finished {
        records: records.to_vec(),
    };
    assert_eq!(report.end, end);
    // Only records are copied.
    assert_eq!(names(&bench.output()), ["0.nfrec", "1.nfrec"]);
    let second = fs::read(&records[1]).expect("record is readable");
    let expected = [0, 1000, 2000].map(|time| (time, vec![2.0]));
    assert_eq!(samples(&second), expected);
    // The environment, the number of arguments and the inputs.
    assert_eq!(
        report.log.text,
        "NODEFLIGHT_L1CONF=l1conf.img
NODEFLIGHT_SIM_DURATION_US=2500
NODEFLIGHT_SIM_IN=in
NODEFLIGHT_SIM_OUT=out
1
in/0.nfrec
in/1.nfrec
"
    );
    assert_eq!(
        (report.errors.text.as_str(), report.errors.omitted),
        ("", 0)
    );
}

#[test]
fn a_failed_run_has_the_message_and_no_records() {
    let bench = Bench::new("fail");
    let report = bench.run(LONG);
    let message = "[load error]: Stop at /int/boot.nfnet:0";
    let end = End::Failed {
        code: 1,
        message: message.to_owned(),
    };
    assert_eq!(report.end, end);
    assert_eq!(report.end.to_string(), message);
    assert!(!bench.output().exists());

    let report = Bench::new("silent").run(LONG);
    assert_eq!(
        report.end.to_string(),
        "[run error]: Exit code 7 of firmware"
    );
}

#[test]
fn a_hanging_run_ends_at_the_limit() {
    let bench = Bench::new("hang");
    let limit = Duration::from_millis(700);
    let start = Instant::now();
    let running = bench.start(limit).expect("program starts");
    let id = running.id();
    let report = running.wait().expect("run ends");
    let elapsed = start.elapsed();
    assert!(elapsed >= limit && elapsed < LONG, "{elapsed:?}");
    assert_eq!(report.end, End::LimitReached(limit));
    assert_eq!(report.log.text, "started\n");
    assert!(!bench.output().exists());
    if cfg!(target_os = "linux") {
        assert!(!Path::new(&format!("/proc/{id}")).exists());
    }
}

/// Returns a run whose inputs have more samples than any disk holds.
fn endless(bench: &Bench, limit: Duration, stop: &Stop) -> RunError {
    let signal = FloatSignal::Constant(level(1.0));
    let batch = Batch {
        #[cfg(target_os = "linux")]
        launcher: None,
        program: stand_in(),
        image: &bench.image,
        duration: microseconds(u64::MAX),
        inputs: &[stimulus("u", clock(1000), signal)],
        output: &bench.output(),
        limit,
        stop,
    };
    batch.start().expect_err("inputs have no end")
}

#[test]
fn inputs_count_for_the_limit() {
    let bench = Bench::new("finish");
    let limit = Duration::from_millis(200);
    let error = endless(&bench, limit, &Stop::default());
    assert_eq!(
        error.to_string(),
        "[run error]: Inputs not written within 0.2 s"
    );
}

#[test]
fn a_stop_ends_a_run_at_any_time() {
    let bench = Bench::new("hang");
    let stop = Stop::default();
    let error = thread::scope(|scope| {
        scope.spawn(|| {
            thread::sleep(Duration::from_millis(100));
            stop.request();
        });
        endless(&bench, LONG, &stop)
    });
    assert!(matches!(error, RunError::Stopped), "{error}");
    let error = endless(&bench, LONG, &stop);
    assert!(matches!(error, RunError::Stopped), "{error}");
}

#[test]
fn a_crash_is_a_signal() {
    let report = Bench::new("crash").run(LONG);
    assert_eq!(report.end, End::Killed { signal: 6 });
}

#[test]
fn much_output_neither_blocks_nor_grows() {
    let report = Bench::new("flood").run(LONG);
    let message = "[io error]: End of flood".to_owned();
    assert_eq!(report.end, End::Failed { code: 1, message });
    for (output, last) in [
        (&report.log, "end of log\n"),
        (&report.errors, "[io error]: End of flood\n"),
    ] {
        assert_eq!(output.text.len(), MAX_CAPTURED_BYTES);
        assert!(output.text.ends_with(last));
        let total = 20_000 * 1024 + last.len();
        assert_eq!(output.omitted as usize + output.text.len(), total);
    }
}

#[test]
fn a_process_left_behind_does_not_block() {
    let directory = tempfile::tempdir().expect("scratch directory");
    let directory = directory.path();
    let bench = Bench::new(&format!("leave\n# directory:{}", directory.display()));
    let report = bench.run(LONG);
    // The process answers, so it was there when the run ended.
    fs::write(directory.join("stop"), "").expect("file is written");
    let start = Instant::now();
    while !directory.join("stopped").exists() {
        assert!(start.elapsed() < LONG, "process ended before the run");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(report.log.text, "left\n");
    assert_eq!(
        report.end,
        End::Finished {
            records: Vec::new()
        }
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_dropped_run_ends_its_process_alone() {
    let bench = Bench::new("hang");
    let [dropped, kept] = [(); 2].map(|()| bench.start(LONG).expect("program starts"));
    let [first, second] = [&dropped, &kept].map(directory_of);
    assert_ne!(first, second);
    let ids = [&dropped, &kept].map(|running| PathBuf::from(format!("/proc/{}", running.id())));
    drop(dropped);
    assert!(!ids[0].exists() && !first.exists());
    assert!(ids[1].exists() && second.exists());
    drop(kept);
    assert!(!ids[1].exists() && !second.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn a_panic_of_the_caller_ends_the_process() {
    let bench = Bench::new("hang");
    let running = bench.start(LONG).expect("program starts");
    let process = PathBuf::from(format!("/proc/{}", running.id()));
    let directory = directory_of(&running);
    let thread = std::thread::spawn(move || {
        let _running = running;
        std::panic::resume_unwind(Box::new("test"));
    });
    assert!(thread.join().is_err());
    assert!(!process.exists() && !directory.exists());
}

#[test]
fn runs_at_the_same_time_are_apart() {
    std::thread::scope(|scope| {
        for index in 0..8_u8 {
            scope.spawn(move || {
                let mut bench = Bench::new("finish");
                let signal = FloatSignal::Constant(level(f64::from(index)));
                bench.inputs = vec![stimulus("u", clock(1000), signal)];
                let End::Finished { records } = bench.run(LONG).end else {
                    panic!("run fails");
                };
                let record = fs::read(&records[0]).expect("record is readable");
                assert_eq!(samples(&record)[2], (2000, vec![f32::from(index)]));
            });
        }
    });
}

#[test]
fn an_output_directory_with_files_is_an_error() {
    let bench = Bench::new("finish");
    fs::create_dir(bench.output()).expect("directory");
    // An empty one is not.
    bench.run(LONG);
    let file = bench.output().join("old.nfrec");
    fs::write(&file, "old").expect("file is written");
    let error = bench.start(LONG).expect_err("directory has files");
    let text = format!(
        "[output error]: Expected empty directory, found files in {}",
        bench.output().display()
    );
    assert_eq!(error.to_string(), text);
    assert_eq!(names(&bench.output()), ["old.nfrec"]);
}

#[test]
fn records_are_copied_together_or_not_at_all() {
    let mut bench = Bench::new("finish");
    bench.inputs = ["a", "b"]
        .map(|name| stimulus(name, clock(1000), FloatSignal::Constant(level(1.0))))
        .to_vec();
    let running = bench.start(LONG).expect("program starts");
    fs::create_dir(bench.output()).expect("directory");
    let clash = bench.output().join("1.nfrec");
    fs::write(&clash, "other").expect("file is written");
    let error = running.wait().expect_err("file is there");
    assert!(
        error.to_string().starts_with("[io error]: Cannot write "),
        "{error}"
    );
    assert_eq!(names(&bench.output()), ["1.nfrec"]);
    assert_eq!(fs::read(&clash).expect("file is there"), b"other");
}

#[test]
fn a_program_that_does_not_start_is_an_error() {
    let bench = Bench::new("finish");
    let output = bench.output();
    // The name of a program of the search path: a path is not looked up there.
    for program in ["missing/program", "true"] {
        let batch = Batch {
            program: Path::new(program),
            #[cfg(target_os = "linux")]
            launcher: None,
            image: &bench.image,
            duration: microseconds(1),
            inputs: &[],
            output: &output,
            limit: LONG,
            stop: &Stop::default(),
        };
        let error = batch.start().expect_err("program is missing");
        assert!(matches!(error, RunError::Start { .. }), "{error}");
        let text = error.to_string();
        assert!(text.starts_with("[io error]: Cannot start /"), "{text}");
    }
}
