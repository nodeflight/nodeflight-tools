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
//! Edits and undos made from an outdated view.

mod support;

use nf_app::{Basis, Origin, Revision, Revisions, StepId};
use serde_json::{Value, json};
use support::{Memory, commands, flat, levels, open, open_for_ai, projects, texts};

/// Returns the revisions of every file that an AI client can read.
fn revisions(workspace: &Memory) -> Revisions {
    let view = workspace.view(Origin::Ai).expect("access is on");
    let files = view.files().into_iter().map(|file| {
        let revision = view.revision(&file.path).expect("file is visible");
        (file.path, revision)
    });
    files.collect()
}

fn edit(workspace: &mut Memory, revisions: &Revisions, batch: &Value) -> Result<StepId, String> {
    let batch = commands(&batch.to_string());
    let basis = Basis::Complete(revisions);
    let applied = workspace.apply_from(Origin::Ai, "Test", &batch, basis);
    applied.map_err(|error| error.to_string())?;
    let view = workspace.view(Origin::Ai).expect("access is on");
    let step = view.undo_steps().next().expect("edit is a step");
    Ok(step.id())
}

#[track_caller]
fn assert_refused(workspace: &mut Memory, revisions: &Revisions, batch: &Value, expected: &str) {
    let before = texts(workspace);
    assert_eq!(edit(workspace, revisions, batch), Err(expected.to_owned()));
    assert_eq!(texts(workspace), before, "{expected}");
}

#[test]
fn an_edit_needs_the_present_revision_of_each_file_that_it_addresses() {
    let lib = projects::project("bench-lib");
    let servo = projects::servo_wave();
    let levels = levels();
    let ai = "ai default=edit";
    let (hardware, peripheral) = {
        let servo = open_for_ai(&servo, "servo-wave.nfproj", ai);
        let view = servo.view(Origin::Ai).expect("access is on");
        let query = view.query();
        let answer = serde_json::to_value(query.peripherals()).expect("answer is JSON");
        let path = answer["in"].as_str().expect("project has a hardware file");
        (path.to_owned(), answer["peripheral"][0]["name"].clone())
    };
    let set = |name: &str| json!({"op": "set_value", "in": "a.nfvars", "name": name, "value": 8});
    let show = |name: &str| json!({"op": "set_shown", "in": "outer", "block": "i", "name": name, "shown": true});
    let own = [
        // The graph that `in` names, by its path and by its name.
        (
            "outer.nfgraph",
            json!({"op": "move_block", "in": "outer.nfgraph", "name": "i", "at": [1, 1]}),
        ),
        (
            "outer.nfgraph",
            json!({"op": "move_block", "in": "outer", "name": "i", "at": [1, 1]}),
        ),
        // The graph that has the port.
        (
            "sub/inner.nfgraph",
            json!({"op": "connect", "in": "outer", "block": "j", "input": "u", "from": "x"}),
        ),
        // The graph with the port beside a new label or tag.
        (
            "outer.nfgraph",
            json!({"op": "wires_to_label", "in": "outer", "from": "x", "name": "input"}),
        ),
        (
            "sub/inner.nfgraph",
            json!({"op": "wires_to_label", "in": "outer", "from": "i.y", "name": "both"}),
        ),
        (
            "outer.nfgraph",
            json!({"op": "add_label", "in": "outer", "name": "input", "from": "x", "at": [0, 0]}),
        ),
        // The files that decide on the place of a value, and on its param.
        (
            "a.nfvars",
            json!({"op": "set_value", "name": "two/j/k", "value": 8}),
        ),
        (
            "b.nfvars",
            json!({"op": "remove_value", "name": "one/gain"}),
        ),
        ("a.nfvars", set("one/gain")),
        ("top.nfgraph", set("one/gain")),
        ("outer.nfgraph", set("one/i/c")),
        ("sub/inner.nfgraph", set("one/i/c")),
        // The graph of the block, and the one that has the name.
        ("outer.nfgraph", show("c")),
        ("sub/inner.nfgraph", show("c")),
    ];
    let own = own.map(|(path, command)| (&levels, flat::NAME, path, command));
    let others = [
        (
            &lib,
            "bench-lib.nfproj",
            "lib/nf-wave/lowpass1.nfgraph",
            json!({"op": "connect", "in": "system.nfgraph", "block": "lp", "input": "in", "from": "gen.out", "side": "top"}),
        ),
        (
            &servo,
            "servo-wave.nfproj",
            hardware.as_str(),
            json!({"op": "rename_peripheral", "name": peripheral, "to": "other"}),
        ),
    ];
    for (files, name, path, command) in own.into_iter().chain(others) {
        let batch = json!([command]);
        let mut revisions = revisions(&open_for_ai(files, name, ai));
        let mut files = files.clone();
        let text = files.get_mut(path).expect("file exists");
        text.extend(b"// Changed\n");
        let mut workspace = open_for_ai(&files, name, ai);
        let expected = format!("[conflict error]: Changed file {path}, read it again");
        assert_refused(&mut workspace, &revisions, &batch, &expected);
        revisions.remove(path);
        let expected = format!("[edit error]: Missing revision of {path}");
        assert_refused(&mut workspace, &revisions, &batch, &expected);
        let present = workspace
            .view(Origin::Ai)
            .expect("access is on")
            .revision(path);
        revisions.insert(path.to_owned(), present.expect("file is visible"));
        edit(&mut workspace, &revisions, &batch).unwrap_or_else(|e| panic!("{path}: {e}"));
    }
}

