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

/// Graph with an adder, two instances of which are in [`MIDDLE`].
pub const OFFSET: &str = "schedule loop
param shift type=float quantity=\"x\" default=1 min=-10 max=10
inport raw { at 0 0; }
outport moved from=\"adder.out\" { at 0 0; }
block adder module=sum { at 0 0; arg s=loop; input a from=\"raw\"; input b param=shift; }
";

/// Graph with two instances of [`OFFSET`], the first with a bound param.
pub const MIDDLE: &str = "schedule run
param bias type=float quantity=\"x\" default=2 min=-5 max=5
inport feed { at 0 0; }
outport done from=\"second.moved\" { at 0 0; }
block first graph=offset { at 0 0; arg loop=run; param shift from=bias; input raw from=\"feed\"; }
block second graph=offset { at 0 0; arg loop=run; input raw from=\"first.moved\"; }
";

/// Top graph with two instances of [`MIDDLE`], after the schedules of
/// [`SOURCES`](core::nested::SOURCES).
pub const TOP: &str = "param base type=float quantity=\"1\" default=1 min=-5 max=5
block watch module=elapsed { at 0 0; arg s=fast; }
block left graph=middle { at 0 0; arg run=fast; input feed from=\"watch.t\"; }
block right graph=middle { at 0 0; arg run=slow; param bias from=base; input feed param=base; }
block view module=show { at 0 0; arg s=fast; input in from=\"left.done\"; }
";

/// Returns a workspace in `/w` with a project of three levels of graphs, two
/// stages and values in two files. Its names are all different.
pub fn nested() -> Memory {
    let project = core::nested::Nested {
        lists: "graph middle \"middle.nfgraph\"\ngraph offset \"offset.nfgraph\"",
        stages: "stage early\nstage late { include right; }",
        top: &format!("{}{TOP}", core::nested::SOURCES),
        files: &[
            ("middle.nfgraph", MIDDLE),
            ("offset.nfgraph", OFFSET),
            (
                "a.nfvars",
                "value base 2\nvalue \"left/bias\" 3\nvalue \"left/second/shift\" 4\n",
            ),
            ("b.nfvars", "value \"right/second/shift\" 5\n"),
        ],
    };
    let mut memory = Memory::new();
    add(&mut memory, "/w", project.files());
    for (module, name) in [("clock", "ticker"), ("divide", "split")] {
        let (from, to) = (format!("block {module} "), format!("block {name} "));
        edit(&mut memory, "/w/top.nfgraph", &from, &to);
    }
    memory
}

/// Returns a workspace in `/w` with the project `loop-sim`, its scenarios and
/// the catalog of the native firmware.
pub fn scenarios() -> Memory {
    let mut memory = Memory::new();
    add(&mut memory, "/w", tree("examples/loop-sim"));
    add(&mut memory, "/w/lib/nf-wave", tree("examples/nf-wave"));
    add(&mut memory, "/w/catalog", tree("sim/catalog"));
    memory
}

/// Returns the library `wave` as a submodule of a repository in `/w`, and the
/// project `bench-lib`, which uses it, in `/w/projects/a`.
pub fn submodule() -> Memory {
    let mut memory = Memory::new();
    for (path, bytes) in example("bench-lib") {
        let path = &path["/w/".len()..];
        let directory = if path.starts_with("lib/") {
            "/w"
        } else {
            "/w/projects/a"
        };
        memory.insert(format!("{directory}/{path}"), bytes);
    }
    edit(
        &mut memory,
        "/w/projects/a/bench-lib.nfproj",
        "path=\"lib/nf-wave\"",
        "path=\"../../lib/nf-wave\"",
    );
    for repository in ["/w", "/w/lib/nf-wave"] {
        memory.insert(format!("{repository}/.git"), Vec::new());
    }
    memory
}

/// Replaces a part of a file, which has it once.
pub fn edit(memory: &mut Memory, path: &str, from: &str, to: &str) {
    let text = core::descriptions::replace(&text(memory, path), from, to);
    memory.insert(path.to_owned(), text.into_bytes());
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
