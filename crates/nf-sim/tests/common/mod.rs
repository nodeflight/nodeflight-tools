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

//! Fixtures, programs and disk images for the tests.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

pub mod disk;
pub mod interactive;

use std::env;
use std::io::{self, Write};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};

use nf_core::model::LoadedProject;
use nf_core::model::simulation::{Pause, Pauses};
use nf_record::{Name, Reader, Sample, Value};
use nf_sim::{Clock, Level, Signal, SimulatedTime, Stimulus, Time};

/// Names the native firmware for the tests that need it.
const FIRMWARE: &str = "NF_SIM_FIRMWARE";
/// Makes a missing program an error, whatever its value.
const REQUIRED: &str = "NF_SIM_REQUIRE_PROGRAMS";

/// Returns the program that `FIRMWARE` names. Without the variable, the test
/// `test` is to be skipped.
pub fn firmware(test: &str) -> Option<PathBuf> {
    let program = env::var_os(FIRMWARE).map(PathBuf::from);
    match &program {
        Some(program) => assert!(program.is_file(), "{FIRMWARE} names no file: {program:?}"),
        None => skip(test, FIRMWARE),
    }
    program
}

/// Returns whether the search path has a program. Without it, the test `test`
/// is to be skipped.
pub fn has_program(test: &str, program: &str) -> bool {
    let path = env::var_os("PATH").unwrap_or_default();
    let is_found = env::split_paths(&path).any(|directory| directory.join(program).is_file());
    if !is_found {
        skip(test, program);
    }
    is_found
}

/// Reports a skipped test, past the capture of the test harness.
fn skip(test: &str, missing: &str) {
    assert!(env::var_os(REQUIRED).is_none(), "missing {missing}");
    let _ = writeln!(io::stderr(), "skipped {test}: missing {missing}");
}

pub fn fixture() -> LoadedProject {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/sim");
    LoadedProject::open(&root.join("sim.nfproj")).expect("fixture loads")
}

pub fn name(text: &str) -> Name {
    Name::new(text).expect("name is valid")
}

pub fn time(seconds: f64) -> Time {
    Time::from_seconds(seconds).expect("time is valid")
}

pub fn level(value: f64) -> Level {
    Level::new(value).expect("level is valid")
}

pub fn microseconds(count: u64) -> SimulatedTime {
    SimulatedTime::from_microseconds(NonZeroU64::new(count).expect("time is not 0"))
}

pub fn clock(rate: u32) -> Clock {
    Clock::new(rate).expect("rate is valid")
}

/// Returns pauses with their starts and ends in microseconds.
pub fn pauses(times: &[(u32, u32)]) -> Pauses {
    let mut pauses = Pauses::default();
    for &(after, until) in times {
        let pause = Pause::new(after, until).expect("pause is valid");
        pauses.insert(pause).expect("pauses do not overlap");
    }
    pauses
}

/// Returns the clock of a `sch_sim` with pauses.
pub fn paused(rate: u32, times: &[(u32, u32)]) -> Clock {
    Clock::with_pauses(rate, pauses(times)).expect("rate is valid")
}

pub fn stimulus(input: &str, clock: Clock, signal: impl Into<Signal>) -> Stimulus {
    Stimulus::new(name(input), clock, signal).expect("stimulus is valid")
}

/// Returns the number of a float channel.
pub fn float(value: Value) -> f32 {
    match value {
        Value::Float(value) => value,
        other => panic!("{other:?} is no float"),
    }
}

/// Returns the samples of a record with float channels: time since the start
/// and values.
pub fn samples(record: &[u8]) -> Vec<(u64, Vec<f32>)> {
    let mut time_us = 0;
    let reader = Reader::new(record).expect("header is valid");
    let samples = reader.map(|sample| {
        let Sample {
            time_us: step,
            values,
            ..
        } = sample.expect("sample is valid");
        time_us += u64::from(step);
        let values = values.into_iter().map(float);
        (time_us, values.collect())
    });
    samples.collect()
}
