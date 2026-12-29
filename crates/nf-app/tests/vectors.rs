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

//! Vectors in queries, edits and the types of ports.

mod support;

use nf_app::Origin;
use nf_core::catalog::{LinkType, VectorSize};
use serde_json::{Value, json};
use support::common::filters::{COEF, TIME, notch, project};
use support::{Files, Memory, apply, flat, open, text};

const TOP: &str = "top.nfgraph";

/// One notch for three signals, the last one in an instance.
fn files() -> Files {
    let part = format!(
        "schedule run\ninport in quantity=\"x\" {{ at 0 0; }}\ninport coef {{ at 0 0; }}\noutport same from=\"coef\" {{ at 0 0; }}\n{}",
        notch("n", "run", "coef").replace("time.t", "in")
    );
    let nodes = [
        COEF,
        TIME,
        &notch("nx", "fast", "nc.coef"),
        &notch("ny", "fast", "nc.coef"),
        "block nz graph=part { at 0 0; arg run=fast; input in from=\"time.t\"; input coef from=\"nc.coef\"; }\n",
    ]
    .concat();
    project(&nodes, &[("part", &part)])
}

/// Returns the errors of a project.
fn errors(workspace: &Memory) -> Vec<String> {
    let found = workspace
        .view(Origin::User)
        .expect("access is on")
        .diagnostics()
        .diagnostics;
    let found = found.iter().map(ToString::to_string);
    found.filter(|text| text.contains(" error: ")).collect()
}

#[test]
fn an_answer_has_the_size() {
    let workspace = open(&files(), flat::NAME);
    let view = workspace.view(Origin::User).expect("access is on");
    let query = view.query();
    let module = |name| -> Value {
        let answer = query.module(name).expect("module exists");
        serde_json::to_value(answer.module).expect("answer has a JSON form")
    };
    assert_eq!(
        module("notch_apply_f")["arg"][2],
        json!({"name": "coef", "kind": "link", "type": "float", "size": 4, "quantity": "notch_coef", "doc": "Coefficients, from notch_coef_f."})
    );
    assert_eq!(
        module("notch_coef_f")["output"],
        json!([{"name": "coef", "type": "float", "size": 4, "quantity": "notch_coef", "doc": "Coefficients for notch_apply_f: S, C, k and m. Valid from the load on."}])
    );
    assert_eq!(module("notch_apply_f")["output"][0].get("size"), None);
}

#[test]
fn a_port_has_the_size_of_its_module() {
    let workspace = open(&files(), flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    let vector = VectorSize::new(4).map(LinkType::Floats);
    assert_eq!(project.output_type(TOP, "nc", "coef"), vector);
    assert_eq!(project.output_type(TOP, "nz", "same"), vector);
    assert_eq!(project.input_type(TOP, "nz", "coef"), vector);
    assert_eq!(project.inport_type("part.nfgraph", "coef"), vector);
}

/// The command applies, and the diagnostics have the reason.
#[test]
fn an_edit_gives_the_reason_of_an_error() {
    let mut workspace = open(&files(), flat::NAME);
    assert_eq!(errors(&workspace), [""; 0]);
    for (json, reason) in [
        (
            r#"{"op": "connect", "in": "system", "block": "nx", "input": "coef", "from": "time.t"}"#,
            "[type error]: Expected float size 4 for coef, found float of time.t",
        ),
        (
            r#"{"op": "set_arg", "in": "system", "block": "ny", "arg": "schedule", "value": "slow"}"#,
            "[schedule error]: Invalid vector between schedules, ny.coef on slow reads nc.coef on fast",
        ),
        (
            r#"{"op": "set_arg", "in": "system", "block": "nz", "arg": "run", "value": "slow"}"#,
            "[schedule error]: Invalid vector between schedules, nz/n.coef on slow reads nc.coef on fast",
        ),
    ] {
        let json = json.replace("\"system\"", &format!("\"{TOP}\""));
        apply(&mut workspace, Origin::User, &json).expect("command applies");
        let found = errors(&workspace);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].ends_with(reason), "{found:?}");
        workspace.undo(Origin::User).expect("command is undone");
    }
}

#[test]
fn a_subsystem_takes_vectors_through_its_ports() {
    let mut workspace = open(&files(), flat::NAME);
    for (blocks, graph) in [(r#"["nx", "ny"]"#, "readers"), (r#"["nc"]"#, "source")] {
        let json = format!(
            r#"{{"op": "create_subsystem", "in": "{TOP}", "blocks": {blocks}, "name": "{graph}", "graph": "{graph}", "path": "{graph}.nfgraph"}}"#
        );
        apply(&mut workspace, Origin::User, &json).expect("blocks can move");
        assert_eq!(errors(&workspace), [""; 0]);
    }
    let readers = text(&workspace, "readers.nfgraph");
    assert!(readers.contains("inport nc {"), "{readers}");
    assert!(!readers.contains("size"), "{readers}");
}

/// Without a memory of the ports that it has visited, the search would try every path.
#[test]
fn a_graph_that_contains_itself_has_no_type() {
    let inner: String = (0..4)
        .map(|n| format!("block b{n} graph=part {{ at 0 0; input u from=\"u\"; }}\n"))
        .collect();
    let part = format!("inport u {{ at 0 0; }}\n{inner}");
    let top = "block a graph=part { at 0 0; }\n";
    let workspace = open(&project(top, &[("part", &part)]), flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    assert_eq!(project.inport_type("part.nfgraph", "u"), None);
    assert_eq!(project.input_type(TOP, "a", "u"), None);
}
