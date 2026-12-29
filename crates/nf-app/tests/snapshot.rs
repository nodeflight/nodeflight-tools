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

//! What an editor asks a snapshot for before it changes a graph.

mod support;

use std::collections::BTreeSet;

use nf_app::command::{Command, NewBlockKind};
use nf_app::{Basis, BatchError, GraphOwner, Origin, Revisions, Snapshot};
use nf_core::model::{ArgumentValue, Name, ParamValue, Point};
use nf_layout::{Interface, Shape};
use support::{Memory, commands, flat, levels, nested, projects};

const AT: Point = Point { x: 40, y: 900 };

fn snapshot(workspace: &Memory) -> Snapshot {
    workspace.snapshot().expect("project loads")
}

/// Returns the paths of the graphs that the user can change.
fn own_graphs(project: &Snapshot) -> Vec<String> {
    let graphs = project.graphs().into_iter();
    let own = graphs.filter(|file| !matches!(file.owner, GraphOwner::Library { .. }));
    own.map(|file| file.path.to_owned()).collect()
}

/// Every module and graph gives a block that the project loads and saves with,
/// at the size that the diagram then has.
#[test]
fn a_new_block_of_every_part_is_valid() {
    for (name, files) in support::all() {
        let mut workspace = support::open(&files, name);
        let texts = |w: &Memory| {
            let paths = w
                .view(Origin::User)
                .expect("access is on")
                .files()
                .into_iter();
            let read = |path: String| {
                w.view(Origin::User)
                    .expect("access is on")
                    .read(&path)
                    .map(<[u8]>::to_vec)
            };
            paths.map(|file| read(file.path)).collect::<Vec<_>>()
        };
        let before = texts(&workspace);
        let project = snapshot(&workspace);
        for path in own_graphs(&project) {
            for part in project.parts() {
                let new = project.new_block(&path, part.kind.clone(), AT);
                let (block, size) = new.expect("part is known");
                let label = format!("{name} {path} {}", part.name);
                let mut revisions = project.revisions(&path);
                revisions.extend(project.part_revision(&path, &part.kind));
                let added = block.name.clone();
                let batch = [Command::AddBlock(block)];
                let basis = Basis::Complete(&revisions);
                let mut applied = workspace.apply_from(Origin::User, "Add", &batch, basis);
                if let Err(BatchError::Unconfirmed(additions)) = applied {
                    let agreed = additions.confirm();
                    applied =
                        workspace.apply_confirmed(Origin::User, "Add", &batch, basis, &agreed);
                }
                applied.unwrap_or_else(|error| panic!("{label}: {error}"));
                let changed = snapshot(&workspace);
                let (_, graph) = changed.graph(&path).expect("graph exists");
                let block = graph.blocks.get(&added).expect("block exists");
                let shape = match changed.target(&path, &added) {
                    Some(target) => {
                        let (_, target) = changed.graph(target).expect("graph exists");
                        Shape::of_block(block, Interface::Graph(target))
                    }
                    None => {
                        let catalog = changed.project().catalog();
                        let module = catalog.modules.get(part.name).expect("module exists");
                        let interface = Interface::Module(module, catalog.symbol_of(block));
                        Shape::of_block(block, interface)
                    }
                };
                assert_eq!(shape.rectangle.size, size, "{label}");
                workspace.undo(Origin::User).expect("step exists");
            }
        }
        assert_eq!(texts(&workspace), before, "{name}");
    }
}

fn id(text: &str) -> Name {
    Name::new(text).expect("name is valid")
}

fn module(name: &str) -> NewBlockKind {
    NewBlockKind::Module(id(name))
}

#[test]
fn a_new_block_has_a_free_name() {
    let mut files = levels();
    // A name that a stage lists without a block.
    projects::edit(
        &mut files,
        flat::NAME,
        "include view",
        "include gain_2 view",
    );
    let mut workspace = support::open(&files, flat::NAME);
    let mut names = Vec::new();
    for _ in 0..3 {
        let new = snapshot(&workspace).new_block("top.nfgraph", module("gain"), AT);
        let (block, _) = new.expect("module is known");
        names.push(block.name.to_string());
        let batch = [Command::AddBlock(block)];
        workspace
            .apply(Origin::User, "Add", &batch)
            .expect("batch applies");
    }
    assert_eq!(names, ["gain", "gain_3", "gain_4"]);
    // The stage counts in the top graph only.
    let project = snapshot(&workspace);
    let new = project.new_block("outer.nfgraph", module("gain"), AT);
    assert_eq!(new.expect("module is known").0.name, id("gain"));
}

