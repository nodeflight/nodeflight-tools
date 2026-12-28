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

//! Blocks that only the top graph can have, against what the compiler reports.

mod support;

use std::collections::BTreeMap;

use nf_app::command::NewBlockKind;
use nf_app::{Origin, Place, Snapshot};
use nf_core::catalog::TopRole;
use nf_core::model::{GraphReference, Name, Named, Point};
use support::common::nested::Nested;
use support::{Files, Memory, flat, levels, open, selection};

const OFFSET: Point = Point { x: 40, y: 500 };
/// Library with a graph of its own.
const LIBRARY: &str = "name l\nversion \"1.0.0\"\ngraph t \"t.nfgraph\"\n";

fn snapshot(workspace: &Memory) -> Snapshot {
    let errors = workspace.load_errors();
    workspace.snapshot().unwrap_or_else(|| panic!("{errors:?}"))
}

fn module(name: &str) -> NewBlockKind {
    NewBlockKind::Module(Name::new(name).expect("name is valid"))
}

fn graph(name: &str) -> NewBlockKind {
    let name = Name::new(name).expect("name is valid");
    NewBlockKind::Graph {
        reference: GraphReference::Own(name),
        params: BTreeMap::new(),
    }
}

/// Returns why a graph cannot have a block, as a list shows it.
fn reason(project: &Snapshot, path: &str, kind: &NewBlockKind) -> Option<String> {
    let misplaced = project.misplaced(path, kind)?;
    Some(misplaced.reason())
}

/// Returns the errors about blocks in the wrong graph when the file has the block.
fn reported(files: &Files, path: &str, module: &str) -> Vec<String> {
    let mut files = files.clone();
    let graph = files.get_mut(path).expect("graph exists");
    graph.extend(format!("block new module={module} {{ at 0 900; }}\n").bytes());
    let errors = open(&files, flat::NAME).compile().err();
    let errors = errors.into_iter().flatten().map(|error| error.to_string());
    errors
        .filter(|error| error.contains("new in control loop"))
        .collect()
}

/// Checks every module in the graph at `path` against the compiler, and returns the
/// refused ones with the reason.
fn compared(files: &Files, path: &str) -> Vec<(String, String)> {
    let project = snapshot(&open(files, flat::NAME));
    let modules = project.project().catalog().modules.iter();
    let refused = modules.filter_map(|own| {
        let reason = reason(&project, path, &module(&own.name));
        let errors = reported(files, path, &own.name);
        assert_eq!(
            reason.is_some(),
            !errors.is_empty(),
            "{}: {errors:?}",
            own.name
        );
        Some((own.name.clone(), reason?))
    });
    refused.collect()
}

fn listed(reasons: &[(&str, &str)]) -> Vec<(String, String)> {
    let reasons = reasons.iter();
    reasons
        .map(|(name, reason)| ((*name).to_owned(), (*reason).to_owned()))
        .collect()
}

#[test]
fn the_rule_is_the_one_of_the_compiler() {
    let files = levels();
    assert_eq!(compared(&files, "top.nfgraph"), []);
    let mut below = listed(&[
        ("clock", "schedule source, top graph only"),
        ("divide", "schedule source, top graph only"),
        ("send", "hardware block, top graph only"),
        (
            "trigger",
            "hardware block and schedule source, top graph only",
        ),
    ]);
    below.sort();
    for path in ["outer.nfgraph", "sub/inner.nfgraph"] {
        let mut found = compared(&files, path);
        found.sort();
        assert_eq!(found, below, "{path}");
    }
    let mut workspace = open(&files, flat::NAME);
    let project = snapshot(&workspace);
    let trigger = project.misplaced("outer.nfgraph", &module("trigger"));
    let trigger = trigger.expect("module is for the top graph");
    assert_eq!(trigger.roles, [TopRole::Hardware, TopRole::ScheduleSource]);
    assert_eq!(trigger.place, Place::ControlLoop);
    assert_eq!(reason(&project, "outer.nfgraph", &module("other")), None);

    // The command adds what an editor refuses.
    let command = r#"{"op":"add_block","in":"outer","name":"p","module":"send","at":[0,900]}"#;
    support::apply(&mut workspace, Origin::User, command).expect("command applies");
}

