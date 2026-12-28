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

//! Difference between the saved files and the present state.

mod support;

use nf_app::{
    ChangeSite, ChangedItem, ContentChanges, FileRole, GraphItem, Origin, Site, Workspace,
};
use nf_core::diff::ContentEdit;
use support::common::flat;
use support::{Memory, all, commands, levels, open, projects};

/// Returns a line per change: the file, the text and the item that it leads to.
fn lines(workspace: &Memory) -> Vec<String> {
    let mut lines = Vec::new();
    for file in workspace.unsaved_files().changes() {
        let role = match &file.role {
            FileRole::Project => "project".to_owned(),
            FileRole::Top => "top".to_owned(),
            FileRole::Hardware => "hardware".to_owned(),
            FileRole::Variables => format!("variables {}", file.path),
            FileRole::Graph(name) => format!("graph {name}"),
        };
        match &file.content {
            ContentChanges::Items(items) => {
                for item in items {
                    let site = match &item.site {
                        ChangeSite::Removed => "gone".to_owned(),
                        ChangeSite::Unplaced => "none".to_owned(),
                        ChangeSite::Present(item) => shown(item),
                    };
                    lines.push(format!("{role}: {} => {site}", item.text));
                }
            }
            ContentChanges::Text => lines.push(format!("{role}: text")),
            ContentChanges::Invalid => lines.push(format!("{role}: invalid")),
        }
    }
    lines
}

fn shown(item: &ChangedItem) -> String {
    match item {
        ChangedItem::Site(Site::Graph { graph, item }) => match item {
            GraphItem::Graph => graph.clone(),
            GraphItem::Schedule(name)
            | GraphItem::Param(name)
            | GraphItem::Inport(name)
            | GraphItem::Outport(name)
            | GraphItem::Label(name)
            | GraphItem::Block(name) => format!("{graph} {name}"),
            GraphItem::Tag { label, tag } => format!("{graph} {label}.{tag}"),
            GraphItem::Input { block, input } => format!("{graph} {block}.{input}"),
            GraphItem::Note { text, position } => {
                format!("{graph} {text} {} {}", position.x, position.y)
            }
        },
        ChangedItem::Site(Site::Value(name)) => format!("value {name}"),
        ChangedItem::Site(Site::Peripheral(tag)) => format!("peripheral {tag}"),
        ChangedItem::Stages => "stages".to_owned(),
    }
}

fn apply(workspace: &mut Memory, json: &str) {
    let applied = workspace.apply(Origin::User, "Test", &commands(json));
    applied.expect("commands apply");
}

#[track_caller]
fn check(commands: &str, expected: &[&str]) {
    let mut workspace = open(&levels(), flat::NAME);
    assert_eq!(lines(&workspace), Vec::<String>::new());
    apply(&mut workspace, commands);
    assert_eq!(lines(&workspace), expected);
    workspace.save(Origin::User).expect("project is saved");
    assert_eq!(lines(&workspace), Vec::<String>::new());
    // The saved files are the new ones, so the undo is a change.
    workspace.undo(Origin::User).expect("step is undone");
    assert!(!lines(&workspace).is_empty());
}

#[test]
fn changes_lead_to_the_items_of_the_present_state() {
    check(
        r#"[
            {"op": "rename_block", "in": "top.nfgraph", "name": "view", "to": "log"},
            {"op": "disconnect", "in": "top.nfgraph", "block": "sum", "input": "c"},
            {"op": "connect", "in": "top.nfgraph", "block": "solo", "input": "u", "from": "one.one"},
            {"op": "move_block", "in": "top.nfgraph", "name": "one", "at": [100, 50]},
            {"op": "change_param", "in": "inner", "name": "k", "default": 3},
            {"op": "add_note", "in": "inner", "text": "New", "at": [10, 20]},
            {"op": "remove_note", "in": "inner", "note": 0, "expect": "Inner"}
        ]"#,
        &[
            "project: stage second block log: added => top.nfgraph log",
            "project: stage second block view: removed => gone",
            "top: block view: renamed to log => top.nfgraph log",
            "top: solo.u: sum.out -> one.one => top.nfgraph solo.u",
            "top: sum.c: removed two.two => gone",
            "top: layout block one at: 100 0 -> 100 50 => top.nfgraph one",
            "graph inner: interface param k default: 2 -> 3 => sub/inner.nfgraph k",
            "graph inner: layout note \"Inner\": removed 0 100 => gone",
            "graph inner: layout note \"New\": added 10 20 => sub/inner.nfgraph New 10 20",
        ],
    );
}