/// The graph stays a valid file, and the compiler names what is missing.
#[test]
fn a_new_block_lacks_what_only_the_user_knows() {
    let loop_graph = "schedule run\nblock a module=show { at 0 0; arg s=run; }\n";
    let mut workspace = support::open(&nested::project("", &[("loop", loop_graph)]), flat::NAME);
    let add = |workspace: &mut Memory, path: &str, name: &str| {
        let new = snapshot(workspace).new_block(path, module(name), AT);
        let (block, _) = new.expect("module is known");
        let arguments = block.arguments.clone();
        let batch = [Command::AddBlock(block)];
        workspace
            .apply(Origin::User, "Add", &batch)
            .expect("batch applies");
        arguments
    };
    // One schedule, so no other one is possible.
    let given = add(&mut workspace, "loop.nfgraph", "gain");
    let schedule = ArgumentValue::Text("run".to_owned());
    assert_eq!(given.into_iter().collect::<Vec<_>>(), [(id("s"), schedule)]);
    // The top graph has two, and the module that is the source of one names none.
    assert!(add(&mut workspace, "top.nfgraph", "gain").is_empty());
    assert!(add(&mut workspace, "top.nfgraph", "clock").is_empty());
    let found = workspace.diagnostics().into_iter();
    let found: BTreeSet<String> = found.map(|found| found.headline).collect();
    for headline in [
        "Missing input in of gain",
        "Missing argument s of gain",
        "Missing argument f of clock_2",
    ] {
        assert!(found.contains(headline), "{headline} in {found:?}");
    }
    workspace.save(Origin::User).expect("project is saved");
}

#[test]
fn a_preview_is_the_result_of_the_commands() {
    let batch = commands(
        r#"[{"op": "orient_block", "in": "sub/inner.nfgraph", "name": "s", "orient": "down"},
            {"op": "disconnect", "in": "sub/inner.nfgraph", "block": "s", "input": "b"},
            {"op": "remove_note", "in": "sub/inner.nfgraph", "note": 0, "expect": "Inner"}]"#,
    );
    let path = "sub/inner.nfgraph";
    let mut workspace = support::open(&levels(), flat::NAME);
    let project = snapshot(&workspace);
    let preview = project.preview(path, &batch).expect("commands apply");
    workspace
        .apply(Origin::User, "Change", &batch)
        .expect("batch applies");
    let changed = snapshot(&workspace);
    assert_eq!(changed.graph(path).map(|(_, graph)| graph), Some(&preview));
    assert_eq!(changed.preview(path, &batch), None);
    let library = commands(r#"[{"op": "move_block", "in": "none", "name": "s", "at": [0, 0]}]"#);
    assert_eq!(changed.preview(path, &library), None);
}

#[test]
fn the_revisions_are_those_of_the_graph_and_its_instances() {
    let workspace = support::open(&levels(), flat::NAME);
    let project = snapshot(&workspace);
    let paths = |path: &str| project.revisions(path).into_keys().collect::<Vec<_>>();
    assert_eq!(
        paths("outer.nfgraph"),
        ["outer.nfgraph", "sub/inner.nfgraph"]
    );
    assert_eq!(paths("none"), [""; 0]);
    let expected: Revisions = project.revisions("sub/inner.nfgraph");
    let read = workspace
        .view(Origin::User)
        .expect("access is on")
        .revision("sub/inner.nfgraph");
    assert_eq!(expected.values().next().copied(), read.ok());
}

