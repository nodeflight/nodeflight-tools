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
//! Sessions with the real `nfmcp`.

mod client;

use std::fs;
use std::process::{Command, Stdio};

use client::{Client, GRAPH, NAME, Project};
use nf_core::digest::Digest;
use serde_json::{Value, json};

const EDIT: &str = "ai default=edit";

/// Tools with a call that has an answer on `bench-lib`, without those that
/// change the project.
fn readers() -> Vec<(&'static str, Value)> {
    vec![
        ("get_project", json!({})),
        ("get_graph", json!({"graph": "wave/lowpass1"})),
        ("get_block", json!({"graph": GRAPH, "block": "lp"})),
        ("get_params", json!({})),
        ("get_peripherals", json!({})),
        ("get_catalog", json!({})),
        ("get_module", json!({"module": "sub_f"})),
        ("get_chip", json!({"instance": "spi1"})),
        ("get_chip", json!({})),
        ("get_diagnostics", json!({})),
        ("get_steps", json!({})),
        ("read_file", json!({"path": GRAPH})),
        ("render_graph", json!({})),
        ("check_build", json!({})),
        ("get_command_schema", json!({"op": ["connect"]})),
        ("preview_commands", json!({"commands": [], "revision": {}})),
    ]
}

fn move_lp(x: i32) -> Value {
    json!([{"op": "move_block", "in": GRAPH, "name": "lp", "at": [x, 50]}])
}

#[test]
fn the_tools_are_listed_with_schemas_and_annotations() {
    let project = Project::new("list", EDIT);
    let mut client = Client::new(&project, "read");
    let tools = client.tools();
    let mut names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    names.sort_unstable();
    let mut expected: Vec<&str> = readers().iter().map(|(name, _)| *name).collect();
    expected.extend(["apply_commands", "undo", "redo"]);
    expected.sort_unstable();
    expected.dedup();
    assert_eq!(names, expected);
    for tool in &tools {
        let name = tool["name"].as_str().expect("tool has a name");
        assert!(tool["description"].is_string(), "{name}");
        assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false, "{name}");
        // Clients refuse a choice at the top of a schema.
        for keyword in ["oneOf", "anyOf", "allOf"] {
            assert_eq!(tool["inputSchema"].get(keyword), None, "{name}");
        }
        let is_reader = readers().iter().any(|(reader, _)| *reader == name);
        assert_eq!(tool["annotations"]["readOnlyHint"], is_reader, "{name}");
        if !is_reader {
            assert_eq!(tool["annotations"]["destructiveHint"], true, "{name}");
        }
        assert_eq!(tool["annotations"]["openWorldHint"], false, "{name}");
    }
    // The list is in the context of each session.
    let size = Value::from(tools).to_string().len();
    assert!(size < 12_000, "{size} bytes");
}