/// A library can list the file of the top graph. The compiler takes it as a control loop
/// as soon as a graph of the project leads to it.
#[test]
fn a_top_graph_with_instances_is_a_control_loop_too() {
    let project = |user: &str| {
        Nested {
            lists: "library l path=\"lib/l\" version=\"1.0\"\ngraph user \"user.nfgraph\"",
            stages: "",
            top: "",
            files: &[
                ("lib/l/l.nflib", LIBRARY),
                ("lib/l/t.nfgraph", "schedule s\n"),
                ("user.nfgraph", user),
            ],
        }
        .files()
    };
    let as_top = |mut files: Files| {
        let text = files.get_mut(flat::NAME).expect("project file exists");
        let new = String::from_utf8_lossy(text).replace("top.nfgraph", "lib/l/t.nfgraph");
        *text = new.into_bytes();
        files
    };
    let unused = as_top(project(""));
    assert_eq!(compared(&unused, "lib/l/t.nfgraph"), []);

    let used = as_top(project(
        "schedule s\nblock i graph=\"l/t\" { at 0 0; arg s=s; }\n",
    ));
    let refused = compared(&used, "lib/l/t.nfgraph");
    assert_eq!(refused.len(), 4);
    for (name, reason) in refused {
        assert!(
            reason.ends_with(", top graph has instances"),
            "{name}: {reason}"
        );
    }
}

/// The compiler reports the block in the graph that has it, so no graph can take an
/// instance.
#[test]
fn an_instance_brings_the_blocks_of_its_graph() {
    let mut files = levels();
    let inner = files.get_mut("sub/inner.nfgraph").expect("graph exists");
    inner.extend(b"block out module=send { at 900 0; arg port=ser; }\n");
    let project = snapshot(&open(&files, flat::NAME));
    let expected = "contains hardware block send, top graph only";
    for path in ["top.nfgraph", "outer.nfgraph"] {
        for name in ["inner", "outer"] {
            let reason = reason(&project, path, &graph(name));
            assert_eq!(reason.as_deref(), Some(expected), "{name} in {path}");
        }
    }
    let clean = snapshot(&open(&levels(), flat::NAME));
    assert_eq!(reason(&clean, "top.nfgraph", &graph("outer")), None);

    let items = selection(["one", "solo", "view"], []);
    let copy = project
        .copy("top.nfgraph", &items)
        .expect("items exist")
        .copy;
    let error = project.paste("top.nfgraph", &copy, OFFSET);
    assert_eq!(
        error.expect_err("graphs have hardware").to_string(),
        "[edit error]: Cannot paste blocks, top graph only: hardware block send in graph inner, \
         hardware block send in graph outer"
    );
}

#[test]
fn a_paste_below_the_top_graph_names_every_module_that_is_refused() {
    let project = snapshot(&open(&levels(), flat::NAME));
    let (_, top) = project.graph("top.nfgraph").expect("graph exists");
    let sources = ["clock", "divide", "sum"];
    assert!(
        sources
            .iter()
            .all(|name| top.blocks.iter().any(|b| b.name() == *name))
    );
    let items = selection(sources, []);
    let cut = project
        .cut("top.nfgraph", &items)
        .expect("items exist")
        .copy;
    let error = project.paste("outer.nfgraph", &cut, OFFSET);
    assert_eq!(
        error.expect_err("schedules have sources").to_string(),
        "[edit error]: Cannot paste blocks, top graph only: schedule source clock, \
         schedule source divide"
    );
    project
        .paste("top.nfgraph", &cut, OFFSET)
        .expect("top graph can have the blocks");
    let sum = project.copy("top.nfgraph", &selection(["sum"], []));
    project
        .paste("outer.nfgraph", &sum.expect("item exists").copy, OFFSET)
        .expect("every graph can have the block");
}
