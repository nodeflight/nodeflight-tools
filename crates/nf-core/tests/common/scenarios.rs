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

//! Scenarios of the fixtures as files in memory.

use std::fs;

use nf_core::model::{LoadedScenario, SourceFile};

use super::projects::{Files, texts};

/// Adds the files of a fixture directory below `target`.
pub fn add(files: &mut Files, source: &str, target: &str) {
    let mut pending = vec![(super::root().join(source), target.to_owned())];
    while let Some((directory, prefix)) = pending.pop() {
        for entry in fs::read_dir(directory).expect("directory is readable") {
            let path = entry.expect("entry is readable").path();
            let name = path.file_name().and_then(|name| name.to_str());
            let name = format!("{prefix}/{}", name.expect("fixture has a name"));
            if path.is_dir() {
                pending.push((path, name));
            } else {
                files.insert(name, fs::read(&path).expect("fixture is readable"));
            }
        }
    }
}

/// Returns the project `loop-sim` in `..`, with library and catalog in their
/// places.
pub fn loop_files() -> Files {
    let mut files = Files::new();
    add(&mut files, "examples/loop-sim", "..");
    // The scenario is in the directory that the paths are relative to.
    for name in ["loop.nfgraph", "loop.nfscen"] {
        let bytes = files.remove(&format!("../scenarios/{name}"));
        files.insert(name.to_owned(), bytes.expect("fixture exists"));
    }
    add(&mut files, "examples/nf-wave", "../lib/nf-wave");
    add(&mut files, "sim/catalog", "../catalog");
    files
}

/// Returns the project `bench` in `..`, with the catalog of the simulation.
pub fn bench_files() -> Files {
    let mut files = Files::new();
    add(&mut files, "examples/bench", "..");
    let scenario = files.remove("../scenarios/lowpass.nfscen");
    files.insert(
        "lowpass.nfscen".to_owned(),
        scenario.expect("fixture exists"),
    );
    add(&mut files, "sim/catalog", "../../../sim/catalog");
    // The catalog of the board plays no part.
    files.retain(|path, _| !path.starts_with("../catalog/"));
    files
}

pub fn load(files: &Files, name: &str) -> Result<LoadedScenario, Vec<String>> {
    let scenario = SourceFile {
        name: name.to_owned(),
        bytes: files[name].clone(),
    };
    LoadedScenario::load(scenario, files).map_err(|errors| texts(&errors))
}
