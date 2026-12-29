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

//! Units of angular velocities in commands, queries, copies and subsystems. The numbers
//! stay in rad/s.

mod support;

use nf_app::{Basis, Origin};
use nf_core::model::{Name, Point};
use serde_json::{Value, json};
use support::common::{flat, nested};
use support::{Files, Memory, apply, assert_error, assert_lines, open, selection, text};

const TOP: &str = "top.nfgraph";

const TURN: &str = r#"nodeflight-modules version=2
module turn {
    doc "Rotation."
    arg s kind=scheduler dir=in { doc "S."; }
    arg rate kind=link type=float quantity="angle/time" unit="Hz" { doc "Rate."; }
    arg top kind=const type=float quantity="angle/time" unit="rpm" min=0 default=10.471975 { doc "Top."; }
    arg low kind=const type=float quantity="angle/time" default=0 { doc "Low."; }
    output out type=float quantity="angle/time" unit="Hz" { doc "Out."; }
    output all type=float size=3 quantity="angle/time" unit="rpm" { doc "All."; }
}
"#;

const PARAM: &str = "param p type=float quantity=\"angle/time\" unit=\"Hz\" default=628.31854";

/// Returns a project with one param for two blocks, one of them in an instance.
fn files() -> Files {
    let top = format!(
        "{PARAM}
param q type=float quantity=\"1\" default=1
block t module=turn {{ at 0 0; arg s=fast top=628.31854; show top low rate; input rate param=p; }}
block i graph=inner {{ at 0 0; arg run=fast; show k; param k from=p; }}
block j graph=inner {{ at 0 0; arg run=fast; show k; }}
"
    );
    let inner = "schedule run
param k type=float quantity=\"angle/time\" unit=\"rpm\" default=5
block a module=turn { at 0 0; arg s=run; input rate param=k; }
";
    let mut files = nested::project(&top, &[("inner", inner)]);
    files.insert("catalog/modules/turn.nfmod".to_owned(), TURN.into());
    files
}

fn workspace() -> Memory {
    open(&files(), flat::NAME)
}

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
fn a_command_sets_and_clears_the_unit() {
    let mut workspace = workspace();
    assert_eq!(errors(&workspace), [""; 0]);
    for (json, expected) in [
        (
            r#"{"op": "add_param", "in": "inner", "name": "x", "type": "float", "quantity": "angle/time", "unit": "rpm", "default": 10, "min": 0, "max": 20}"#,
            &[
                "inner.nfgraph",
                "+param x type=float quantity=\"angle/time\" unit=\"rpm\" default=10.0 min=0.0 max=20.0",
            ][..],
        ),
        (
            r#"{"op": "change_param", "in": "inner", "name": "x", "unit": "Hz"}"#,
            &[
                "inner.nfgraph",
                "-param x type=float quantity=\"angle/time\" unit=\"rpm\" default=10.0 min=0.0 max=20.0",
                "+param x type=float quantity=\"angle/time\" unit=\"Hz\" default=10.0 min=0.0 max=20.0",
            ],
        ),
        (
            r#"{"op": "change_param", "in": "inner", "name": "x", "unit": null, "default": 11}"#,
            &[
                "inner.nfgraph",
                "-param x type=float quantity=\"angle/time\" unit=\"Hz\" default=10.0 min=0.0 max=20.0",
                "+param x type=float quantity=\"angle/time\" default=11 min=0.0 max=20.0",
            ],
        ),
        (
            r#"{"op": "change_param", "in": "inner", "name": "x", "unit": "rpm"}"#,
            &[
                "inner.nfgraph",
                "-param x type=float quantity=\"angle/time\" default=11 min=0.0 max=20.0",
                "+param x type=float quantity=\"angle/time\" unit=\"rpm\" default=11 min=0.0 max=20.0",
            ],
        ),
        // The other quantity has no unit.
        (
            r#"{"op": "change_param", "in": "inner", "name": "x", "quantity": "1/time", "unit": null}"#,
            &[
                "inner.nfgraph",
                "-param x type=float quantity=\"angle/time\" unit=\"rpm\" default=11 min=0.0 max=20.0",
                "+param x type=float quantity=\"1/time\" default=11 min=0.0 max=20.0",
            ],
        ),
    ] {
        assert_lines(&mut workspace, json, expected);
    }
}

