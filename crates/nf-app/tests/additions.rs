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

//! Refusal and confirmation of blocks whose modules have a warning.

mod support;

use nf_app::{Addition, Additions, Basis, BatchError, GraphCopy, Origin, Revisions};
use nf_core::digest::Digest;
use nf_core::model::Point;
use support::common::arming::{GATE, project};
use support::{Files, Memory, apply, commands, flat, open, open_for_ai, selection, texts};

const TOP: &str = "top.nfgraph";

/// Graph with a flagged block and one of a module with a class only.
const PART: &str = r#"schedule run
block always module=arming_always { at 0 0; arg schedule=run; }
block odd module=experiment { at 0 100; }
"#;

const OUTER: &str = r#"schedule run
block in graph=part { at 0 0; arg run=run; }
"#;

/// The graphs `part` and `outer` have no instance in the top graph.
fn files(top: &str) -> Files {
    let graphs = [("part", PART), ("outer", OUTER), ("empty", "")];
    project(&format!("{GATE}{top}"), &graphs)
}

const OWN: &str = "block own module=arming_always { at 0 0; arg schedule=fast; }\n";
const INSTANCE: &str = "block p graph=part { at 0 0; arg run=fast; }\n";

fn workspace(top: &str) -> Memory {
    open(&files(top), flat::NAME)
}

fn add(name: &str) -> String {
    format!(
        r#"{{"op": "add_block", "in": "top.nfgraph", "name": "{name}", "module": "arming_always", "at": [0, 0], "arg": {{"schedule": "fast"}}}}"#
    )
}

fn add_graph(name: &str, graph: &str) -> String {
    format!(
        r#"{{"op": "add_block", "in": "top.nfgraph", "name": "{name}", "graph": "{graph}", "at": [0, 0], "arg": {{"run": "fast"}}}}"#
    )
}

