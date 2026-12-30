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
//! What `nfsim run` leaves when a signal ends it.

#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::Bench;

const PATIENCE: Duration = Duration::from_secs(30);

/// Program in a process group of its own, with a directory for its temporary files.
struct Started {
    bench: Bench,
    program: Child,
}

impl Drop for Started {
    fn drop(&mut self) {
        // A failed test leaves the program. Its firmware ends with it.
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

/// Waits until `find` returns a value.
#[track_caller]
fn wait_for<T>(mut find: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = find() {
            return found;
        }
        assert!(start.elapsed() < PATIENCE, "nothing happens");
        thread::sleep(Duration::from_millis(5));
    }
}

impl Started {
    /// Starts scenarios whose firmware hangs, and waits until `running` of them run.
    fn new(prefix: &[&str], scenarios: usize, running: usize) -> Self {
        let bench = Bench::new(
            "duration 0.02\nstimulus u { constant 0; }\nstimulus v { constant 0; }\n\
             stimulus w { constant 0; }\n",
        );
        fs::create_dir_all(bench.path("records")).expect("directory is created");
        bench.write("records/hang", "");
        fs::create_dir(bench.path("temporary")).expect("directory is created");
        let nfsim = env!("CARGO_BIN_EXE_nfsim");
        let words = [prefix, &[nfsim]].concat();
        let program = Command::new(words[0])
            .args(&words[1..])
            .args(["run", "--jobs", "2"])
            .args(vec![bench.path("project/scenarios/s.nfscen"); scenarios])
            .arg("--firmware")
            .arg(bench.path("firmware"))
            .arg("--out")
            .arg(bench.path("out"))
            .env("TMPDIR", bench.path("temporary"))
            .process_group(0)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("program starts");
        let started = Self { bench, program };
        wait_for(|| (started.firmware().len() == running).then_some(()));
        started
    }

    /// Returns the processes of the firmware: those with the program of the bench.
    fn firmware(&self) -> Vec<PathBuf> {
        let program = self.bench.path("firmware");
        let processes = fs::read_dir("/proc").expect("directory is readable");
        let processes = processes.map(|entry| entry.expect("entry is readable").path());
        let is_firmware =
            |path: &PathBuf| fs::read_link(path.join("exe")).is_ok_and(|exe| exe == program);
        processes.filter(is_firmware).collect()
    }

    /// Sends a signal to the program alone, or to its group as a terminal does.
    fn send(&self, signal: &str, is_group: bool) {
        let id = self.program.id();
        let target = if is_group {
            format!("-{id}")
        } else {
            id.to_string()
        };
        let mut kill = Command::new("kill");
        let sent = kill.args(["-s", signal, "--", &target]).status();
        assert!(sent.expect("program starts").success());
    }

    fn end(&mut self) -> (ExitStatus, String) {
        let status = wait_for(|| self.program.try_wait().expect("program is a child"));
        let mut text = String::new();
        let mut errors = self.program.stderr.take().expect("stderr is a pipe");
        errors.read_to_string(&mut text).expect("text is UTF-8");
        (status, text)
    }

    fn temporary(&self) -> Vec<String> {
        self.bench.names("temporary")
    }
}

#[test]
fn a_signal_ends_the_runs_and_removes_their_files() {
    for (signal, code, is_group) in [
        ("TERM", 143, false),
        ("INT", 130, false),
        ("INT", 130, true),
        ("HUP", 129, false),
    ] {
        for (scenarios, running) in [(1, 1), (3, 2)] {
            let mut started = Started::new(&[], scenarios, running);
            assert!(!started.temporary().is_empty());
            started.send(signal, is_group);
            let (status, errors) = started.end();
            assert_eq!(status.code(), Some(code), "{signal}: {errors}");
            assert_eq!(errors, "[run error]: Stopped by signal\n", "{signal}");
            assert_eq!(started.firmware(), Vec::<PathBuf>::new(), "{signal}");
            assert_eq!(started.temporary(), Vec::<String>::new(), "{signal}");
            let out = started.bench.path("out");
            // Only several scenarios have their directory from the start on.
            assert_eq!(out.exists(), scenarios > 1, "{signal}");
            assert!(!out.join("summary.txt").exists(), "{signal}");
        }
    }
}

#[test]
fn a_killed_program_leaves_no_process() {
    let mut started = Started::new(&[], 2, 2);
    started.send("KILL", false);
    let (status, _) = started.end();
    assert_eq!(status.signal(), Some(9));
    wait_for(|| started.firmware().is_empty().then_some(()));
}

#[test]
fn an_ignored_signal_stays_ignored() {
    // As with `nohup`.
    let shell = ["sh", "-c", "trap '' HUP; exec \"$@\"", "sh"];
    let mut started = Started::new(&shell, 1, 1);
    started.send("HUP", false);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(started.firmware().len(), 1);
    started.send("TERM", false);
    assert_eq!(started.end().0.code(), Some(143));
}