#[test]
fn a_param_of_an_instance_has_a_value_with_its_file() {
    let files = projects::project("bench-lib");
    let workspace = support::open(&files, "bench-lib.nfproj");
    let project = snapshot(&workspace);
    let gain = project.project_param("lp", "gain").expect("block exists");
    assert_eq!(gain.as_str(), "lp/gain");
    let (file, value) = project.value(&gain).expect("file has a value");
    assert_eq!(file, "variables.nfvars");
    assert!(matches!(value, ParamValue::Number(number) if number.get() == 10.0));
    assert!(project.value("lp/none").is_none());
    assert_eq!(project.project_param("none", "gain"), None);
    let revisions = project.value_revisions(&gain);
    let paths: Vec<&str> = revisions.keys().map(String::as_str).collect();
    let library = "lib/nf-wave/lowpass1.nfgraph";
    assert_eq!(paths, [library, "system.nfgraph", "variables.nfvars"]);
    // The revisions suffice for the command.
    let set = r#"[{"op": "set_value", "in": "variables.nfvars", "name": "lp/gain", "value": 2.5}]"#;
    let mut workspace = workspace;
    let basis = Basis::Complete(&revisions);
    let applied = workspace.apply_from(Origin::User, "Set", &commands(set), basis);
    applied.unwrap_or_else(|error| panic!("{error}"));
}

/// The bindings lead from the inner instance to the param of the outermost graph.
#[test]
fn a_bound_param_stands_for_the_one_above() {
    let workspace = support::open(&levels(), flat::NAME);
    let project = snapshot(&workspace);
    let computed = project.analyse().computed;
    let mut count = 0;
    for instance in computed.instances.values().flatten() {
        for (param, expected) in &instance.params {
            let found = project.project_param(&instance.name, param);
            assert_eq!(found.as_ref(), Some(expected), "{}/{param}", instance.name);
            count += 1;
        }
    }
    assert!(count > 0);
}

/// Every `#@ origin` of a compiled project leads to a graph with the block, through the
/// instance that it names.
#[test]
fn an_origin_leads_to_its_graph() {
    let mut counts = [0; 2];
    for (name, files) in support::all() {
        let workspace = support::open(&files, name);
        let project = snapshot(&workspace);
        let compiled = nf_core::compile::compile(project.project());
        let Ok(compiled) = compiled else { continue };
        let texts = compiled.files.iter().map(|file| &file.bytes);
        for text in texts.filter_map(|bytes| std::str::from_utf8(bytes).ok()) {
            let origins = text.lines().filter_map(|l| l.strip_prefix("#@ origin "));
            for origin in origins {
                let mut words = origin.split(' ');
                let graphs = project.graphs_of(words.next().expect("origin has a file"));
                let mut values = words.filter_map(|word| word.split_once('='));
                let Some(("block", block)) = values.next() else {
                    continue;
                };
                let graph = match values.next() {
                    Some((_, instance)) => {
                        let instances = project.instances_to(instance);
                        let instances = instances.expect("instance is there");
                        assert_eq!(instances.len(), instance.split('/').count());
                        counts[1] += 1;
                        instances.last().expect("instance has a graph").1
                    }
                    None => project.project().top().path(),
                };
                assert!(graphs.contains(&graph), "{name}: {origin}");
                let (_, content) = project.graph(graph).expect("graph is there");
                assert!(content.blocks.get(block).is_some(), "{name}: {origin}");
                counts[0] += 1;
            }
        }
    }
    assert!(counts.iter().all(|count| *count > 0), "{counts:?}");
}

#[test]
fn a_graph_has_its_project_path_and_the_one_of_annotations() {
    let files = projects::project("bench-lib");
    let workspace = support::open(&files, "bench-lib.nfproj");
    let project = snapshot(&workspace);
    let library = "lib/nf-wave/lowpass1.nfgraph";
    for file in [library, "nf-wave/lowpass1.nfgraph"] {
        assert_eq!(project.graphs_of(file), [library]);
    }
    assert_eq!(project.graphs_of("system.nfgraph"), ["system.nfgraph"]);
    for file in ["lowpass1.nfgraph", "wave/lowpass1", "nf-wave", ""] {
        assert!(project.graphs_of(file).is_empty(), "{file}");
    }
    assert_eq!(project.instances_to("lp"), Some(vec![("lp", library)]));
    for instance in ["none", "filt", "lp/err", "lp/", ""] {
        assert_eq!(project.instances_to(instance), None, "{instance}");
    }
}