#[test]
fn a_command_that_leaves_a_wrong_unit_is_refused() {
    let mut workspace = workspace();
    for (fields, expected) in [
        (
            r#""name": "q", "unit": "Hz""#,
            "Unexpected unit beside quantity 1 on param q, expected angle/time",
        ),
        (
            r#""name": "p", "quantity": "1/time""#,
            "Unexpected unit beside quantity 1/time on param p, expected angle/time",
        ),
        (
            r#""name": "p", "type": "int", "default": 1"#,
            "Unexpected unit on int parameter p",
        ),
    ] {
        let json = format!(r#"{{"op": "change_param", "in": "{TOP}", {fields}}}"#);
        assert_error(
            &mut workspace,
            &json,
            &format!("[edit error]: Invalid change of {TOP}, {expected}"),
        );
    }
}

fn to_json(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).expect("answer has a JSON form")
}

#[test]
fn an_answer_has_the_unit_beside_the_quantity() {
    let workspace = workspace();
    let view = workspace.view(Origin::User).expect("access is on");
    let query = view.query();
    let module = to_json(query.module("turn").expect("module exists").module);
    let item = |value: &Value| {
        let mut value = value.clone();
        let fields = value.as_object_mut().expect("item is an object");
        fields.remove("doc");
        value
    };
    assert_eq!(
        item(&module["arg"][1]),
        json!({"name": "rate", "kind": "link", "type": "float", "quantity": "angle/time", "unit": "Hz"})
    );
    let number = f64::from(10.471_975_f32);
    let top = item(&module["arg"][2]);
    assert_eq!((&top["unit"], &top["min"]), (&json!("rpm"), &json!(0.0)));
    assert!((top["default"].as_f64().expect("default is a number") - number).abs() < 1e-6);
    assert_eq!(module["arg"][3].get("unit"), None);
    assert_eq!(
        item(&module["output"][0]),
        json!({"name": "out", "type": "float", "quantity": "angle/time", "unit": "Hz"})
    );
    assert_eq!(
        item(&module["output"][1]),
        json!({"name": "all", "type": "float", "size": 3, "quantity": "angle/time", "unit": "rpm"})
    );
    let graph = to_json(query.graph(None).expect("graph is known"));
    let params = &graph["param"];
    assert_eq!(
        (&params[0]["name"], &params[0]["unit"]),
        (&json!("p"), &json!("Hz"))
    );
    assert_eq!(params[1].get("unit"), None, "{params}");
    // The effective values.
    let params = to_json(query.params());
    let find = |name: &str| {
        let list = params["param"].as_array().expect("params are a list");
        list.iter()
            .find(|own| own["name"] == name)
            .expect("param exists")
    };
    assert_eq!(find("p")["unit"], "Hz", "{params}");
}

#[test]
fn a_drawing_has_the_unit_of_the_declaration() {
    let workspace = workspace();
    let view = workspace.view(Origin::User).expect("access is on");
    let query = view.query();
    let svg = query.drawing(None).expect("graph is known");
    // The catalog has the unit of a value without a choice. A value that a param of this
    // graph gives has the unit of that param, and any other the one of the instance.
    for line in [
        "top = 6000 rpm",
        "low = 0 rad/s",
        "rate = p = 100 Hz",
        "k = p = 100 Hz",
        "k = 47.746483 rpm",
    ] {
        assert!(svg.contains(&format!(">{line}<")), "{line}\n{svg}");
    }
}

