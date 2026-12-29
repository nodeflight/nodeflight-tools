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

//! Projects for the tests, on the helpers of `nf-core`.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

#[path = "../../../nf-core/tests/common/mod.rs"]
pub mod common;
pub mod shape;

use std::collections::{BTreeMap, BTreeSet};

use nf_app::command::{Command, from_json};
use nf_app::{Access, Origin, Selection, Workspace};

use common::labels::{Tags, with_labels};
pub use common::projects::Files;
pub use common::{flat, nested, projects};

/// Workspace on files in memory.
pub type Memory = Workspace<Files>;

const INNER: &str = r#"// Loop with a feedback
schedule run
param k type=float quantity="1" default=2 min=0 max=10 {
    doc "Gain."
}
param c type=float quantity="1" default=5
inport u quantity="1" { at 0 0; }
outport y from="g.out" { at 500 0; }
outport z from="s.out" { at 500 50; }
// Sums the input and the feedback
block s module=sum {
    at 100 0
    arg s=run
    input a from="u"
    input b from="g.out" { via 300 100; via 90 100; }
    input c param=c
}
block g module=gain { at 250 0; arg s=run; input in from="s.out"; input k param=k; }
note "Inner" { at 0 100; }
"#;

const OUTER: &str = r#"schedule a
schedule b
param gain type=float quantity="1" default=3 min=0 max=10
inport x { at 0 0; }
outport one from="i.y" { at 900 0; }
outport two from="j.z" { at 900 90; }
block i graph="inner" {
    at 200 0
    arg run=a
    param k from=gain
    input u from="x"
    output y side=top
}
block j graph="inner" { at 400 0; arg run=b; input u from="i.y"; }
block end module=show { at 600 0; arg s=b label=run; input in from="j.y"; }
"#;

const TOP: &str = r#"param level type=float quantity="1" default=2 min=0 max=10
block one graph="outer" { at 100 0; arg a=fast b=slow; input x from="two.one"; }
block two graph="outer" { at 300 0; arg a=slow b=fast; input x param=level; param gain from=level; }
block solo graph="inner" { at 0 300; arg run=fast; input u from="sum.out"; }
block sum module=sum { at 500 0; arg s=fast; input a from="one.one"; input b from="solo.y"; input c from="two.two"; }
block view module=show { at 700 0; arg s=slow; input in from="sum.out"; }
"#;

/// Returns a project of three levels, with values for params of instances and
/// with two stages. No file is canonical.
pub fn levels() -> Files {
    nested::Nested {
        lists: "graph outer \"outer.nfgraph\"\ngraph inner \"sub/inner.nfgraph\"",
        stages: "stage first; stage second { include view; }",
        top: &format!("{}{TOP}", nested::SOURCES),
        files: &[
            ("outer.nfgraph", OUTER),
            ("sub/inner.nfgraph", INNER),
            (
                "a.nfvars",
                "// Values\nvalue \"one/i/c\" 1.50\nvalue \"one/gain\" 4\nvalue \"solo/k\" 1\n",
            ),
            ("b.nfvars", "value \"two/j/k\" 7 // tuned\n"),
        ],
    }
    .files()
}

/// Returns the projects of the tests by the name of the project file.
pub fn all() -> Vec<(&'static str, Files)> {
    vec![
        ("bench.nfproj", projects::project("bench")),
        ("bench-lib.nfproj", projects::project("bench-lib")),
        ("servo-wave.nfproj", projects::servo_wave()),
        (flat::NAME, flat::files()),
        (flat::NAME, levels()),
    ]
}

/// Returns projects of the tests with labels in place of the wires.
pub fn labelled() -> Vec<(&'static str, Files)> {
    let bench = projects::project("bench");
    vec![
        ("bench.nfproj", with_labels(&bench, Tags::PerReader).0),
        (flat::NAME, with_labels(&levels(), Tags::PerReader).0),
        (flat::NAME, with_labels(&levels(), Tags::Shared).0),
    ]
}

pub fn open(files: &Files, name: &str) -> Memory {
    let workspace = Workspace::open(files.clone(), name);
    workspace.expect("project file is readable")
}

