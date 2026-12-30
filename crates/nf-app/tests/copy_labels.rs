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

//! Labels and tags on their way through a copy, a cut and a paste.

mod support;

use nf_app::command::Command;
use nf_app::{Basis, GraphCopy, Origin, Paste, RestoredCut, Selection, Snapshot};
use nf_core::diagnostic::Severity;
use nf_core::model::{BlockKind, Graph, Name, Named, Point, Source};
use support::{Files, Memory, apply, flat, nested, open, text, texts};

const TOP: &str = "top.nfgraph";
const PLACE: Point = Point { x: 0, y: 0 };
const ASIDE: Point = Point { x: 1000, y: 0 };

const NODES: &str = r#"label far from="aux.out" { at 200 0; via 150 5; tag t { at 280 100; }; }
label sum from="gen.out" { at 200 50 orient=up; via 150 10; via 150 20; doc "Sum."; tag a { at 280 0 orient=left; }; tag b { at 280 50; }; }
block add module=sum { at 300 50; arg s=fast; input a from="sum.a"; input b from="sum.b"; input c from="far.t"; }
block aux module=sum { at 100 200; arg s=fast; input a from="add.out"; }
block gen module=sum { at 100 0; arg s=fast; input a from="sum.b"; }
block view module=show { at 300 0; arg s=fast; input in from="sum.a" side=top { via 1 2; }; }
"#;

/// Graph with a label of the same name.
const OTHER: &str = r#"schedule loop
label sum from="s.out" { at 0 0; tag b { at 0 0; }; }
block s module=sum { at 0 0; arg s=loop; }
"#;

fn files() -> Files {
    let nodes = format!("{NODES}block other graph=other {{ at 300 200; arg loop=fast; }}\n");
    nested::project(&nodes, &[("other", OTHER)])
}

fn start() -> Memory {
    open(&files(), flat::NAME)
}

fn snapshot(workspace: &Memory) -> Snapshot {
    workspace.snapshot().expect("project loads")
}

fn graph(workspace: &Memory, path: &str) -> Graph {
    let project = snapshot(workspace);
    project.graph(path).expect("graph exists").1.clone()
}

