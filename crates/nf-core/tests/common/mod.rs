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

//! Files of the fixtures.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

pub mod arming;
pub mod descriptions;
pub mod filters;
pub mod flat;
pub mod function;
pub mod heartbeat;
pub mod labels;
pub mod large;
pub mod lists;
pub mod nested;
pub mod projects;
pub mod recorders;
pub mod scenarios;
pub mod symbols;

use std::fs;
use std::path::{Path, PathBuf};

use nf_core::diagnostic::Diagnostic;
use nf_core::model::SourceFile;

/// Returns the directory of the fixtures.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

/// Returns the paths of the netlists of the fixtures, sorted.
pub fn netlists() -> Vec<PathBuf> {
    let paths = files("", "nfnet");
    assert!(paths.len() > 10, "{} netlists", paths.len());
    paths
}

/// Returns the paths of the description files of the firmware with a suffix,
/// sorted. The catalog of an example has copies of them.
pub fn descriptions(suffix: &str) -> Vec<PathBuf> {
    files("firmware", suffix)
}

/// Returns the paths below a directory of the fixtures with a suffix, sorted.
pub fn files(directory: &str, suffix: &str) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    collect(&root().join(directory), suffix, &mut paths);
    paths.sort();
    paths
}

fn collect(directory: &Path, suffix: &str, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("fixture directory is readable") {
        let path = entry.expect("fixture entry is readable").path();
        if path.is_dir() {
            collect(&path, suffix, paths);
        } else if path.extension().is_some_and(|e| e == suffix) {
            paths.push(path);
        }
    }
}

/// Parses the text of a valid file with the reader of its format.
pub fn read_model<T>(text: &str, parse: fn(&SourceFile) -> Result<T, Vec<Diagnostic>>) -> T {
    let file = SourceFile {
        name: "file".to_owned(),
        bytes: text.as_bytes().to_vec(),
    };
    parse(&file).unwrap_or_else(|errors| panic!("{errors:?}\n{text}"))
}

/// Xorshift generator, so that every run tests the same texts.
pub struct Random(pub u64);

impl Random {
    /// Returns a number below `limit`.
    pub fn next(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit as u64).expect("remainder is below a usize")
    }
}

/// Changes a text at one place, with one of `pieces` or a part of the text.
pub fn mutate(bytes: &mut Vec<u8>, pieces: &[&[u8]], random: &mut Random) {
    let at = random.next(bytes.len() + 1);
    let end = (at + random.next(40)).min(bytes.len());
    let piece = pieces[random.next(pieces.len())];
    match random.next(4) {
        0 => drop(bytes.splice(at..at, piece.iter().copied())),
        1 => drop(bytes.drain(at..end)),
        2 => drop(bytes.splice(at..end, piece.iter().copied())),
        _ => {
            let copy = bytes[at..end].to_vec();
            let to = random.next(bytes.len() + 1);
            bytes.splice(to..to, copy);
        }
    }
}
