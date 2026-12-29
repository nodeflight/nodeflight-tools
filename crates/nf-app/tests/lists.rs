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

//! Commands on blocks with a list of inputs.

mod support;

use nf_app::{Basis, Origin};
use nf_core::model::{Named, Point};
use support::common::lists;
use support::{Files, Memory, assert_error, assert_lines, flat, open, selection, text};

const TOP: &str = "top.nfgraph";

/// Returns a project with inputs that are not in the order of their names.
fn files() -> Files {
    lists::files(
        "block x module=total { at 0 0; arg s=fast; input gyro from=\"time.t\"; input c from=\"time.t\"; input a from=\"time.t\"; }
block y module=all { at 0 0; arg s=fast; input a param=on; }
",
    )
}

fn workspace() -> Memory {
    open(&files(), flat::NAME)
}

fn command(op: &str, more: &str) -> String {
    format!(r#"{{"op": "{op}", "in": "{TOP}", "block": "x", {more}}}"#)
}

/// Returns the names of the inputs of a block in the order of the file.
fn inputs(workspace: &Memory, path: &str, block: &str) -> Vec<String> {
    let project = workspace.snapshot().expect("project loads");
    let (_, graph) = project.graph(path).expect("graph exists");
    let blocks = graph.blocks.iter();
    let mut blocks = blocks.filter(|own| own.name() == block);
    let block = blocks.next().expect("block exists");
    block.input_names().map(str::to_owned).collect()
}

#[test]
fn a_new_input_comes_last() {
    let mut workspace = workspace();
    let before = text(&workspace, TOP);
    let connect = command("connect", r#""input": "b", "from": "time.t""#);
    support::lines(&mut workspace, &connect);
    let bind = command("bind_input", r#""input": "aa", "param": "level""#);
    assert_lines(&mut workspace, &bind, &[TOP, "+    input aa param=level"]);
    assert_eq!(inputs(&workspace, TOP, "x"), ["gyro", "c", "a", "b", "aa"]);
    // A change of a present input keeps its place.
    let bind = command("bind_input", r#""input": "c", "param": "level""#);
    support::lines(&mut workspace, &bind);
    let side = command("set_input_side", r#""input": "gyro", "side": "top""#);
    support::lines(&mut workspace, &side);
    assert_eq!(inputs(&workspace, TOP, "x"), ["gyro", "c", "a", "b", "aa"]);
    for _ in 0..4 {
        workspace.undo(Origin::User).expect("step can be undone");
    }
    assert_eq!(text(&workspace, TOP), before);
}

#[test]
fn a_removal_keeps_the_names_of_the_others() {
    let mut workspace = workspace();
    let disconnect = command("disconnect", r#""input": "c""#);
    support::lines(&mut workspace, &disconnect);
    assert_eq!(inputs(&workspace, TOP, "x"), ["gyro", "a"]);
    // The last input of a list of one or more can go as well.
    let last = r#"{"op": "disconnect", "in": "top.nfgraph", "block": "y", "input": "a"}"#;
    support::lines(&mut workspace, last);
    assert_eq!(inputs(&workspace, TOP, "y"), [""; 0]);
}

#[test]
fn the_name_of_another_argument_is_no_input() {
    let mut workspace = workspace();
    for json in [
        command("connect", r#""input": "s", "from": "time.t""#),
        command("bind_input", r#""input": "s", "param": "level""#),
    ] {
        let expected = "[edit error]: Unknown input s of total";
        assert_error(&mut workspace, &json, expected);
    }
}

#[test]
fn a_copy_keeps_the_order() {
    let mut workspace = workspace();
    let project = workspace.snapshot().expect("project loads");
    let copying = project.copy(TOP, &selection(["x", "time"], []));
    let copy = copying.expect("items exist").copy;
    let paste = project.paste(TOP, &copy, Point { x: 0, y: 400 });
    let paste = paste.expect("graph takes the copy");
    let basis = Basis::Complete(&paste.revisions);
    let applied = workspace.apply_from(Origin::User, "Paste", &paste.commands, basis);
    applied.expect("commands apply");
    let project = workspace.snapshot().expect("project loads");
    let (_, graph) = project.graph(TOP).expect("graph exists");
    let new = graph.blocks.iter().map(Named::name);
    let new = new.filter(|name| name.starts_with('x') && *name != "x");
    let new: Vec<_> = new.collect();
    assert_eq!(new.len(), 1);
    assert_eq!(inputs(&workspace, TOP, new[0]), ["gyro", "c", "a"]);
}

#[test]
fn a_subsystem_and_a_new_name_keep_the_inputs() {
    let mut workspace = workspace();
    let rename = r#"{"op": "rename_block", "in": "top.nfgraph", "name": "x", "to": "z"}"#;
    support::lines(&mut workspace, rename);
    let json = r#"{"op": "create_subsystem", "in": "top.nfgraph", "blocks": ["z"], "name": "sub", "graph": "sub"}"#;
    support::lines(&mut workspace, json);
    assert_eq!(inputs(&workspace, "sub.nfgraph", "z"), ["gyro", "c", "a"]);
}

#[test]
fn a_query_has_the_least_number() {
    let workspace = workspace();
    let view = workspace.view(Origin::User).expect("access is on");
    for (module, expected) in [("total", 0), ("all", 1)] {
        let answer = view.query().module(module).expect("module exists");
        let json = serde_json::to_value(&answer).expect("answer has a JSON form");
        let argument = &json["arg"][1];
        assert_eq!(argument["name"], "in");
        assert_eq!(argument["list"], expected, "{json:#}");
        assert!(argument.get("optional").is_none(), "{json:#}");
    }
}
