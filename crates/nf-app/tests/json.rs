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

//! JSON form of the commands.

use std::collections::BTreeSet;
use std::path::Path;

use nf_app::command::{from_json, from_values, to_json};
use serde_json::{Value, json};

fn error(json: &str) -> String {
    let error = from_json(json).expect_err(json).to_string();
    let end = error.find(" at line").unwrap_or(error.len());
    error[..end].to_owned()
}

/// Returns the names of all commands, from the text of an error.
fn ops() -> BTreeSet<String> {
    let error = error(r#"[{"op": "?"}]"#);
    let names = error.split('`').skip(3).step_by(2);
    names.map(str::to_owned).collect()
}

#[test]
fn documented_examples_cover_every_command() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/commands.md");
    let text = std::fs::read_to_string(path).expect("file is readable");
    let mut found = BTreeSet::new();
    for example in text.split("```json\n").skip(1) {
        let (json, _) = example.split_once("```").expect("example has an end");
        let mut json: Value = serde_json::from_str(json).expect("example is JSON");
        if !json.is_array() {
            json = Value::Array(vec![json]);
        }
        for command in json.as_array().expect("batch is an array") {
            found.insert(command["op"].as_str().expect("op is a string").to_owned());
        }
        let batch = from_json(&json.to_string()).unwrap_or_else(|e| panic!("{e}: {json}"));
        let values = json.as_array().expect("batch is an array").clone();
        assert_eq!(from_values(values).as_ref(), Ok(&batch));
        let written = to_json(&batch).expect("commands have a JSON form");
        let written: Value = serde_json::from_str(&written).expect("text is JSON");
        assert_eq!(written, json);
    }
    assert_eq!(found, ops());
    assert_eq!(found.len(), 61);
}