fn items<'a>(blocks: &[&'a str], labels: &[&'a str], tags: &[(&'a str, &'a str)]) -> Selection<'a> {
    Selection {
        blocks: blocks.iter().copied().collect(),
        labels: labels.iter().copied().collect(),
        tags: tags.iter().copied().collect(),
        ..Selection::default()
    }
}

/// Copies items and returns the text, which reads as the same copy.
fn copy(workspace: &Memory, items: &Selection<'_>) -> String {
    let copying = snapshot(workspace).copy(TOP, items);
    let copy = copying.expect("items exist").copy;
    let text = copy.to_text();
    assert_eq!(GraphCopy::parse(&text).as_ref(), Ok(&copy), "{text}");
    text
}

/// Cuts items as one step and returns the text.
fn cut(workspace: &mut Memory, path: &str, items: &Selection<'_>) -> String {
    let copying = snapshot(workspace).cut(path, items);
    let copy = copying.expect("items exist").copy;
    let text = copy.to_text();
    assert_eq!(GraphCopy::parse(&text).as_ref(), Ok(&copy), "{text}");
    let name = |name: &str| Name::new(name).expect("name is valid");
    let graph = || path.to_owned();
    let tags = items.tags.iter();
    let tags = tags.filter(|(label, _)| !items.labels.contains(label));
    let tags = tags.map(|(label, tag)| Command::RemoveTag {
        graph: graph(),
        label: name(label),
        name: name(tag),
    });
    let labels = items.labels.iter().map(|label| Command::RemoveLabel {
        graph: graph(),
        name: name(label),
    });
    let blocks = items.blocks.iter().map(|block| Command::RemoveBlock {
        graph: graph(),
        name: name(block),
    });
    let commands: Vec<Command> = tags.chain(labels).chain(blocks).collect();
    let applied = workspace.apply(Origin::User, "Cut", &commands);
    applied.expect("items can go");
    text
}

/// Pastes a text as one step, takes it back and applies it again.
fn paste_at(workspace: &mut Memory, path: &str, text: &str, offset: Point) -> (Paste, RestoredCut) {
    let copy = GraphCopy::parse(text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    let paste = snapshot(workspace).paste(path, &copy, offset);
    let paste = paste.unwrap_or_else(|error| panic!("{error}\n{text}"));
    let restored = paste.cut.as_ref().map(|cut| workspace.restore_cut(cut));
    let restored = restored.unwrap_or_default();
    let commands = [paste.commands.clone(), restored.commands.clone()].concat();
    let mut revisions = paste.revisions.clone();
    revisions.extend(restored.revisions.clone());
    let before = texts(workspace);
    let basis = Basis::Complete(&revisions);
    let applied = workspace.apply_from(Origin::User, "Paste", &commands, basis);
    applied.unwrap_or_else(|error| panic!("{error}\n{text}"));
    let after = texts(workspace);
    workspace.undo(Origin::User).expect("step is there");
    assert_eq!(texts(workspace), before);
    workspace.redo(Origin::User).expect("step is there");
    assert_eq!(texts(workspace), after);
    (paste, restored)
}

fn left(restored: &RestoredCut) -> Vec<String> {
    restored.wires.iter().map(ToString::to_string).collect()
}

/// Returns the source of an input, or `open`.
fn source(workspace: &Memory, path: &str, block: &str, input: &str) -> String {
    let graph = graph(workspace, path);
    let block = graph.blocks.get(block).expect("block exists");
    match block.inputs.get(input).map(|input| &input.source) {
        Some(Source::Wire { from, .. }) => from.value.to_string(),
        Some(Source::Param(param)) => format!("param {}", param.value),
        Some(Source::Open) | None => "open".to_owned(),
    }
}

/// Returns the source and the number of the bends of a label, or `open`.
fn feed(workspace: &Memory, path: &str, label: &str) -> String {
    let graph = graph(workspace, path);
    let label = graph.labels.get(label).expect("label exists");
    let source = label.source.as_ref();
    source.map_or("open".to_owned(), |source| {
        format!("{} {}", source.from.value, source.via.len())
    })
}

fn names<N: ToString>(names: &[N]) -> Vec<String> {
    names.iter().map(ToString::to_string).collect()
}

#[test]
fn the_text_has_labels_and_tags() {
    let w = start();
    let text = copy(
        &w,
        &items(&["add"], &["sum"], &[("sum", "a"), ("far", "t")]),
    );
    assert_eq!(
        text,
        r#"nodeflight-copy version=1 project="flat" graph="top.nfgraph" {
    tag "far.t" { at 280 100; }
}
nodeflight-graph version=1

label sum from="gen.out" {
    at 200 50 orient=up
    doc "Sum."
    via 150 10
    via 150 20
    tag a {
        at 280 0 orient=left
    }
}

block add module=sum {
    at 300 50
    arg s=fast
    input a from="sum.a"
    input b from="sum.b"
    input c from="far.t"
}
"#
    );
    let text = copy(&w, &items(&[], &[], &[("sum", "a")]));
    let node = "{\n    tag \"sum.a\" { at 280 0 orient=left; }\n}\n";
    assert!(text.contains(node), "{text}");
    let copy = GraphCopy::parse(&copy(&w, &items(&["add"], &["sum"], &[("sum", "a")])));
    assert_eq!(copy.expect("text is a copy").count(), 3);
}

#[test]
fn a_tag_becomes_another_one_of_its_label() {
    let mut w = start();
    let text = copy(&w, &items(&["view"], &[], &[("sum", "a")]));
    for (tag, block) in [("t1", "view_2"), ("t2", "view_3")] {
        let (paste, _) = paste_at(&mut w, TOP, &text, ASIDE);
        assert_eq!(names(&paste.blocks), [block]);
        let tags: Vec<_> = paste.tags.iter().map(|(l, t)| format!("{l}.{t}")).collect();
        assert_eq!(tags, [format!("sum.{tag}")]);
        assert_eq!(paste.open, [""; 0]);
        assert_eq!(source(&w, TOP, block, "in"), format!("sum.{tag}"));
    }
    let top = graph(&w, TOP);
    let label = top.labels.get("sum").expect("label exists");
    let tag = label.tags.get("t1").expect("tag exists");
    assert_eq!((tag.position.x, tag.position.y), (1280, 0));
    assert_eq!(tag.orientation.to_string(), "left");
    // The wires that read the original stay.
    assert_eq!(source(&w, TOP, "view", "in"), "sum.a");
}

#[test]
fn a_block_without_the_tag_reads_the_present_one() {
    let mut w = start();
    let text = copy(&w, &items(&["view"], &[], &[]));
    paste_at(&mut w, TOP, &text, ASIDE);
    assert_eq!(source(&w, TOP, "view_2", "in"), "sum.a");
}

#[test]
fn another_graph_gets_no_tag() {
    let mut w = start();
    let other = "other.nfgraph";
    let text = copy(&w, &items(&["view"], &[], &[("sum", "a"), ("sum", "b")]));
    let (paste, _) = paste_at(&mut w, other, &text, PLACE);
    assert_eq!(paste.left_tags, ["sum.a", "sum.b"]);
    assert_eq!(paste.open, ["view.in"]);
    assert_eq!(paste.tags, []);
    assert_eq!(source(&w, other, "view", "in"), "open");
    // Nothing would be left of the copy.
    let text = copy(&w, &items(&[], &[], &[("sum", "a")]));
    let copy = GraphCopy::parse(&text).expect("text is a copy");
    let error = snapshot(&w).paste(other, &copy, PLACE);
    assert_eq!(
        error.expect_err("tag has no label").to_string(),
        "[edit error]: Cannot paste tags, other graph"
    );
    let json = r#"{"op": "remove_label", "in": "top.nfgraph", "name": "sum"}"#;
    apply(&mut w, Origin::User, json).expect("label exists");
    let error = snapshot(&w).paste(TOP, &copy, PLACE);
    assert_eq!(
        error.expect_err("tag has no label").to_string(),
        "[edit error]: Cannot paste tags, unknown label sum"
    );
}

#[test]
fn a_label_gets_a_free_name_that_its_readers_follow() {
    let mut w = start();
    let chosen = items(&["gen", "view"], &["sum"], &[("sum", "a")]);
    let text = copy(&w, &chosen);
    let (paste, _) = paste_at(&mut w, TOP, &text, ASIDE);
    assert_eq!(names(&paste.labels), ["sum_2"]);
    assert_eq!(names(&paste.blocks), ["gen_2", "view_2"]);
    assert_eq!(source(&w, TOP, "view_2", "in"), "sum_2.a");
    // The tag is not in the copy.
    assert_eq!(source(&w, TOP, "gen_2", "a"), "sum.b");
    // The source moves along, so the bends do.
    assert_eq!(feed(&w, TOP, "sum_2"), "gen_2.out 2");
    let top = graph(&w, TOP);
    let label = top.labels.get("sum_2").expect("label exists");
    assert_eq!((label.position.x, label.position.y), (1200, 50));
    assert_eq!(label.doc.as_deref(), Some("Sum."));
    assert_eq!(
        label.source.as_ref().map(|source| source.via[0].x),
        Some(1150)
    );

    assert!(w.compile().is_ok());

    // The label of the other graph has the name.
    let (paste, _) = paste_at(&mut w, "other.nfgraph", &text, ASIDE);
    assert_eq!(names(&paste.labels), ["sum_2"]);
    assert_eq!(paste.open, ["gen.a"]);
    assert_eq!(source(&w, "other.nfgraph", "view", "in"), "sum_2.a");
}

#[test]
fn a_label_without_its_source_loses_it_in_another_graph() {
    let mut w = start();
    let text = copy(&w, &items(&[], &["sum"], &[]));
    let (paste, _) = paste_at(&mut w, "other.nfgraph", &text, ASIDE);
    assert_eq!(paste.open, ["sum_2"]);
    assert_eq!(paste.merged, []);
    assert_eq!(feed(&w, "other.nfgraph", "sum_2"), "open");
}

fn tags(paste: &Paste) -> Vec<String> {
    let tags = paste.tags.iter();
    tags.map(|(label, tag)| format!("{label}.{tag}")).collect()
}

#[test]
fn a_signal_keeps_its_label_and_gets_the_tags_of_the_copy() {
    let mut w = start();
    let chosen = items(&["add", "view"], &["sum"], &[("sum", "a"), ("sum", "b")]);
    let text = copy(&w, &chosen);
    let json = r#"{"op": "rename_label", "in": "top.nfgraph", "name": "sum", "to": "total"}"#;
    apply(&mut w, Origin::User, json).expect("label exists");
    let json = r#"{"op": "remove_tag", "in": "top.nfgraph", "label": "total", "name": "b"}"#;
    apply(&mut w, Origin::User, json).expect("tag exists");
    let (paste, _) = paste_at(&mut w, TOP, &text, ASIDE);
    assert_eq!(names(&paste.merged), ["sum to total"]);
    assert_eq!(names(&paste.labels), [""; 0]);
    assert_eq!(paste.open, [""; 0]);
    // The wire of `gen` has lost `b`, whose name a new tag must not take.
    assert_eq!(tags(&paste), ["total.t1", "total.b"]);
    assert_eq!(source(&w, TOP, "view_2", "in"), "total.t1");
    assert_eq!(source(&w, TOP, "add_2", "a"), "total.t1");
    assert_eq!(source(&w, TOP, "add_2", "b"), "total.b");
    assert_eq!(source(&w, TOP, "view", "in"), "total.a");
    let top = graph(&w, TOP);
    let tag = top.labels.get("total").expect("label exists");
    let tag = tag.tags.get("t1").expect("tag exists");
    assert_eq!((tag.position.x, tag.position.y), (1280, 0));
    assert_eq!(tag.orientation.to_string(), "left");
}

#[test]
fn a_label_without_tags_becomes_a_tag_of_the_present_one() {
    let mut w = start();
    let text = copy(&w, &items(&[], &["sum"], &[]));
    let (paste, _) = paste_at(&mut w, TOP, &text, ASIDE);
    assert_eq!(names(&paste.merged), ["sum"]);
    assert_eq!(tags(&paste), ["sum.t1"]);
    let top = graph(&w, TOP);
    let label = top.labels.get("sum").expect("label exists");
    let tag = label.tags.get("t1").expect("tag exists");
    assert_eq!((tag.position.x, tag.position.y), (1200, 50));
    assert_eq!(tag.orientation.to_string(), "up");
    assert!(w.compile().is_ok());
}

/// A file with an error can have two labels for one signal, and so can its copy.
#[test]
fn two_copied_labels_of_a_signal_become_one() {
    let mut w = start();
    let text = r#"nodeflight-copy version=1 project="x" graph="x.nfgraph" cut="5b0c0f3e9a12" {
    wire from="s.out" to="third"
}
nodeflight-graph version=1
label first from="s.out" { at 0 0; tag a { at 1 1; }; tag t1 { at 2 2; }; }
label second from="s.out" { at 0 50; tag a { at 3 3; }; tag b { at 4 4; }; }
block s module=sum { at 0 0; arg s=fast; input a from="second.a"; input b from="second.b"; input c from="first.a"; }
"#;
    let (paste, _) = paste_at(&mut w, TOP, text, PLACE);
    assert_eq!(names(&paste.labels), ["first"]);
    assert_eq!(names(&paste.merged), ["second to first"]);
    assert_eq!(tags(&paste), ["first.a", "first.t1", "first.t2", "first.b"]);
    let wires = ["a", "b", "c"].map(|input| source(&w, TOP, "s", input));
    assert_eq!(wires, ["first.t2", "first.b", "first.a"]);

    let text = text.replace(
        r#"project="x" graph="x.nfgraph""#,
        r#"project="flat" graph="top.nfgraph""#,
    );
    let (_, restored) = paste_at(&mut w, TOP, &text, PLACE);
    assert_eq!(left(&restored), ["s.out to third (signal has label)"]);
}