#[test]
fn values_lead_to_their_params() {
    check(
        r#"[
            {"op": "set_value", "name": "solo/k", "value": 2},
            {"op": "set_value", "name": "solo/c", "value": 6},
            {"op": "remove_value", "name": "one/gain"}
        ]"#,
        &[
            "variables a.nfvars: value one/gain: removed 4 => gone",
            "variables a.nfvars: value solo/k: 1 -> 2 => value solo/k",
            "variables b.nfvars: value solo/c: added 6 => value solo/c",
        ],
    );
}

#[test]
fn stages_and_labels_have_their_places() {
    check(
        r#"[
            {"op": "add_stage", "name": "third", "blocks": ["solo"]},
            {"op": "wires_to_label", "in": "top.nfgraph", "from": "sum.out", "name": "total"}
        ]"#,
        &[
            "project: stages: first, second -> first, second, third => stages",
            "project: stage third: added solo => stages",
            "top: layout label total: added sum.out => top.nfgraph total",
            "top: layout solo.u from: sum.out -> total.t1 => top.nfgraph solo.u",
            "top: layout view.in from: sum.out -> total.t2 => top.nfgraph view.in",
        ],
    );
}

#[test]
fn peripherals_have_their_tags() {
    let mut workspace = open(&projects::project("bench-lib"), "bench-lib.nfproj");
    apply(
        &mut workspace,
        r#"[
            {"op": "change_peripheral", "name": "bench_tim", "instance": "tim3_ch1"},
            {"op": "add_peripheral", "name": "spare", "instance": "tim2_ch1"}
        ]"#,
    );
    let expected = [
        "hardware: peripheral bench_tim instance: tim4_ch1 -> tim3_ch1 => peripheral bench_tim",
        "hardware: peripheral spare: added tim2_ch1 => peripheral spare",
    ];
    assert_eq!(lines(&workspace), expected);
}

#[test]
fn a_new_graph_is_a_file_of_its_own() {
    let mut workspace = open(&levels(), flat::NAME);
    apply(&mut workspace, r#"[{"op": "add_graph", "name": "new"}]"#);
    let changes = workspace.unsaved_files().changes();
    let new = &changes[1];
    assert_eq!(new.role, FileRole::Graph("new".to_owned()));
    assert_eq!(
        (new.edit, &new.content),
        (ContentEdit::Added, &ContentChanges::Text)
    );
    assert_eq!(
        lines(&workspace)[0],
        "project: graph new: added new.nfgraph => new.nfgraph"
    );
    // After a save, the undo removes the file.
    workspace.save(Origin::User).expect("project is saved");
    workspace.undo(Origin::User).expect("step is undone");
    let changes = workspace.unsaved_files().changes();
    assert_eq!(changes[1].edit, ContentEdit::Removed);
    assert_eq!(changes[1].role, FileRole::Graph("new".to_owned()));
    assert_eq!(
        lines(&workspace)[0],
        "project: graph new: removed new.nfgraph => gone"
    );
}

/// A reload is a step, and its undo gives texts that only differ in comments, or that have
/// errors.
#[test]
fn a_file_without_changed_items_is_named() {
    for (from, to, expected) in [
        ("// Values", "// Other", "variables a.nfvars: text"),
        (
            "value \"solo/k\" 1",
            "value 1",
            "variables a.nfvars: invalid",
        ),
    ] {
        let mut files = levels();
        let text = String::from_utf8(files["a.nfvars"].clone()).expect("file is UTF-8");
        files.insert("a.nfvars".to_owned(), text.replace(from, to).into_bytes());
        let mut workspace = Workspace::open(files, flat::NAME).expect("project opens");
        let mut other = workspace.recovery();
        assert!(other.take().is_none());
        let json = serde_json::json!({
            "files": {"a.nfvars": {"base": null, "text": {"text": text}}}
        });
        let recovery = serde_json::from_value(json).expect("JSON has the form");
        workspace.restore(&recovery).expect("texts are valid");
        assert_eq!(lines(&workspace), [expected]);
    }
}

/// The meaning of a file against nothing is the list of its items.
#[test]
fn every_project_compares_with_itself() {
    for (name, files) in all() {
        assert_eq!(lines(&open(&files, name)), Vec::<String>::new(), "{name}");
    }
}