#[test]
fn a_client_edits_the_project() {
    let project = Project::new(
        "edit",
        "ai default=read { level \"system.nfgraph\" edit; level \"variables.nfvars\" edit; }",
    );
    let before = project.tree();
    let mut client = Client::new(&project, "edit");
    let graph = client.ask("get_graph", &json!({}));
    let params = client.ask("get_params", &json!({"below": "lp"}));
    assert_eq!(params["param"].as_array().map(Vec::len), Some(1));
    let mut revision = graph["revision"].clone();
    revision["variables.nfvars"] = params["revision"]["variables.nfvars"].clone();
    let batch = json!([
        {"op": "add_block", "in": GRAPH, "name": "half", "module": "mul_f", "at": [440, 200],
         "arg": {"schedule": "slow"}, "input": {"a": {"from": "lp.out"}, "b": {"param": "factor"}}},
        {"op": "add_param", "in": GRAPH, "name": "factor", "type": "float", "quantity": "1", "default": 0.5},
        {"op": "connect", "in": GRAPH, "block": "filt", "input": "in", "from": "half.out"},
        {"op": "set_value", "name": "lp/gain", "value": 12.5},
    ]);
    let arguments = json!({"commands": batch, "revision": revision});
    let preview = client.ask("preview_commands", &arguments);
    let changes = &preview["file"][1];
    assert_eq!(
        *changes,
        json!({"path": "variables.nfvars", "change": ["value lp/gain: 10.0 -> 12.5"]})
    );
    assert_eq!(project.tree(), before);

    let first = client.apply(&batch, &revision).expect("files may change");
    assert_eq!(first["changed"], json!([GRAPH, "variables.nfvars"]));
    assert_eq!(first["diagnostic"], preview["diagnostic"]);
    // The client knows the content of the files that it has read.
    let paths = |revisions: &Value| {
        let revisions = revisions.as_object().expect("revisions are a map");
        revisions.keys().cloned().collect::<Vec<_>>()
    };
    assert_eq!(paths(&first["revision"]), paths(&revision));
    // The files on the disk are those of the answers.
    assert!(
        project
            .read("variables.nfvars")
            .contains("value \"lp/gain\" 12.5")
    );
    let compiled = project.compile();
    let build = client.ask("check_build", &json!({}));
    let output = build["output"].as_array().expect("project compiles");
    assert_eq!(output.len(), compiled.files.len());
    for (listed, file) in output.iter().zip(&compiled.files) {
        assert_eq!(listed["name"], file.name.as_str());
        assert_eq!(listed["sha256"], Digest::of(&file.bytes).to_string());
    }
    let place = client.call("read_file", &json!({"path": GRAPH, "line": 2, "count": 1}));
    let place = place.expect("file is readable");
    assert_eq!(place[1], "nodeflight-graph version=1\n");
    let place: Value = serde_json::from_str(&place[0]).expect("block is JSON");
    assert_eq!(place["revision"], first["revision"][GRAPH]);

    // The next edit needs no further read.
    let after = project.tree();
    let second = client.apply(&move_lp(250), &first["revision"]);
    let second = second.expect("revisions are present");
    let none = client
        .apply(&move_lp(250), &second["revision"])
        .expect("edit has no effect");
    assert_eq!((none.get("step"), none.get("changed")), (None, None));
    let steps = client.ask("get_steps", &json!({}));
    assert_eq!(steps["undo"].as_array().map(Vec::len), Some(2));

    let undo = |step: &Value| json!({"step": step["step"]});
    let error = client
        .call("undo", &undo(&first))
        .expect_err("another step is the last");
    assert!(error.ends_with(", other step first"), "{error}");
    client.ask("undo", &undo(&second));
    assert_eq!(project.tree(), after);
    client.ask("undo", &undo(&first));
    assert_eq!(project.tree(), before);
    let redone = client.ask("redo", &undo(&first));
    assert_eq!(redone["changed"], first["changed"]);
    assert_eq!(project.tree(), after);
    assert_eq!(client.close(), (Some(0), String::new()));
}

#[test]
fn a_client_works_with_labels() {
    let project = Project::new("labels", EDIT);
    let before = project.tree();
    let netlist = |project: &Project| -> Vec<_> {
        let files = project.compile().files.into_iter();
        let files = files.filter(|file| file.name.ends_with(".nfnet"));
        files.map(|file| file.bytes).collect()
    };
    let direct = netlist(&project);
    let mut client = Client::new(&project, "edit");
    let revision = client.revisions();
    let batch = json!([
        {"op": "wires_to_label", "in": GRAPH, "from": "gen.out", "name": "sine_gen"},
        {"op": "add_tag", "in": GRAPH, "label": "sine_gen", "name": "spare", "at": [0, 500]},
    ]);
    let arguments = json!({"commands": batch, "revision": revision});
    let preview = client.ask("preview_commands", &arguments);
    assert_eq!(preview["file"][0]["path"], GRAPH);
    let changes = preview["file"][0]["change"].as_array();
    let changes = changes.expect("file has changes");
    // The meaning is the same, so every line is one of the layout.
    let is_layout = |line: &Value| line.as_str().is_some_and(|l| l.starts_with("layout "));
    assert!(changes.iter().all(is_layout), "{preview}");
    assert!(
        changes.contains(&json!("layout label sine_gen: added gen.out")),
        "{preview}"
    );
    assert_eq!(project.tree(), before);
    let first = client.apply(&batch, &revision).expect("files may change");
    assert_eq!(netlist(&project), direct);

    let fields = json!({"fields": ["label", "reader"]});
    let graph = client.ask("get_graph", &fields);
    assert_eq!(graph["label"][0]["from"], "gen.out");
    let readers = graph["reader"]["sine_gen"].as_object();
    let readers = readers.expect("label has readers").clone();
    assert!(!readers.contains_key("spare"), "{graph}");
    // An edit from the state before the label is refused.
    let rename = json!([{"op": "rename_label", "in": GRAPH, "name": "sine_gen", "to": "wave"}]);
    let error = format!("[conflict error]: Changed file {GRAPH}, read it again");
    assert_eq!(client.apply(&rename, &revision), Err(error));
    let second = client.apply(&rename, &first["revision"]);
    let second = second.expect("revisions are present");
    let graph = client.ask("get_graph", &fields);
    assert_eq!(graph["reader"]["wave"], Value::Object(readers));

    let remove = json!([{"op": "remove_label", "in": GRAPH, "name": "wave"}]);
    let third = client.apply(&remove, &second["revision"]);
    let third = third.expect("no outport reads the label");
    assert_eq!(client.ask("get_graph", &fields).get("label"), None);
    for step in [&third, &second, &first] {
        client.ask("undo", &json!({"step": step["step"]}));
    }
    assert_eq!(project.tree(), before);
    assert_eq!(client.close(), (Some(0), String::new()));
}

