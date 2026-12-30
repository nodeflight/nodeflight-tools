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

//! Wires that a paste after a cut brings back.

mod support;

use std::collections::BTreeMap;

use nf_app::command::Command;
use nf_app::{Basis, GraphCopy, GraphOwner, Origin, Snapshot, Workspace};
use nf_core::model::{Block, Graph, Name, Named, Point, Source, WireReference};
use support::common::{Random, arming, filters, nested};
use support::{Files, Memory, all, apply, flat, open, selection, text, texts};

const TOP: &str = "top.nfgraph";
const PLACE: Point = Point { x: 0, y: 0 };
const ASIDE: Point = Point { x: 40, y: 500 };

const NODES: &str = r#"block time module=elapsed { at 0 0; arg s=fast; }
block gen module=sum { at 100 0; arg s=fast; input a from="time.t"; input b from="gen.out"; }
block view module=show {
    at 300 0
    arg s=fast
    input in from="gen.out" side=top { via 200 10; via 200 90; }
}
block add module=sum { at 300 100; arg s=fast; input a from="gen.out"; input b from="time.t"; }
block part graph=part { at 300 200; arg loop=fast; input in from="gen.out"; }
"#;

const PART: &str = "schedule loop\ninport in quantity=\"time\" { at 0 0; }\n";

fn files() -> Files {
    nested::project(NODES, &[("part", PART)])
}

fn snapshot(workspace: &Memory) -> Snapshot {
    workspace.snapshot().expect("project loads")
}

fn graph(workspace: &Memory, path: &str) -> Graph {
    let project = snapshot(workspace);
    project.graph(path).expect("graph exists").1.clone()
}

/// Cuts blocks and returns the text for the clipboard.
fn cut(workspace: &mut Memory, path: &str, blocks: &[&str]) -> String {
    let copying = snapshot(workspace).cut(path, &selection(blocks.iter().copied(), []));
    let text = copying.expect("blocks exist").copy.to_text();
    let commands = blocks.iter().map(|name| Command::RemoveBlock {
        graph: path.to_owned(),
        name: Name::new(name).expect("name is valid"),
    });
    let commands: Vec<Command> = commands.collect();
    let applied = workspace.apply(Origin::User, "Cut", &commands);
    applied.expect("items can go");
    text
}

/// Pastes a text as one step and returns the wires that stay away.
fn paste_at(workspace: &mut Memory, path: &str, text: &str, offset: Point) -> Vec<String> {
    let copy = GraphCopy::parse(text).unwrap_or_else(|error| panic!("{error}\n{text}"));
    let paste = snapshot(workspace).paste(path, &copy, offset);
    let paste = paste.expect("paste is possible");
    let restored = paste.cut.as_ref().map(|cut| workspace.restore_cut(cut));
    let restored = restored.unwrap_or_default();
    let commands = paste.commands.into_iter().chain(restored.commands);
    let commands: Vec<Command> = commands.collect();
    let mut revisions = paste.revisions;
    revisions.extend(restored.revisions);
    let basis = Basis::Complete(&revisions);
    let applied = workspace.apply_from(Origin::User, "Paste", &commands, basis);
    applied.expect("batch applies");
    restored.wires.iter().map(ToString::to_string).collect()
}

fn paste(workspace: &mut Memory, text: &str) -> Vec<String> {
    paste_at(workspace, TOP, text, PLACE)
}

/// Applies commands of the user as one batch.
fn edit(workspace: &mut Memory, json: &str) {
    apply(workspace, Origin::User, json).unwrap_or_else(|error| panic!("{error}\n{json}"));
}

/// Returns the source of an input with its bends, or `open`.
fn source(workspace: &Memory, block: &str, input: &str) -> String {
    let graph = graph(workspace, TOP);
    let block = graph.blocks.get(block).expect("block exists");
    match block.inputs.get(input).map(|input| &input.source) {
        Some(Source::Wire { from, side, via }) => format!("{} {side} {}", from.value, via.len()),
        Some(Source::Param(param)) => format!("param {}", param.value),
        Some(Source::Open) | None => "open".to_owned(),
    }
}

