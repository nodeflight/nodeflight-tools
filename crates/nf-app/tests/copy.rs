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

//! Copies of graph items as texts, and their way into a graph.

mod support;

use nf_app::command::{Command, NewInput};
use nf_app::{Basis, GraphCopy, GraphOwner, Origin, Paste, Snapshot};
use nf_core::model::{Graph, Named, Point};
use support::common::{Random, mutate, recorders};
use support::{Files, Memory, all, flat, levels, open, projects, selection, text, texts};

const OFFSET: Point = Point { x: 40, y: 500 };

fn snapshot(workspace: &Memory) -> Snapshot {
    workspace.snapshot().expect("project loads")
}

fn copy(project: &Snapshot, path: &str, blocks: &[&str], notes: &[usize]) -> GraphCopy {
    let items = selection(blocks.iter().copied(), notes.iter().copied());
    let copy = project.copy(path, &items);
    copy.expect("items exist").copy
}

/// Copies every block and note; `None` for an empty graph.
fn copy_all(project: &Snapshot, path: &str) -> Option<GraphCopy> {
    let (_, graph) = project.graph(path)?;
    let blocks = graph.blocks.iter().map(Named::name);
    let items = selection(blocks, 0..graph.notes.len());
    let copying = project.copy(path, &items).ok()?;
    Some(copying.copy)
}

fn paste(workspace: &mut Memory, path: &str, copy: &GraphCopy) -> Paste {
    let paste = snapshot(workspace).paste(path, copy, OFFSET);
    let paste = paste.unwrap_or_else(|error| panic!("{path}: {error}"));
    let basis = Basis::Complete(&paste.revisions);
    let applied = workspace.apply_from(Origin::User, "Paste", &paste.commands, basis);
    applied.unwrap_or_else(|error| panic!("{path}: {error}"));
    paste
}

fn parse(text: &str) -> Result<GraphCopy, String> {
    GraphCopy::parse(text).map_err(|error| error.to_string())
}

/// Returns the source of an input that a paste adds, as the command has it.
fn source<'a>(paste: &'a Paste, block: &str, input: &str) -> Option<&'a NewInput> {
    let mut blocks = paste.commands.iter().filter_map(|command| match command {
        Command::AddBlock(new) => Some(new),
        _ => None,
    });
    let block = blocks.find(|new| new.name.as_str() == block);
    block.expect("block is pasted").inputs.get(input)
}

fn wire(source: Option<&NewInput>) -> String {
    match source {
        Some(NewInput::Wire { from, via, .. }) => format!("{from} {}", via.len()),
        Some(NewInput::Param(param)) => format!("param {param}"),
        Some(NewInput::Open) => "open".to_owned(),
        None => "no node".to_owned(),
    }
}

/// Returns the bench with other text in its top graph.
fn bench_with(from: &str, to: &str) -> Files {
    let mut files = projects::project("bench");
    let graph = files.get_mut("system.nfgraph").expect("graph exists");
    let text = String::from_utf8(graph.clone()).expect("graph is UTF-8");
    assert!(text.contains(from), "{from}");
    *graph = text.replace(from, to).into_bytes();
    files
}

#[test]
fn text_is_a_graph_file_with_its_origin() {
    let workspace = open(&projects::project("bench"), "bench.nfproj");
    let copy = copy(&snapshot(&workspace), "system.nfgraph", &["gen"], &[]);
    let expected = r#"nodeflight-copy version=1 project="bench" graph="system.nfgraph" {
    value "gen_offset" 0.0
}
nodeflight-graph version=1

param gen_offset type=float quantity="1" default=0.0 min=-100.0 max=100.0 {
    doc "Offset of the sine."
}

block gen module=add_f {
    at 520 60
    arg schedule=slow
    input a from="gen_amp_m.out"
    input b param=gen_offset
}
"#;
    assert_eq!(copy.to_text(), expected);
}

#[test]
fn every_graph_survives_the_text() {
    let mut count = 0;
    for (name, files) in all() {
        let project = snapshot(&open(&files, name));
        for file in project.graphs() {
            let Some(copy) = copy_all(&project, file.path) else {
                continue;
            };
            let text = copy.to_text();
            assert_eq!(parse(&text).as_ref(), Ok(&copy), "{name} {}", file.path);
            // A program that changes the text can use another layout.
            let loose = format!(
                "\n  {}",
                text.replace("\n    ", "\n\t  ").replace('\n', "\r\n")
            );
            assert_eq!(parse(&loose).as_ref(), Ok(&copy), "{name} {}", file.path);
            count += 1;
        }
    }
    assert!(count > 10, "{count}");
}

