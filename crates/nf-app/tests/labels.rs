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

//! Commands about labels and their tags.

mod support;

use std::collections::BTreeSet;

use nf_app::Origin;
use nf_core::model::{Graph, WireReference};
use support::{
    Files, Memory, apply, assert_error, assert_lines, commands, flat, nested, open, projects, text,
    texts,
};

const SYSTEM: &str = "system.nfgraph";

fn bench() -> Memory {
    open(&projects::project("bench"), "bench.nfproj")
}

/// Applies a command with the graph `system.nfgraph`, checks the changed lines, and
/// takes the command back and applies it again.
#[track_caller]
fn assert_step(workspace: &mut Memory, fields: &str, expected: &[&str]) {
    let before = texts(workspace);
    let steps = workspace.undo_steps().count();
    let expected: Vec<&str> = [SYSTEM]
        .into_iter()
        .chain(expected.iter().copied())
        .collect();
    assert_lines(
        workspace,
        &format!(r#"{{"in": "{SYSTEM}", {fields}}}"#),
        &expected,
    );
    let after = texts(workspace);
    assert_eq!(workspace.undo_steps().count(), steps + 1);
    workspace.undo(Origin::User).expect("step is there");
    assert_eq!(texts(workspace), before);
    workspace.redo(Origin::User).expect("step is there");
    assert_eq!(texts(workspace), after);
}

#[test]
fn each_command_is_one_step_with_exact_lines() {
    let mut w = bench();
    assert_step(
        &mut w,
        r#""op": "add_label", "name": "filtered", "from": "lp.out", "via": [[900, 90]], "at": [920, 40],
           "orient": "up", "doc": "Low-pass.",
           "tag": {"view": {"at": [1200, 400], "orient": "left"}, "log": {"at": [1200, 300]}}"#,
        &[
            "+label filtered from=\"lp.out\" {",
            "+    at 920 40 orient=up",
            "+    doc \"Low-pass.\"",
            "+    via 900 90",
            "+    tag log {",
            "+        at 1200 300",
            "+    }",
            "+    tag view {",
            "+        at 1200 400 orient=left",
            "+    }",
            "+}",
            "+",
        ],
    );
    // Beside the first reader. The bends led to the old source.
    assert_step(
        &mut w,
        r#""op": "add_tag", "label": "filtered", "reader": ["lp_err.neg", "filt.in"]"#,
        &[
            "-    input in from=\"lp.out\"",
            "-    input neg from=\"lp.out\" {",
            "-        via 1200 87",
            "-        via 1200 150",
            "-        via 680 150",
            "-        via 680 93",
            "-    }",
            "+    tag t1 {",
            "+        at 700 93",
            "+    }",
            "+    input in from=\"filtered.t1\"",
            "+    input neg from=\"filtered.t1\"",
        ],
    );
    assert_step(
        &mut w,
        r#""op": "change_tag", "label": "filtered", "name": "log", "at": [1, 2], "orient": "up""#,
        &["-        at 1200 300", "+        at 1 2 orient=up"],
    );
    assert_step(
        &mut w,
        r#""op": "change_label", "name": "filtered", "from": "gen.out", "orient": "right", "doc": null"#,
        &[
            "-label filtered from=\"lp.out\" {",
            "-    at 920 40 orient=up",
            "-    doc \"Low-pass.\"",
            "-    via 900 90",
            "+label filtered from=\"gen.out\" {",
            "+    at 920 40",
        ],
    );
    assert_step(
        &mut w,
        r#""op": "change_label", "name": "filtered", "via": [[1, 2], [3, 4]], "doc": "Both.""#,
        &["+    doc \"Both.\"", "+    via 1 2", "+    via 3 4"],
    );
    assert_step(
        &mut w,
        r#""op": "rename_label", "name": "filtered", "to": "both""#,
        &[
            "-label filtered from=\"gen.out\" {",
            "-    input in from=\"filtered.t1\"",
            "-    input neg from=\"filtered.t1\"",
            "+label both from=\"gen.out\" {",
            "+    input in from=\"both.t1\"",
            "+    input neg from=\"both.t1\"",
        ],
    );
    assert_step(
        &mut w,
        r#""op": "remove_tag", "label": "both", "name": "t1""#,
        &[
            "-    tag t1 {",
            "-        at 700 93",
            "-    }",
            "-    input in from=\"both.t1\"",
            "-    input neg from=\"both.t1\"",
            "+    input in",
            "+    input neg",
        ],
    );
    assert_step(
        &mut w,
        r#""op": "connect", "block": "filt", "input": "in", "from": "both.view", "via": [[5, 6]]"#,
        &[
            "-    input in",
            "+    input in from=\"both.view\" {",
            "+        via 5 6",
            "+    }",
        ],
    );
    assert_step(
        &mut w,
        r#""op": "change_label", "name": "both", "from": null"#,
        &[
            "-label both from=\"gen.out\" {",
            "-    via 1 2",
            "-    via 3 4",
            "+label both {",
        ],
    );
    assert_step(
        &mut w,
        r#""op": "remove_label", "name": "both""#,
        &[
            "-label both {",
            "-    at 920 40",
            "-    doc \"Both.\"",
            "-    tag log {",
            "-        at 1 2 orient=up",
            "-    }",
            "-    tag view {",
            "-        at 1200 400 orient=left",
            "-    }",
            "-}",
            "-",
            "-    input in from=\"both.view\" {",
            "-        via 5 6",
            "-    }",
            "+    input in",
        ],
    );
}

#[test]
fn wires_turn_into_a_label_and_back() {
    let mut w = bench();
    assert_step(
        &mut w,
        r#""op": "wires_to_label", "from": "gen.out", "name": "sine_gen""#,
        &[
            "-    input pos from=\"gen.out\"",
            "-    input in from=\"gen.out\"",
            "+label sine_gen from=\"gen.out\" {",
            "+    at 580 80",
            "+    tag t1 {",
            "+        at 700 80",
            "+    }",
            "+    tag t2 {",
            "+        at 700 220",
            "+    }",
            "+}",
            "+",
            "+    input pos from=\"sine_gen.t1\"",
            "+    input in from=\"sine_gen.t2\"",
        ],
    );
    assert_step(
        &mut w,
        r#""op": "label_to_wires", "name": "sine_gen""#,
        &[
            "-label sine_gen from=\"gen.out\" {",
            "-    at 580 80",
            "-    tag t1 {",
            "-        at 700 80",
            "-    }",
            "-    tag t2 {",
            "-        at 700 220",
            "-    }",
            "-}",
            "-",
            "-    input pos from=\"sine_gen.t1\"",
            "-    input in from=\"sine_gen.t2\"",
            "+    input pos from=\"gen.out\"",
            "+    input in from=\"gen.out\"",
        ],
    );
    // One wire of two.
    assert_step(
        &mut w,
        r#""op": "wires_to_label", "from": "gen.out", "name": "one", "at": [600, 10], "reader": ["sine.in"]"#,
        &[
            "-    input in from=\"gen.out\"",
            "+label one from=\"gen.out\" {",
            "+    at 600 10",
            "+    tag t1 {",
            "+        at 700 220",
            "+    }",
            "+}",
            "+",
            "+    input in from=\"one.t1\"",
        ],
    );
}

const PART: &str = "schedule run
inport u { at 0 0; }
outport y from=\"out.t\" { at 400 0; }
outport z from=\"s.out\" { at 400 100; }
label out from=\"s.out\" { at 0 0; tag t { at 0 0; }; tag spare { at 0 0; }; }
label open { at 0 0; tag t { at 0 0; }; }
block s module=sum { at 100 0 orient=left; arg s=run; input a from=\"u\" side=top; }
block w module=sum { at 200 0; arg s=run; input a from=\"open.t\"; input b from=\"out.gone\"; }
";

/// Project whose graph `part` has a label that an outport reads, and one without a
/// source.
fn part() -> Memory {
    let top = "block part graph=part { at 0 0; arg run=fast; }\n";
    open(&nested::project(top, &[("part", PART)]), flat::NAME)
}

#[test]
fn an_outport_stays_without_the_source_that_a_command_takes() {
    let g = r#""in": "part""#;
    for (fields, y, z) in [
        (r#""op": "remove_block", "name": "s""#, Some("out.t"), None),
        (
            r#""op": "remove_label", "name": "out""#,
            None,
            Some("s.out"),
        ),
        (
            r#""op": "remove_tag", "label": "out", "name": "t""#,
            None,
            Some("s.out"),
        ),
        (
            r#""op": "change_label", "name": "out", "from": null"#,
            Some("out.t"),
            Some("s.out"),
        ),
    ] {
        let mut w = part();
        let before = texts(&w);
        let json = format!("{{{g}, {fields}}}");
        apply(&mut w, Origin::User, &json).unwrap_or_else(|error| panic!("{error}: {json}"));
        let after = texts(&w);
        let project = w.snapshot().expect("project loads");
        let (_, graph) = project.graph("part.nfgraph").expect("graph exists");
        let sources = graph.outports.iter().map(|port| {
            let from = port.from.as_ref();
            from.map(|from| from.value.to_string())
        });
        let expected = [y, z].map(|from| from.map(str::to_owned));
        assert_eq!(sources.collect::<Vec<_>>(), expected, "{json}");
        w.undo(Origin::User).expect("step can be undone");
        assert_eq!(texts(&w), before);
        w.redo(Origin::User).expect("step can be redone");
        assert_eq!(texts(&w), after);
    }
}

#[test]
fn readers_can_be_outports_and_inputs_with_a_param() {
    let mut w = part();
    let part = "part.nfgraph";
    assert_lines(
        &mut w,
        r#"{"op": "add_tag", "in": "part", "label": "out", "name": "all", "orient": "up", "reader": ["z", "w.c"]}"#,
        &[
            part,
            "-outport z from=\"s.out\" { at 400 100; }",
            "-label out from=\"s.out\" { at 0 0; tag t { at 0 0; }; tag spare { at 0 0; }; }",
            "-block w module=sum { at 200 0; arg s=run; input a from=\"open.t\"; input b from=\"out.gone\"; }",
            "+outport z from=\"out.all\" { at 400 100; }",
            "+label out from=\"s.out\" { at 0 0; tag t { at 0 0; }; tag spare { at 0 0; };",
            "+    tag all {",
            "+        at 380 110 orient=up",
            "+    }",
            "+ }",
            "+block w module=sum { at 200 0; arg s=run; input a from=\"open.t\"; input b from=\"out.gone\";",
            "+    input c from=\"out.all\"",
            "+ }",
        ],
    );
    // The input `a` is at the top of its block.
    assert_lines(
        &mut w,
        r#"{"op": "wires_to_label", "in": "part", "from": "u", "name": "input"}"#,
        &[
            part,
            "-block s module=sum { at 100 0 orient=left; arg s=run; input a from=\"u\" side=top; }",
            "+label input from=\"u\" {",
            "+    at 50 10",
            "+    tag t1 {",
            "+        at 160 -20 orient=down",
            "+    }",
            "+}",
            "+block s module=sum { at 100 0 orient=left; arg s=run; input a from=\"input.t1\" side=top; }",
        ],
    );
}

#[test]
fn errors_name_the_label() {
    for (fields, expected) in [
        (
            r#""op": "add_label", "name": "out", "at": [0, 0]"#,
            "Duplicate label out, used by label out",
        ),
        (
            r#""op": "add_label", "name": "s", "at": [0, 0]"#,
            "Duplicate label s, used by block s",
        ),
        (
            r#""op": "add_label", "name": "x", "from": "s.none", "at": [0, 0]"#,
            "Unknown source s.none",
        ),
        (
            r#""op": "add_label", "name": "x", "from": "out.t", "at": [0, 0]"#,
            "Invalid source out.t of label x, names label",
        ),
        (
            r#""op": "change_label", "name": "open", "from": "out.t""#,
            "Invalid source out.t of label open, names label",
        ),
        (
            r#""op": "change_label", "name": "s", "at": [0, 0]"#,
            "Unknown label s",
        ),
        (
            r#""op": "change_label", "name": "open", "via": []"#,
            "Unexpected via on label open, missing source",
        ),
        (
            r#""op": "rename_label", "name": "x", "to": "z""#,
            "Unknown label x",
        ),
        (
            r#""op": "rename_label", "name": "out", "to": "open""#,
            "Duplicate label open, used by label open",
        ),
        (
            r#""op": "rename_label", "name": "out", "to": "s""#,
            "Duplicate label s, used by block s",
        ),
        (r#""op": "remove_label", "name": "s""#, "Unknown label s"),
        (r#""op": "add_tag", "label": "x""#, "Unknown label x"),
        (
            r#""op": "add_tag", "label": "out", "name": "t", "at": [0, 0]"#,
            "Duplicate tag t of label out",
        ),
        (
            r#""op": "add_tag", "label": "out""#,
            "Missing place of tag in label out",
        ),
        (
            r#""op": "add_tag", "label": "out", "reader": ["w.a", "z", "w.a"]"#,
            "Duplicate reader w.a",
        ),
        (
            r#""op": "add_tag", "label": "out", "reader": ["x.a"]"#,
            "Unknown block x",
        ),
        (
            r#""op": "add_tag", "label": "out", "reader": ["x"]"#,
            "Unknown outport x",
        ),
        (
            r#""op": "add_tag", "label": "out", "reader": ["w.x"]"#,
            "Unknown input x of sum",
        ),
        (
            r#""op": "change_tag", "label": "out", "name": "gone", "at": [0, 0]"#,
            "Unknown tag gone of label out",
        ),
        (
            r#""op": "remove_tag", "label": "s", "name": "t""#,
            "Unknown label s",
        ),
        (
            r#""op": "connect", "block": "w", "input": "a", "from": "out.none""#,
            "Unknown source out.none",
        ),
        (
            r#""op": "wires_to_label", "from": "u", "name": "w""#,
            "Duplicate label w, used by block w",
        ),
        (
            r#""op": "wires_to_label", "from": "out.t", "name": "x""#,
            "Invalid source out.t of label x, names label",
        ),
        (
            r#""op": "wires_to_label", "from": "s.no", "name": "x""#,
            "Unknown source s.no",
        ),
        (
            r#""op": "wires_to_label", "from": "w.out", "name": "x""#,
            "Missing wire of w.out",
        ),
        (
            r#""op": "wires_to_label", "from": "u", "name": "x", "reader": []"#,
            "Missing wire of u",
        ),
        (
            r#""op": "wires_to_label", "from": "u", "name": "x", "reader": ["s.a", "s.a"]"#,
            "Duplicate reader s.a",
        ),
        (
            r#""op": "wires_to_label", "from": "u", "name": "x", "reader": ["y"]"#,
            "Unexpected reader y, not wired to u",
        ),
        (
            r#""op": "wires_to_label", "from": "s.out", "name": "x""#,
            "Duplicate label x of s.out, has label out",
        ),
        (
            r#""op": "add_label", "name": "x", "from": "s.out", "at": [0, 0]"#,
            "Duplicate label x of s.out, has label out",
        ),
        (
            r#""op": "change_label", "name": "open", "from": "s.out""#,
            "Duplicate label open of s.out, has label out",
        ),
        (
            r#""op": "label_to_wires", "name": "open""#,
            "Cannot replace label open by wires, missing source",
        ),
    ] {
        let json = format!(r#"{{"in": "part", {fields}}}"#);
        assert_error(&mut part(), &json, &format!("[edit error]: {expected}"));
    }
}

#[test]
fn a_batch_can_use_a_label_before_and_after_its_other_changes() {
    let mut w = bench();
    let g = r#""in": "system.nfgraph""#;
    let batch = format!(
        r#"[{{"op": "connect", {g}, "block": "filt", "input": "in", "from": "new.t"}},
            {{"op": "add_label", {g}, "name": "new", "from": "half.out", "at": [0, 0], "tag": {{"t": {{"at": [0, 0]}}}}}},
            {{"op": "add_block", {g}, "name": "half", "module": "mul_f", "at": [0, 0], "arg": {{"schedule": "fast"}}}},
            {{"op": "rename_label", {g}, "name": "new", "to": "newer"}},
            {{"op": "rename_block", {g}, "name": "half", "to": "whole"}}]"#
    );
    w.apply(Origin::User, "Test", &commands(&batch))
        .expect("references are complete at the end");
    let system = text(&w, SYSTEM);
    assert!(
        system.contains("label newer from=\"whole.out\""),
        "{system}"
    );
    assert!(system.contains("input in from=\"newer.t\""), "{system}");

    // A name of both is an error of a single command, so also of two in one batch.
    let add = r#"{"op": "add_label", "in": "system.nfgraph", "name": "x", "at": [0, 0]}"#;
    let block = r#"{"op": "add_block", "in": "system.nfgraph", "name": "x", "module": "mul_f", "at": [0, 0]}"#;
    for (batch, expected) in [
        (
            format!("[{add}, {block}]"),
            "Duplicate block x, used by label x, command 1",
        ),
        (
            format!("[{block}, {add}]"),
            "Duplicate label x, used by block x, command 1",
        ),
        (
            format!("[{add}, {add}]"),
            "Duplicate label x, used by label x, command 1",
        ),
    ] {
        let error = w.apply(Origin::User, "Test", &commands(&batch));
        let error = error.expect_err("name is taken").to_string();
        assert_eq!(error, format!("[edit error]: {expected}"));
    }
}

/// Returns the compiled files without the manifest, which has the digests of the inputs.
fn output(workspace: &Memory) -> Vec<(String, Vec<u8>)> {
    let compiled = workspace.compile().expect("project compiles");
    let files = compiled.files.into_iter();
    let files = files.filter(|file| file.name != nf_core::compile::MANIFEST_FILE);
    files.map(|file| (file.name, file.bytes)).collect()
}

fn direct_sources(graph: &Graph) -> BTreeSet<WireReference> {
    let read = graph.read_references().map(|from| &from.value);
    read.filter(|from| graph.label_of(from).is_none())
        .cloned()
        .collect()
}

/// Replaces the direct wires of a source by a label: by the one that it has, else by a new
/// one with `name`. Returns the command.
fn label_wires(w: &mut Memory, path: &str, from: &WireReference, name: &str) -> String {
    let snapshot = w.snapshot().expect("project loads");
    let (_, graph) = snapshot.graph(path).expect("graph exists");
    let json = match graph.label_from(from) {
        None => format!(
            r#"{{"op": "wires_to_label", "in": "{path}", "from": "{from}", "name": "{name}"}}"#
        ),
        Some(label) => {
            let inputs = graph.blocks.iter().flat_map(|block| {
                let inputs = block.inputs.iter();
                let inputs = inputs.filter(|i| i.source.wire().is_some_and(|w| w.value == *from));
                inputs.map(|input| format!("{}.{}", block.name.value, input.name.value))
            });
            let outports = graph.outports.iter();
            let outports = outports.filter(|p| p.from.as_ref().is_some_and(|f| f.value == *from));
            let outports = outports.map(|port| port.name.value.to_string());
            let readers: Vec<String> = inputs.chain(outports).collect();
            let label = &label.name.value;
            format!(
                r#"{{"op": "add_tag", "in": "{path}", "label": "{label}", "reader": {readers:?}}}"#
            )
        }
    };
    apply(w, Origin::User, &json).unwrap_or_else(|error| panic!("{error}: {json}"));
    json
}

/// Replaces every wire of a project by labels and back, and compares the netlist after
/// each command. Returns the number of the commands.
fn there_and_back(name: &str, files: &Files) -> usize {
    let mut w = open(files, name);
    let expected = output(&w);
    let project = w.loaded().expect("project loads");
    let own = project.graphs().map(|(_, file)| file.path().to_owned());
    let paths: Vec<String> = own.chain([project.top().path().to_owned()]).collect();
    let mut count = 0;
    for path in paths {
        let sources = {
            let snapshot = w.snapshot().expect("project loads");
            direct_sources(snapshot.graph(&path).expect("graph exists").1)
        };
        for from in sources {
            let json = label_wires(&mut w, &path, &from, &format!("new_{count}"));
            assert_eq!(output(&w), expected, "{json}");
            count += 1;
        }
        let snapshot = w.snapshot().expect("project loads");
        let (_, graph) = snapshot.graph(&path).expect("graph exists");
        assert_eq!(direct_sources(graph), BTreeSet::new());
        for label in &graph.labels {
            let name = &label.name.value;
            let json = format!(r#"{{"op": "label_to_wires", "in": "{path}", "name": "{name}"}}"#);
            apply(&mut w, Origin::User, &json).unwrap_or_else(|error| panic!("{error}: {json}"));
            assert_eq!(output(&w), expected, "{json}");
            count += 1;
        }
        let snapshot = w.snapshot().expect("project loads");
        assert!(
            snapshot
                .graph(&path)
                .expect("graph exists")
                .1
                .labels
                .is_empty()
        );
    }
    count
}

#[test]
fn labels_in_place_of_wires_keep_the_netlist() {
    let all = support::all().into_iter().chain(support::labelled());
    let counts: Vec<usize> = all
        .map(|(name, files)| there_and_back(name, &files))
        .collect();
    assert!(counts.iter().sum::<usize>() > 60, "{counts:?}");
}

/// Blocks `o`, `p` and `q`, which move, with labels from each side to each side.
const CROSSING: &str = "// Read on both sides
label both from=\"x.out\" { at 10 0 orient=up; via 1 2; tag a { at 0 0; }; tag b { at 0 1; }; tag spare { at 0 2; }; }
label into from=\"y.out\" { at 20 0; tag t { at 5 5; }; }
label inside from=\"q.out\" { at 30 0; via 3 4; tag t { at 6 6; }; tag spare { at 7 7; }; }
label mid from=\"p.out\" { at 40 0; via 5 6; doc \"Middle.\"; tag in { at 8 8; }; tag out { at 9 9; }; }
label open { at 50 0; tag t { at 0 0; }; }
label unread from=\"o.out\" { at 60 0; }
block o module=sum { at 100 300; arg s=fast; }
block p module=sum { at 100 100; arg s=fast; input a from=\"both.a\"; input b from=\"into.t\"; input c from=\"x.out\"; }
block q module=sum { at 100 200; arg s=fast; input a from=\"mid.in\"; input b from=\"inside.t\"; }
block r module=sum { at 300 0; arg s=fast; input a from=\"both.b\"; input b from=\"mid.out\"; input c from=\"p.out\"; }
block x module=sum { at 0 0; arg s=fast; }
block y module=sum { at 0 200; arg s=fast; }
";

#[test]
fn a_label_is_on_each_side_of_a_subsystem_that_reads_it() {
    let mut w = open(&nested::project(CROSSING, &[]), flat::NAME);
    let before = texts(&w);
    let steps = w.undo_steps().count();
    let json = r#"{"op": "create_subsystem", "in": "top.nfgraph", "blocks": ["o", "p", "q"], "name": "pq", "graph": "pq"}"#;
    apply(&mut w, Origin::User, json).expect("blocks can move");
    assert_eq!(w.undo_steps().count(), steps + 1);
    let top = text(&w, "top.nfgraph");
    let labels = top.find("// Read").expect("label is there");
    assert_eq!(&top[labels..], TOP_AFTER);
    assert_eq!(text(&w, "pq.nfgraph"), INNER);
    w.undo(Origin::User).expect("step is there");
    assert_eq!(texts(&w), before);
    w.redo(Origin::User).expect("step is there");
    assert_eq!(text(&w, "top.nfgraph"), top);
}

const TOP_AFTER: &str = "// Read on both sides
label both from=\"x.out\" { at 10 0 orient=up; via 1 2; tag a { at 0 0; }; tag b { at 0 1; }; tag spare { at 0 2; }; }
label into from=\"y.out\" { at 20 0; tag t { at 5 5; }; }
label mid from=\"pq.mid\" { at 40 0; doc \"Middle.\"; tag out { at 9 9; }; }
label open { at 50 0; tag t { at 0 0; }; }
block pq graph=\"pq\" {
    at 100 100
    arg fast=fast
    input both from=\"both.a\"
    input into from=\"into.t\"
}
block r module=sum { at 300 0; arg s=fast; input a from=\"both.b\"; input b from=\"mid.out\"; input c from=\"pq.mid\"; }
block x module=sum { at 0 0; arg s=fast; }
block y module=sum { at 0 200; arg s=fast; }
";
const INNER: &str = "nodeflight-graph version=1

schedule fast
inport both {
    at -20 100
}
inport into {
    at -20 140
}
outport mid from=\"p.out\" {
    at 340 100
}

label both from=\"both\" {
    at 30 110
    tag a {
        at 0 0
    }
}
label inside from=\"q.out\" {
    at 30 0
    via 3 4
    tag t {
        at 6 6
    }
    tag spare {
        at 7 7
    }
}
label into from=\"into\" {
    at 30 150
    tag t {
        at 5 5
    }
}
label mid from=\"p.out\" {
    at 40 0
    doc \"Middle.\"
    via 5 6
    tag in {
        at 8 8
    }
}
label unread from=\"o.out\" {
    at 60 0
}

block o module=sum {
    at 100 300
    arg s=fast
}
block p module=sum {
    at 100 100
    arg s=fast
    input a from=\"both.a\"
    input b from=\"into.t\"
    input c from=\"both\"
}
block q module=sum {
    at 100 200
    arg s=fast
    input a from=\"mid.in\"
    input b from=\"inside.t\"
}
";

#[test]
fn the_name_of_an_instance_can_be_the_one_of_a_label_that_leaves() {
    let json = |name| {
        format!(
            r#"{{"op": "create_subsystem", "in": "top.nfgraph", "blocks": ["p", "q"], "name": "{name}", "graph": "pq"}}"#
        )
    };
    let mut w = open(&nested::project(CROSSING, &[]), flat::NAME);
    for name in ["both", "mid", "open"] {
        let expected = format!("[edit error]: Duplicate block {name}, used by label {name}");
        assert_error(&mut w, &json(name), &expected);
    }
    apply(&mut w, Origin::User, &json("inside")).expect("label moves");
}

#[test]
fn a_label_without_a_source_gets_an_inport() {
    let mut w = part();
    let json = r#"{"op": "create_subsystem", "in": "part.nfgraph", "blocks": ["w"], "name": "sub", "graph": "sub"}"#;
    apply(&mut w, Origin::User, json).expect("block can move");
    let sub = text(&w, "sub.nfgraph");
    assert_eq!(sub, OPEN_INNER);
}

/// A command that changes the netlist is refused, so each accepted one keeps it.
#[test]
fn every_block_with_labels_can_move_into_a_subsystem() {
    let mut count = 0;
    for (name, files) in support::all().into_iter().chain(support::labelled()) {
        let mut w = open(&files, name);
        let top = {
            let project = w.loaded().expect("project loads");
            project.top().path().to_owned()
        };
        let graph = |w: &Memory| {
            let snapshot = w.snapshot().expect("project loads");
            snapshot.graph(&top).expect("graph exists").1.clone()
        };
        for (index, from) in direct_sources(&graph(&w)).into_iter().enumerate() {
            label_wires(&mut w, &top, &from, &format!("new_{index}"));
        }
        for block in &graph(&w).blocks {
            let block = &block.name.value;
            let json = format!(
                r#"{{"op": "create_subsystem", "in": "{top}", "blocks": ["{block}"], "name": "{block}", "graph": "moved_{block}"}}"#
            );
            match apply(&mut w, Origin::User, &json) {
                Ok(_) => {
                    w.compile().unwrap_or_else(|_| panic!("compiles: {json}"));
                    w.undo(Origin::User).expect("step is there");
                    count += 1;
                }
                Err(error) => {
                    let expected = [", hardware block", ", source of schedule"];
                    assert!(expected.iter().any(|end| error.ends_with(end)), "{error}");
                }
            }
        }
    }
    assert!(count > 20, "{count}");
}

const OPEN_INNER: &str = "nodeflight-graph version=1

schedule run
inport open {
    at 80 0
}
inport out {
    at 80 40
}

label open from=\"open\" {
    at 130 10
    tag t {
        at 0 0
    }
}

block w module=sum {
    at 200 0
    arg s=run
    input a from=\"open.t\"
    input b from=\"out\"
}
";

#[test]
fn the_error_of_a_taken_name_has_its_item() {
    use nf_app::{GraphItem, Site};
    let mut w = part();
    for (fields, wanted, holder) in [
        (
            r#""op": "add_label", "name": "s", "at": [0, 0]"#,
            "label",
            "block",
        ),
        (
            r#""op": "rename_label", "name": "open", "to": "out""#,
            "label",
            "label",
        ),
        (
            r#""op": "rename_block", "name": "w", "to": "s""#,
            "block",
            "block",
        ),
        (
            r#""op": "add_block", "name": "out", "module": "sum", "at": [0, 0]"#,
            "block",
            "label",
        ),
        (
            r#""op": "create_subsystem", "blocks": ["w"], "name": "out", "graph": "x""#,
            "block",
            "label",
        ),
    ] {
        let batch = commands(&format!(r#"[{{"in": "part", {fields}}}]"#));
        let error = w.apply(Origin::User, "Test", &batch);
        let error = error.expect_err("name is taken").into_error();
        let Some(Site::Graph { graph, item }) = error.name_holder() else {
            panic!("{error}");
        };
        assert_eq!(graph, "part.nfgraph");
        let (kind, name) = match item {
            GraphItem::Block(name) => ("block", name),
            GraphItem::Label(name) => ("label", name),
            item => panic!("{item:?}"),
        };
        assert_eq!(kind, holder);
        let expected = format!("Duplicate {wanted} {name}, used by {holder} {name}");
        assert_eq!(error.headline(), expected);
    }
    let batch = commands(r#"[{"op": "remove_label", "in": "part", "name": "gone"}]"#);
    let error = w.apply(Origin::User, "Test", &batch);
    let error = error.expect_err("label is unknown").into_error();
    assert_eq!(error.name_holder(), None);
}

#[test]
fn a_second_label_is_refused_with_the_first_one() {
    use nf_app::{GraphItem, Site};
    let mut w = part();
    for fields in [
        r#""op": "add_label", "name": "x", "from": "s.out", "at": [0, 0]"#,
        r#""op": "change_label", "name": "open", "from": "s.out""#,
        r#""op": "wires_to_label", "name": "x", "from": "s.out""#,
    ] {
        let batch = commands(&format!(r#"[{{"in": "part", {fields}}}]"#));
        let error = w.apply(Origin::User, "Test", &batch);
        let error = error.expect_err("signal has a label").into_error();
        let Some(Site::Graph { graph, item }) = error.name_holder() else {
            panic!("{error}");
        };
        assert_eq!(graph, "part.nfgraph");
        assert!(matches!(item, GraphItem::Label(name) if *name == *"out"));
    }
}

/// The end of the batch counts, by the names that the labels have then.
#[test]
fn a_batch_can_give_a_signal_another_label() {
    let g = r#""in": "part""#;
    let add = format!(r#"{{{g}, "op": "add_label", "name": "x", "from": "s.out", "at": [0, 0]}}"#);
    let clear = format!(r#"{{{g}, "op": "change_label", "name": "out", "from": null}}"#);
    let rename = format!(r#"{{{g}, "op": "rename_label", "name": "x", "to": "y"}}"#);
    let remove = format!(r#"{{{g}, "op": "remove_label", "name": "x"}}"#);
    for list in [[&add, &clear], [&clear, &add], [&add, &remove]] {
        let batch = format!("[{}, {}]", list[0], list[1]);
        let applied = part().apply(Origin::User, "Test", &commands(&batch));
        applied.unwrap_or_else(|error| panic!("{error}: {batch}"));
    }
    let batch = commands(&format!("[{add}, {rename}]"));
    let error = part().apply(Origin::User, "Test", &batch);
    assert_eq!(
        error.expect_err("signal has a label").to_string(),
        "[edit error]: Duplicate label y of s.out, has label out, command 0"
    );
}

/// A file with two labels for one signal stays editable, and the user can correct it.
#[test]
fn a_file_with_two_labels_of_a_signal_can_be_changed() {
    let second = "label second from=\"s.out\" { at 9 9; }\nblock w ";
    let files = nested::project(
        "block part graph=part { at 0 0; arg run=fast; }\n",
        &[("part", &PART.replace("block w ", second))],
    );
    let mut w = open(&files, flat::NAME);
    let duplicates = |w: &Memory| {
        let found = w.diagnostics().into_iter();
        let found = found.filter(|own| own.headline.starts_with("Duplicate label"));
        found.map(|own| own.headline).collect::<Vec<_>>()
    };
    let expected = "Duplicate label second of s.out, has label out";
    assert_eq!(duplicates(&w), [expected]);
    let change = r#"{"in": "part", "op": "change_label", "name": "second", "at": [1, 1]}"#;
    apply(&mut w, Origin::User, change).expect("place can change");
    assert_eq!(duplicates(&w), [expected]);
    let remove = r#"{"in": "part", "op": "remove_label", "name": "out"}"#;
    apply(&mut w, Origin::User, remove).expect("label can go");
    assert_eq!(duplicates(&w), [""; 0]);
}

/// Label `free` of the inner graph and block `part` of the top graph.
const FREE: &str = "schedule run
outport y from=\"s.out\" { at 400 0; }
label free from=\"s.out\" { at 200 100; }
block s module=sum { at 100 0; arg s=run; }
";

#[test]
fn a_label_and_a_block_of_different_graphs_can_have_one_name() {
    let top = "schedule run
label sum from=\"part.y\" { at 200 100; }
block part graph=part { at 0 0; arg run=run; }
";
    let project = nested::project(top, &[("part", FREE)]);
    let mut w = open(&project, flat::NAME);
    let rename = r#"{"op": "rename_label", "in": "part", "name": "free", "to": "part"}"#;
    apply(&mut w, Origin::User, rename).expect("block is in another graph");
    let add = r#"{"op": "add_label", "in": "part", "name": "sum", "at": [0, 0]}"#;
    apply(&mut w, Origin::User, add).expect("label is in another graph");
    let add = r#"{"op": "add_label", "in": "top.nfgraph", "name": "s", "at": [0, 0]}"#;
    apply(&mut w, Origin::User, add).expect("block is in another graph");
    let found = w.diagnostics();
    let is_duplicate = |headline: &str| headline.starts_with("Duplicate");
    assert!(
        !found.iter().any(|own| is_duplicate(&own.headline)),
        "{found:?}"
    );

    let mut w = open(&project, flat::NAME);
    let rename = r#"{"op": "rename_label", "in": "part", "name": "free", "to": "s"}"#;
    let expected = "[edit error]: Duplicate label s, used by block s";
    assert_error(&mut w, rename, expected);
    let add = r#"{"op": "add_label", "in": "top.nfgraph", "name": "part", "at": [0, 0]}"#;
    let expected = "[edit error]: Duplicate label part, used by block part";
    assert_error(&mut w, add, expected);
}

#[test]
fn a_tag_without_readers_adds_no_finding() {
    let mut w = bench();
    let g = r#""in": "system.nfgraph""#;
    let label =
        format!(r#"{{"op": "wires_to_label", {g}, "from": "gen.out", "name": "sine_gen"}}"#);
    apply(&mut w, Origin::User, &label).expect("wires exist");
    let findings = |w: &Memory| {
        let found = w.diagnostics().into_iter();
        found.map(|found| found.headline).collect::<Vec<_>>()
    };
    let (before, files) = (findings(&w), output(&w));
    let tag = format!(r#"{{"op": "add_tag", {g}, "label": "sine_gen", "at": [0, 0]}}"#);
    apply(&mut w, Origin::User, &tag).expect("label exists");
    assert_eq!(findings(&w), before);
    assert_eq!(output(&w), files);
}
