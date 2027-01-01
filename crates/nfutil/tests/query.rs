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

//! Answers of `nfutil query`.

mod common;

use std::fs;
use std::path::Path;

use common::{edit, project, run, text, tree};
use serde_json::Value;

/// Asks about a project, with the subject as the words of the command line.
fn ask(path: &Path, subject: &[&str]) -> (Option<i32>, String, String) {
    run(&[&["query", text(path)], subject].concat(), "")
}

/// Removes the white space outside of strings.
fn compact(json: &str) -> String {
    let (mut is_string, mut is_escaped) = (false, false);
    let kept = json.chars().filter(|&c| {
        let is_kept = is_string || !c.is_whitespace();
        is_string ^= c == '"' && !is_escaped;
        is_escaped = c == '\\' && !is_escaped;
        is_kept
    });
    kept.collect()
}

/// A golden file has the subjects, each after `$ `, and the answers with line
/// breaks. It changes with the examples, the catalog and the form of the
/// answers. `<commit>` and `<build-id>` stand for those of the catalog.
fn compare(name: &str, example: &str) {
    let root = project(name, example);
    let old = tree(&root);
    let path = root.join(format!("{example}.nfproj"));
    let golden = format!("tests/golden/query-{example}.txt");
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join(golden);
    let golden = fs::read_to_string(golden).expect("golden file is readable");
    let index = fs::read_to_string(root.join("catalog/catalog.nfcat")).expect("index is readable");
    let value = |key: &str| {
        let (_, rest) = index.split_once(&format!("{key}=\"")).expect("key exists");
        rest.split('"').next().expect("value ends").to_owned()
    };
    let golden = golden.replace("<commit>", &value("commit"));
    let golden = golden.replace("<build-id>", &value("build-id"));
    let sections = golden.strip_prefix("$ ").expect("first line is a subject");
    for section in sections.split("\n$ ") {
        let (subject, answer) = section.split_once('\n').expect("subject has an answer");
        let words: Vec<&str> = subject.split(' ').collect();
        let (code, out, err) = ask(&path, &words);
        assert_eq!((code, err.as_str()), (Some(0), ""), "{subject}");
        assert_eq!(out, compact(answer) + "\n", "{subject}");
        assert_eq!(ask(&path, &words).1, out, "{subject}");
    }
    assert_eq!(tree(&root), old);
}

#[test]
fn answers_describe_a_project() {
    compare("query-bench", "bench");
}

#[test]
fn answers_describe_a_project_with_a_library() {
    compare("query-bench-lib", "bench-lib");
}

