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

//! Fixture files for the tests.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

/// Suffixes of the KDL formats of `nodeflight-fw` and of scenarios.
pub const LAYOUT_ONLY: [&str; 6] = [
    "nfmod", "nfunits", "nfperiph", "nfchip", "nfboard", "nfscen",
];

/// Suffixes of the project formats, which have a canonical form.
pub const PROJECT: [&str; 7] = [
    "nfproj", "nflib", "nfgraph", "nfhw", "nfvars", "nfman", "nfcat",
];

pub struct Fixture {
    pub path: PathBuf,
    pub text: String,
}

/// Reads the fixtures with one of `suffixes`, sorted by path.
pub fn fixtures(suffixes: &[&str]) -> Vec<Fixture> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut paths = Vec::new();
    collect(&root, suffixes, &mut paths);
    paths.sort();
    assert!(!paths.is_empty(), "no fixture with {suffixes:?}");
    let read = |path: PathBuf| Fixture {
        text: fs::read_to_string(&path).expect("fixture is readable"),
        path,
    };
    paths.into_iter().map(read).collect()
}

fn collect(directory: &Path, suffixes: &[&str], paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("fixture directory is readable") {
        let path = entry.expect("fixture entry is readable").path();
        if path.is_dir() {
            collect(&path, suffixes, paths);
        } else if path
            .extension()
            .is_some_and(|e| suffixes.iter().any(|s| e == *s))
        {
            paths.push(path);
        }
    }
}