#[test]
fn errors_name_the_field() {
    for (json, expected) in [
        ("{}", "Invalid type: map, expected a sequence"),
        ("[{}]", "Missing field `op`"),
        (
            r#"[{"op": "remove_block", "in": "a", "name": "b", "x": 1}]"#,
            "Unknown field `x`, expected `in` or `name`",
        ),
        (
            r#"[{"op": "remove_block", "in": "a"}]"#,
            "Missing field `name`",
        ),
        (
            r#"[{"op": "remove_block", "in": "a", "name": "b", "name": "c"}]"#,
            "Duplicate field `name`",
        ),
        (
            r#"[{"op": "remove_block", "in": "a", "name": "1b"}]"#,
            "Invalid name 1b",
        ),
        (
            r#"[{"op": "remove_block", "in": "a", "name": ""}]"#,
            "Invalid name \"\"",
        ),
        (
            r#"[{"op": "orient_block", "in": "a", "name": "b", "orient": "Up"}]"#,
            "Invalid keyword Up, expected right, left, up, down",
        ),
        (
            r#"[{"op": "resize_block", "in": "a", "name": "b", "size": [0, 1]}]"#,
            "Invalid size 0 1, expected at least 1",
        ),
        (
            r#"[{"op": "connect", "in": "a", "block": "b", "input": "i", "from": "a.b.c"}]"#,
            "Invalid wire reference a.b.c",
        ),
        (
            r#"[{"op": "connect", "in": "a", "block": "b", "input": "i", "from": "a", "side": null}]"#,
            "Invalid type: null, expected a string",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "at": [0, 0]}]"#,
            "Expected one of module, graph",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "module": "m", "graph": "g", "at": [0, 0]}]"#,
            "Expected one of module, graph",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "module": "m", "at": [0, 0], "param": {"p": {"from": "q"}}}]"#,
            "Unexpected param beside module",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "module": "m", "at": [0, 0], "arg": {"p": 1, "p": 2}}]"#,
            "Duplicate key p",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "module": "m", "at": [0, 0], "input": {"p": {"from": "a", "param": "b"}}}]"#,
            "Expected at most one of from, param",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "module": "m", "at": [0, 0], "input": {"p": {"side": "top"}}}]"#,
            "Unexpected side without from",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "module": "m", "at": [0, 0], "input": {"p": {"via": [[1, 2]]}}}]"#,
            "Unexpected via without from",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "module": "m", "at": [0, 0], "input": {"p": {"param": "a", "side": "top"}}}]"#,
            "Unexpected side beside param",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "module": "m", "at": [0, 0], "input": {"p": {"param": "a", "via": [[1, 2]]}}}]"#,
            "Unexpected via beside param",
        ),
        (
            r#"[{"op": "add_block", "in": "a", "name": "b", "module": "m", "at": [0, 0], "y": 1}]"#,
            "Unknown field `y`, expected one of `in`, `name`, `module`, `graph`, `at`, `orient`, `size`, `doc`, `arg`, `show`, `param`, `input`, `output`",
        ),
        (
            r#"[{"op": "add_param", "in": "a", "name": "b", "type": "float", "default": 1}]"#,
            "Missing quantity beside type float",
        ),
        (
            r#"[{"op": "add_param", "in": "a", "name": "b", "type": "bool", "default": true, "min": 1}]"#,
            "Unexpected min beside type bool",
        ),
        (
            r#"[{"op": "add_param", "in": "a", "name": "b", "type": "int", "quantity": "1", "default": 1.5}]"#,
            "Expected int for default, found 1.5",
        ),
        (
            r#"[{"op": "add_param", "in": "a", "name": "b", "type": "bool", "default": 1}]"#,
            "Expected bool for default, found 1",
        ),
        (
            r#"[{"op": "add_param", "in": "a", "name": "b", "type": "int", "quantity": "1", "default": 1, "min": 0}]"#,
            "Expected both min and max",
        ),
        (
            r#"[{"op": "add_param", "in": "a", "name": "b", "type": "bool", "default": true, "unit": "Hz"}]"#,
            "Unexpected unit beside type bool",
        ),
        (
            r#"[{"op": "add_param", "in": "a", "name": "b", "type": "int", "quantity": "angle/time", "default": 1, "unit": "Hz"}]"#,
            "Unexpected unit beside type int",
        ),
        (
            r#"[{"op": "add_param", "in": "a", "name": "b", "type": "float", "quantity": "1/time", "default": 1, "unit": "Hz"}]"#,
            "Unexpected unit beside quantity 1/time, expected angle/time",
        ),
        (
            r#"[{"op": "change_param", "in": "a", "name": "b", "unit": "rad/s"}]"#,
            "Invalid keyword rad/s, expected Hz, rpm",
        ),
        (
            r#"[{"op": "create_subsystem", "in": "a", "blocks": ["b"], "name": "c", "graph": "d", "path": "../d.nfgraph"}]"#,
            "Invalid path ../d.nfgraph",
        ),
        (
            r#"[{"op": "set_value", "name": "a", "value": 1e300}]"#,
            "Invalid number or bool beyond float",
        ),
        (
            r#"[{"op": "set_value", "name": "a//b", "value": 1}]"#,
            "Invalid hierarchical name a//b",
        ),
    ] {
        assert_eq!(error(json), format!("[json error]: {expected}"), "{json}");
    }
    let positioned = from_json("[{\"op\": \"nothing\"}]").expect_err("op is unknown");
    assert_eq!(positioned.code(), "json error");
    assert!(
        positioned.headline().contains(" at line 1 column "),
        "{positioned}"
    );
}

#[test]
fn errors_of_values_name_the_command() {
    let batch = json!([
        {"op": "remove_block", "in": "a", "name": "b"},
        {"op": "remove_block", "in": "a"},
    ]);
    let values = batch.as_array().expect("batch is an array").clone();
    let error = from_values(values).expect_err("name is missing");
    let expected = "[json error]: Missing field `name`, command 1";
    assert_eq!(error.to_string(), expected);
}

/// Numbers keep their value, whatever their spelling.
#[test]
fn numbers_round_trip() {
    for number in [
        "0",
        "-0.0",
        "1",
        "2147483647",
        "-2147483647",
        "0.1",
        "1e-7",
        "3.5e30",
        "16777217",
    ] {
        let json = format!(r#"[{{"op":"set_value","name":"a","value":{number}}}]"#);
        let batch = from_json(&json).unwrap_or_else(|e| panic!("{e}: {number}"));
        let written = to_json(&batch).expect("commands have a JSON form");
        assert_eq!(
            from_json(&written).as_ref(),
            Ok(&batch),
            "{number} {written}"
        );
    }
    let huge = r#"[{"op":"set_value","name":"a","value":1e400}]"#;
    assert!(from_json(huge).is_err());
}