fn remove(name: &str) -> String {
    format!(r#"{{"op": "remove_block", "in": "top.nfgraph", "name": "{name}"}}"#)
}

fn rename(graph: &str, name: &str, to: &str) -> String {
    format!(r#"{{"op": "rename_block", "in": "{graph}", "name": "{name}", "to": "{to}"}}"#)
}

fn subsystem(blocks: &str, name: &str, graph: &str) -> String {
    format!(
        r#"{{"op": "create_subsystem", "in": "top.nfgraph", "blocks": [{blocks}], "name": "{name}", "graph": "{graph}"}}"#
    )
}

/// Lists additions as `<graph>:<path> <module>`.
fn listed(additions: &Additions) -> Vec<String> {
    let line = |found: &Addition| {
        assert!(!found.warning.is_empty());
        let path: Vec<_> = found.path.iter().map(|name| name.as_str()).collect();
        format!("{}:{} {}", found.graph, path.join("/"), found.module)
    };
    additions.iter().map(line).collect()
}

/// Returns the additions for which a batch is refused, none when it applies. A refused
/// batch changes nothing.
fn refused(workspace: &mut Memory, batch: &[String]) -> Vec<String> {
    let before = texts(workspace);
    let batch = commands(&format!("[{}]", batch.join(",")));
    match workspace.apply(Origin::User, "Test", &batch) {
        Ok(_) => Vec::new(),
        Err(BatchError::Unconfirmed(additions)) => {
            assert_eq!(texts(workspace), before);
            listed(&additions)
        }
        Err(error) => panic!("{error}"),
    }
}

const NONE: [&str; 0] = [];

#[test]
fn a_new_block_is_an_addition() {
    let mut w = workspace("");
    let own = ["top.nfgraph:new arming_always"];
    assert_eq!(refused(&mut w, &[add("new")]), own);
    let gate = add("safe").replace("arming_always", "lamp");
    assert_eq!(refused(&mut w, &[gate]), NONE);
    // A class without a warning has no text to confirm.
    let class = add("class").replace("arming_always", "experiment");
    let class = class.replace(r#", "arg": {"schedule": "fast"}"#, "");
    assert_eq!(refused(&mut w, &[class]), NONE);
    // The second block is one of its own.
    let mut w = workspace(OWN);
    assert_eq!(refused(&mut w, &[add("new")]), own);
}

#[test]
fn an_instance_is_an_addition_at_any_depth() {
    let mut w = workspace("");
    assert_eq!(
        refused(&mut w, &[add_graph("i", "outer")]),
        ["top.nfgraph:i/in/always arming_always"]
    );
    assert_eq!(
        refused(
            &mut w,
            &[add_graph("e", "empty").replace(r#", "arg": {"run": "fast"}"#, "")]
        ),
        NONE
    );
    // Another instance places the block again.
    let mut w = workspace(INSTANCE);
    assert_eq!(
        refused(&mut w, &[add_graph("q", "part")]),
        ["top.nfgraph:q/always arming_always"]
    );
}

#[test]
fn a_block_in_a_graph_counts_there_and_in_its_instances() {
    let top = "block e graph=empty { at 0 0; }\n";
    let mut w = workspace(top);
    let note = r#"{"op": "add_block", "in": "empty.nfgraph", "name": "n", "module": "notice", "at": [0, 0]}"#;
    let expected = ["empty.nfgraph:n notice", "top.nfgraph:e/n notice"];
    assert_eq!(refused(&mut w, &[note.to_owned()]), expected);
    // The name of the graph in place of its path.
    let named = note.replace("empty.nfgraph", "empty");
    assert_eq!(refused(&mut w, &[named]), expected);
    // Without an instance.
    let mut w = workspace("");
    assert_eq!(refused(&mut w, &[note.to_owned()]), expected[..1]);
}

#[test]
fn a_new_graph_with_content_is_an_addition() {
    let mut w = workspace("");
    let batch = [
        r#"{"op": "add_graph", "name": "fresh"}"#.to_owned(),
        r#"{"op": "add_block", "in": "fresh", "name": "n", "module": "notice", "at": [0, 0]}"#
            .to_owned(),
        add_graph("f", "fresh").replace(r#", "arg": {"run": "fast"}"#, ""),
    ];
    assert_eq!(
        refused(&mut w, &batch),
        ["fresh.nfgraph:n notice", "top.nfgraph:f/n notice"]
    );
}

#[test]
fn a_graph_of_a_library_is_an_addition_when_it_is_placed() {
    let mut files = files("");
    let library =
        "nodeflight-library version=1\nname lib\nversion \"0.1.0\"\ngraph used \"used.nfgraph\"\n";
    files.insert("lib/l.nflib".to_owned(), library.into());
    let used = format!("nodeflight-graph version=1\n{PART}");
    files.insert("lib/used.nfgraph".to_owned(), used.into_bytes());
    let project = String::from_utf8(files[flat::NAME].clone()).expect("file is UTF-8");
    let entry = "library lib path=\"lib\" version=\"0.1\"\ngraph part ";
    let project = project.replacen("graph part ", entry, 1);
    files.insert(flat::NAME.to_owned(), project.into_bytes());
    let mut w = open(&files, flat::NAME);
    assert_eq!(
        refused(&mut w, &[add_graph("i", "lib/used")]),
        ["top.nfgraph:i/always arming_always"]
    );
}

#[test]
fn a_paste_and_a_duplicate_are_additions() {
    let mut w = workspace(&format!("{OWN}{INSTANCE}"));
    let project = w.snapshot().expect("project loads");
    let copying = project.copy(TOP, &selection(["own", "p"], []));
    let text = copying.expect("blocks exist").copy.to_text();
    let copy = GraphCopy::parse(&text).expect("text is a copy");
    let paste = project.paste(TOP, &copy, Point { x: 50, y: 50 });
    let batch = paste.expect("paste is possible").commands;
    let error = w
        .apply(Origin::User, "Paste", &batch)
        .expect_err("adds blocks");
    let BatchError::Unconfirmed(additions) = &error else {
        panic!("{error}");
    };
    let expected = [
        "top.nfgraph:own_2 arming_always",
        "top.nfgraph:p_2/always arming_always",
    ];
    assert_eq!(listed(additions), expected);
    assert_eq!(
        error.to_string(),
        "[confirmation error]: Unconfirmed arming_always in block own_2 of top.nfgraph and 1 more, confirm in editor"
    );
}

#[test]
fn a_change_of_a_present_block_is_no_addition() {
    let mut w = workspace(&format!("{OWN}{INSTANCE}"));
    let batch = [
        r#"{"op": "move_block", "in": "top.nfgraph", "name": "own", "at": [9, 9]}"#.to_owned(),
        r#"{"op": "set_arg", "in": "top.nfgraph", "block": "own", "arg": "schedule", "value": "slow"}"#.to_owned(),
        r#"{"op": "add_block", "in": "top.nfgraph", "name": "m", "module": "motor", "at": [0, 0], "arg": {"schedule": "fast"}, "input": {"armed": {"from": "own.out"}}}"#.to_owned(),
    ];
    assert_eq!(refused(&mut w, &batch), NONE);
    assert_eq!(refused(&mut w, &[remove("own"), remove("p")]), NONE);
}

#[test]
fn a_rename_keeps_a_block() {
    let mut w = workspace(&format!("{OWN}{INSTANCE}"));
    let batch = [
        rename(TOP, "own", "x"),
        rename(TOP, "x", "y"),
        rename(TOP, "p", "own"),
        rename("part", "always", "inner"),
    ];
    assert_eq!(refused(&mut w, &batch), NONE);
    // An exchange of two names.
    let batch = [
        rename(TOP, "y", "t"),
        rename(TOP, "own", "y"),
        rename(TOP, "t", "own"),
    ];
    assert_eq!(refused(&mut w, &batch), NONE);
    // The name of a renamed block is free for a new one.
    assert_eq!(
        refused(&mut w, &[rename(TOP, "own", "z"), add("own")]),
        ["top.nfgraph:own arming_always"]
    );
    // A rename does not carry a block that the batch adds.
    assert_eq!(
        refused(&mut w, &[add("n"), remove("own"), rename(TOP, "n", "own")]),
        ["top.nfgraph:own arming_always"]
    );
}

#[test]
fn a_block_that_is_removed_and_added_is_an_addition() {
    let mut w = workspace(&format!("{OWN}{INSTANCE}"));
    let own = ["top.nfgraph:own arming_always"];
    assert_eq!(refused(&mut w, &[remove("own"), add("own")]), own);
    assert_eq!(
        refused(&mut w, &[remove("p"), add_graph("p", "part")]),
        ["top.nfgraph:p/always arming_always"]
    );
    // Another module under the same name.
    let other = add("own").replace("arming_always", "arming_from_bool");
    assert_eq!(
        refused(&mut w, &[remove("own"), other]),
        ["top.nfgraph:own arming_from_bool"]
    );
    // In two batches.
    assert_eq!(refused(&mut w, &[remove("own")]), NONE);
    assert_eq!(refused(&mut w, &[add("own")]), own);
}

#[test]
fn a_stage_that_takes_its_blocks_away_leaves_no_identity() {
    let mut files = files(OWN);
    let project = String::from_utf8(files[flat::NAME].clone()).expect("file is UTF-8");
    let stages = "output dir=\"/ext/nf\" {\nstage a\nstage b { include own; }\n}";
    let project = project.replacen("output dir=\"/ext/nf\" {\n\n}", stages, 1);
    assert!(project.contains("stage b"));
    files.insert(flat::NAME.to_owned(), project.into_bytes());
    let mut w = open(&files, flat::NAME);
    let gone = r#"{"op": "remove_stage", "name": "b", "delete": ["own"]}"#.to_owned();
    assert_eq!(
        refused(&mut w, &[gone.clone(), add("own")]),
        ["top.nfgraph:own arming_always"]
    );
    assert_eq!(refused(&mut w, &[gone]), NONE);
}

#[test]
fn a_subsystem_keeps_the_blocks_that_it_moves() {
    let top = format!("{OWN}{INSTANCE}");
    let sub = subsystem(r#""own", "p""#, "s", "sub");
    assert_eq!(
        refused(&mut workspace(&top), std::slice::from_ref(&sub)),
        NONE
    );
    // Renames before and after, by the name and by the path of the new graph.
    let batch = [
        rename(TOP, "own", "first"),
        subsystem(r#""first", "p""#, "own", "sub"),
        rename("sub", "first", "second"),
        rename("sub.nfgraph", "second", "third"),
        rename(TOP, "own", "s"),
    ];
    assert_eq!(refused(&mut workspace(&top), &batch), NONE);
    // A second instance of the new graph, and a block that joins the moved ones.
    let second = add_graph("t", "sub").replace("run", "fast");
    assert_eq!(
        refused(&mut workspace(&top), &[sub.clone(), second]),
        [
            "top.nfgraph:t/p/always arming_always",
            "top.nfgraph:t/own arming_always",
        ]
    );
    let joined = add("n").replace(TOP, "sub");
    assert_eq!(
        refused(&mut workspace(&top), &[sub.clone(), joined]),
        [
            "sub.nfgraph:n arming_always",
            "top.nfgraph:s/n arming_always"
        ]
    );
    // A block that the batch adds first is new in the subsystem as well.
    let moved = subsystem(r#""own", "n""#, "s", "sub");
    assert_eq!(
        refused(&mut workspace(&top), &[add("n"), moved]),
        [
            "sub.nfgraph:n arming_always",
            "top.nfgraph:s/n arming_always"
        ]
    );
    // The instance takes no identity over once it is removed.
    let again = add_graph("s", "sub").replace("run", "fast");
    assert_eq!(
        refused(&mut workspace(&top), &[sub, remove("s"), again]),
        [
            "top.nfgraph:s/p/always arming_always",
            "top.nfgraph:s/own arming_always",
        ]
    );
}

#[test]
fn a_confirmation_covers_its_list_only() {
    let mut w = workspace("");
    let revisions = Revisions::new();
    let basis = || Basis::Partial(&revisions);
    let ask = |w: &mut Memory, json: &[String]| {
        let batch = commands(&format!("[{}]", json.join(",")));
        match w.apply(Origin::User, "Test", &batch) {
            Err(BatchError::Unconfirmed(additions)) => (batch, additions),
            other => panic!("{other:?}"),
        }
    };
    let (one, first) = ask(&mut w, &[add("a")]);
    let (two, both) = ask(&mut w, &[add("a"), add("b")]);
    let (_, other) = ask(&mut w, &[add("b")]);
    let (first, both, other) = (first.confirm(), both.confirm(), other.confirm());
    // Fewer, more, and others than those of the list.
    for (batch, confirmation, expected) in [(&two, &first, 2), (&one, &both, 1), (&one, &other, 1)]
    {
        match w.apply_confirmed(Origin::User, "Test", batch, basis(), confirmation) {
            Err(BatchError::Unconfirmed(found)) => assert_eq!(found.iter().count(), expected),
            result => panic!("{result:?}"),
        }
    }
    w.apply_confirmed(Origin::User, "Test", &two, basis(), &both)
        .expect("list is confirmed");
    // A confirmation is for one batch; the blocks exist by now.
    let (third, _) = ask(&mut w, &[add("c")]);
    assert!(
        w.apply_confirmed(Origin::User, "Test", &third, basis(), &both)
            .is_err()
    );

    // The history does not ask again.
    let placed = texts(&w);
    w.undo(Origin::User).expect("step is undone");
    w.redo(Origin::User).expect("step is repeated");
    assert_eq!(texts(&w), placed);
    // The undo of a removal adds the block.
    assert_eq!(refused(&mut w, &[remove("a")]), NONE);
    w.undo(Origin::User).expect("step is undone");
    assert_eq!(texts(&w), placed);
}

#[test]
fn an_ai_client_is_refused_as_well() {
    let files = files("");
    let mut w = open_for_ai(&files, flat::NAME, "ai default=edit");
    let batch = add("a");
    assert_eq!(
        apply(&mut w, Origin::Ai, &batch).expect_err("adds a block"),
        "[confirmation error]: Unconfirmed arming_always in block a of top.nfgraph, confirm in editor"
    );
    let batch = add_graph("i", "outer");
    let error = apply(&mut w, Origin::Ai, &batch).expect_err("adds a block");
    assert!(error.starts_with("[confirmation error]: "), "{error}");
}

#[test]
fn a_confirmed_batch_stays_that_of_the_ai_client() {
    let files = files("");
    let mut w = open_for_ai(&files, flat::NAME, "ai default=edit");
    let batch = commands(&format!("[{}]", add("a")));
    let revisions = Revisions::new();
    let basis = || Basis::Partial(&revisions);
    let additions = match w.apply(Origin::Ai, "Test", &batch) {
        Err(BatchError::Unconfirmed(additions)) => additions,
        other => panic!("{other:?}"),
    };
    let confirmation = additions.confirm();
    w.apply_confirmed(Origin::Ai, "Test", &batch, basis(), &confirmation)
        .expect("list is confirmed");
    let step = w.undo_steps().next().expect("batch is a step");
    assert_eq!(step.origin(), Origin::Ai);

    // The user agrees to the blocks, not to an edit of a file that the client can only read.
    // Such a batch is not one to ask about in the first place.
    let digest = Digest::of(&files[TOP]);
    let lock = format!("ai default=edit {{ lock \"{TOP}\" sha256=\"{digest}\"; }}");
    for ai in ["ai default=read", &lock] {
        let mut w = open_for_ai(&files, flat::NAME, ai);
        for error in [
            w.apply(Origin::Ai, "Test", &batch),
            w.apply_confirmed(Origin::Ai, "Test", &batch, basis(), &confirmation),
        ] {
            let error = error.expect_err("file is not open for edits").to_string();
            assert!(error.starts_with("[access error]"), "{error}");
        }
        assert_eq!(w.undo_steps().count(), 0);
    }
}