#[test]
fn a_project_with_errors_has_an_answer_and_the_errors() {
    let root = project("query-errors", "bench");
    let path = root.join("bench.nfproj");
    edit(
        &root.join("system.nfgraph"),
        "input in from=\"tf_us.out\"",
        "input in from=\"tf_us.none\"",
    );
    let (code, out, err) = ask(&path, &["graph"]);
    assert_eq!(code, Some(1));
    let answer: Value = serde_json::from_str(&out).expect("answer is JSON");
    assert!(answer["block"].is_array() && answer["interface"].is_object());
    // The order is not known, the rates are.
    let computed = &answer["computed"][0];
    assert_eq!(
        (computed["rate"]["fast"].as_i64(), computed.get("place")),
        (Some(1000), None)
    );
    assert!(!err.is_empty());
    assert!(
        err.lines()
            .all(|line| line.starts_with("system.nfgraph:") && line.contains(": error: ")),
        "{err}"
    );

    // The answer has the errors itself.
    let (code, out, err) = ask(&path, &["diagnostics"]);
    assert_eq!((code, err.as_str()), (Some(1), ""));
    let answer: Value = serde_json::from_str(&out).expect("answer is JSON");
    let (_, check, _) = run(&["check", "--format", "json", text(&path)], "");
    let check: Value = serde_json::from_str(&check).expect("output is JSON");
    assert_eq!(answer["diagnostic"], check);

    // Without an answer, the errors tell why.
    fs::write(root.join("system.nfgraph"), "none\n").expect("file is written");
    let (code, out, err) = ask(&path, &["graph"]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(err.starts_with("system.nfgraph:1:1: error: "), "{err}");
    assert!(
        err.ends_with("[project error]: Cannot read system.nfgraph, file with errors\n"),
        "{err}"
    );
}

#[test]
fn a_chip_is_described_as_a_whole_or_by_instance() {
    let path = project("query-chip", "bench").join("bench.nfproj");
    let (code, out, err) = ask(&path, &["chip"]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let answer: Value = serde_json::from_str(&out).expect("answer is JSON");
    assert_eq!(answer["target"], "stm32f746xg");
    let mut pins = answer["pin"].as_array().expect("chip has pins").iter();
    let pin = pins.find(|pin| pin["name"] == "pin_a05");
    let slots = &pin.expect("chip has the pin")["slot"];
    assert_eq!(slots["spi1"], serde_json::json!(["pin_sck"]));
    // The answer about the instance has the same slot.
    let (_, out, _) = ask(&path, &["chip", "spi1"]);
    let answer: Value = serde_json::from_str(&out).expect("answer is JSON");
    let mut slots = answer["slot"].as_array().expect("spi1 has slots").iter();
    let slot = slots.find(|slot| slot["name"] == "pin_sck");
    let resources = slot.expect("spi1 has the slot")["resource"].as_array();
    assert!(resources.is_some_and(|names| names.contains(&"pin_a05".into())));
}

#[test]
fn unknown_names_are_usage_errors() {
    let path = project("query-unknown", "bench").join("bench.nfproj");
    for (subject, expected) in [
        (&["graph", "none"][..], "Unknown graph none"),
        (&["block", "system.nfgraph", "none"], "Unknown block none"),
        (&["module", "none"], "Unknown module none"),
        (&["chip", "none"], "Unknown instance none"),
    ] {
        let expected = format!("[query error]: {expected}\n");
        assert_eq!(ask(&path, subject), (Some(2), String::new(), expected));
    }
    for subject in [&["none"][..], &[], &["block", "system.nfgraph"]] {
        let (code, out, err) = ask(&path, subject);
        assert_eq!((code, out.as_str()), (Some(2), ""));
        assert!(err.starts_with("[usage error]: "), "{err}");
    }
    let (code, out, err) = ask(&path.with_file_name("none.nfproj"), &["project"]);
    assert_eq!((code, out.as_str()), (Some(1), ""));
    assert!(err.contains("none.nfproj"), "{err}");
}

/// Moves a block and changes a value with what the answers say.
#[test]
fn an_answer_is_input_of_edit() {
    let path = project("query-edit", "bench").join("bench.nfproj");
    let answer = |subject: &[&str]| -> Value {
        serde_json::from_str(&ask(&path, subject).1).expect("answer is JSON")
    };
    let found = answer(&["block", "system.nfgraph", "gen"]);
    let mut add = found["block"].clone();
    add["op"] = "add_block".into();
    add["in"] = found["in"].clone();
    add["name"] = "copy".into();
    add["at"] = serde_json::json!([0, 900]);
    let params = answer(&["params"]);
    let params = params["param"].as_array().expect("params are a list");
    let mut set = params
        .iter()
        .find(|p| p.get("in").is_some())
        .expect("a value is in a file")
        .clone();
    let fields = set.as_object_mut().expect("param is an object");
    fields.retain(|key, _| ["name", "in"].contains(&key.as_str()));
    fields.insert("op".to_owned(), "set_value".into());
    fields.insert("value".to_owned(), 0.5.into());
    let name = set["name"].clone();
    let (code, out, err) = run(
        &["edit", text(&path), "-"],
        &Value::from(vec![add, set]).to_string(),
    );
    assert_eq!(
        (code, out.as_str()),
        (Some(0), "system.nfgraph\nvariables.nfvars\n"),
        "{err}"
    );
    let copy = answer(&["block", "system.nfgraph", "copy"]);
    assert_eq!(copy["block"]["arg"], found["block"]["arg"]);
    assert_eq!(copy["block"].get("input"), found["block"].get("input"));
    let params = answer(&["params"]);
    let mut params = params["param"]
        .as_array()
        .expect("params are a list")
        .iter();
    assert_eq!(
        params.find(|p| p["name"] == name).map(|p| &p["value"]),
        Some(&0.5.into())
    );
}

/// Commands of the samples in `docs/queries.md`, in their order, with their project.
const SAMPLES: [(&str, &[&str]); 10] = [
    ("bench-lib", &["project"]),
    ("bench-lib", &["graph", "lib/nf-wave/lowpass1.nfgraph"]),
    ("bench", &["block", "system.nfgraph", "lp"]),
    ("bench-lib", &["params"]),
    ("bench-lib", &["peripherals"]),
    ("bench-lib", &["catalog"]),
    ("bench-lib", &["module", "print_f"]),
    ("bench-lib", &["chip", "spi1"]),
    ("bench-lib", &["chip"]),
    ("bench", &["diagnostics"]),
];

/// Fields whose texts differ: short descriptions, and the build of the fixtures.
const FREE: [&str; 3] = ["doc", "commit", "build-id"];

/// Collects what a sample has and the answer does not. A sample can leave out fields and
/// items of lists.
fn compare_sample(sample: &Value, answer: &Value, path: &str, found: &mut Vec<String>) {
    match (sample, answer) {
        (Value::Object(sample), Value::Object(answer)) => {
            for (key, value) in sample {
                let path = format!("{path}/{key}");
                match answer.get(key) {
                    Some(Value::String(_)) if FREE.contains(&key.as_str()) && value.is_string() => {
                    }
                    Some(answer) => compare_sample(value, answer, &path, found),
                    None => found.push(format!("{path}: no such field")),
                }
            }
        }
        (Value::Array(sample), Value::Array(answer)) if sample.iter().any(Value::is_object) => {
            for (index, item) in sample.iter().enumerate() {
                // The closest item tells the most.
                let differences = answer.iter().map(|other| {
                    let mut found = Vec::new();
                    compare_sample(item, other, &format!("{path}/{index}"), &mut found);
                    found
                });
                match differences.min_by_key(Vec::len) {
                    Some(closest) => found.extend(closest),
                    None => found.push(format!("{path}: empty list")),
                }
            }
        }
        _ if sample == answer => {}
        _ => found.push(format!("{path}: {sample}, answer {answer}")),
    }
}

#[test]
fn the_documented_samples_are_parts_of_real_answers() {
    let document = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/queries.md");
    let document = fs::read_to_string(document).expect("document is readable");
    let samples = document.split("```json\n").skip(1);
    let samples = samples.map(|rest| rest.split("```").next().unwrap_or_default());
    let samples: Vec<Value> = samples
        .map(|text| serde_json::from_str(text).expect("sample is JSON"))
        .collect();
    assert_eq!(samples.len(), SAMPLES.len());
    let mut found = Vec::new();
    for (sample, (example, query)) in samples.iter().zip(SAMPLES) {
        let root = project(&format!("query-samples-{example}"), example);
        let file = root.join(format!("{example}.nfproj"));
        let (_, answer, error) = run(&[&["query", text(&file)], query].concat(), "");
        let answer = serde_json::from_str(&answer).expect(&error);
        compare_sample(sample, &answer, &query.join(" "), &mut found);
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