/// Cuts `gen`, lets `change` act and pastes. Returns the state of `view.in` and what the
/// paste names about it.
fn between(change: impl FnOnce(&mut Memory)) -> (String, Vec<String>) {
    let mut workspace = open(&files(), flat::NAME);
    let text = cut(&mut workspace, TOP, &["gen"]);
    change(&mut workspace);
    let left = paste(&mut workspace, &text);
    let left = left.into_iter().filter(|wire| wire.contains(" to view."));
    let left = left.collect();
    let graph = graph(&workspace, TOP);
    let state = match graph.blocks.get("view") {
        Some(_) => source(&workspace, "view", "in"),
        None => "gone".to_owned(),
    };
    (state, left)
}

/// Returns the outports of a graph with their sources.
fn fed(graph: &Graph) -> Vec<(&str, Option<&WireReference>)> {
    let ports = graph.outports.iter();
    let ports = ports.map(|port| (port.name(), port.from.as_ref().map(|from| &from.value)));
    ports.collect()
}

/// Block without the parts whose order has no meaning, by its inputs.
type Content = (Block, BTreeMap<String, Source>, BTreeMap<String, String>);

/// Returns the blocks of a graph. A wire that `is_rerouted` accepts by its two blocks
/// has no bends.
fn contents(
    graph: &Graph,
    is_rerouted: impl Fn(&WireReference, &str) -> bool,
) -> BTreeMap<String, Content> {
    let blocks = graph.blocks.iter().map(|block| {
        let inputs = block.inputs.iter().map(|input| {
            let mut source = input.source.clone();
            if let Source::Wire { from, via, .. } = &mut source
                && is_rerouted(&from.value, block.name())
            {
                via.clear();
            }
            (input.name().to_owned(), source)
        });
        let arguments = block.arguments.iter();
        let arguments =
            arguments.map(|own| (own.name().to_owned(), format!("{:?}", own.value.value)));
        let rest = Block {
            inputs: nf_core::model::Items::default(),
            arguments: nf_core::model::Items::default(),
            ..block.clone()
        };
        let content = (rest, inputs.collect(), arguments.collect());
        (block.name().to_owned(), content)
    });
    blocks.collect()
}

#[test]
fn a_cut_and_a_paste_in_place_give_the_same_graph() {
    let (mut count, mut wires, mut random) = (0, 0, Random(0x5eed));
    for (name, files) in all().into_iter().chain([(flat::NAME, self::files())]) {
        let mut workspace = open(&files, name);
        let project = snapshot(&workspace);
        for file in project.graphs() {
            if matches!(file.owner, GraphOwner::Library { .. }) {
                continue;
            }
            let (path, graph) = (file.path, graph(&workspace, file.path));
            let names: Vec<&str> = graph.blocks.iter().map(Named::name).collect();
            let mut selections: Vec<Vec<&str>> = names.iter().map(|name| vec![*name]).collect();
            for _ in 0..12 {
                let chosen = names.iter().filter(|_| random.next(3) == 0);
                selections.push(chosen.copied().collect());
            }
            for blocks in selections.iter().filter(|blocks| !blocks.is_empty()) {
                let before = texts(&workspace);
                let text = cut(&mut workspace, path, blocks);
                let after_cut = texts(&workspace);
                assert_eq!(
                    GraphCopy::parse(&text).map(|copy| copy.to_text()),
                    Ok(text.clone())
                );
                for offset in [PLACE, ASIDE] {
                    let left = paste_at(&mut workspace, path, &text, offset);
                    assert_eq!(left, [""; 0], "{name} {path} {blocks:?}");
                    let pasted = self::graph(&workspace, path);
                    let is_cut = |name: &str| blocks.contains(&name);
                    // A paste gives a wire from an item that stayed an automatic route,
                    // and with a move also a wire to one.
                    let is_rerouted = |from: &WireReference, to: &str| {
                        let from = match from {
                            WireReference::Output { block, .. } => is_cut(block),
                            WireReference::Inport(_) => false,
                        };
                        is_cut(to) && !from || offset != PLACE && from && !is_cut(to)
                    };
                    let mut expected = contents(&graph, is_rerouted);
                    let shift = |point: &mut Point| {
                        (point.x, point.y) = (point.x + offset.x, point.y + offset.y);
                    };
                    for block in blocks {
                        let (rest, inputs, _) = expected.get_mut(*block).expect("block exists");
                        shift(&mut rest.position);
                        for source in inputs.values_mut() {
                            if let Source::Wire { via, .. } = source {
                                via.iter_mut().for_each(shift);
                            }
                        }
                    }
                    let found = contents(&pasted, |_, _| false);
                    assert_eq!(found, expected, "{name} {path} {blocks:?}");
                    assert_eq!(fed(&pasted), fed(&graph), "{name} {path} {blocks:?}");
                    workspace.undo(Origin::User).expect("step exists");
                    assert_eq!(texts(&workspace), after_cut);
                }
                wires += text.matches("    wire ").count();
                workspace.undo(Origin::User).expect("step exists");
                assert_eq!(texts(&workspace), before);
                count += 1;
            }
        }
    }
    assert!(count > 100 && wires > 100, "{count} {wires}");
}

