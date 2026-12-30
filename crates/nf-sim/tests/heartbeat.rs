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

//! Heartbeats between schedules in simulated time, with the native firmware in its
//! interactive mode. The environment variable `NF_SIM_FIRMWARE` names the program; the
//! tests are skipped without it, and with a firmware before the type `heartbeat`.

#![cfg(unix)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::firmware;
use common::interactive::{CONTROL, Simulation};

/// Returns the program if it has the modules.
fn heartbeats(test: &str) -> Option<PathBuf> {
    let program = firmware(test)?;
    let name = b"heartbeat_monitor";
    let bytes = fs::read(&program).expect("program is readable");
    let is_new = bytes.windows(name.len()).any(|part| part == name);
    if !is_new {
        eprintln!("skipped {test}: firmware without heartbeat_monitor");
    }
    is_new.then_some(program)
}

/// Returns the first value of a monitor with an age of 200 ms and each change, with its
/// time in ms. The source runs every 500 ms, the monitor every 1 ms in a later stage.
fn changes(program: &std::path::Path, source: &str) -> Vec<(u64, bool)> {
    // The schedule of a higher priority runs first at a common time.
    let netlist = format!(
        "begin first 0.1\n{CONTROL}\
         sch slow 4\nmod - sch_sim slow 2\n\
         {source}\n\
         end first\n\
         begin second 0.1\n\
         sch fast 3\nmod - sch_sim fast 1000\n\
         mod ok heartbeat_monitor fast beat.out 0.2\n\
         end second\n"
    );
    let mut simulation = Simulation::start(program, &netlist, "fast", "ok.healthy");
    simulation.run_until_ms(1000);
    let samples = simulation.samples(1000);
    samples
        .chunk_by(|a, b| a.value == b.value)
        .map(|equal| (equal[0].time_us / 1000, equal[0].value))
        .collect()
}

#[test]
fn a_monitor_reports_a_heartbeat_that_is_too_old() {
    let Some(program) = heartbeats("a_monitor_reports_a_heartbeat_that_is_too_old") else {
        return;
    };
    let expected = [(0, true), (200, false), (500, true), (700, false)];
    assert_eq!(
        changes(&program, "mod beat heartbeat_source slow"),
        expected
    );
    let gated = |healthy: &str| {
        format!("var ok_now bool {healthy}\nmod beat heartbeat_source_gated slow @ok_now")
    };
    assert_eq!(changes(&program, &gated("true")), expected);
    assert_eq!(changes(&program, &gated("false")), [(0, false)]);
}
