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
//! Hidden files: neither their names nor their content reach the client.

mod client;

use std::collections::BTreeSet;

use client::{Client, GRAPH, NAME, Project, common::projects};
use serde_json::{Value, json};

/// Texts that only the hidden files have, the names of some of them included.
const SECRETS: [&str; 2] = ["secret", "77.125"];

/// `off` for the library, one variables file and the hardware file.
const AI: &str = "ai default=edit {
    level \"lib\" off
    level \"extra.nfvars\" off
    level \"bench.nfhw\" off
}";

/// Returns `bench-lib` with secrets in the hidden files: names, descriptions, a
/// comment, a value, and a graph that only a hidden graph uses. `breaks` adds an
/// error to one of them.
fn project(name: &str, breaks: Option<(&str, &str)>) -> Project {
    let mut files = projects::project("bench-lib");
    let mut edit = |path: &str, from: &str, to: &str| projects::edit(&mut files, path, from, to);
    edit(
        "lib/nf-wave/wave.nflib",
        "graph sine_gen",
        "graph secret_part \"secret_part.nfgraph\"\ngraph sine_gen",
    );
    edit(
        "lib/nf-wave/lowpass1.nfgraph",
        "block err ",
        "// secret comment
param secret_param type=float quantity=\"1\" default=77.125 { doc \"secret doc\"; }
block secret_block graph=\"secret_part\" { at 0 300; }
note \"secret note\" { at 0 400; }
block err ",
    );
    edit(
        "bench.nfhw",
        "peripheral bench_tim",
        "peripheral secret_led instance=usb_vcp2\nperipheral bench_tim",
    );
    edit(
        "bench-lib.nfproj",
        "variables \"variables.nfvars\"",
        "variables \"variables.nfvars\"\nvariables \"extra.nfvars\"",
    );
    edit(
        "system.nfgraph",
        "block fast_src",
        "param level type=float quantity=\"1\" default=1.0\nblock fast_src",
    );
    files.insert(
        "lib/nf-wave/secret_part.nfgraph".to_owned(),
        b"nodeflight-graph version=1\nparam secret_gain type=float quantity=\"1\" default=1.0\n"
            .to_vec(),
    );
    files.insert(
        "extra.nfvars".to_owned(),
        b"nodeflight-vars version=1\n// secret value\nvalue level 77.125\nvalue \"lp/secret_param\" 77.125\n"
            .to_vec(),
    );
    if let Some((path, text)) = breaks {
        let file = files.get_mut(path).expect("file exists");
        file.extend(text.as_bytes());
    }
    Project::with(name, AI, files)
}