#[test]
fn the_text_of_a_cut_names_the_wires() {
    let mut workspace = open(&files(), flat::NAME);
    let revision = snapshot(&workspace).revision(TOP).expect("file exists");
    let copy = snapshot(&workspace).copy(TOP, &selection(["gen"], []));
    let copy = copy.expect("block exists").copy.to_text();
    let text = cut(&mut workspace, TOP, &["gen"]);
    let nodes = format!(
        r#" cut="{revision}" {{
    wire from="gen.out" to="add.a" type=float quantity="x"
    wire from="gen.out" to="part.in" quantity="time"
    wire from="gen.out" to="view.in" type=float quantity="x"
}}
"#
    );
    assert_eq!(text.replacen(&nodes, "\n", 1), copy);
    assert_ne!(text, copy);

    // The text of a copy restores nothing.
    assert_eq!(paste(&mut workspace, &copy), [""; 0]);
    assert_eq!(source(&workspace, "view", "in"), "open");
    // Without a reader, a cut has the revision only.
    let text = cut(&mut workspace, TOP, &["view"]);
    let first = text.lines().next().expect("text has a node");
    assert!(
        first.contains(" cut=\"") && !first.ends_with('{'),
        "{first}"
    );
}

#[test]
fn damaged_wires_are_refused_with_a_reason() {
    let mut workspace = open(&files(), flat::NAME);
    let text = cut(&mut workspace, TOP, &["gen"]);
    let start = text.find(" cut=\"").expect("text has the revision");
    let revision = &text[start..start + " cut=\"\"".len() + 12];
    let wire = "    wire from=\"gen.out\" to=\"view.in\" type=float quantity=\"x\"\n";
    let to = "to=\"view.in\"";
    let cases = [
        (revision, "", "Missing property cut"),
        (revision, " cut=\"12\"", "Invalid revision 12"),
        (revision, " cut=1", "Expected text for property cut"),
        (to, "to=\"add.a\"", "Duplicate wire to add.a"),
        (to, "to=\"view.in.x\"", "Invalid port view.in.x of wire"),
        (
            to,
            "to=\"view\"",
            "Unexpected property type of wire to label",
        ),
        (to, "to=\"gen.a\"", "Unexpected copied block gen of wire"),
        (to, "", "Missing property to of wire"),
        (to, "to=\"view.in\" via=1", "Unknown property via of wire"),
        (to, "1 to=\"view.in\"", "Unexpected content of node wire"),
        (
            "from=\"gen.out\" to=\"view",
            "from=\"time.t\" to=\"view",
            "Unknown block time of wire",
        ),
        ("type=float", "type=text", "Unknown type text"),
        ("quantity=\"x\"", "quantity=\"x**\"", "Invalid quantity x**"),
        (
            "quantity=\"x\"",
            "quantity=1",
            "Expected text for property quantity",
        ),
    ];
    assert!(text.contains(wire));
    for (from, to, reason) in cases {
        let damaged = text.replacen(from, to, 1);
        let error = GraphCopy::parse(&damaged).expect_err(reason).to_string();
        assert_eq!(error, format!("[copy error]: Invalid copy, {reason}"));
    }
}

#[test]
fn a_wire_leads_to_the_new_name() {
    let (state, left) = between(|workspace| {
        edit(
            workspace,
            r#"{"op": "add_block", "in": "top.nfgraph", "name": "gen", "module": "elapsed", "at": [0, 400]}"#,
        );
    });
    assert_eq!((state.as_str(), left), ("gen_2.out top 2", Vec::new()));
}

