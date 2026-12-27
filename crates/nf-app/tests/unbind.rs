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

//! Removal of the binding of a param, which keeps the effective values.

mod support;

use std::collections::BTreeMap;

use nf_app::command::Command;
use nf_app::{Basis, GraphOwner, Origin, Unbinding};
use nf_core::model::{BlockKind, Name};
use support::{Files, Memory, all, flat, levels, open, projects, texts};

const OUTER: &str = "outer.nfgraph";
const TOP: &str = "top.nfgraph";

/// Returns [`levels`] with more values in its last variables file.
fn levels_with(values: &str) -> Files {
    let mut files = levels();
    let file = files.get_mut("b.nfvars").expect("file exists");
    file.extend(values.bytes());
    files
}

fn name(text: &str) -> Name {
    Name::new(text).expect("name is valid")
}

fn unbind(workspace: &mut Memory, path: &str, block: &str, param: &str) -> Unbinding {
    let project = workspace.snapshot().expect("project loads");
    let unbinding = project.unbind(path, &name(block), &name(param));
    let basis = Basis::Complete(&unbinding.revisions);
    let applied = workspace.apply_from(Origin::User, "Unbind", &unbinding.commands, basis);
    applied.unwrap_or_else(|error| panic!("{path}: {error}"));
    unbinding
}

/// Returns the effective value of every param of the netlist.
fn effective(workspace: &Memory) -> BTreeMap<String, String> {
    use nf_app::query::params::Origin::{Default, File};
    let view = workspace.view(Origin::User);
    let params = view.query().expect("project is readable").params();
    let params = params.param.expect("top graph is known").into_iter();
    let values = params.map(|param| {
        let value = param.value.expect("variables files are known");
        let (File { value, .. } | Default { value }) = value;
        (param.name.to_string(), value.to_string())
    });
    values.collect()
}

fn set(unbinding: &Unbinding) -> Vec<String> {
    let commands = unbinding.commands.iter();
    let set = commands.filter_map(|command| match command {
        Command::SetValue { name, .. } => Some(name.to_string()),
        _ => None,
    });
    set.collect()
}

fn unset(unbinding: &Unbinding) -> Vec<String> {
    let unset = unbinding.unset.iter();
    let unset = unset.map(|v| format!("{} {} ({})", v.name, v.value, v.reason));
    unset.collect()
}

#[test]
fn every_binding_goes_without_a_change_of_a_value() {
    let tuned = levels_with("value \"level\" 6\n");
    let mut count = 0;
    for (project_name, files) in all().into_iter().chain([(flat::NAME, tuned)]) {
        let mut workspace = open(&files, project_name);
        let project = workspace.snapshot().expect("project loads");
        let before = (effective(&workspace), texts(&workspace));
        for file in project.graphs() {
            if matches!(file.owner, GraphOwner::Library { .. }) {
                continue;
            }
            let (_, graph) = project.graph(file.path).expect("graph exists");
            for block in &graph.blocks {
                let BlockKind::Graph { bindings, .. } = &block.kind else {
                    continue;
                };
                for binding in bindings {
                    let (block, param) = (&block.name.value, &binding.name.value);
                    // The values that the instances have by the binding.
                    let analysis = project.analyse();
                    let computed = analysis.computed;
                    let scopes = match file.path {
                        TOP => vec![String::new()],
                        path => {
                            let instances = &computed.instances[path];
                            instances.iter().map(|i| format!("{}/", i.name)).collect()
                        }
                    };
                    let mut expected = before.0.clone();
                    for scope in scopes {
                        let from = binding.from.value.as_str();
                        let source = project.project_param(scope.trim_end_matches('/'), from);
                        let source = source.expect("param has a source");
                        let value = before.0[source.as_str()].clone();
                        expected.insert(format!("{scope}{block}/{param}"), value);
                    }
                    let unbinding = unbind(&mut workspace, file.path, block, param);
                    assert_eq!(unset(&unbinding), [""; 0]);
                    assert_eq!(effective(&workspace), expected, "{block}/{param}");
                    workspace.undo(Origin::User).expect("step exists");
                    assert_eq!(texts(&workspace), before.1);
                    count += 1;
                }
            }
        }
    }
    assert!(count >= 4, "{count}");
}

