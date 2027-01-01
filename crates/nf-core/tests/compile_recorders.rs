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

//! Data that recorders write, as the compiler reports it.

mod common;

use common::flat::{NAME, report_without_heartbeats as report};
use common::projects::{Files, edit, load};
use common::recorders::{BLOCKS, project};
use nf_core::compile::{RecorderSum, Recording, computed};

const TOP: &str = "top.nfgraph";

fn infos(files: &Files) -> Vec<String> {
    let (compiles, mut found) = report(files);
    assert!(compiles, "{found:#?}");
    found.retain(|line| line.contains("[recorder info]"));
    found
}

#[test]
fn the_compiler_tells_what_recorders_write() {
    let files = project(BLOCKS, "", &[]);
    // (8 + 4) bytes at 250 Hz and at 100 Hz.
    assert_eq!(
        infos(&files),
        [
            "top.nfgraph:1:1: info: [recorder info]: 2 recorders write 4.2 kB/s, bridge pause of about 16 s, about 137 KB memory",
            "top.nfgraph:7:7: info: [recorder info]: Recorder quick writes 1 value at 250 Hz, 3.0 kB/s, bridges pause of about 16 s, about 69 KB memory",
            "top.nfgraph:8:7: info: [recorder info]: Recorder slow_rec writes 1 value at 100 Hz, 1.2 kB/s, bridges pause of about 41 s, about 69 KB memory",
        ]
    );
}

#[test]
fn an_unknown_rate_leaves_the_sum_open() {
    let source = "schedule ext priority=3
block pins module=trigger { at 0 0; arg p=ser s=ext; }
block e_rec module=recorder { at 0 0; arg schedule=ext; }
block c_t module=rec_f { at 0 0; arg recorder=e_rec; input value from=\"time.t\"; }
";
    let mut files = project(&format!("{BLOCKS}{source}"), "", &[]);
    files.insert(
        "flat.nfhw".to_owned(),
        b"nodeflight-hw version=1\nperipheral ser instance=uart2 pin_tx=pin_a02\n".to_vec(),
    );
    edit(
        &mut files,
        NAME,
        "top \"top.nfgraph\"",
        "top \"top.nfgraph\"\nhardware \"flat.nfhw\"",
    );
    let found = infos(&files);
    assert!(found[0].ends_with("3 recorders write at least 4.2 kB/s, 1 of unknown rate, bridge pause of about 16 s, about 205 KB memory"), "{found:#?}");
    assert!(
        found.iter().any(|line| line
            .ends_with("Recorder e_rec writes 1 value, rate not known, about 69 KB memory")),
        "{found:#?}"
    );
}

#[test]
fn a_recorder_without_a_value_writes_nothing() {
    let mut files = project(BLOCKS, "", &[]);
    edit(&mut files, TOP, "recorder=slow_rec", "recorder=none");
    // The project has an error, and still its recorders.
    let found = computed(&load(&files, NAME).expect("project loads")).recorders;
    let values: Vec<_> = found
        .iter()
        .map(|own| (own.name.as_str(), own.recording.values()))
        .collect();
    assert_eq!(values, [("quick", 1), ("slow_rec", 0)]);
    let empty = &found[1];
    assert_eq!(empty.recording, Recording::Never);
    assert_eq!((empty.speed(), empty.pause()), (None, None));
    let sum = RecorderSum::of(&found);
    assert_eq!(sum.speed.to_string(), "3.0 kB/s");
    assert_eq!(sum.pause, found[0].pause());
    assert_eq!((sum.unknown, sum.buffers), (0, 98304));
    // The firmware reserves the memory all the same.
    assert_eq!(sum.memory, 2 * empty.memory());
}