fn paste(workspace: &mut Memory, copy: &nf_app::GraphCopy) -> Vec<String> {
    let project = workspace.snapshot().expect("project loads");
    let paste = project.paste(TOP, copy, Point { x: 0, y: 0 });
    let paste = paste.expect("copy fits");
    let basis = Basis::Complete(&paste.revisions);
    let applied = workspace.apply_from(Origin::User, "Paste", &paste.commands, basis);
    applied.expect("commands apply");
    let params = paste.params.iter().map(|param| param.name.to_string());
    params.collect()
}

#[test]
fn a_copy_has_the_unit() {
    let mut source = workspace();
    let project = source.snapshot().expect("project loads");
    let copying = project.copy(TOP, &selection(["t"], []));
    let copy = copying.expect("block exists").copy;
    assert!(copy.to_text().contains(PARAM), "{}", copy.to_text());

    let mut empty = files();
    let graph = format!("nodeflight-graph version=1\n{}", nested::SOURCES);
    empty.insert(TOP.to_owned(), graph.into());
    let mut target = open(&empty, flat::NAME);
    paste(&mut target, &copy);
    assert!(text(&target, TOP).contains(PARAM), "{}", text(&target, TOP));

    // Another unit is the same param, which keeps its declaration.
    let json = format!(r#"{{"op": "change_param", "in": "{TOP}", "name": "p", "unit": "rpm"}}"#);
    apply(&mut source, Origin::User, &json).expect("command applies");
    assert_eq!(paste(&mut source, &copy), [""; 0]);
    let text = text(&source, TOP);
    assert!(text.contains(&PARAM.replace("Hz", "rpm")), "{text}");
    assert_eq!(text.matches("param p").count(), 1, "{text}");
}

#[test]
fn a_message_about_a_value_has_the_unit() {
    let mut files = files();
    let inner = String::from_utf8(files["inner.nfgraph"].clone()).expect("file is UTF-8");
    let inner = inner.replace("default=5", "default=5 min=0 max=10");
    files.insert("inner.nfgraph".to_owned(), inner.into());
    let project = open(&files, flat::NAME).snapshot();
    let project = project.expect("project loads");
    let [block, param] = ["i", "k"].map(|name| Name::new(name).expect("name is valid"));
    let unbinding = project.unbind(TOP, &block, &param);
    let unset = unbinding.unset.iter();
    let unset: Vec<_> = unset.map(|v| (v.name.as_str(), v.value.as_str())).collect();
    assert_eq!(unset, [("i/k", "6000 rpm")]);

    let mut tuned = |value: &str| {
        let values = format!("nodeflight-vars version=1\nvalue p {value}\n");
        files.insert("b.nfvars".to_owned(), values.into());
        let project = open(&files, flat::NAME).snapshot();
        let graph = String::from_utf8(files[TOP].clone()).expect("file is UTF-8");
        files.insert(TOP.to_owned(), graph.replace("\"Hz\"", "\"rpm\"").into());
        project.expect("project loads")
    };
    let copy = tuned("62.831853").copy(TOP, &selection(["t"], []));
    let copy = copy.expect("block exists").copy;
    // The graph has another unit by then, which the message uses.
    let project = tuned("314.15927");
    let paste = project.paste(TOP, &copy, Point { x: 0, y: 0 });
    let kept = paste.expect("copy fits").kept.into_iter();
    let kept: Vec<_> = kept.map(|v| [v.name, v.present, v.copied]).collect();
    assert_eq!(kept, [["p", "3000 rpm", "600 rpm"].map(str::to_owned)]);
}

#[test]
fn a_subsystem_has_the_unit() {
    let mut workspace = workspace();
    let json = format!(
        r#"{{"op": "create_subsystem", "in": "{TOP}", "blocks": ["t"], "name": "s", "graph": "s", "path": "s.nfgraph"}}"#
    );
    apply(&mut workspace, Origin::User, &json).expect("block can move");
    let text = text(&workspace, "s.nfgraph");
    assert!(text.contains(PARAM), "{text}");
    assert_eq!(errors(&workspace), [""; 0]);
}