#[test]
fn bends_come_back_between_ends_at_their_places() {
    let (state, _) = between(|_| {});
    assert_eq!(state, "gen.out top 2");
    let (state, left) = between(|workspace| {
        edit(
            workspace,
            r#"{"op": "move_block", "in": "top.nfgraph", "name": "view", "at": [300, 10]}"#,
        );
    });
    assert_eq!((state.as_str(), left), ("gen.out top 0", Vec::new()));
    let mut workspace = open(&files(), flat::NAME);
    let text = cut(&mut workspace, TOP, &["gen"]);
    assert_eq!(paste_at(&mut workspace, TOP, &text, ASIDE), [""; 0]);
    assert_eq!(source(&workspace, "view", "in"), "gen.out top 0");
}

#[test]
fn other_changes_do_not_stop_a_wire() {
    let changes = [
        r#"{"op": "set_arg", "in": "top.nfgraph", "block": "view", "arg": "label", "value": "a"}"#,
        r#"{"op": "remove_block", "in": "top.nfgraph", "name": "add"}"#,
        r#"{"op": "rename_block", "in": "top.nfgraph", "name": "time", "to": "clock_2"}"#,
        r#"{"op": "add_inport", "in": "part", "name": "in_2", "at": [0, 0]}"#,
    ];
    for change in changes {
        let (state, left) = between(|workspace| {
            edit(workspace, change);
            workspace.save(Origin::User).expect("storage is writable");
        });
        assert_eq!(
            (state.as_str(), left),
            ("gen.out top 2", Vec::new()),
            "{change}"
        );
    }
    // A step that was taken back leaves no trace.
    let (state, left) = between(|workspace| {
        edit(
            workspace,
            r#"{"op": "remove_block", "in": "top.nfgraph", "name": "view"}"#,
        );
        workspace.undo(Origin::User).expect("step exists");
        workspace.undo(Origin::User).expect("step exists");
        workspace.redo(Origin::User).expect("step exists");
    });
    assert_eq!((state.as_str(), left), ("gen.out top 2", Vec::new()));
}

#[test]
fn an_input_in_use_keeps_its_source() {
    let (state, left) = between(|workspace| {
        edit(
            workspace,
            r#"{"op": "connect", "in": "top.nfgraph", "block": "view", "input": "in", "from": "time.t"}"#,
        );
    });
    assert_eq!(state, "time.t left 0");
    assert_eq!(left, ["gen.out to view.in (input in use)"]);
    let (state, left) = between(|workspace| {
        edit(
            workspace,
            r#"{"op": "add_param", "in": "top.nfgraph", "name": "p", "type": "float", "quantity": "1", "default": 1}"#,
        );
        edit(
            workspace,
            r#"{"op": "bind_input", "in": "top.nfgraph", "block": "view", "input": "in", "param": "p"}"#,
        );
    });
    assert_eq!(state, "param p");
    assert_eq!(left, ["gen.out to view.in (input in use)"]);
    // The cut was taken back.
    let (state, left) = between(|workspace| {
        workspace.undo(Origin::User).expect("step exists");
    });
    assert_eq!(state, "gen.out top 2");
    assert_eq!(left, ["gen.out to view.in (input in use)"]);
}