#[test]
fn a_client_edits_the_stages() {
    // `filt` has a schedule of its own, which goes to another stage with it.
    let mut files = client::common::projects::project("bench-lib");
    for (from, to) in [
        (
            "block filt module=print_f {\n    at 440 50\n    arg schedule=slow",
            "block filt module=print_f {\n    at 440 50\n    arg schedule=view",
        ),
        (
            "schedule slow priority=2\n",
            "schedule slow priority=2\nschedule view priority=1\n",
        ),
        (
            "block slow_src ",
            "block view_src module=sch_decim {\n    at 360 200\n    arg schedule_in=fast schedule_out=view decimation_factor=10\n}\nblock slow_src ",
        ),
    ] {
        client::common::projects::edit(&mut files, GRAPH, from, to);
    }
    let project = Project::with("stages", EDIT, files);
    let before = project.tree();
    let mut client = Client::new(&project, "edit");
    let revision = client.revisions();
    let add = json!([{"op": "add_stage", "name": "view", "blocks": ["filt", "view_src"]}]);
    // The names of the blocks depend on the top graph.
    let mut partial = revision.clone();
    let files = partial.as_object_mut().expect("revisions are a map");
    files.remove(GRAPH).expect("top graph has a revision");
    assert_eq!(
        client.apply(&add, &partial),
        Err(format!("[edit error]: Missing revision of {GRAPH}"))
    );
    let added = client.apply(&add, &revision).expect("stage is new");
    assert_eq!(added["changed"], json!([NAME]));
    let with_stage = project.tree();
    let stages = client.ask("get_project", &json!({}))["output"]["stage"].clone();
    let names: Vec<&str> = stages
        .as_array()
        .expect("stages are a list")
        .iter()
        .filter_map(|stage| stage["name"].as_str())
        .collect();
    assert_eq!(names, ["bench_lib", "view"]);
    assert_eq!(stages[1]["include"], json!(["filt", "view_src"]));
    let compiled = project.compile();
    assert!(compiled.files.iter().any(|file| file.name == "view.nfnet"));

    let remove = |choice: Value| {
        let mut command = json!({"op": "remove_stage", "name": "view"});
        let fields = command.as_object_mut().expect("command is a map");
        fields.extend(choice.as_object().expect("choice is a map").clone());
        json!([command])
    };
    for (choice, expected) in [
        (json!({}), "Missing target for blocks of stage view"),
        (
            json!({"delete": []}),
            "Missing block filt in delete, in stage view",
        ),
    ] {
        assert_eq!(
            client.apply(&remove(choice), &added["revision"]),
            Err(format!("[edit error]: {expected}"))
        );
        assert_eq!(project.tree(), with_stage);
    }
    let undo = |step: &Value| json!({"step": step["step"]});
    let deleted = client
        .apply(
            &remove(json!({"delete": ["filt", "view_src"]})),
            &added["revision"],
        )
        .expect("list is complete");
    assert!(!project.read(GRAPH).contains("block filt "));
    client.ask("undo", &undo(&deleted));
    assert_eq!(project.tree(), with_stage);
    let merged = client
        .apply(&remove(json!({"into": "bench_lib"})), &added["revision"])
        .expect("stage exists");
    assert!(!project.read(NAME).contains("view"));
    assert!(project.read(GRAPH).contains("block filt "));
    client.ask("undo", &undo(&merged));
    client.ask("undo", &undo(&added));
    assert_eq!(project.tree(), before);
    assert_eq!(client.close(), (Some(0), String::new()));
}