/// Returns calls of every tool: on what is visible, on what is hidden, and
/// wrong ones.
fn calls(revision: &Value) -> Vec<(&'static str, Value)> {
    let mut calls = vec![
        ("get_project", json!({})),
        ("get_params", json!({})),
        ("get_params", json!({"below": "lp"})),
        ("get_peripherals", json!({})),
        ("get_catalog", json!({})),
        ("get_module", json!({"module": "sub_f"})),
        ("get_module", json!({"module": "none"})),
        ("get_chip", json!({"instance": "gpio_b00"})),
        ("get_chip", json!({"instance": "none"})),
        ("get_chip", json!({})),
        ("get_diagnostics", json!({})),
        ("get_diagnostics", json!({"path": "extra.nfvars"})),
        ("get_steps", json!({})),
        ("render_graph", json!({})),
        ("check_build", json!({})),
        ("get_command_schema", json!({})),
        ("undo", json!({"step": "000000000000"})),
        ("redo", json!({"step": "000000000000"})),
    ];
    for graph in [
        GRAPH,
        "wave/lowpass1",
        "lib/nf-wave/lowpass1.nfgraph",
        "none",
    ] {
        calls.push(("get_graph", json!({"graph": graph})));
        calls.push(("render_graph", json!({"graph": graph})));
        for block in ["lp", "err", "fast_src", "none"] {
            calls.push(("get_block", json!({"graph": graph, "block": block})));
        }
    }
    for path in [
        NAME,
        GRAPH,
        "variables.nfvars",
        "extra.nfvars",
        "bench.nfhw",
        "lib/nf-wave/wave.nflib",
        "lib/nf-wave/lowpass1.nfgraph",
        "lib/nf-wave",
        "catalog/catalog.nfcat",
    ] {
        calls.push(("read_file", json!({"path": path})));
    }
    for command in [
        json!({"op": "move_block", "in": GRAPH, "name": "lp", "at": [1, 1]}),
        json!({"op": "rename_block", "in": GRAPH, "name": "lp", "to": "low"}),
        json!({"op": "connect", "in": GRAPH, "block": "lp", "input": "guess", "from": "gen.guess"}),
        json!({"op": "bind_param", "in": GRAPH, "block": "lp", "param": "gain", "from": "level"}),
        json!({"op": "rename_param", "in": GRAPH, "name": "level", "to": "height"}),
        json!({"op": "remove_param", "in": GRAPH, "name": "level"}),
        json!({"op": "change_param", "in": GRAPH, "name": "level", "max": 2, "min": 0}),
        json!({"op": "set_graph_doc", "in": "lib/nf-wave/lowpass1.nfgraph", "doc": "x"}),
        json!({"op": "set_value", "name": "level", "value": 2}),
        json!({"op": "set_value", "name": "lp/gain", "value": 2}),
        json!({"op": "remove_value", "name": "level"}),
        json!({"op": "set_value", "in": "extra.nfvars", "name": "level", "value": 2}),
        json!({"op": "add_peripheral", "name": "x", "instance": "gpio_b00"}),
        json!({"op": "rename_peripheral", "name": "bench_tim", "to": "x"}),
        json!({"op": "create_subsystem", "in": GRAPH, "blocks": ["lp", "filt"], "name": "part", "graph": "part"}),
        json!({"op": "add_stage", "name": "part", "blocks": ["lp"]}),
        json!({"op": "rename_stage", "name": "bench_lib", "to": "part"}),
        json!({"op": "set_block_stage", "blocks": ["none"], "stage": "bench_lib"}),
    ] {
        let mut arguments = json!({"commands": [command], "revision": revision});
        calls.push(("preview_commands", arguments.clone()));
        arguments["label"] = json!("Test");
        calls.push(("apply_commands", arguments.clone()));
        for path in ["extra.nfvars", "lib/nf-wave/lowpass1.nfgraph"] {
            arguments["revision"][path] = json!("000000000000");
            calls.push(("apply_commands", arguments.clone()));
        }
    }
    calls
}

/// Runs every call, and undoes and redoes each edit. Returns the answers.
fn answers(project: &Project) -> Vec<String> {
    let mut client = Client::new(project, "edit");
    let mut answers = Vec::new();
    let mut tools = BTreeSet::new();
    let revision = client.revisions();
    for (tool, arguments) in calls(&revision) {
        tools.insert(tool);
        let answer = client.call(tool, &arguments);
        answers.push(format!("{tool} {answer:?}"));
        let Ok(texts) = answer else {
            continue;
        };
        if tool == "apply_commands" {
            let applied: Value = serde_json::from_str(&texts[0]).expect("answer is JSON");
            if let Some(step) = applied.get("step") {
                for (tool, arguments) in [
                    ("get_graph", json!({})),
                    ("get_diagnostics", json!({})),
                    ("undo", json!({"step": step})),
                    ("redo", json!({"step": step})),
                    ("undo", json!({"step": step})),
                ] {
                    let answer = client.call(tool, &arguments);
                    assert!(answer.is_ok(), "{answer:?}");
                    answers.push(format!("{tool} {answer:?}"));
                }
            }
        }
    }
    let listed = client.tools();
    let listed: BTreeSet<&str> = listed.iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!(tools, listed, "a tool has no call");
    answers
}

fn assert_no_secret(project: &Project, answers: &[String]) {
    let root = project.root().display().to_string();
    for answer in answers {
        for secret in SECRETS.iter().copied().chain([root.as_str()]) {
            assert!(!answer.contains(secret), "{secret} in {answer}");
        }
    }
}