#[test]
fn a_second_paste_restores_nothing() {
    let mut workspace = open(&files(), flat::NAME);
    let text = cut(&mut workspace, TOP, &["gen"]);
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    let all = ["add.a", "part.in", "view.in"];
    let left = |reason| all.map(|input| format!("gen.out to {input} ({reason})"));
    assert_eq!(paste(&mut workspace, &text), left("input in use"));
    assert_eq!(source(&workspace, "view", "in"), "gen.out top 2");
    // The user has removed the block again, so the inputs are open for another reason.
    for name in ["gen", "gen_2"] {
        edit(
            &mut workspace,
            &format!(r#"{{"op": "remove_block", "in": "top.nfgraph", "name": "{name}"}}"#),
        );
    }
    assert_eq!(
        paste(&mut workspace, &text),
        left("input changed since cut")
    );
    assert_eq!(source(&workspace, "view", "in"), "open");
    // Without these steps, the first paste is possible again.
    for _ in 0..5 {
        workspace.undo(Origin::User).expect("step exists");
    }
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
}

#[test]
fn an_input_that_can_be_another_one_stays_open() {
    let remove = r#"{"op": "remove_block", "in": "top.nfgraph", "name": "view"}"#;
    let add = r#"{"op": "add_block", "in": "top.nfgraph", "name": "view", "module": "show", "at": [300, 0], "arg": {"s": "fast"}}"#;
    let other = r#"{"op": "add_block", "in": "top.nfgraph", "name": "view", "module": "gain", "at": [300, 0], "arg": {"s": "fast"}}"#;
    let rename = r#"{"op": "rename_block", "in": "top.nfgraph", "name": "view", "to": "old"}"#;
    let changed = ["gen.out to view.in (input changed since cut)"];
    let batches: [&[&str]; 5] = [
        &[remove, add],
        &[remove, other],
        &[&format!("{remove},{add}")],
        &[&format!("{rename},{add}")],
        &[rename, add],
    ];
    for batch in batches {
        let (state, left) = between(|workspace| batch.iter().for_each(|b| edit(workspace, b)));
        assert_eq!(state, "open", "{batch:?}");
        assert_eq!(left, changed, "{batch:?}");
    }
    let unknown = ["gen.out to view.in (unknown input)"];
    for change in [remove, rename] {
        let (state, left) = between(|workspace| edit(workspace, change));
        assert_eq!(state, "gone");
        assert_eq!(left, unknown);
    }
}

/// The names in a text prove nothing, whoever has written it.
#[test]
fn a_text_cannot_connect_an_input_that_had_no_such_wire() {
    let mut workspace = open(&files(), flat::NAME);
    let text = cut(&mut workspace, TOP, &["gen"]);
    let forged = text.replacen("to=\"add.a\"", "to=\"add.c\"", 1);
    assert_ne!(forged, text);
    let left = paste(&mut workspace, &forged);
    assert_eq!(left, ["gen.out to add.c (input changed since cut)"]);
    assert_eq!(source(&workspace, "add", "c"), "open");
    assert_eq!(source(&workspace, "add", "a"), "open");

    let mut workspace = open(&files(), flat::NAME);
    let text = cut(&mut workspace, TOP, &["gen", "time"]);
    let (own, other) = (
        "from=\"time.t\" to=\"add.b\"",
        "from=\"gen.out\" to=\"add.b\"",
    );
    assert!(text.contains(own));
    let left = paste(&mut workspace, &text.replacen(own, other, 1));
    assert_eq!(left, ["gen.out to add.b (input changed since cut)"]);
    assert_eq!(source(&workspace, "add", "b"), "open");
}

/// The inport of a graph is the input of its instances.
#[test]
fn an_inport_that_can_be_another_one_stays_open() {
    let remove = r#"{"op": "remove_inport", "in": "part", "name": "in"}"#;
    let add =
        r#"{"op": "add_inport", "in": "part", "name": "in", "quantity": "time", "at": [0, 0]}"#;
    let quantity = r#"{"op": "change_inport", "in": "part", "name": "in", "quantity": "length"}"#;
    let rename = r#"{"op": "rename_inport", "in": "part", "name": "in", "to": "x"}"#;
    let changed = "gen.out to part.in (input changed since cut)";
    let cases: [(&[&str], &str); 5] = [
        (&[remove, add], changed),
        (&[&format!("{remove},{add}")], changed),
        (&[&format!("{rename},{add}")], changed),
        (&[quantity], changed),
        (&[rename], "gen.out to part.in (unknown input)"),
    ];
    for (batch, expected) in cases {
        let mut workspace = open(&files(), flat::NAME);
        let text = cut(&mut workspace, TOP, &["gen"]);
        // The open input uses the inport.
        edit(
            &mut workspace,
            r#"{"op": "disconnect", "in": "top.nfgraph", "block": "part", "input": "in"}"#,
        );
        for commands in batch {
            edit(&mut workspace, commands);
        }
        assert_eq!(paste(&mut workspace, &text), [expected], "{batch:?}");
        assert_eq!(source(&workspace, "part", "in"), "open");
    }
}

#[test]
fn a_text_from_another_state_restores_nothing() {
    let mut first = open(&files(), flat::NAME);
    let text = cut(&mut first, TOP, &["gen"]);
    first.save(Origin::User).expect("storage is writable");
    // The program was started again.
    let saved: Files = texts(&first)
        .into_iter()
        .map(|(path, text)| (path, text.into_bytes()))
        .collect();
    let mut all = files();
    all.extend(saved);
    let mut second: Memory = Workspace::open(all, flat::NAME).expect("project opens");
    let left = paste(&mut second, &text);
    assert_eq!(left.len(), 3);
    assert_eq!(left[2], "gen.out to view.in (cut not in history)");
    assert_eq!(source(&second, "view", "in"), "open");

    // A graph of the same project has blocks with these names.
    let mut other = open(
        &nested::project(NODES, &[("part", PART), ("mine", NODES)]),
        flat::NAME,
    );
    let text = cut(&mut other, TOP, &["gen"]);
    edit(
        &mut other,
        r#"{"op": "disconnect", "in": "mine", "block": "view", "input": "in"}"#,
    );
    let left = paste_at(&mut other, "mine.nfgraph", &text, PLACE);
    assert_eq!(left[2], "gen.out to view.in (other graph)");
    // `gen_2` reads its own output, and no other block reads it.
    let mine = self::text(&other, "mine.nfgraph");
    assert_eq!(mine.matches("from=\"gen_2.out\"").count(), 1);
}

/// A cut that was taken back is no cut, also when a later step begins with its graph.
#[test]
fn a_cut_that_was_taken_back_restores_nothing() {
    let (state, left) = between(|workspace| {
        workspace.undo(Origin::User).expect("step exists");
        edit(
            workspace,
            r#"{"op": "disconnect", "in": "top.nfgraph", "block": "view", "input": "in"}"#,
        );
    });
    assert_eq!(state, "open");
    assert_eq!(left, ["gen.out to view.in (cut not in history)"]);
}

#[test]
fn the_wires_of_a_permit_come_back() {
    let part = "schedule run\ninport permit { at 0 0; }\nblock m module=motor { at 0 0; arg schedule=run; input armed from=\"permit\"; }\n";
    let nodes = r#"block m module=motor { at 0 0; arg schedule=fast; input armed from="gate.out"; }
block s module=arming_to_bool { at 0 0; arg schedule=fast; input in from="gate.out"; }
block p graph=part { at 0 0; arg run=fast; input permit from="gate.out"; }
"#;
    let files = arming::project(&format!("{}{nodes}", arming::GATE), &[("part", part)]);
    for blocks in [&["gate"][..], &["m"], &["switch"], &["m", "s", "p"]] {
        let mut workspace = open(&files, flat::NAME);
        let before = graph(&workspace, TOP);
        let text = cut(&mut workspace, TOP, blocks);
        if blocks == ["gate"] {
            let wire = "wire from=\"gate.out\" to=\"m.armed\" type=arming";
            assert!(text.contains(wire), "{text}");
        }
        assert_eq!(paste(&mut workspace, &text), [""; 0], "{blocks:?}");
        let after = graph(&workspace, TOP);
        let same = |graph| contents(graph, |_, _| false);
        assert_eq!(same(&after), same(&before), "{blocks:?}");
        let expected = "gate.out left 0";
        for (block, input) in [("m", "armed"), ("s", "in"), ("p", "permit")] {
            assert_eq!(source(&workspace, block, input), expected, "{blocks:?}");
        }
    }
}

#[test]
fn the_wire_of_a_vector_has_its_size() {
    let nodes = [
        filters::COEF,
        filters::TIME,
        &filters::notch("n", "fast", "nc.coef"),
    ]
    .concat();
    let files = filters::project(&nodes, &[]);
    let mut workspace = open(&files, flat::NAME);
    let text = cut(&mut workspace, TOP, &["nc"]);
    let wire = "wire from=\"nc.coef\" to=\"n.coef\" type=float size=4 quantity=\"notch_coef\"\n";
    assert!(text.contains(wire), "{text}");
    for (from, to, reason) in [
        ("size=4", "size=1", "Invalid size 1 of wire"),
        ("size=4", "size=17", "Invalid size 17 of wire"),
        ("size=4", "size=4.0", "Invalid size 4.0 of wire"),
        (
            "type=float size=4",
            "type=bool size=4",
            "Unexpected size of wire without type float",
        ),
        (
            "type=float size=4",
            "size=4",
            "Unexpected size of wire without type float",
        ),
    ] {
        let damaged = text.replacen(from, to, 1);
        let error = GraphCopy::parse(&damaged).expect_err(reason).to_string();
        assert_eq!(error, format!("[copy error]: Invalid copy, {reason}"));
    }
    assert_eq!(paste(&mut workspace, &text), [""; 0]);
    assert_eq!(source(&workspace, "n", "coef"), "nc.coef left 0");
    // The history has the wire, and the text another declaration.
    let text = cut(&mut workspace, TOP, &["nc"]);
    let other = text.replacen("size=4", "size=3", 1);
    let left = paste(&mut workspace, &other);
    assert_eq!(left, ["nc.coef to n.coef (input changed since cut)"]);
}