#[test]
fn another_project_gets_a_copy() {
    let w = start();
    let chosen = items(&["gen", "view"], &["sum"], &[("sum", "a"), ("far", "t")]);
    let text = copy(&w, &chosen);
    // A block with the name of the label.
    let top = "block sum module=sum { at 0 0; arg s=fast; }\n";
    let files = nested::project(top, &[]);
    let mut other = open(&files, flat::NAME);
    let text = text.replace("project=\"flat\"", "project=\"elsewhere\"");
    let (paste, _) = paste_at(&mut other, TOP, &text, PLACE);
    assert_eq!(names(&paste.labels), ["sum_2"]);
    assert_eq!(paste.left_tags, ["far.t"]);
    assert_eq!(paste.open, ["gen.a"]);
    assert_eq!(source(&other, TOP, "view", "in"), "sum_2.a");
    assert!(other.compile().is_err());
    let found = other.diagnostics();
    let found = found.iter().filter(|own| own.severity == Severity::Error);
    let found: Vec<&str> = found.map(|own| own.headline.as_str()).collect();
    assert_eq!(found, ["Missing source of input a of gen"]);
}

#[test]
fn a_cut_label_comes_back_with_its_name_and_readers() {
    let mut w = start();
    let before = graph(&w, TOP);
    let text = cut(&mut w, TOP, &items(&[], &["sum"], &[]));
    for wire in [
        "    wire from=\"sum.a\" to=\"add.a\" type=float quantity=\"x\"\n",
        "    wire from=\"sum.b\" to=\"gen.a\" type=float quantity=\"x\"\n",
        "    wire from=\"sum.a\" to=\"view.in\" type=float quantity=\"x\"\n",
    ] {
        assert!(text.contains(wire), "{text}");
    }
    assert_eq!(source(&w, TOP, "view", "in"), "open");
    let (paste, restored) = paste_at(&mut w, TOP, &text, PLACE);
    assert_eq!(names(&paste.labels), ["sum"]);
    assert_eq!(left(&restored), [""; 0]);
    let mut expected = before.clone();
    unbend(&mut expected, "sum");
    assert_eq!(graph(&w, TOP), expected);

    // The inputs have a source now, and the signal has its label.
    let (paste, restored) = paste_at(&mut w, TOP, &text, ASIDE);
    assert_eq!(names(&paste.merged), ["sum"]);
    assert_eq!(tags(&paste), ["sum.t1", "sum.t2"]);
    assert_eq!(
        left(&restored),
        [
            "sum.a to add.a (input in use)",
            "sum.b to add.b (input in use)",
            "sum.b to gen.a (input in use)",
            "sum.a to view.in (input in use)",
        ]
    );
}