/// The level of each file, and the consent of the user, apply on their own.
#[test]
fn an_edit_beyond_the_access_changes_nothing() {
    let digest = Digest::of(&client::common::projects::project("bench-lib")[GRAPH]);
    let lock = format!(
        "ai default=edit {{ level \"{GRAPH}\" read; lock \"{GRAPH}\" sha256=\"{digest}\"; }}"
    );
    let value = json!([{"op": "set_value", "name": "lp/gain", "value": 1}]);
    let library =
        json!([{"op": "set_graph_doc", "in": "lib/nf-wave/lowpass1.nfgraph", "doc": "x"}]);
    let rename = json!([{"op": "rename_block", "in": GRAPH, "name": "lp", "to": "low"}]);
    let outside = |path: &str| json!([{"op": "create_subsystem", "in": GRAPH, "blocks": ["lp"], "name": "part", "graph": "part", "path": path}]);
    for (index, (access, ai, batch, expected)) in [
        (
            "read",
            EDIT,
            move_lp(1),
            "[access error]: Cannot change system.nfgraph, level read",
        ),
        (
            "edit",
            "ai default=read",
            move_lp(1),
            "[access error]: Cannot change system.nfgraph, level read",
        ),
        (
            "edit",
            "ai default=edit { level \"variables.nfvars\" read; }",
            value,
            "[access error]: Cannot change variables.nfvars, level read",
        ),
        // The rename changes the name of the value.
        (
            "edit",
            "ai default=edit { level \"variables.nfvars\" read; }",
            rename,
            "[access error]: Cannot change variables.nfvars, level read",
        ),
        (
            "edit",
            &lock,
            move_lp(1),
            "[access error]: Cannot change system.nfgraph, locked",
        ),
        (
            "edit",
            EDIT,
            library,
            "[edit error]: Cannot change lib/nf-wave/lowpass1.nfgraph, file of library wave",
        ),
        (
            "edit",
            EDIT,
            outside("../part.nfgraph"),
            "[json error]: Invalid path ../part.nfgraph",
        ),
        // Without a node, the level is `read`.
        (
            "edit",
            "",
            move_lp(1),
            "[access error]: Cannot change system.nfgraph, level read",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let project = Project::new(&format!("access-{index}"), ai);
        let before = project.tree();
        let mut client = Client::new(&project, access);
        let revision = client.revisions();
        for tool in ["preview_commands", "apply_commands"] {
            let mut arguments = json!({"commands": batch, "revision": revision});
            if tool == "apply_commands" {
                arguments["label"] = json!("Test");
            }
            let error = client.call(tool, &arguments).expect_err("edit is refused");
            assert_eq!(error, expected, "{ai} {batch}");
        }
        assert_eq!(project.tree(), before);
        for (tool, arguments) in readers() {
            let answer = client.call(tool, &arguments);
            match tool {
                "preview_commands" => assert_eq!(
                    answer,
                    Err("[edit error]: Missing command in batch".to_owned())
                ),
                _ => assert!(answer.is_ok(), "{tool} {answer:?}"),
            }
        }
        let step = json!({"step": "000000000000"});
        let error = client.call("undo", &step).expect_err("there is no step");
        let missing = "[history error]: Unknown step 000000000000 to undo";
        assert_eq!(error, missing);
    }
}

/// Takes the consent back while the server runs.
#[test]
fn a_change_of_the_ai_node_applies_to_the_next_call() {
    let project = Project::new("consent", EDIT);
    let mut client = Client::new(&project, "edit");
    let revision = client.revisions();
    let step = client.apply(&move_lp(1), &revision).expect("level is edit");
    project.edit(NAME, EDIT, "ai default=read");
    let revision = client.revisions();
    let read = "[access error]: Cannot change system.nfgraph, level read";
    let error = client
        .apply(&move_lp(2), &revision)
        .expect_err("level is read");
    assert!(error.starts_with(read), "{error}");
    let error = client.call("undo", &json!({"step": step["step"]}));
    assert!(error.is_err());
    // Without the node, the client still reads, its step included.
    project.edit(NAME, "ai default=read", "");
    let steps = client.ask("get_steps", &json!({}));
    assert_eq!(steps["undo"][0]["step"], step["step"]);
    assert_eq!(steps["undo"][0]["changed"], json!([GRAPH]));
    client.ask("get_graph", &json!({}));
    let revision = client.revisions();
    let error = client.apply(&move_lp(2), &revision);
    assert_eq!(error, Err(read.to_owned()));
}

#[test]
fn an_edit_from_an_outdated_view_changes_nothing() {
    let project = Project::new("outdated", EDIT);
    let mut client = Client::new(&project, "edit");
    let lowpass = "lib/nf-wave/lowpass1.nfgraph";
    let wire = json!([{"op": "connect", "in": GRAPH, "block": "lp", "input": "in", "from": "gen.out", "side": "top"}]);
    let value = json!([{"op": "set_value", "name": "lp/gain", "value": 1}]);
    let peripheral = json!([{"op": "rename_peripheral", "name": "bench_tim", "to": "tim"}]);
    for (path, batch) in [
        (GRAPH, move_lp(1)),
        (GRAPH, value.clone()),
        (lowpass, wire),
        (lowpass, value.clone()),
        ("variables.nfvars", value),
        ("bench.nfhw", peripheral),
        // No command is about the file, but the client has read it.
        (NAME, move_lp(1)),
    ] {
        let mut revision = client.revisions();
        let text = project.read(path);
        fs::write(project.path(path), format!("{text}// Changed\n")).expect("file is writable");
        let before = project.tree();
        let error = format!("[conflict error]: Changed file {path}, read it again");
        assert_eq!(client.apply(&batch, &revision), Err(error.clone()));
        let arguments = json!({"commands": batch, "revision": revision});
        assert_eq!(client.call("preview_commands", &arguments), Err(error));
        // Leaving out the revision is no way around it.
        revision
            .as_object_mut()
            .expect("revisions are a map")
            .remove(path);
        if path != NAME {
            let error = format!("[edit error]: Missing revision of {path}");
            assert_eq!(client.apply(&batch, &revision), Err(error));
        }
        assert_eq!(project.tree(), before);
        let present = client.revisions();
        client
            .apply(&batch, &present)
            .unwrap_or_else(|e| panic!("{path}: {e}"));
    }
}

/// An edit relies on the description of a module, such as the order of its
/// arguments.
#[test]
fn an_edit_from_an_outdated_module_changes_nothing() {
    let project = Project::new("module", EDIT);
    let mut client = Client::new(&project, "edit");
    let batch = json!([
        {"op": "move_block", "in": GRAPH, "name": "lp", "at": [1, 50]},
        {"op": "add_block", "in": GRAPH, "name": "sub", "module": "sub_f", "at": [0, 0]},
    ]);
    let module = client.ask("get_module", &json!({"module": "sub_f"}));
    let files = module["revision"].as_object().expect("module has a file");
    let [path] = &files.keys().collect::<Vec<_>>()[..] else {
        panic!("{module}");
    };
    let with = |mut revisions: Value, module: &Value| {
        revisions[path.as_str()] = module["revision"][path.as_str()].clone();
        revisions
    };

    // Another file of the catalog is no part of the description.
    let units = "catalog/units.nfunits";
    let text = project.read(units);
    fs::write(project.path(units), format!("{text}// Changed\n")).expect("file is writable");
    let revision = with(client.revisions(), &module);
    let arguments = json!({"commands": batch, "revision": revision});
    client
        .call("preview_commands", &arguments)
        .expect("module is the same");

    project.edit(path, "module sub_f {", "module sub_f { // Changed");
    let before = project.tree();
    let error = format!("[conflict error]: Changed file {path}, read it again");
    assert_eq!(client.apply(&batch, &revision), Err(error.clone()));
    assert_eq!(client.call("preview_commands", &arguments), Err(error));
    assert_eq!(project.tree(), before);

    let module = client.ask("get_module", &json!({"module": "sub_f"}));
    let revision = with(client.revisions(), &module);
    let answer = client
        .apply(&batch, &revision)
        .expect("module is read again");
    assert_eq!(answer["revision"][path.as_str()], revision[path.as_str()]);
}

/// The hardware file needs no revision for the name of a peripheral. The build
/// has the error.
#[test]
fn a_wrong_peripheral_is_an_error_of_the_build() {
    let project = Project::new("peripheral", EDIT);
    let mut client = Client::new(&project, "edit");
    let mut revision = client.revisions();
    let files = revision.as_object_mut().expect("revisions are a map");
    files
        .remove("bench.nfhw")
        .expect("client has read the file");
    let batch = json!([{"op": "set_arg", "in": GRAPH, "block": "fast_src", "arg": "timer", "value": "none"}]);
    let answer = client
        .apply(&batch, &revision)
        .expect("name is not checked");
    assert_eq!(answer["changed"], json!([GRAPH]));
    let diagnostics = answer["diagnostic"].as_array().expect("answer has a list");
    assert!(
        diagnostics.iter().any(|d| d["severity"] == "error"),
        "{answer}"
    );
    assert!(
        client
            .ask("check_build", &json!({}))
            .get("output")
            .is_none()
    );
}

/// A change on the disk is a step of the user, whichever files it has.
#[test]
fn a_change_of_another_file_keeps_a_client_from_undoing() {
    let project = Project::new("undo-other", EDIT);
    let mut client = Client::new(&project, "edit");
    let revision = client.revisions();
    let step = client.apply(&move_lp(1), &revision).expect("level is edit");
    let text = project.read("bench.nfhw");
    fs::write(project.path("bench.nfhw"), format!("{text}// Changed\n")).expect("file is writable");
    let id = step["step"].as_str().expect("edit is a step");
    let error = format!("[history error]: Cannot undo step {id}, other step first");
    assert_eq!(client.call("undo", &json!({"step": id})), Err(error));
}

/// The user or another client gives the name to another block.
#[test]
fn a_name_that_moved_is_not_edited() {
    let project = Project::new("renamed", EDIT);
    let mut client = Client::new(&project, "edit");
    let mut other = Client::new(&project, "edit");
    let revision = client.revisions();
    let swap = json!([
        {"op": "rename_block", "in": GRAPH, "name": "sine", "to": "old"},
        {"op": "rename_block", "in": GRAPH, "name": "filt", "to": "sine"},
    ]);
    other
        .apply(&swap, &revision)
        .expect("other client is first");
    let before = project.tree();
    let remove = json!([{"op": "remove_block", "in": GRAPH, "name": "sine"}]);
    let error = "[conflict error]: Changed file system.nfgraph, read it again".to_owned();
    assert_eq!(client.apply(&remove, &revision), Err(error));
    assert_eq!(project.tree(), before);
}

#[test]
fn an_undo_does_not_take_back_changes_of_others() {
    let project = Project::new("undo", EDIT);
    let mut client = Client::new(&project, "edit");
    let revision = client.revisions();
    let step = client.apply(&move_lp(1), &revision).expect("level is edit");
    project.edit(
        "variables.nfvars",
        "value \"lp/gain\" 10.0",
        "value \"lp/gain\" 11.0",
    );
    let before = project.tree();
    let id = step["step"].as_str().expect("edit is a step");
    let error = format!("[history error]: Cannot undo step {id}, other step first");
    assert_eq!(client.call("undo", &json!({"step": id})), Err(error));
    assert_eq!(project.tree(), before);
    // The steps of a server end with it.
    let mut other = Client::new(&project, "edit");
    let error = format!("[history error]: Unknown step {id} to undo");
    assert_eq!(other.call("undo", &json!({"step": id})), Err(error));
}

#[test]
fn a_project_file_that_is_gone_can_come_back() {
    let project = Project::new("gone", EDIT);
    let mut client = Client::new(&project, "edit");
    let revision = client.revisions();
    let text = project.read(NAME);
    let gone = "[project error]: Cannot read project";
    fs::remove_file(project.path(NAME)).expect("file exists");
    for (tool, arguments) in readers() {
        if !matches!(tool, "get_command_schema") {
            assert_eq!(
                client.call(tool, &arguments),
                Err(gone.to_owned()),
                "{tool}"
            );
        }
    }
    assert_eq!(client.apply(&move_lp(1), &revision), Err(gone.to_owned()));
    fs::write(project.path(NAME), &text).expect("file is writable");
    client
        .apply(&move_lp(1), &revision)
        .expect("project is back");
    // A project with errors has answers.
    project.edit(GRAPH, "schedule fast", "schedul fast");
    let found = client.ask("get_diagnostics", &json!({"severity": "error"}));
    assert_eq!(found["diagnostic"][0]["path"], GRAPH);
    let build = client.ask("check_build", &json!({}));
    assert_eq!(build.get("output"), None);
    let (code, stderr) = client.close();
    assert_eq!(code, Some(0));
    assert!(
        stderr
            .lines()
            .all(|line| line == "[io error]: Missing file bench-lib.nfproj"),
        "{stderr}"
    );
}

/// The client can tell the user what is wrong, and changes nothing meanwhile.
#[test]
fn a_client_reads_a_project_file_with_errors() {
    let project = Project::new("broken", EDIT);
    let mut client = Client::new(&project, "edit");
    let revision = client.revisions();
    let step = client.apply(&move_lp(1), &revision).expect("level is edit");
    project.edit(NAME, "name bench_lib", "tuning bench_lib");
    let before = project.tree();
    let found = client.ask("get_diagnostics", &json!({"severity": "error"}));
    let errors = found["diagnostic"].as_array().expect("answer has a list");
    let is_named = |error: &Value| error["headline"] == "Unknown node tuning";
    assert!(errors.iter().any(is_named), "{found}");
    let text = client.call("read_file", &json!({"path": NAME}));
    assert_eq!(text.expect("file is readable")[1], project.read(NAME));
    // The other inputs are those that the file names, and it cannot be parsed.
    let graph = client.call("read_file", &json!({"path": GRAPH}));
    assert_eq!(graph, Err(format!("[access error]: Unknown file {GRAPH}")));
    let build = client.ask("check_build", &json!({}));
    assert_eq!(build["diagnostic"], found["diagnostic"]);
    for (tool, arguments) in readers() {
        if !["preview_commands", "read_file"].contains(&tool)
            && let Err(error) = client.call(tool, &arguments)
        {
            assert!(!error.starts_with("[access error]"), "{tool}: {error}");
        }
    }
    let unknown = "[access error]: Cannot change project, levels unknown";
    let edit = json!({"commands": move_lp(2), "revision": {}});
    let preview = client.call("preview_commands", &edit);
    assert_eq!(preview, Err(unknown.to_owned()));
    assert_eq!(
        client.apply(&move_lp(2), &json!({})),
        Err(unknown.to_owned())
    );
    for tool in ["undo", "redo"] {
        let answer = client.call(tool, &json!({"step": step["step"]}));
        assert_eq!(answer, Err(unknown.to_owned()), "{tool}");
    }
    assert_eq!(project.tree(), before);
    assert_eq!(client.close(), (Some(0), String::new()));
}

#[test]
fn wrong_requests_have_errors() {
    let project = Project::new("requests", EDIT);
    let mut client = Client::new(&project, "edit");
    for (tool, arguments, expected) in [
        (
            "get_graph",
            json!({"name": "x"}),
            "[argument error]: Unknown field `name`, expected `graph` or `fields`",
        ),
        (
            "get_graph",
            json!({"graph": "none"}),
            "[query error]: Unknown graph none",
        ),
        (
            "get_project",
            json!({"path": "x"}),
            "[argument error]: Unknown field `path`, there are no fields",
        ),
        (
            "get_block",
            json!({"graph": GRAPH}),
            "[argument error]: Missing field `block`",
        ),
        (
            "get_diagnostics",
            json!({"path": "none"}),
            "[access error]: Unknown file none",
        ),
        (
            "read_file",
            json!({"path": "/etc/passwd"}),
            "[access error]: Unknown file /etc/passwd",
        ),
        (
            "read_file",
            json!({"path": "../project/system.nfgraph"}),
            "[access error]: Unknown file ../project/system.nfgraph",
        ),
        (
            "read_file",
            json!({"path": GRAPH, "line": 1000}),
            "[argument error]: Invalid line 1000, range 1 to 34",
        ),
        (
            "read_file",
            json!({"path": GRAPH, "line": 0}),
            "[argument error]: Invalid line 0, range 1 to 34",
        ),
        (
            "get_command_schema",
            json!({"op": ["none"]}),
            "[argument error]: Unknown command none",
        ),
        (
            "undo",
            json!({"step": "x"}),
            "[argument error]: Invalid step x",
        ),
        ("undo", json!({}), "[argument error]: Missing field `step`"),
        (
            "apply_commands",
            json!({"label": "x", "commands": move_lp(1)}),
            "[argument error]: Missing field `revision`",
        ),
        (
            "apply_commands",
            json!({"label": "x", "commands": move_lp(1), "revision": {}}),
            "[edit error]: Missing revision of system.nfgraph",
        ),
        (
            "apply_commands",
            json!({"label": "x", "commands": move_lp(1), "revision": {GRAPH: "1"}}),
            "[argument error]: Invalid revision 1",
        ),
        (
            "apply_commands",
            json!({"label": "x", "commands": [{"op": "move_block"}], "revision": {}}),
            "[json error]: Missing field `in`",
        ),
        (
            "apply_commands",
            json!({"label": " ", "commands": [], "revision": {}}),
            "[argument error]: Invalid label, expected one line of 1 to 100 characters",
        ),
        (
            "apply_commands",
            json!({"label": "a\nb", "commands": [], "revision": {}}),
            "[argument error]: Invalid label, expected one line of 1 to 100 characters",
        ),
        (
            "apply_commands",
            json!({"label": "a".repeat(101), "commands": [], "revision": {}}),
            "[argument error]: Invalid label, expected one line of 1 to 100 characters",
        ),
    ] {
        assert_eq!(
            client.call(tool, &arguments),
            Err(expected.to_owned()),
            "{tool} {arguments}"
        );
    }
    // Only a request without a tool is an error of the protocol.
    let answer = client.request("tools/call", &json!({"name": "none", "arguments": {}}));
    assert_eq!(answer["error"]["code"], -32602);
    client.ask("get_steps", &json!({}));
}

/// `rmcp` reads the message before the server sees it, so the server cannot refuse the key.
#[test]
fn the_last_one_of_a_repeated_key_counts() {
    let project = Project::new("repeated-key", EDIT);
    let mut client = Client::new(&project, "edit");
    let revision = client.revisions();
    let call = format!(
        r#"{{"jsonrpc": "2.0", "id": 99, "method": "tools/call", "params": {{"name": "apply_commands", "arguments": {{
            "label": "Move", "revision": {revision}, "commands": [
            {{"op": "move_block", "in": "{GRAPH}", "name": "gen", "name": "lp", "at": [1, 1], "at": [7, 9]}}]}}}}}}"#
    );
    client.send(&call.replace('\n', " "));
    let answer = client.receive();
    assert_ne!(answer["result"]["isError"], true, "{answer}");
    let graph = client.ask("get_graph", &json!({}));
    let blocks = graph["block"].as_array().expect("graph has blocks");
    let block = blocks.iter().find(|block| block["name"] == "lp");
    assert_eq!(block.expect("block is there")["at"], json!([7, 9]));
}

