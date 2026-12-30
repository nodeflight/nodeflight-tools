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

//! Readers of a removed item, which stay without a source.

mod support;

use std::collections::BTreeSet;

use nf_app::command::Command;
use nf_app::{Basis, GraphCopy, GraphOwner, Origin, Snapshot, Workspace};
use nf_core::diagnostic::Severity;
use nf_core::model::{Graph, Items, Name, Named, Point, Source, WireReference};
use support::common::{lists, nested};
use support::{Files, Memory, all, apply, assert_error, flat, open, selection, text, texts};

const HEALTH: &str = "health.nfgraph";
const G: &str = r#""in": "health.nfgraph""#;

/// Graph whose list `no_fault` combines three checks, one of them of an instance.
const CHECKS: &str = "nodeflight-graph version=1
schedule fast
param on type=bool default=#true
inport value { at 0 0; }
outport ok from=\"no_fault.out\" { at 900 0; }
outport raw from=\"finite.ok\" { at 900 100; }
block finite graph=part { at 0 0; arg run=fast; input in from=\"value\"; }
block low module=all { at 0 100; arg s=fast; input a param=on; }
block high module=all { at 0 200; arg s=fast; input a param=on; }
block no_fault module=all {
    at 300 0
    arg s=fast
    input a from=\"low.out\"
    input d from=\"finite.ok\" side=top { via 200 10; via 200 90; }
    input b from=\"high.out\"
}
";

const TOP: &str =
    "block health graph=health { at 0 0; arg fast=fast; input value from=\"time.t\"; }\n";

const PART: &str = "nodeflight-graph version=1
schedule run
param on type=bool default=#true
inport in { at 0 0; }
outport ok from=\"c.out\" { at 400 0; }
outport same from=\"in\" { at 400 100; }
block c module=all { at 0 0; arg s=run; input a param=on; }
block v module=total { at 0 100; arg s=run; input x from=\"in\"; input y from=\"in\"; }
";

fn files() -> Files {
    let mut files = lists::files(TOP);
    files.insert(HEALTH.to_owned(), CHECKS.as_bytes().to_vec());
    files.insert("part.nfgraph".to_owned(), PART.as_bytes().to_vec());
    let project = files.get_mut(flat::NAME).expect("project exists");
    let listed = String::from_utf8(project.clone()).expect("text is valid");
    let listed = listed.replacen(
        "top ",
        "graph part \"part.nfgraph\"\ngraph health \"health.nfgraph\"\ntop ",
        1,
    );
    *project = listed.into_bytes();
    files
}

fn snapshot(workspace: &Memory) -> Snapshot {
    workspace.snapshot().expect("project loads")
}

fn graph(workspace: &Memory, path: &str) -> Graph {
    let project = snapshot(workspace);
    project.graph(path).expect("graph exists").1.clone()
}

/// Returns the errors of a build, which gives no file with one.
fn errors(workspace: &mut Memory) -> Vec<String> {
    let is_built = workspace.compile().is_ok();
    let found = workspace.diagnostics().into_iter();
    let found = found.filter(|own| own.severity == Severity::Error);
    let found: Vec<String> = found.map(|own| own.headline.clone()).collect();
    assert_eq!(is_built, found.is_empty(), "{found:?}");
    found
}

fn edit(workspace: &mut Memory, json: &str) {
    apply(workspace, Origin::User, json).unwrap_or_else(|error| panic!("{error}\n{json}"));
}

/// Returns the readers of a graph, with an open one as `<reader>!`.
fn readers(graph: &Graph) -> Vec<String> {
    let mark = |name: String, is_open: bool| if is_open { format!("{name}!") } else { name };
    let inputs = graph.blocks.iter().flat_map(|block| {
        block.inputs.iter().map(move |input| {
            let name = format!("{}.{}", block.name(), input.name());
            mark(name, input.source == Source::Open)
        })
    });
    let outports = graph.outports.iter();
    let outports = outports.map(|port| mark(port.name().to_owned(), port.from.is_none()));
    inputs.chain(outports).collect()
}

#[test]
fn a_list_keeps_the_input_of_a_removed_block() {
    let mut w = open(&files(), flat::NAME);
    assert_eq!(errors(&mut w), [""; 0]);
    let before = texts(&w);
    edit(
        &mut w,
        &format!(r#"{{"op": "remove_block", {G}, "name": "finite"}}"#),
    );
    let after = texts(&w);
    let expected = [
        "Missing source of outport raw",
        "Missing source of input d of no_fault",
    ];
    assert_eq!(errors(&mut w), expected);
    let content = text(&w, HEALTH);
    // Side and bends led to the block.
    let inputs = "    input a from=\"low.out\"\n    input d\n    input b from=\"high.out\"\n";
    assert!(content.contains(inputs), "{content}");
    assert_eq!(w.undo_steps().count(), 1);
    w.undo(Origin::User).expect("step can be undone");
    assert_eq!(texts(&w), before);
    assert_eq!(errors(&mut w), [""; 0]);
    w.redo(Origin::User).expect("step can be redone");
    assert_eq!(texts(&w), after);

    // The same after a save.
    w.save(Origin::User).expect("storage is writable");
    let mut saved = files();
    saved.extend(
        after
            .into_iter()
            .map(|(path, text)| (path, text.into_bytes())),
    );
    let mut w: Memory = Workspace::open(saved, flat::NAME).expect("project opens");
    assert_eq!(text(&w, HEALTH), content);
    assert_eq!(errors(&mut w), expected);

    // The user removes the input itself.
    edit(
        &mut w,
        &format!(
            r#"{{"op": "disconnect", {G}, "block": "no_fault", "input": "d"}},
               {{"op": "change_outport", {G}, "name": "raw", "from": "low.out"}}"#
        ),
    );
    assert_eq!(errors(&mut w), [""; 0]);
}

#[test]
fn an_inport_goes_unless_an_instance_wires_it() {
    let remove = r#"{"op": "remove_inport", "in": "part", "name": "in"}"#;
    let mut w = open(&files(), flat::NAME);
    let unwire = format!(r#"{{"op": "disconnect", {G}, "block": "finite", "input": "in"}}"#);
    edit(&mut w, &format!("{unwire},{remove}"));
    let expected = [
        "Missing source of outport same",
        "Missing source of input x of v",
        "Missing source of input y of v",
    ];
    assert_eq!(errors(&mut w), expected);
    // Also an instance whose input has no source names the inport.
    for input in [r#""connect", "from": "value""#, r#""open_input""#] {
        let mut w = open(&files(), flat::NAME);
        let wire = format!(r#"{{"op": {input}, {G}, "block": "finite", "input": "in"}}"#);
        edit(&mut w, &wire);
        let error = apply(&mut w, Origin::User, remove).expect_err("inport is in use");
        let expected =
            "[edit error]: Cannot remove inport in, used by block finite in health.nfgraph";
        assert_eq!(error, expected);
    }
    assert_error(
        &mut open(&files(), flat::NAME),
        r#"{"op": "remove_outport", "in": "part", "name": "ok"}"#,
        "[edit error]: Cannot remove outport ok, used by outport raw in health.nfgraph",
    );
}

#[test]
fn an_outport_can_be_without_a_source() {
    let mut w = open(&files(), flat::NAME);
    edit(
        &mut w,
        &format!(
            r#"{{"op": "add_outport", {G}, "name": "new", "at": [0, 0]}},
               {{"op": "change_outport", {G}, "name": "raw", "from": null}}"#
        ),
    );
    let expected = [
        "Missing source of outport raw",
        "Missing source of outport new",
    ];
    assert_eq!(errors(&mut w), expected);
    edit(
        &mut w,
        &format!(r#"{{"op": "change_outport", {G}, "name": "new", "at": [5, 5]}}"#),
    );
    assert!(text(&w, HEALTH).contains("outport new {\n    at 5 5\n}"));
}

/// Command that removes an item, with the wires that read it.
struct Removal {
    json: String,
    is_read: Box<dyn Fn(&WireReference) -> bool>,
    /// Whether another graph can use the item, which refuses the command.
    is_shared: bool,
}

fn removals(graph: &Graph, path: &str) -> Vec<Removal> {
    let command = |op: &str, more: String| format!(r#"{{"op": "{op}", "in": "{path}", {more}}}"#);
    let of_name = |op: &str, own: &Name| {
        let json = command(op, format!(r#""name": "{own}""#));
        let own = own.clone();
        Removal {
            json,
            is_read: Box::new(move |from| match from {
                WireReference::Output { block, .. } => *block == own,
                WireReference::Inport(_) => false,
            }),
            is_shared: false,
        }
    };
    let blocks = graph.blocks.iter();
    let blocks = blocks.map(|block| of_name("remove_block", &block.name.value));
    let labels = graph.labels.iter();
    let labels = labels.map(|label| of_name("remove_label", &label.name.value));
    let inports = graph.inports.iter().map(|port| {
        let own = WireReference::Inport(port.name.value.clone());
        Removal {
            json: command("remove_inport", format!(r#""name": "{own}""#)),
            is_read: Box::new(move |from| *from == own),
            is_shared: true,
        }
    });
    let tags = graph.labels.iter().flat_map(|label| {
        label.tags.iter().map(|tag| {
            let own = WireReference::Output {
                block: label.name.value.clone(),
                output: tag.name.value.clone(),
            };
            let names = format!(r#""label": "{}", "name": "{}""#, label.name(), tag.name());
            Removal {
                json: command("remove_tag", names),
                is_read: Box::new(move |from| *from == own),
                is_shared: false,
            }
        })
    });
    blocks.chain(labels).chain(inports).chain(tags).collect()
}

/// Returns the readers of `before` that a removal leaves, with those that it opens, and
/// the number of these.
fn expected(before: &Graph, after: &Graph, removal: &Removal) -> (Vec<String>, usize) {
    let is_read = |from: &WireReference| (removal.is_read)(from);
    let mut lost = 0;
    let mut blocks = before.blocks.as_slice().to_vec();
    blocks.retain(|block| after.blocks.get(block.name()).is_some());
    for block in &mut blocks {
        let mut inputs = block.inputs.as_slice().to_vec();
        for input in &mut inputs {
            if input.source.wire().is_some_and(|from| is_read(&from.value)) {
                input.source = Source::Open;
                lost += 1;
            }
        }
        block.inputs = Items::new(inputs).expect("names are unique");
    }
    let mut outports = before.outports.as_slice().to_vec();
    for port in &mut outports {
        let taken = port.from.take_if(|from| is_read(&from.value));
        lost += usize::from(taken.is_some());
    }
    let labels = before.labels.iter().filter(|label| {
        let source = label.source.as_ref();
        after.labels.get(label.name()).is_some()
            && source.is_some_and(|source| is_read(&source.from.value))
    });
    lost += labels.count();
    let graph = Graph {
        blocks: Items::new(blocks).expect("names are unique"),
        outports: Items::new(outports).expect("names are unique"),
        ..before.clone()
    };
    (readers(&graph), lost)
}

#[test]
fn no_removal_takes_a_reader() {
    let (mut count, mut opened) = (0, 0);
    let projects = all().into_iter().chain(support::labelled());
    for (name, files) in projects.chain([(flat::NAME, self::files())]) {
        let mut w = open(&files, name);
        let project = snapshot(&w);
        for file in project.graphs() {
            if matches!(file.owner, GraphOwner::Library { .. }) {
                continue;
            }
            let before = graph(&w, file.path);
            let start = texts(&w);
            for removal in removals(&before, file.path) {
                let json = &removal.json;
                if let Err(error) = apply(&mut w, Origin::User, json) {
                    assert!(
                        removal.is_shared && error.contains(" used by "),
                        "{error}\n{json}"
                    );
                    continue;
                }
                let after = graph(&w, file.path);
                let (left, lost) = expected(&before, &after, &removal);
                assert_eq!(readers(&after), left, "{name} {json}");
                let found = errors(&mut w);
                let found = found.iter();
                let kinds = ["input", "outport", "label"];
                let found = found.filter(|own| {
                    let kind = own.strip_prefix("Missing source of ");
                    kind.is_some_and(|own| kinds.iter().any(|kind| own.starts_with(kind)))
                });
                assert_eq!(found.count(), lost, "{name} {json}");
                w.undo(Origin::User).expect("step can be undone");
                assert_eq!(texts(&w), start);
                count += 1;
                opened += lost;
            }
        }
    }
    assert!(count > 100 && opened > 100, "{count} {opened}");
}

/// Cuts blocks and returns the text for the clipboard.
fn cut(workspace: &mut Memory, blocks: &[&str]) -> String {
    let copying = snapshot(workspace).cut(HEALTH, &selection(blocks.iter().copied(), []));
    let text = copying.expect("blocks exist").copy.to_text();
    let commands = blocks.iter().map(|name| Command::RemoveBlock {
        graph: HEALTH.to_owned(),
        name: Name::new(name).expect("name is valid"),
    });
    let commands: Vec<Command> = commands.collect();
    let applied = workspace.apply(Origin::User, "Cut", &commands);
    applied.expect("blocks can go");
    text
}

/// Pastes a text into the graph at `path`. Returns the wires that stay away and the
/// inputs that lose their source.
fn paste(workspace: &mut Memory, path: &str, text: &str) -> (Vec<String>, Vec<String>) {
    let copy = GraphCopy::parse(text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    assert_eq!(copy.to_text(), text);
    let paste = snapshot(workspace).paste(path, &copy, Point { x: 0, y: 0 });
    let paste = paste.expect("paste is possible");
    let restored = paste.cut.as_ref().map(|cut| workspace.restore_cut(cut));
    let restored = restored.unwrap_or_default();
    let commands = [paste.commands, restored.commands].concat();
    let mut revisions = paste.revisions;
    revisions.extend(restored.revisions);
    let basis = Basis::Complete(&revisions);
    let applied = workspace.apply_from(Origin::User, "Paste", &commands, basis);
    applied.expect("batch applies");
    let left = restored.wires.iter().map(ToString::to_string).collect();
    (left, paste.open)
}

#[test]
fn a_cut_block_feeds_its_outports_and_lists_again() {
    let mut w = open(&files(), flat::NAME);
    let before = graph(&w, HEALTH);
    let text = cut(&mut w, &["finite"]);
    let wire = "    wire from=\"finite.ok\" outport=\"raw\"\n";
    assert!(text.contains(wire), "{text}");
    assert_eq!(paste(&mut w, HEALTH, &text), (vec![], vec![]));
    let after = graph(&w, HEALTH);
    let list = |graph: &Graph| graph.blocks.get("no_fault").expect("block exists").clone();
    assert_eq!(list(&after), list(&before));
    assert_eq!(readers(&after).len(), readers(&before).len());
    assert_eq!(errors(&mut w), [""; 0]);

    // The readers have a source now.
    let (left, _) = paste(&mut w, HEALTH, &text);
    let in_use = [
        "finite.ok to no_fault.d (input in use)",
        "finite.ok to raw (outport in use)",
    ];
    assert_eq!(left, in_use);

    let left = |json: &str| {
        let mut w = open(&files(), flat::NAME);
        let text = cut(&mut w, &["finite"]);
        edit(&mut w, json);
        let (left, _) = paste(&mut w, HEALTH, &text);
        left
    };
    let remove = format!(r#"{{"op": "remove_outport", {G}, "name": "raw"}}"#);
    let add = format!(r#"{{"op": "add_outport", {G}, "name": "raw", "at": [0, 0]}}"#);
    assert_eq!(left(&remove), ["finite.ok to raw (unknown outport)"]);
    assert_eq!(
        left(&format!("{remove},{add}")),
        ["finite.ok to raw (outport changed since cut)"]
    );
}

#[test]
fn a_damaged_wire_to_an_outport_is_refused() {
    let mut w = open(&files(), flat::NAME);
    let text = cut(&mut w, &["finite"]);
    for (to, reason) in [
        ("outport=\"a b\"", "Invalid outport a b of wire"),
        ("outport=1", "Expected text for property outport"),
        (
            "outport=\"raw\" to=\"x\"",
            "Unexpected property to of wire to outport",
        ),
        (
            "outport=\"raw\" type=float",
            "Unexpected property type of wire to outport",
        ),
        (
            "outport=\"raw\"\n    wire from=\"finite.ok\" outport=\"raw\"",
            "Duplicate wire to raw",
        ),
    ] {
        let damaged = text.replacen("outport=\"raw\"", to, 1);
        let error = GraphCopy::parse(&damaged).expect_err(reason).to_string();
        assert_eq!(error, format!("[copy error]: Invalid copy, {reason}"));
    }
}

/// A list without the inputs would compile in the other graph.
#[test]
fn a_paste_keeps_the_inputs_whose_source_stays_behind() {
    let mut w = open(&files(), flat::NAME);
    let copying = snapshot(&w).copy(HEALTH, &selection(["no_fault"], []));
    let text = copying.expect("block exists").copy.to_text();
    let (_, lost) = paste(&mut w, "part.nfgraph", &text);
    assert_eq!(lost, ["no_fault.a", "no_fault.d", "no_fault.b"]);
    let found = readers(&graph(&w, "part.nfgraph"));
    let found: Vec<_> = found.iter().filter(|own| own.ends_with('!')).collect();
    assert_eq!(found, ["no_fault.a!", "no_fault.d!", "no_fault.b!"]);
    let found = errors(&mut w).into_iter();
    let found = found.filter(|own| own.starts_with("Missing source of input "));
    assert_eq!(found.count(), 3);
}

#[test]
fn a_new_graph_takes_open_readers_along() {
    let mut w = open(&files(), flat::NAME);
    edit(
        &mut w,
        &format!(
            r#"{{"op": "remove_block", {G}, "name": "finite"}},
               {{"op": "create_subsystem", {G}, "blocks": ["no_fault"], "name": "sum", "graph": "checks"}}"#
        ),
    );
    let inner = text(&w, "checks.nfgraph");
    let inputs = "    input a from=\"low\"\n    input d\n    input b from=\"high\"\n";
    assert!(inner.contains(inputs), "{inner}");
    let found: BTreeSet<_> = errors(&mut w).into_iter().collect();
    let expected = [
        "Missing source of input d of no_fault",
        "Missing source of outport raw",
    ];
    assert_eq!(found, expected.map(str::to_owned).into());
}

#[test]
fn an_open_input_of_an_instance_stays_open_with_a_rename() {
    let part = "schedule run
inport in { at 0 0; }
block v module=show { at 0 0; arg s=run; input in from=\"in\"; }
";
    let top = "block t module=elapsed { at 0 0; arg s=fast; }
block p graph=part { at 0 0; arg run=fast; input in from=\"t.t\"; }
";
    let mut w = open(&nested::project(top, &[("part", part)]), flat::NAME);
    edit(
        &mut w,
        r#"{"op": "remove_block", "in": "top.nfgraph", "name": "t"},
               {"op": "rename_inport", "in": "part", "name": "in", "to": "x"}"#,
    );
    assert_eq!(errors(&mut w), ["Missing source of input x of p"]);
}