/// Removes the bends of the wire to a label, which a source that stays does not keep.
fn unbend(graph: &mut Graph, label: &str) {
    let labels = std::mem::take(&mut graph.labels);
    let labels = labels.iter().cloned().map(|mut own| {
        if own.name() == label
            && let Some(source) = &mut own.source
        {
            source.via.clear();
        }
        own
    });
    graph.labels = nf_core::model::Items::new(labels.collect()).expect("names are unique");
}

#[test]
fn a_cut_tag_comes_back_with_its_readers() {
    let mut w = start();
    let before = graph(&w, TOP);
    let text = cut(&mut w, TOP, &items(&["add"], &[], &[("sum", "a")]));
    assert!(
        text.contains("    wire from=\"sum.a\" to=\"view.in\" type=float quantity=\"x\"\n"),
        "{text}"
    );
    let (_, restored) = paste_at(&mut w, TOP, &text, PLACE);
    assert_eq!(left(&restored), [""; 0]);
    assert_eq!(sorted(&graph(&w, TOP)), sorted(&before));
}

/// Returns a graph with the tags of each label by name: a new one is the last.
fn sorted(graph: &Graph) -> Graph {
    let mut graph = graph.clone();
    let labels = std::mem::take(&mut graph.labels);
    let labels = labels.iter().cloned().map(|mut label| {
        let mut tags: Vec<_> = label.tags.iter().cloned().collect();
        tags.sort_by(|a, b| a.name.value.cmp(&b.name.value));
        label.tags = nf_core::model::Items::new(tags).expect("names are unique");
        label
    });
    graph.labels = nf_core::model::Items::new(labels.collect()).expect("names are unique");
    graph
}