#[test]
fn a_server_that_cannot_start_says_why() {
    let project = Project::new("start", EDIT);
    let run = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_nfmcp"));
        let command = command.args(arguments).current_dir(project.path(""));
        let output = command.stdin(Stdio::null()).output().expect("nfmcp starts");
        let text = |bytes| String::from_utf8(bytes).expect("output is UTF-8");
        (
            output.status.code(),
            text(output.stdout),
            text(output.stderr),
        )
    };
    let usage = "Usage: nfmcp --access <read|edit> <project.nfproj>\n";
    let none = String::new;
    let missing = format!("[usage error]: Missing argument `--access <read|edit>`\n{usage}");
    assert_eq!(run(&[NAME]), (Some(2), none(), missing));
    let error = "[io error]: Missing file none.nfproj\n".to_owned();
    assert_eq!(
        run(&["--access", "read", "none.nfproj"]),
        (Some(1), none(), error)
    );
    let error = "system.nfgraph:1:1: error: [format error]: Unsupported suffix .nfgraph\n";
    assert_eq!(
        run(&["--access=read", GRAPH]),
        (Some(1), none(), error.to_owned())
    );
    // A client that leaves before the session.
    let (code, stdout, stderr) = run(&["--access=read", NAME]);
    assert_eq!((code, stdout), (Some(2), none()));
    assert!(
        stderr.starts_with("[protocol error]: Cannot continue session, "),
        "{stderr}"
    );
    let (code, stdout, stderr) = run(&["--help"]);
    assert_eq!((code, stderr), (Some(0), none()));
    assert!(stdout.starts_with(usage), "{stdout}");
}