#[test]
fn no_answer_and_no_error_has_a_secret() {
    let project = project("hidden", None);
    // The secrets are part of the project.
    let compiled = project.compile();
    let netlists = compiled
        .files
        .iter()
        .map(|file| String::from_utf8_lossy(&file.bytes));
    assert!(netlists.collect::<String>().contains("77.125"));
    let answers = answers(&project);
    assert_no_secret(&project, &answers);
    let count = |start: &str| answers.iter().filter(|a| a.starts_with(start)).count();
    assert!(count("apply_commands Ok") >= 4, "{answers:#?}");
    assert!(count("apply_commands Err") >= 10, "{answers:#?}");
    let build = "check_build Err(\"[access error]: Cannot compile project, hidden file involved\")";
    assert_eq!(count(build), 1);
}

/// Checks a project whose hidden file has an error that quotes it.
fn assert_error_is_hidden(name: &str, path: &str, text: &str) {
    let project = project(name, Some((path, text)));
    let answers = answers(&project);
    assert_no_secret(&project, &answers);
    // The visible files are still there.
    assert!(answers.iter().any(|a| a.starts_with("get_graph Ok")));
}

// One test each, so that they run at the same time.

#[test]
fn an_error_of_a_hidden_graph_has_no_secret() {
    let path = "lib/nf-wave/lowpass1.nfgraph";
    assert_error_is_hidden("hidden-graph", path, "secret_node 77.125\n");
}

#[test]
fn an_error_of_a_hidden_library_has_no_secret() {
    let text = "graph secret_other \"secret_other.nfgraph\"\n";
    assert_error_is_hidden("hidden-library", "lib/nf-wave/wave.nflib", text);
}

#[test]
fn an_error_of_hidden_values_has_no_secret() {
    let text = "value \"secret_block/none\" 77.125\n";
    assert_error_is_hidden("hidden-values", "extra.nfvars", text);
}

#[test]
fn an_error_of_hidden_hardware_has_no_secret() {
    let text = "peripheral secret_two instance=secret_instance\n";
    assert_error_is_hidden("hidden-hardware", "bench.nfhw", text);
}

/// A client that guesses a name learns nothing about it.
#[test]
fn a_hidden_file_answers_like_a_missing_one() {
    let project = project("hidden-guess", None);
    let mut client = Client::new(&project, "edit");
    let revision = client.revisions();
    let guess = |name: &str| {
        let path = format!("lib/nf-wave/{name}.nfgraph");
        let mut given = revision.clone();
        given[&path] = json!("000000000000");
        let commands = json!([{"op": "move_block", "in": GRAPH, "name": "lp", "at": [1, 1]}]);
        let edit = json!([{"op": "set_graph_doc", "in": path, "doc": "x"}]);
        let add = json!([{"op": "add_block", "in": GRAPH, "name": "x", "graph": format!("wave/{name}"), "at": [0, 0]}]);
        vec![
            ("read_file", json!({"path": path})),
            ("get_diagnostics", json!({"path": path})),
            ("get_graph", json!({"graph": path})),
            ("get_graph", json!({"graph": format!("wave/{name}")})),
            ("get_block", json!({"graph": path, "block": "x"})),
            ("render_graph", json!({"graph": path})),
            (
                "preview_commands",
                json!({"commands": edit, "revision": revision}),
            ),
            (
                "preview_commands",
                json!({"commands": add, "revision": revision}),
            ),
            (
                "apply_commands",
                json!({"label": "x", "commands": commands, "revision": given}),
            ),
        ]
    };
    for (hidden, missing) in guess("secret_part").into_iter().zip(guess("missing_one")) {
        let (tool, arguments) = hidden;
        let hidden = client.call(tool, &arguments).expect_err("file is hidden");
        let missing = client
            .call(missing.0, &missing.1)
            .expect_err("file is missing");
        assert_eq!(
            hidden.replace("secret_part", "missing_one"),
            missing,
            "{tool}"
        );
    }
}