#[test]
fn every_graph_can_be_pasted_into_itself_and_undone() {
    for (name, files) in all() {
        let mut workspace = open(&files, name);
        let project = snapshot(&workspace);
        let graphs = project.graphs().into_iter();
        let own = graphs.filter(|file| !matches!(file.owner, GraphOwner::Library { .. }));
        let paths: Vec<String> = own.map(|file| file.path.to_owned()).collect();
        for path in &paths {
            let Some(copy) = copy_all(&project, path) else {
                continue;
            };
            let before = texts(&workspace);
            let pasted = paste(&mut workspace, path, &copy);
            assert_eq!(pasted.open, Vec::<String>::new(), "{name} {path}");
            assert_eq!(pasted.params, [], "{name} {path}");
            let after = snapshot(&workspace);
            let (_, graph) = after.graph(path).expect("graph exists");
            check_pasted(&copy, &pasted, graph);
            let together = texts(&workspace);
            workspace.undo(Origin::User).expect("step exists");
            assert_eq!(texts(&workspace), before, "{name} {path}");

            // A command between two others makes the workspace read the file after each.
            let doc = Command::SetGraphDoc {
                graph: path.clone(),
                doc: project.graph(path).and_then(|(_, graph)| graph.doc.clone()),
            };
            let commands = pasted.commands.iter();
            let single: Vec<Command> = commands.flat_map(|c| [c.clone(), doc.clone()]).collect();
            let applied = workspace.apply(Origin::User, "Paste", &single);
            applied.expect("batch applies");
            assert_eq!(texts(&workspace), together, "{name} {path}");
            workspace.undo(Origin::User).expect("step exists");
        }
    }
}

/// Checks that the new blocks are the old ones with other names and places.
fn check_pasted(copy: &GraphCopy, paste: &Paste, graph: &Graph) {
    let old = &copy.content().blocks;
    assert_eq!(old.len(), paste.blocks.len());
    let names: Vec<(&str, &str)> = old
        .iter()
        .map(Named::name)
        .zip(paste.blocks.iter().map(|name| name.as_str()))
        .collect();
    let renamed = |from: String| {
        let new = names.iter().find_map(|(old, new)| {
            let output = from.strip_prefix(old)?.strip_prefix('.')?;
            Some(format!("{new}.{output}"))
        });
        new.unwrap_or(from)
    };
    for (old, new) in old.iter().zip(&paste.blocks) {
        let new = graph.blocks.get(new).expect("block is new");
        assert_eq!(new.position.x, old.position.x + OFFSET.x);
        assert_eq!(new.position.y, old.position.y + OFFSET.y);
        assert_eq!((&new.kind, &new.arguments), (&old.kind, &old.arguments));
        let size = |block: &nf_core::model::Block| block.size.map(|size| size.value);
        assert_eq!((size(new), &new.doc), (size(old), &old.doc));
        let shown = |block: &nf_core::model::Block| -> Vec<String> {
            let names = block.shown.iter();
            names.map(|name| name.value.to_string()).collect()
        };
        assert_eq!(shown(new), shown(old));
        let sources = |block: &nf_core::model::Block| {
            let inputs = block.inputs.iter().map(|input| match &input.source {
                nf_core::model::Source::Wire { from, side, via } => {
                    (from.value.to_string(), Some(*side), via.clone())
                }
                nf_core::model::Source::Param(param) => (param.value.to_string(), None, vec![]),
                nf_core::model::Source::Open => (String::new(), None, vec![]),
            });
            inputs.collect::<Vec<_>>()
        };
        let expected = sources(old).into_iter().map(|(from, side, via)| {
            let is_inner = renamed(from.clone()) != from;
            let via = via.into_iter().filter(|_| is_inner).map(|point| Point {
                x: point.x + OFFSET.x,
                y: point.y + OFFSET.y,
            });
            (renamed(from), side, via.collect())
        });
        assert_eq!(sources(new), expected.collect::<Vec<_>>());
    }
    let notes = &graph.notes[paste.notes.clone()];
    let texts = |notes: &[nf_core::model::Note]| -> Vec<String> {
        notes.iter().map(|note| note.text.clone()).collect()
    };
    assert_eq!(texts(notes), texts(&copy.content().notes));
}