#[test]
fn each_instance_has_a_value_of_its_own() {
    let mut workspace = open(&levels_with("value \"level\" 6\n"), flat::NAME);
    let unbinding = unbind(&mut workspace, OUTER, "i", "k");
    assert_eq!(set(&unbinding), ["one/i/k", "two/i/k"]);
    let values = effective(&workspace);
    assert_eq!((&*values["one/i/k"], &*values["two/i/k"]), ("4", "6"));
}

#[test]
fn a_value_from_before_the_binding_does_not_come_back() {
    // `gain` has the default 3.
    for value in ["6", "3"] {
        let lines = format!("value \"level\" {value}\nvalue \"two/gain\" 1\n");
        let mut workspace = open(&levels_with(&lines), flat::NAME);
        unbind(&mut workspace, TOP, "two", "gain");
        assert_eq!(effective(&workspace)["two/gain"], value);
    }
}

#[test]
fn an_equal_default_needs_no_value() {
    let mut files = levels();
    projects::edit(&mut files, TOP, "default=2", "default=3.0");
    let mut workspace = open(&files, flat::NAME);
    let unbinding = unbind(&mut workspace, TOP, "two", "gain");
    assert_eq!(unbinding.commands.len(), 1);
}

#[test]
fn a_value_that_the_param_cannot_have_is_named() {
    // The instances differ, so one of them keeps its value.
    let mut files = levels_with("value \"level\" 6\n");
    let (from, to) = ("default=2 min=0 max=10", "default=2 min=0 max=5");
    projects::edit(&mut files, "sub/inner.nfgraph", from, to);
    projects::edit(&mut files, "b.nfvars", "\"two/j/k\" 7", "\"two/j/k\" 5");
    let mut workspace = open(&files, flat::NAME);
    let unbinding = unbind(&mut workspace, OUTER, "i", "k");
    assert_eq!(set(&unbinding), ["one/i/k"]);
    assert_eq!(unset(&unbinding), ["two/i/k 6 (outside limits)"]);
}

#[test]
fn a_project_without_a_variables_file_names_the_value() {
    let mut files = levels();
    let lists = "variables \"a.nfvars\"\nvariables \"b.nfvars\"\n";
    projects::edit(&mut files, flat::NAME, lists, "");
    let mut workspace = open(&files, flat::NAME);
    let unbinding = unbind(&mut workspace, TOP, "two", "gain");
    assert_eq!(unset(&unbinding), ["two/gain 2 (no variables file)"]);
    assert_eq!(unbinding.commands.len(), 1);
}

#[test]
fn a_graph_without_an_instance_names_the_default() {
    let mut files = levels();
    let list = "graph outer \"outer.nfgraph\"";
    let more = format!("{list}\ngraph spare \"spare.nfgraph\"");
    projects::edit(&mut files, flat::NAME, list, &more);
    let spare = "nodeflight-graph version=1\nschedule a\nparam g type=float quantity=\"1\" default=9\nblock s graph=inner { at 0 0; arg run=a; param k from=g; }\n";
    files.insert("spare.nfgraph".to_owned(), spare.into());
    let mut workspace = open(&files, flat::NAME);
    let unbinding = unbind(&mut workspace, "spare.nfgraph", "s", "k");
    assert_eq!(unset(&unbinding), ["s/k 9 (graph without instance)"]);
}

#[test]
fn a_changed_value_refuses_the_batch() {
    let mut workspace = open(&levels(), flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    let unbinding = project.unbind(OUTER, &name("i"), &name("k"));
    let other = r#"{"op": "set_value", "name": "one/gain", "value": 5}"#;
    support::apply(&mut workspace, Origin::User, other).expect("param exists");
    let basis = Basis::Complete(&unbinding.revisions);
    let error = workspace.apply_from(Origin::User, "Unbind", &unbinding.commands, basis);
    let error = error
        .expect_err("value has changed")
        .into_error()
        .to_string();
    assert!(
        error.starts_with("[conflict error]: Changed file a.nfvars"),
        "{error}"
    );
}

#[test]
fn what_is_not_bound_is_refused_by_the_command() {
    let mut workspace = open(&levels(), flat::NAME);
    let project = workspace.snapshot().expect("project loads");
    for (block, param) in [
        ("one", "gain"),
        ("sum", "k"),
        ("none", "k"),
        ("two", "none"),
    ] {
        let unbinding = project.unbind(TOP, &name(block), &name(param));
        assert_eq!((unbinding.commands.len(), unbinding.unset.len()), (1, 0));
        let applied = workspace.apply(Origin::User, "Unbind", &unbinding.commands);
        assert!(applied.is_err(), "{block}/{param}");
    }
}