#[test]
fn other_files_need_no_revision() {
    let mut workspace = open_for_ai(&levels(), flat::NAME, "ai default=edit");
    let all = revisions(&workspace);
    let of = |paths: &[&str]| -> Revisions {
        let paths = paths.iter().map(|path| ((*path).to_owned(), all[*path]));
        paths.collect()
    };
    // The values follow the name.
    let rename = json!([{"op": "rename_block", "in": "top.nfgraph", "name": "one", "to": "first"}]);
    edit(&mut workspace, &of(&["top.nfgraph"]), &rename).expect("one file is named");
    assert!(support::text(&workspace, "a.nfvars").contains("first/gain"));
    // A file that is given is checked although no command addresses it.
    let step = json!([{"op": "move_block", "in": "outer", "name": "i", "at": [1, 1]}]);
    let given = of(&["outer.nfgraph", "a.nfvars"]);
    let expected = "[conflict error]: Changed file a.nfvars, read it again";
    assert_refused(&mut workspace, &given, &step, expected);
    // A file of the batch itself has none.
    let batch = json!([
        {"op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "part", "graph": "part"},
        {"op": "set_graph_doc", "in": "part", "doc": "New"},
    ]);
    edit(&mut workspace, &of(&["outer.nfgraph"]), &batch).expect("graph is new");
    // A new graph is no item of the project file yet. A given revision counts.
    let given = of(&["flat.nfproj"]);
    let batch = json!([{"op": "add_graph", "name": "empty"}]);
    let expected = "[conflict error]: Changed file flat.nfproj, read it again";
    assert_refused(&mut workspace, &given, &batch, expected);
    edit(&mut workspace, &Revisions::new(), &batch).expect("name is free");
}

/// The end of a batch looks up the sources of its wires.
#[test]
fn the_source_of_a_wire_addresses_the_graph_of_its_block() {
    let files = projects::project("bench-lib");
    let mut workspace = open_for_ai(&files, "bench-lib.nfproj", "ai default=edit");
    let mut revisions = revisions(&workspace);
    revisions.remove("lib/nf-wave/lowpass1.nfgraph");
    let batch = json!([
        {"op": "move_block", "in": "system.nfgraph", "name": "lp", "at": [1, 1]},
        {"op": "connect", "in": "system.nfgraph", "block": "filt", "input": "in", "from": "lp.out"},
        {"op": "move_block", "in": "system.nfgraph", "name": "lp", "at": [2, 1]},
    ]);
    let expected = "[edit error]: Missing revision of lib/nf-wave/lowpass1.nfgraph, command 1";
    assert_refused(&mut workspace, &revisions, &batch, expected);
}

/// The name leads to another item than the one that the client has read.
#[test]
fn a_name_that_moved_to_another_item_is_refused() {
    let mut workspace = open_for_ai(&levels(), flat::NAME, "ai default=edit");
    let old = revisions(&workspace);
    let swap = json!([
        {"op": "rename_block", "in": "top.nfgraph", "name": "one", "to": "other"},
        {"op": "rename_block", "in": "top.nfgraph", "name": "two", "to": "one"},
    ]);
    let swap = commands(&swap.to_string());
    let applied = workspace.apply(Origin::User, "Swap", &swap);
    applied.expect("names are free");
    let mut graph = old.clone();
    graph.retain(|path, _| path == "top.nfgraph");
    let expected = "[conflict error]: Changed file top.nfgraph, read it again";
    for command in [
        json!({"op": "move_block", "in": "top.nfgraph", "name": "one", "at": [1, 1]}),
        json!({"op": "remove_block", "in": "top.nfgraph", "name": "one"}),
    ] {
        assert_refused(&mut workspace, &graph, &json!([command]), expected);
    }
    // The present variables files are not enough for the name of a param.
    let mut variables = revisions(&workspace);
    variables.remove("top.nfgraph");
    let value = json!([{"op": "set_value", "name": "one/gain", "value": 8}]);
    let expected = "[edit error]: Missing revision of top.nfgraph";
    assert_refused(&mut workspace, &variables, &value, expected);
}

#[test]
fn the_revisions_after_an_edit_are_those_of_the_next_one() {
    let mut workspace = open_for_ai(&levels(), flat::NAME, "ai default=edit");
    let old = revisions(&workspace);
    let step = |x: i32| json!([{"op": "move_block", "in": "outer", "name": "i", "at": [x, 0]}]);
    let first = edit(&mut workspace, &old, &step(1)).expect("view is present");
    let new = revisions(&workspace);
    let second = edit(&mut workspace, &new, &step(2)).expect("view is present");
    let expected = "[conflict error]: Changed file outer.nfgraph, read it again";
    assert_refused(&mut workspace, &new, &step(3), expected);
    // An undo brings the bytes back, and so the revisions.
    let undone = workspace.undo_step(Origin::Ai, second);
    undone.expect("step is the last one");
    assert_eq!(revisions(&workspace), new);
    let undone = workspace.undo_step(Origin::Ai, first);
    undone.expect("step is the last one");
    assert_eq!(revisions(&workspace), old);
}

#[test]
fn a_hidden_file_has_no_revision() {
    let ai = "ai default=edit { level \"sub\" off; }";
    let mut workspace = open_for_ai(&levels(), flat::NAME, ai);
    let step = json!([{"op": "move_block", "in": "outer", "name": "i", "at": [1, 1]}]);
    let whole = open(&levels(), flat::NAME);
    let right = whole
        .view(Origin::User)
        .expect("access is on")
        .revision("sub/inner.nfgraph");
    let right = right.expect("user reads all files");
    let wrong = Revision::parse("000000000000").expect("text is a revision");
    for path in ["sub/inner.nfgraph", "sub/none.nfgraph", "/etc/passwd"] {
        for revision in [right, wrong] {
            let mut revisions = revisions(&workspace);
            revisions.insert(path.to_owned(), revision);
            let expected = format!("[access error]: Unknown file {path}");
            assert_refused(&mut workspace, &revisions, &step, &expected);
        }
    }
    // The answers have none either.
    let view = workspace.view(Origin::Ai).expect("access is on");
    let query = view.query();
    let graph = query.graph(Some("outer")).expect("graph is visible");
    let paths: Vec<_> = graph.revision.keys().collect();
    assert_eq!(paths, ["outer.nfgraph"]);
    let params = query.params();
    let paths: Vec<_> = params.revision.keys().collect();
    assert_eq!(
        paths,
        ["a.nfvars", "b.nfvars", "outer.nfgraph", "top.nfgraph"]
    );
}

#[test]
fn an_undo_names_its_step() {
    let mut w = open_for_ai(&levels(), flat::NAME, "ai default=edit");
    let step = |x: i32| json!([{"op": "move_block", "in": "outer", "name": "i", "at": [x, 0]}]);
    let present = revisions(&w);
    let first = edit(&mut w, &present, &step(1)).expect("view is present");
    let present = revisions(&w);
    let second = edit(&mut w, &present, &step(2)).expect("view is present");
    let undo = |w: &mut Memory, id| {
        let before = texts(w);
        let result = w.undo_step(Origin::Ai, id);
        let result = result.map(|_| ()).map_err(|error| error.to_string());
        assert_eq!(result.is_err(), texts(w) == before);
        result
    };
    let blocked = |id| {
        Err(format!(
            "[history error]: Cannot undo step {id}, other step first"
        ))
    };
    let unknown = |id| Err(format!("[history error]: Unknown step {id} to undo"));
    assert_eq!(undo(&mut w, first), blocked(first));
    assert_eq!(undo(&mut w, second), Ok(()));
    // The client asks again, since it did not get the first answer.
    assert_eq!(undo(&mut w, second), unknown(second));
    let error = w.redo_step(Origin::Ai, first).map_err(|e| e.to_string());
    let expected = format!("[history error]: Unknown step {first} to redo");
    assert_eq!(error.err(), Some(expected));
    w.redo_step(Origin::Ai, second).expect("step is the next");
    // The step of the user is on top, and its identifier stays unknown.
    let user = commands(&step(3).to_string());
    let applied = w.apply(Origin::User, "User", &user);
    applied.expect("user may edit");
    assert_eq!(undo(&mut w, second), blocked(second));
    let id = w.undo_steps().next().expect("edit is a step").id();
    assert_eq!(undo(&mut w, id), unknown(id));
    let view = w.view(Origin::Ai).expect("access is on");
    let query = view.query();
    let steps = serde_json::to_value(query.steps()).expect("answer is JSON");
    let item = |id: StepId| json!({"step": id, "label": "Test", "changed": ["outer.nfgraph"]});
    let expected = json!({"undo": [item(second), item(first)], "redo": []});
    assert_eq!(steps, expected);
}

#[test]
fn equal_changes_are_different_steps() {
    let mut w = open_for_ai(&levels(), flat::NAME, "ai default=edit");
    let mut ids = Vec::new();
    for x in [1, 2, 1, 2, 1] {
        let present = revisions(&w);
        let step = json!([{"op": "move_block", "in": "outer", "name": "i", "at": [x, 0]}]);
        let id = edit(&mut w, &present, &step).expect("view is present");
        ids.push(id.to_string());
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 5);
}
