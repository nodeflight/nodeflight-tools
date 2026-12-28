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

//! Labels in the commands that read and write graphs.

mod common;

use std::fs;
use std::path::Path;

use common::{edit, project, run, text};
use nf_core::compile::compile;
use nf_core::model::LoadedProject;

/// Runs a command and expects `code` without messages. Returns stdout.
#[track_caller]
fn output(arguments: &[&str], code: i32) -> String {
    let (found, out, err) = run(arguments, "");
    assert_eq!((found, err.as_str()), (Some(code), ""), "{arguments:?}");
    out
}

fn build(root: &Path) -> Vec<(String, Vec<u8>)> {
    let project = LoadedProject::open(&root.join("bench.nfproj"));
    let compiled = project.and_then(|project| compile(&project));
    let files = compiled
        .unwrap_or_else(|errors| panic!("{errors:#?}"))
        .files;
    // The manifest has the digests of the sources.
    let netlists = files
        .into_iter()
        .filter(|file| file.name.ends_with(".nfnet"));
    netlists.map(|file| (file.name, file.bytes)).collect()
}

/// Puts a label in place of the wires from `lp`.
fn add_label(root: &Path) {
    let batch =
        r#"[{"op": "wires_to_label", "in": "system.nfgraph", "from": "lp.out", "name": "low"}]"#;
    let (code, _, err) = run(&["edit", text(&root.join("bench.nfproj")), "-"], batch);
    assert_eq!(code, Some(0), "{err}");
}

#[test]
fn a_label_keeps_check_format_and_netlist() {
    let (direct, labelled) = (
        project("labels-direct", "bench"),
        project("labels-check", "bench"),
    );
    add_label(&labelled);
    let graph = labelled.join("system.nfgraph");
    let content = fs::read_to_string(&graph).expect("graph is readable");
    assert!(
        content.contains("\nlabel low from=\"lp.out\" {"),
        "{content}"
    );
    assert_eq!(output(&["fmt", "--check", text(&graph)], 0), "");
    // `import` reads the netlist, which has no trace of the label.
    assert_eq!(build(&labelled), build(&direct));

    // A finding names the source of the label.
    let headlines = |root: &Path| -> Vec<String> {
        let (code, _, err) = run(&["check", text(&root.join("bench.nfproj"))], "");
        // The project has a warning.
        assert_eq!(code, Some(1), "{err}");
        let headline = |line: &str| {
            let (_, headline) = line.split_once(": ").expect("line has a place");
            headline.to_owned()
        };
        err.lines().map(headline).collect()
    };
    let found = headlines(&labelled);
    assert!(!found.is_empty());
    assert_eq!(found, headlines(&direct));
}

#[test]
fn a_new_label_is_a_change_of_the_layout() {
    let (old, new) = (
        project("labels-old", "bench"),
        project("labels-new", "bench"),
    );
    add_label(&new);
    let paths = |file: &str| [old.join(file), new.join(file)];
    let [first, second] = paths("bench.nfproj");
    let projects = [text(&first), text(&second)];
    let arguments = ["diff", projects[0], projects[1]];
    assert_eq!(output(&arguments, 0), "top: layout: only layout changed\n");
    let found = output(&["diff", "--layout", projects[0], projects[1]], 0);
    for line in [
        "top: layout label low: added lp.out\n",
        "top: layout lp_err.neg from: lp.out -> low.",
        "top: layout filt.in from: lp.out -> low.",
    ] {
        assert!(found.contains(line), "{line}\n{found}");
    }

    let [_, graph] = paths("system.nfgraph");
    let renamed = new.join("renamed.nfgraph");
    let content = fs::read_to_string(&graph).expect("graph is readable");
    let content = content
        .replace("label low ", "label slow_sine ")
        .replace("\"low.", "\"slow_sine.");
    fs::write(&renamed, content).expect("graph is written");
    let arguments = ["diff", "--layout", text(&graph), text(&renamed)];
    assert_eq!(
        output(&arguments, 0),
        "layout label low: renamed to slow_sine\n"
    );
    // Another source changes the netlist.
    edit(
        &renamed,
        "label slow_sine from=\"lp.out\"",
        "label slow_sine from=\"gen.out\"",
    );
    let found = output(&arguments, 1);
    assert!(found.contains("lp_err.neg: lp.out -> gen.out\n"), "{found}");
}

#[test]
fn a_drawing_has_the_label_and_its_tags() {
    let root = project("labels-render", "bench");
    add_label(&root);
    let svg = output(&["render", text(&root.join("bench.nfproj"))], 0);
    let graph = fs::read_to_string(root.join("system.nfgraph")).expect("graph is readable");
    let tags = graph.matches("\n    tag ").count();
    assert!(tags >= 2, "{graph}");
    assert_eq!(svg.matches(">low</text>").count(), 1 + tags, "{svg}");
}
