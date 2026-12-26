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

//! Workspaces in memory from the fixtures.

// Every test binary compiles this file and uses a part of it.
#![allow(dead_code)]

#[path = "../../../nf-core/tests/common/mod.rs"]
pub mod core;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use nf_core::LineIndex;
use nflsp::language::navigate::Place;
use nflsp::language::snapshot::{Settings, Snapshot};
use nflsp::language::storage::Memory;

/// Adds files below a directory.
pub fn add(memory: &mut Memory, directory: &str, files: BTreeMap<String, Vec<u8>>) {
    let files = files.into_iter();
    memory.extend(files.map(|(path, bytes)| (format!("{directory}/{path}"), bytes)));
}

/// Reads a directory of the fixtures with its subdirectories.
pub fn tree(directory: &str) -> BTreeMap<String, Vec<u8>> {
    fn read(directory: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(directory).expect("directory is readable") {
            let path = entry.expect("entry is readable").path();
            let name = path.file_name().and_then(|name| name.to_str());
            let name = format!("{prefix}{}", name.expect("name is UTF-8"));
            if path.is_dir() {
                read(&path, &format!("{name}/"), files);
            } else {
                files.insert(name, fs::read(&path).expect("file is readable"));
            }
        }
    }
    let mut files = BTreeMap::new();
    read(&core::root().join(directory), "", &mut files);
    files
}

/// Returns a workspace with the project of the small flat design in `/w`.
pub fn flat() -> Memory {
    let mut memory = Memory::new();
    add(&mut memory, "/w", core::flat::files());
    memory
}

/// Returns a workspace with the complete project `name` of the fixtures in `/w`.
pub fn example(name: &str) -> Memory {
    let mut memory = Memory::new();
    add(&mut memory, "/w", core::projects::project(name));
    memory
}

/// Returns a workspace with the source tree of the firmware in `/fw`.
pub fn firmware() -> Memory {
    let mut memory = Memory::new();
    add(&mut memory, "/fw", tree("firmware"));
    memory
}

/// Builds the state of a workspace with the folders `/w` and `/fw`.
pub fn snapshot(memory: &Memory) -> Snapshot {
    let settings = Settings {
        folders: vec!["/w".to_owned(), "/fw".to_owned()],
        ..Settings::default()
    };
    Snapshot::new(Arc::new(memory.clone()), settings)
}

/// Returns the text of a file of a workspace.
pub fn text(memory: &Memory, path: &str) -> String {
    let bytes = memory.get(path).unwrap_or_else(|| panic!("no {path}"));
    String::from_utf8(bytes.clone()).expect("file is UTF-8")
}

/// Opens a file with a part replaced. A `|` in `to` is the cursor, whose
/// offset is the second value.
pub fn opened(memory: &Memory, path: &str, from: &str, to: &str) -> (Snapshot, usize) {
    let text = text(memory, path);
    let start = text
        .find(from)
        .unwrap_or_else(|| panic!("no {from} in {path}"));
    let text = core::descriptions::replace(&text, from, &to.replacen('|', "", 1));
    let cursor = start + to.find('|').unwrap_or(0);
    (snapshot(memory).with_texts([(path, text)]), cursor)
}

/// Returns the offset of the `|` in `pattern`, whose other characters are a
/// part of the file.
pub fn cursor(memory: &Memory, path: &str, pattern: &str) -> usize {
    let at = pattern.find('|').expect("pattern has a cursor");
    let found = text(memory, path).find(&pattern.replacen('|', "", 1));
    found.unwrap_or_else(|| panic!("no {pattern} in {path}")) + at
}

/// Shows places as `<path>:<line>:<column> <text>`.
pub fn shown(snapshot: &Snapshot, places: &[Place]) -> Vec<String> {
    let show = |place: &Place| {
        let document = snapshot.document(&place.path).expect("file exists");
        let position = LineIndex::new(document.bytes()).position(place.span.start);
        let text = document.slice(place.range());
        let text = format!(
            "{}:{}:{} {text}",
            place.path, position.line, position.column
        );
        text.trim_end().to_owned()
    };
    places.iter().map(show).collect()
}