/// Opens a project for AI clients, with the nodes of an `ai` node.
pub fn open_for_ai(files: &Files, name: &str, ai: &str) -> Memory {
    let mut files = files.clone();
    let text = files.get_mut(name).expect("project file exists");
    let lines = String::from_utf8(text.clone()).expect("project file is UTF-8");
    let end = lines.find("\nai ").map_or(lines.len(), |at| at + 1);
    *text = format!("{}{ai}\n", &lines[..end]).into_bytes();
    let mut workspace = open(&files, name);
    workspace.set_ai_consent(Some(Access::Edit));
    workspace
}

/// Selects blocks and notes for a copy.
pub fn selection<'a>(
    blocks: impl IntoIterator<Item = &'a str>,
    notes: impl IntoIterator<Item = usize>,
) -> Selection<'a> {
    Selection {
        blocks: blocks.into_iter().collect::<BTreeSet<_>>(),
        notes: notes.into_iter().collect(),
        ..Selection::default()
    }
}

pub fn commands(json: &str) -> Vec<Command> {
    from_json(json).unwrap_or_else(|error| panic!("{error}\n{json}"))
}

/// Applies one command in the JSON form.
pub fn apply(workspace: &mut Memory, origin: Origin, json: &str) -> Result<Vec<String>, String> {
    let applied = workspace.apply(origin, "Test", &commands(&format!("[{json}]")));
    let applied = applied.map_err(|error| error.to_string())?;
    Ok(applied.files.iter().map(ToString::to_string).collect())
}

/// Returns the present texts of the files that the user sees.
pub fn texts(workspace: &Memory) -> BTreeMap<String, String> {
    let view = workspace.view(Origin::User).expect("access is on");
    let files = view.files().into_iter().map(|file| {
        let bytes = view.read(&file.path).expect("file is readable");
        let text = String::from_utf8_lossy(bytes).into_owned();
        (file.path, text)
    });
    files.collect()
}

pub fn text(workspace: &Memory, path: &str) -> String {
    texts(workspace).remove(path).expect("file exists")
}

/// Applies a command and returns the changed lines per file: `-` removed, `+`
/// added, each in their order.
pub fn lines(workspace: &mut Memory, json: &str) -> Vec<String> {
    let before = texts(workspace);
    apply(workspace, Origin::User, json).unwrap_or_else(|error| panic!("{error}\n{json}"));
    let after = texts(workspace);
    let mut found = Vec::new();
    for (path, new) in &after {
        let old = before.get(path).map_or("", String::as_str);
        if old == new {
            continue;
        }
        found.push(path.clone());
        found.extend(difference(old, new));
    }
    found
}

/// Returns the removed and the added lines, by the longest common subsequence.
fn difference(old: &str, new: &str) -> Vec<String> {
    let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let mut common = vec![vec![0; new.len() + 1]; old.len() + 1];
    for (i, a) in old.iter().enumerate().rev() {
        for (j, b) in new.iter().enumerate().rev() {
            common[i][j] = if a == b {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let (mut removed, mut added) = (Vec::new(), Vec::new());
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            (i, j) = (i + 1, j + 1);
        } else if j == new.len() || (i < old.len() && common[i + 1][j] >= common[i][j + 1]) {
            removed.push(format!("-{}", old[i]));
            i += 1;
        } else {
            added.push(format!("+{}", new[j]));
            j += 1;
        }
    }
    removed.into_iter().chain(added).collect()
}

#[track_caller]
pub fn assert_lines(workspace: &mut Memory, json: &str, expected: &[&str]) {
    let found = lines(workspace, json);
    assert_eq!(found, expected, "{json}\n{found:#?}");
}

#[track_caller]
pub fn assert_error(workspace: &mut Memory, json: &str, expected: &str) {
    let before = texts(workspace);
    let error = apply(workspace, Origin::User, json).expect_err(json);
    assert_eq!(error, expected, "{json}");
    assert_eq!(texts(workspace), before);
    assert_eq!(workspace.undo_steps().count(), 0);
}