#[test]
fn a_cut_source_feeds_its_label_again() {
    let wire = "gen.out to sum (";
    // In place, elsewhere, and into another graph.
    let mut w = start();
    let text = cut(&mut w, TOP, &items(&["gen"], &[], &[]));
    assert!(
        text.contains("    wire from=\"gen.out\" to=\"sum\"\n"),
        "{text}"
    );
    assert_eq!(feed(&w, TOP, "sum"), "open");
    let (_, restored) = paste_at(&mut w, TOP, &text, PLACE);
    assert_eq!(left(&restored), [""; 0]);
    assert_eq!(graph(&w, TOP), graph(&start(), TOP));
    w.undo(Origin::User).expect("step is there");
    paste_at(&mut w, TOP, &text, ASIDE);
    assert_eq!(feed(&w, TOP, "sum"), "gen.out 0");
    let (_, restored) = paste_at(&mut w, "other.nfgraph", &text, PLACE);
    assert_eq!(left(&restored), [format!("{wire}other graph)")]);

    let change = |json: &str, expected: Option<&str>| {
        let mut w = start();
        let text = cut(&mut w, TOP, &items(&["gen"], &[], &[]));
        let batch = support::commands(&format!("[{json}]"));
        w.apply(Origin::User, "Test", &batch)
            .expect("batch applies");
        let (_, restored) = paste_at(&mut w, TOP, &text, PLACE);
        let left = left(&restored);
        let expected = expected.map(|reason| format!("{wire}{reason})"));
        let expected: Vec<_> = expected.into_iter().collect();
        assert_eq!(left, expected, "{json}");
        w
    };
    let g = r#""in": "top.nfgraph""#;
    change(
        &format!(r#"{{"op": "remove_label", {g}, "name": "sum"}}"#),
        Some("unknown label"),
    );
    change(
        &format!(r#"{{"op": "change_label", {g}, "name": "sum", "from": "add.out"}}"#),
        Some("label in use"),
    );
    change(
        &format!(
            r#"{{"op": "remove_label", {g}, "name": "sum"}},
                {{"op": "add_label", {g}, "name": "sum", "at": [200, 0]}}"#
        ),
        Some("label changed since cut"),
    );
    change(
        &format!(
            r#"{{"op": "rename_label", {g}, "name": "sum", "to": "x"}},
                {{"op": "add_label", {g}, "name": "sum", "at": [200, 0]}}"#
        ),
        Some("label changed since cut"),
    );
    // The bends led to another place.
    let w = change(
        &format!(r#"{{"op": "change_label", {g}, "name": "sum", "at": [1, 1]}}"#),
        None,
    );
    assert_eq!(feed(&w, TOP, "sum"), "gen.out 0");
}

#[test]
fn a_source_that_a_label_had_since_keeps_it_open() {
    let mut w = start();
    let text = cut(&mut w, TOP, &items(&["gen"], &[], &[]));
    for from in [r#""add.out""#, "null"] {
        let json = format!(
            r#"{{"op": "change_label", "in": "top.nfgraph", "name": "sum", "from": {from}}}"#
        );
        apply(&mut w, Origin::User, &json).expect("label exists");
    }
    let (_, restored) = paste_at(&mut w, TOP, &text, PLACE);
    assert_eq!(
        left(&restored),
        ["gen.out to sum (label changed since cut)"]
    );
    assert_eq!(feed(&w, TOP, "sum"), "open");
}

#[test]
fn a_paste_for_an_outdated_graph_is_refused() {
    let mut w = start();
    let text = copy(
        &w,
        &items(&["view"], &["sum"], &[("sum", "a"), ("far", "t")]),
    );
    let copy = GraphCopy::parse(&text).expect("text is a copy");
    let paste = snapshot(&w).paste(TOP, &copy, PLACE).expect("parts exist");
    let json = r#"{"op": "rename_label", "in": "top.nfgraph", "name": "far", "to": "near"}"#;
    apply(&mut w, Origin::User, json).expect("label exists");
    let before = texts(&w);
    let basis = Basis::Complete(&paste.revisions);
    let error = w.apply_from(Origin::User, "Paste", &paste.commands, basis);
    let error = error.expect_err("graph has changed").to_string();
    assert!(error.starts_with("[conflict error]: "), "{error}");
    assert_eq!(texts(&w), before);
}

#[test]
fn items_that_do_not_exist_are_no_copy() {
    let project = snapshot(&start());
    for (items, expected) in [
        (items(&[], &["x"], &[]), "Unknown label x"),
        (items(&[], &["gen"], &[]), "Unknown label gen"),
        (items(&[], &[], &[("x", "t")]), "Unknown label x"),
        (
            items(&[], &[], &[("sum", "t")]),
            "Unknown tag t of label sum",
        ),
        (items(&[], &[], &[]), "Missing blocks, labels and notes"),
    ] {
        let expected = format!("[copy error]: {expected}");
        let error = project.copy(TOP, &items).expect_err("items are unknown");
        assert_eq!(error.to_string(), expected);
        let error = project.cut(TOP, &items).expect_err("items are unknown");
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn damaged_tags_and_wires_are_refused_with_a_reason() {
    let content = "nodeflight-graph version=1\nlabel l { at 0 0; tag t { at 0 0; }; }\nblock b module=m { at 0 0; }\n";
    let read = |nodes: &str| {
        let text = format!(
            "nodeflight-copy version=1 project=p graph=\"g\" cut=\"5b0c0f3e9a12\" {{\n{nodes}\n}}\n{content}"
        );
        GraphCopy::parse(&text).map_err(|error| error.to_string())
    };
    for nodes in [
        "tag a.t { at 1 2 orient=up; }",
        "tag a.t { at 1 2; }\nwire from=a.t to=c.in\nwire from=l.t to=d.in\nwire from=b.o to=x",
    ] {
        read(nodes).unwrap_or_else(|error| panic!("{error}: {nodes}"));
    }
    for (nodes, expected) in [
        ("tag { at 0 0; }", "Missing name of tag"),
        ("tag 1 { at 0 0; }", "Expected text for name of tag"),
        ("tag a { at 0 0; }", "Invalid tag a"),
        ("tag l.x { at 0 0; }", "Unexpected tag l.x, copied label"),
        (
            "tag a.t { at 0 0; }\ntag a.t { at 1 1; }",
            "Duplicate tag a.t",
        ),
        ("tag a.t", ""),
        ("tag a.t b { at 0 0; }", ""),
        ("tag a.t from=x { at 0 0; }", ""),
        ("tag a.t { at 0; }", ""),
        ("tag a.t { at 0 0; at 0 0; }", ""),
        ("tag a.t { at 0 0 orient=no; }", ""),
        ("wire from=a.t to=c.in", "Unknown block a of wire"),
        ("wire from=l.x to=c.in", "Unknown block l of wire"),
        ("wire from=b.o to=l", "Unexpected copied label l of wire"),
        ("wire from=l.t to=x", "Unexpected wire of tag l.t to label"),
        (
            "wire from=b.o to=x type=float",
            "Unexpected property type of wire to label",
        ),
        (
            "wire from=b.o to=x\nwire from=b.p to=x",
            "Duplicate wire to x",
        ),
    ] {
        let error = read(nodes).expect_err("text is damaged");
        let reason = error.strip_prefix("[copy error]: Invalid copy, ");
        let reason = reason.unwrap_or_else(|| panic!("{error}: {nodes}"));
        match expected {
            "" => assert!(!reason.is_empty(), "{nodes}"),
            expected => assert_eq!(reason, expected, "{nodes}"),
        }
    }
}

/// Cuts each label, tag and block alone and pastes it in place.
#[test]
fn every_item_with_labels_comes_back_in_place() {
    let mut count = 0;
    for (name, files) in support::labelled() {
        let mut w = open(&files, name);
        let paths: Vec<String> = {
            let project = w.loaded().expect("project loads");
            let own = project.graphs().map(|(_, file)| file.path().to_owned());
            own.chain([project.top().path().to_owned()]).collect()
        };
        for path in paths {
            let before = graph(&w, &path);
            let labels = before.labels.iter().map(|l| items(&[], &[l.name()], &[]));
            let tags = before.labels.iter().flat_map(|label| {
                let tags = label.tags.iter();
                tags.map(|tag| items(&[], &[], &[(label.name(), tag.name())]))
            });
            let blocks = before.blocks.iter();
            let blocks = blocks.filter(|b| matches!(b.kind, BlockKind::Module(_)));
            let blocks = blocks.map(|block| items(&[block.name()], &[], &[]));
            for chosen in labels.chain(tags).chain(blocks) {
                let text = cut(&mut w, &path, &chosen);
                let (paste, restored) = paste_at(&mut w, &path, &text, PLACE);
                assert_eq!(left(&restored), [""; 0], "{path} {chosen:?}");
                assert_eq!(paste.open, [""; 0], "{path} {chosen:?}");
                let shape = |graph: &Graph| {
                    let labels = sorted(graph).labels;
                    let inputs = graph.blocks.iter().map(|b| {
                        let inputs = b.inputs.iter().map(|input| match &input.source {
                            Source::Wire { from, .. } => format!("{}={}", input.name(), from.value),
                            Source::Param(param) => format!("{}:{}", input.name(), param.value),
                            Source::Open => input.name().to_owned(),
                        });
                        let mut inputs: Vec<String> = inputs.collect();
                        inputs.sort();
                        (b.name().to_owned(), inputs)
                    });
                    let labels = labels.iter().map(|label| {
                        let from = label.source.as_ref().map(|s| s.from.value.to_string());
                        let tags = label.tags.iter().map(|t| (t.name().to_owned(), t.position));
                        (
                            label.name().to_owned(),
                            from,
                            label.position,
                            label.doc.clone(),
                            tags.collect::<Vec<_>>(),
                        )
                    });
                    (inputs.collect::<Vec<_>>(), labels.collect::<Vec<_>>())
                };
                let after = graph(&w, &path);
                assert_eq!(shape(&after), shape(&before), "{path} {chosen:?}");
                for _ in 0..2 {
                    w.undo(Origin::User).expect("step is there");
                }
                count += 1;
            }
        }
        assert!(!text(&w, name).is_empty());
    }
    assert!(count > 40, "{count}");
}