/// The names go to the order of the description. One that the module or the graph does
/// not have stays out of the new block.
#[test]
fn shown_names_are_copied() {
    let mut files = levels();
    for (path, from, to) in [
        (
            "top.nfgraph",
            "arg run=fast;",
            "arg run=fast; show k gone c u;",
        ),
        ("top.nfgraph", "arg s=slow;", "arg s=slow; show label in;"),
    ] {
        let file = files.get_mut(path).expect("file exists");
        let text = String::from_utf8(file.clone()).expect("file is UTF-8");
        *file = text.replace(from, to).into_bytes();
    }
    let mut workspace = open(&files, flat::NAME);
    let copy = copy(&snapshot(&workspace), "top.nfgraph", &["solo", "view"], &[]);
    let copied = parse(&copy.to_text()).expect("text is a copy");
    assert!(copied.to_text().contains("show k gone c u"));
    paste(&mut workspace, "top.nfgraph", &copied);
    let text = text(&workspace, "top.nfgraph");
    let shown: Vec<&str> = text.lines().filter(|l| l.starts_with("    show")).collect();
    assert_eq!(shown, ["    show u k c", "    show in label"]);
}

#[test]
fn names_continue_a_number() {
    let mut workspace = open(&projects::project("bench"), "bench.nfproj");
    let mut names = Vec::new();
    for _ in 0..3 {
        // Each copy is one of the block that the last paste has added.
        let last = names.last().map_or("lp", String::as_str);
        let items = copy(&snapshot(&workspace), "system.nfgraph", &[last], &[]);
        let pasted = paste(&mut workspace, "system.nfgraph", &items);
        names.push(pasted.blocks[0].to_string());
    }
    assert_eq!(names, ["lp_2", "lp_3", "lp_4"]);
    workspace
        .apply(
            Origin::User,
            "Remove",
            &support::commands(r#"[{"op":"remove_block","in":"system.nfgraph","name":"lp_3"}]"#),
        )
        .expect("block exists");
    let items = copy(
        &snapshot(&workspace),
        "system.nfgraph",
        &["lp", "lp_2"],
        &[],
    );
    let pasted = paste(&mut workspace, "system.nfgraph", &items);
    assert_eq!(
        pasted.blocks.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
        ["lp_3", "lp_5"]
    );
}

#[test]
fn a_new_block_does_not_take_the_name_that_a_broken_wire_reads() {
    let files = bench_with("from=\"tf_us.out\"", "from=\"gen_2.out\"");
    let mut workspace = open(&files, "bench.nfproj");
    let items = copy(&snapshot(&workspace), "system.nfgraph", &["gen"], &[]);
    let pasted = paste(&mut workspace, "system.nfgraph", &items);
    assert_eq!(pasted.blocks[0].as_str(), "gen_3");
}

#[test]
fn a_name_in_a_stage_is_taken() {
    let mut workspace = open(&levels(), flat::NAME);
    let project = snapshot(&workspace);
    let items = copy(&project, "outer.nfgraph", &["end"], &[]);
    let text = items.to_text().replace("block end", "block view");
    let items = parse(&text).expect("text is a copy");
    workspace
        .apply(
            Origin::User,
            "Rename",
            &support::commands(
                r#"[{"op":"rename_block","in":"outer.nfgraph","name":"end","to":"view"}]"#,
            ),
        )
        .expect("block exists");
    // The stage is one of the top graph only.
    assert_eq!(
        paste(&mut workspace, "sub/inner.nfgraph", &items).blocks[0].as_str(),
        "view"
    );
    assert_eq!(
        paste(&mut workspace, "top.nfgraph", &items).blocks[0].as_str(),
        "view_2"
    );
}

#[test]
fn a_value_without_a_param_does_not_go_to_the_copy() {
    let mut files = levels();
    let values = files.get_mut("b.nfvars").expect("file exists");
    values.extend(b"value \"c\" 9\nvalue \"two/s/c\" 9\nvalue \"g/c\" 9\n");
    let mut workspace = open(&files, flat::NAME);
    let items = copy(&snapshot(&workspace), "sub/inner.nfgraph", &["g", "s"], &[]);
    for (path, blocks, param) in [
        ("top.nfgraph", ["g_2", "s"], "c_2"),
        ("outer.nfgraph", ["g", "s_2"], "c"),
    ] {
        let pasted = paste(&mut workspace, path, &items);
        let names: Vec<&str> = pasted.blocks.iter().map(|name| name.as_str()).collect();
        assert_eq!(names, blocks, "{path}");
        let params = pasted.params.iter().map(|param| param.name.as_str());
        assert_eq!(params.collect::<Vec<_>>(), ["k", param], "{path}");
    }
}

#[test]
fn wires_from_outside_stay_in_the_graph_of_the_copy() {
    let mut workspace = open(&projects::project("bench"), "bench.nfproj");
    let blocks = ["lp_err", "lp_rate", "lp"];
    let items = copy(&snapshot(&workspace), "system.nfgraph", &blocks, &[]);

    let pasted = paste(&mut workspace, "system.nfgraph", &items);
    assert_eq!(wire(source(&pasted, "lp_err_2", "pos")), "gen.out 0");
    assert_eq!(wire(source(&pasted, "lp_err_2", "neg")), "lp_2.out 4");
    assert_eq!(wire(source(&pasted, "lp_rate_2", "b")), "param lp_gain");
    assert_eq!(pasted.open, Vec::<String>::new());

    // The source has another name by now, which is not the one that was copied.
    workspace
        .apply(
            Origin::User,
            "Rename",
            &support::commands(
                r#"[{"op":"rename_block","in":"system.nfgraph","name":"gen","to":"sum"}]"#,
            ),
        )
        .expect("block exists");
    let pasted = paste(&mut workspace, "system.nfgraph", &items);
    assert_eq!(wire(source(&pasted, "lp_err_3", "pos")), "open");
    assert_eq!(pasted.open, ["lp_err_3.pos"]);

    // A project with another name has other blocks, whatever their names.
    let mut other = projects::project("bench");
    let file = other.get_mut("bench.nfproj").expect("project file exists");
    let text = String::from_utf8(file.clone()).expect("project file is UTF-8");
    *file = text.replace("name bench", "name other").into_bytes();
    let mut other = open(&other, "bench.nfproj");
    let pasted = paste(&mut other, "system.nfgraph", &items);
    assert_eq!(pasted.open, ["lp_err_2.pos"]);
    assert_eq!(wire(source(&pasted, "lp_err_2", "neg")), "lp_2.out 4");
}

#[test]
fn an_inport_is_a_source_of_the_same_graph_only() {
    let mut workspace = open(&levels(), flat::NAME);
    let items = copy(&snapshot(&workspace), "sub/inner.nfgraph", &["s"], &[0]);
    let pasted = paste(&mut workspace, "sub/inner.nfgraph", &items);
    assert_eq!(wire(source(&pasted, "s_2", "a")), "u 0");
    assert_eq!(wire(source(&pasted, "s_2", "b")), "g.out 0");
    assert_eq!(pasted.notes, 1..2);
    let pasted = paste(&mut workspace, "outer.nfgraph", &items);
    assert_eq!(pasted.open, ["s.a", "s.b"]);
    assert_eq!(pasted.notes, 0..1);
    // The schedule of the copy stays, and the compiler reports that it is missing.
    assert!(text(&workspace, "outer.nfgraph").contains("arg s=run"));
    let errors = workspace.diagnostics();
    let mut errors = errors.iter().map(|error| error.headline.as_str());
    assert!(
        errors.any(|headline| headline.contains("schedule run")),
        "{:?}",
        workspace.diagnostics()
    );
}

#[test]
fn a_param_is_added_with_its_declaration() {
    let mut workspace = open(&levels(), flat::NAME);
    let items = copy(&snapshot(&workspace), "sub/inner.nfgraph", &["g", "s"], &[]);
    let pasted = paste(&mut workspace, "outer.nfgraph", &items);
    let names = pasted
        .params
        .iter()
        .map(|p| (p.original.as_str(), p.name.as_str()));
    assert_eq!(names.collect::<Vec<_>>(), [("k", "k"), ("c", "c")]);
    let project = snapshot(&workspace);
    let kinds = |path: &str, name: &str| {
        let (_, graph) = project.graph(path).expect("graph exists");
        let param = graph.params.get(name).expect("param exists");
        (param.kind.clone(), param.doc.clone())
    };
    for name in ["k", "c"] {
        assert_eq!(
            kinds("outer.nfgraph", name),
            kinds("sub/inner.nfgraph", name)
        );
    }
    // The second time, the graph has them.
    let pasted = paste(&mut workspace, "outer.nfgraph", &items);
    assert_eq!(pasted.params, []);
    assert_eq!(wire(source(&pasted, "g_2", "k")), "param k");
}

#[test]
fn a_param_with_another_declaration_stays_and_the_copy_gets_its_own() {
    let present = r#"param lp_gain type=float quantity="1/time" default=10.0 min=0.0 max=500.0"#;
    let items = {
        let workspace = open(&projects::project("bench"), "bench.nfproj");
        copy(&snapshot(&workspace), "system.nfgraph", &["lp_rate"], &[])
    };
    for (other, name) in [
        // The same values in another spelling.
        (
            r#"param lp_gain type=float quantity="1/time" default=1e1 min=0 max=500"#,
            None,
        ),
        (
            r#"param lp_gain type=float quantity="1/time" default=11.0 min=0.0 max=500.0"#,
            Some("lp_gain_2"),
        ),
        (
            r#"param lp_gain type=float quantity="1/time" default=10.0 min=0.0 max=501.0"#,
            Some("lp_gain_2"),
        ),
        (
            r#"param lp_gain type=float quantity="1/time" default=10.0"#,
            Some("lp_gain_2"),
        ),
        (
            r#"param lp_gain type=float quantity="1" default=10.0 min=0.0 max=500.0"#,
            Some("lp_gain_2"),
        ),
        (
            r#"param lp_gain type=int quantity="1/time" default=10 min=0 max=500"#,
            Some("lp_gain_2"),
        ),
    ] {
        let mut workspace = open(&bench_with(present, other), "bench.nfproj");
        let pasted = paste(&mut workspace, "system.nfgraph", &items);
        let new = pasted.params.first().map(|param| param.name.as_str());
        assert_eq!(new, name, "{other}");
        let expected = format!("param {}", name.unwrap_or("lp_gain"));
        assert_eq!(wire(source(&pasted, "lp_rate_2", "b")), expected);
        let text = text(&workspace, "system.nfgraph");
        assert!(text.contains(other), "present declaration stays: {other}");
        assert_eq!(
            text.contains(&present.replace("lp_gain", "lp_gain_2")),
            name.is_some()
        );
    }
}

#[test]
fn a_param_without_a_declaration_is_one_of_the_graph() {
    let mut workspace = open(&projects::project("bench"), "bench.nfproj");
    let text = |param: &str| {
        let block = format!("block a module=mul_f {{ at 0 0; input b param={param}; }}");
        format!(
            "nodeflight-copy version=1 project=p graph=\"g\"\nnodeflight-graph version=1\n{block}\n"
        )
    };
    let known = parse(&text("lp_gain")).expect("text is a copy");
    let pasted = paste(&mut workspace, "system.nfgraph", &known);
    assert_eq!(wire(source(&pasted, "a", "b")), "param lp_gain");
    let unknown = parse(&text("other")).expect("text is a copy");
    let pasted = paste(&mut workspace, "system.nfgraph", &unknown);
    assert_eq!(pasted.open, ["a_2.b"]);
    assert_eq!(pasted.params, []);
}

#[test]
fn a_copy_of_a_library_graph_names_the_library() {
    let (name, files) = ("servo-wave.nfproj", projects::servo_wave());
    let mut workspace = open(&files, name);
    let project = snapshot(&workspace);
    let mut found = 0;
    let graphs = project.graphs().into_iter();
    let libraries = graphs.filter(|file| matches!(file.owner, GraphOwner::Library { .. }));
    for file in libraries {
        let Some(copy) = copy_all(&project, file.path) else {
            continue;
        };
        let pasted = paste(&mut workspace, project.graphs()[0].path, &copy);
        workspace.undo(Origin::User).expect("step exists");
        assert_eq!(pasted.blocks.len(), copy.content().blocks.len());
        found += 1;

        // The file of the library itself does not change.
        let own = project
            .paste(file.path, &copy, OFFSET)
            .expect("parts are known");
        let error = workspace.apply(Origin::User, "Paste", &own.commands);
        let error = error
            .expect_err("file of a library")
            .into_error()
            .to_string();
        assert!(error.starts_with("[edit error]: Cannot change "), "{error}");
    }
    assert!(found > 0);
}

#[test]
fn an_own_graph_of_a_library_gets_the_name_of_the_library() {
    let block = "block i graph=\"inner\" { at 0 0; arg run=run; }";
    let nested = support::nested::Nested {
        lists: "library lib path=\"lib\" version=\"0.1.0\"",
        stages: "",
        top: support::nested::SOURCES,
        files: &[
            ("a.nfvars", ""),
            ("b.nfvars", ""),
            (
                "lib/library.nflib",
                "name lib\nversion \"0.1.0\"\ngraph outer \"outer.nfgraph\"\ngraph inner \"inner.nfgraph\"",
            ),
            ("lib/outer.nfgraph", &format!("schedule run\n{block}")),
            ("lib/inner.nfgraph", "schedule run"),
        ],
    };
    let files = nested.files();
    let workspace = open(&files, flat::NAME);
    assert_eq!(workspace.load_errors(), []);
    let project = snapshot(&open(&files, flat::NAME));
    let mut references = Vec::new();
    for file in project.graphs() {
        if !matches!(file.owner, GraphOwner::Library { .. }) {
            continue;
        }
        for block in copy_all(&project, file.path)
            .iter()
            .flat_map(|c| &c.content().blocks)
        {
            if let nf_core::model::BlockKind::Graph { reference, .. } = &block.kind {
                let reference = reference.value.to_string();
                references.push(reference);
            }
        }
    }
    assert_eq!(references, ["lib/inner"]);
}

#[test]
fn unknown_modules_and_graphs_refuse_the_paste() {
    let project = snapshot(&open(&levels(), flat::NAME));
    let items = copy(&project, "outer.nfgraph", &["end", "i", "j"], &[]);
    let text = items.to_text().replace("module=show", "module=other");
    let items = parse(&text).expect("text is a copy");
    let bench = snapshot(&open(&projects::project("bench"), "bench.nfproj"));
    let error = bench.paste("system.nfgraph", &items, OFFSET);
    let error = error.expect_err("parts are unknown").to_string();
    assert_eq!(
        error,
        "[edit error]: Cannot paste blocks, unknown graph inner, module other"
    );
    let error = bench.paste("other.nfgraph", &items, OFFSET);
    let error = error.expect_err("graph is unknown").to_string();
    assert_eq!(error, "[edit error]: Unknown graph other.nfgraph");
}

#[test]
fn a_graph_does_not_get_a_copy_that_contains_it() {
    let project = snapshot(&open(&levels(), flat::NAME));
    let containers = |path| project.containers(path).into_iter().collect::<Vec<_>>();
    let all = ["outer.nfgraph", "sub/inner.nfgraph", "top.nfgraph"];
    assert_eq!(containers("sub/inner.nfgraph"), all);
    assert_eq!(
        containers("outer.nfgraph"),
        ["outer.nfgraph", "top.nfgraph"]
    );
    assert_eq!(containers("top.nfgraph"), ["top.nfgraph"]);

    let items = copy(&project, "top.nfgraph", &["one", "solo", "sum"], &[]);
    for (path, expected) in [
        ("top.nfgraph", None),
        ("outer.nfgraph", Some("outer")),
        // `outer` has instances of `inner`.
        ("sub/inner.nfgraph", Some("inner, outer")),
    ] {
        let error = project.paste(path, &items, OFFSET).map(|_| ()).err();
        let error = error.map(|error| error.to_string());
        let expected = expected
            .map(|names| format!("[edit error]: Cannot paste blocks, recursive graph {names}"));
        assert_eq!(error, expected, "{path}");
    }
}

/// A client gets the block, and the compiler reports the loop.
#[test]
fn the_command_adds_a_recursive_instance_with_an_error() {
    let mut workspace = open(&levels(), flat::NAME);
    let command = r#"{"op":"add_block","in":"inner","name":"r","graph":"outer","at":[0,900]}"#;
    support::apply(&mut workspace, Origin::User, command).expect("command applies");
    let errors = workspace.compile().expect_err("graph contains itself");
    let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
    let is_named = |error: &String| error.contains("[graph error]: Recursive graph");
    assert!(errors.iter().any(is_named), "{errors:?}");
}

#[test]
fn a_paste_from_an_outdated_state_is_refused() {
    let mut workspace = open(&levels(), flat::NAME);
    let project = snapshot(&workspace);
    let items = copy(&project, "outer.nfgraph", &["i"], &[]);
    let pasted = project
        .paste("top.nfgraph", &items, OFFSET)
        .expect("parts are known");
    // The new instance takes its ports from this graph.
    workspace
        .apply(
            Origin::User,
            "Add",
            &support::commands(
                r#"[{"op":"add_param","in":"inner","name":"new","type":"bool","default":true}]"#,
            ),
        )
        .expect("command applies");
    let before = texts(&workspace);
    let basis = Basis::Complete(&pasted.revisions);
    let error = workspace.apply_from(Origin::User, "Paste", &pasted.commands, basis);
    let error = error.expect_err("graph has changed").into_error();
    assert_eq!(error.code(), "conflict error");
    assert_eq!(texts(&workspace), before);
}

#[test]
fn items_that_do_not_exist_are_no_copy() {
    let project = snapshot(&open(&projects::project("bench"), "bench.nfproj"));
    let error = |path: &str, blocks: &[&str], notes: &[usize]| {
        let items = selection(blocks.iter().copied(), notes.iter().copied());
        let copy = project.copy(path, &items);
        copy.expect_err("items are unknown").to_string()
    };
    let top = "system.nfgraph";
    assert_eq!(error("a", &["gen"], &[]), "[copy error]: Unknown graph a");
    assert_eq!(
        error(top, &["gen", "x"], &[]),
        "[copy error]: Unknown block x"
    );
    assert_eq!(error(top, &["gen"], &[1]), "[copy error]: Unknown note 1");
    assert_eq!(
        error(top, &[], &[]),
        "[copy error]: Missing blocks, labels and notes"
    );
}

#[test]
fn other_texts_are_refused_with_a_reason() {
    let head = "nodeflight-copy version=1 project=p graph=\"g\"\n";
    let graph = "nodeflight-graph version=1\n";
    let note = "note \"N\" { at 0 0; }\n";
    let other = "[copy error]: Expected copied blocks or notes";
    for (text, expected) in [
        (String::new(), other),
        ("Some words".to_owned(), other),
        (format!("{graph}{note}"), other),
        (
            "nodeflight-copy".to_owned(),
            "[copy error]: Invalid copy, Missing property version",
        ),
        (
            "nodeflight-copying a=1".to_owned(),
            "[copy error]: Invalid copy, Expected node nodeflight-copy, found nodeflight-copying",
        ),
        (
            format!("{}{graph}{note}", head.replace("=1", "=2")),
            "[copy error]: Invalid copy, Unknown version 2, expected 1",
        ),
        (
            format!("{}{graph}{note}", head.replace("project=p", "project=1")),
            "[copy error]: Invalid copy, Expected text for property project",
        ),
        (
            format!(
                "{}{graph}{note}",
                head.replace("project=p", "project=\"a b\"")
            ),
            "[copy error]: Invalid copy, Invalid project a b",
        ),
        (
            format!("{}{graph}{note}", head.replace("\"g\"", "\"/g\"")),
            "[copy error]: Invalid copy, Invalid graph /g",
        ),
        (
            format!("{}{graph}{note}", head.replace("project", "other")),
            "[copy error]: Invalid copy, Unknown property other",
        ),
        (
            format!("{head}{graph}"),
            "[copy error]: Invalid copy, Missing blocks, labels and notes",
        ),
        (
            format!("{head}{graph}{note}schedule a"),
            "[copy error]: Invalid copy, Unexpected node schedule",
        ),
        (
            format!("{head}{graph}doc \"D\"\n{note}"),
            "[copy error]: Invalid copy, Unexpected node doc",
        ),
        (
            format!("{head}{graph}{note}inport a {{ at 0 0; }}"),
            "[copy error]: Invalid copy, Unexpected node inport",
        ),
        (format!("{head}{graph}note \"N\" {{ at 0"), ""),
        (format!("{head}{graph}note \"N\""), ""),
        (format!("{head}{note}"), ""),
        (head.to_owned(), ""),
    ] {
        let error = parse(&text).expect_err("text is no copy");
        if expected.is_empty() {
            assert!(
                error.starts_with("[copy error]: Invalid copy, "),
                "{text}: {error}"
            );
            assert!(error.len() > 32, "{text}: {error}");
        } else {
            assert_eq!(error, expected, "{text}");
        }
    }
}

const PIECES: &[&[u8]] = &[
    b"{",
    b"}",
    b"\"",
    b"\\",
    b"\0",
    b"\xc3",
    b"9",
    b"-",
    b";",
    b"\n",
    b"=",
    b"r#\"",
    b"/*",
    b"param k type=bool default=true\n",
    b"version",
    b"input in from=\"a.b\";",
];

#[test]
fn damaged_texts_do_not_stop_the_program() {
    let mut random = Random(7);
    let mut accepted = 0;
    let projects: Vec<_> = all()
        .into_iter()
        .map(|(name, files)| open(&files, name))
        .collect();
    for workspace in &projects {
        let project = snapshot(workspace);
        let top = project.graphs()[0].path.to_owned();
        let texts: Vec<String> = project
            .graphs()
            .iter()
            .filter_map(|file| Some(copy_all(&project, file.path)?.to_text()))
            .collect();
        for index in 0..400 {
            let mut bytes = texts[index % texts.len()].clone().into_bytes();
            for _ in 0..=random.next(3) {
                mutate(&mut bytes, PIECES, &mut random);
            }
            let text = String::from_utf8_lossy(&bytes);
            let Ok(copy) = GraphCopy::parse(&text) else {
                continue;
            };
            assert_eq!(parse(&copy.to_text()).as_ref(), Ok(&copy));
            // What is read can be pasted or is refused, at any place.
            let far = Point {
                x: i32::MAX,
                y: i32::MIN,
            };
            if let Ok(paste) = project.paste(&top, &copy, far) {
                accepted += usize::from(project.preview(&top, &paste.commands).is_some());
            }
        }
    }
    assert!(accepted > 40, "{accepted}");
}

#[test]
fn a_paste_can_be_sent_in_the_json_form() {
    let mut workspace = open(&levels(), flat::NAME);
    let project = snapshot(&workspace);
    let items = copy(&project, "outer.nfgraph", &["i", "j"], &[]);
    let paste = project.paste("top.nfgraph", &items, OFFSET);
    let paste = paste.expect("parts are known");
    let json = nf_app::command::to_json(&paste.commands).expect("commands have a JSON form");
    let applied = workspace.apply(Origin::User, "Paste", &support::commands(&json));
    applied.expect("batch applies");
    let present = texts(&workspace);
    workspace.undo(Origin::User).expect("step exists");
    let applied = workspace.apply(Origin::User, "Paste", &paste.commands);
    applied.expect("batch applies");
    // The JSON form of a real number has a decimal point.
    let number = |text: &str| text.replace("3.0", "3").replace("0.0", "0");
    let after = text(&workspace, "top.nfgraph");
    assert_eq!(number(&present["top.nfgraph"]), number(&after));
}

#[test]
fn a_pasted_block_names_the_pasted_recorder() {
    let recorder = |text: &str, block: &str| {
        let (_, rest) = text.split_once(&format!("block {block} ")).expect("block");
        let (_, rest) = rest.split_once("recorder=").expect("argument");
        rest.split([' ', ';', '\n']).next().map(str::to_owned)
    };
    let files = recorders::project(recorders::BLOCKS, "", &[("part", "")]);
    let path = "top.nfgraph";
    let mut workspace = open(&files, flat::NAME);
    let both = copy(&snapshot(&workspace), path, &["quick", "a_t"], &[]);
    let lone = copy(&snapshot(&workspace), path, &["a_t"], &[]);
    paste(&mut workspace, path, &both);
    paste(&mut workspace, path, &lone);
    let top = text(&workspace, path);
    assert_eq!(recorder(&top, "a_t").as_deref(), Some("quick"), "{top}");
    assert_eq!(recorder(&top, "a_t_2").as_deref(), Some("quick_2"), "{top}");
    assert_eq!(recorder(&top, "a_t_3").as_deref(), Some("quick"), "{top}");
}
