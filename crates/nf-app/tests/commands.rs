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

//! Effect of the commands on the texts, and their errors.

mod support;

use nf_app::command::{Command, Setting};
use nf_app::{BatchError, Origin};
use nf_core::catalog::Export;
use nf_core::model::{BlockKind, Graph, Name, Orientation, Point, Side, Size, Source};
use support::{
    Files, Memory, apply, assert_error, assert_lines, commands, flat, levels, lines, nested, open,
    projects, text, texts,
};

fn bench() -> Memory {
    open(&projects::project("bench"), "bench.nfproj")
}

fn three() -> Memory {
    open(&levels(), flat::NAME)
}

#[test]
fn blocks_change_at_their_place() {
    let mut w = bench();
    let system = "system.nfgraph";
    let g = r#""in": "system.nfgraph""#;
    assert_lines(
        &mut w,
        &format!(r#"{{"op": "move_block", {g}, "name": "lp_err", "at": [1, -2]}}"#),
        &[system, "-    at 720 67", "+    at 1 -2"],
    );
    assert_lines(
        &mut w,
        &format!(r#"{{"op": "orient_block", {g}, "name": "tf", "orient": "up"}}"#),
        &[system, "-    at 40 280", "+    at 40 280 orient=up"],
    );
    assert_lines(
        &mut w,
        &format!(r#"{{"op": "orient_block", {g}, "name": "tf", "orient": "right"}}"#),
        &[system, "-    at 40 280 orient=up", "+    at 40 280"],
    );
    assert_lines(
        &mut w,
        &format!(r#"{{"op": "resize_block", {g}, "name": "tf", "size": [200, 50]}}"#),
        &[system, "+    size 200 50"],
    );
    assert_lines(
        &mut w,
        &format!(r#"{{"op": "resize_block", {g}, "name": "tf", "size": null}}"#),
        &[system, "-    size 200 50"],
    );
    assert_lines(
        &mut w,
        &format!(r#"{{"op": "set_block_doc", {g}, "name": "tf", "doc": "Time"}}"#),
        &[system, "+    doc \"Time\""],
    );
    assert_lines(
        &mut w,
        &format!(
            r#"{{"op": "add_block", {g}, "name": "half", "module": "mul_f", "at": [880, 200], "orient": "left",
                "size": [120, 60], "doc": "Half.", "arg": {{"schedule": "fast"}}, "show": ["b", "a"],
                "input": {{"b": {{"param": "gen_amp"}}, "a": {{"from": "lp.out", "side": "right", "via": [[1100, 90]]}}}},
                "output": {{"out": {{"side": "bottom"}}}}}}"#
        ),
        &[
            system,
            "+block half module=mul_f {",
            "+    at 880 200 orient=left",
            "+    doc \"Half.\"",
            "+    arg schedule=fast",
            "+    show a b",
            "+    input a from=\"lp.out\" side=right {",
            "+        via 1100 90",
            "+    }",
            "+    input b param=gen_amp",
            "+    output out side=bottom",
            "+}",
        ],
    );
    let text = text(&w, system);
    let order: Vec<_> = text.lines().filter(|l| l.starts_with("block ")).collect();
    assert!(order.is_sorted(), "{order:?}");
}

/// The symbol gives the size, so a stored one goes with the next edit of its block.
#[test]
fn a_block_with_a_symbol_loses_its_size() {
    let system = "system.nfgraph";
    let mut files = projects::project("bench");
    let graph = String::from_utf8(files[system].clone()).expect("graph is a text");
    let mut sized = String::new();
    for line in graph.lines() {
        let is_place = sized.ends_with("block lp_err module=sub_f {\n")
            || sized.ends_with("block tf module=time_diff_f {\n");
        sized += line;
        sized += if is_place {
            "\n    size 120 60\n"
        } else {
            "\n"
        };
    }
    assert_eq!(sized.matches("size 120 60").count(), 2);
    files.insert(system.to_owned(), sized.into_bytes());

    let g = r#""in": "system.nfgraph""#;
    for command in [
        r#""op": "move_block", "name": "lp_err", "at": [720, 80]"#,
        r#""op": "orient_block", "name": "lp_err", "orient": "left""#,
        r#""op": "resize_block", "name": "lp_err", "size": null"#,
        r#""op": "set_block_doc", "name": "lp_err", "doc": "Error.""#,
        r#""op": "rename_block", "name": "lp_err", "to": "lp_error""#,
        r#""op": "connect", "block": "lp_err", "input": "pos", "from": "tf.out""#,
        r#""op": "bind_input", "block": "lp_err", "input": "pos", "param": "gen_amp""#,
        r#""op": "disconnect", "block": "lp_err", "input": "pos""#,
        r#""op": "set_via", "block": "lp_err", "input": "neg", "via": []"#,
        r#""op": "set_arg", "block": "lp_err", "arg": "schedule", "value": "slow""#,
    ] {
        let mut w = open(&files, "bench.nfproj");
        apply(&mut w, Origin::User, &format!("{{{command}, {g}}}"))
            .unwrap_or_else(|error| panic!("{command}: {error}"));
        let text = text(&w, system);
        assert_eq!(text.matches("size 120 60").count(), 1, "{command}");
    }

    // A block without a symbol, and one that only feeds the changed one, keep it.
    let mut w = open(&files, "bench.nfproj");
    let command = format!(r#"{{"op": "move_block", {g}, "name": "tf", "at": [0, 0]}}"#);
    let found = lines(&mut w, &command);
    assert_eq!(found, [system, "-    at 40 280", "+    at 0 0"]);

    let command = format!(r#"{{"op": "resize_block", {g}, "name": "lp_err", "size": [80, 80]}}"#);
    let error = apply(&mut w, Origin::User, &command).expect_err("size is fixed");
    let expected = "[edit error]: Cannot resize block lp_err, size fixed by symbol";
    assert!(error.contains(expected), "{error}");
}

/// Only an input that reads a param counts for `when=param`.
#[test]
fn a_block_with_a_symbol_for_one_param_loses_its_size() {
    let (system, modules) = ("system.nfgraph", "catalog/modules/arithmetic.nfmod");
    let mut files = projects::project("bench");
    let edits = [
        // The other case of the module has no symbol.
        (modules, "symbol product", "symbol none"),
        (
            system,
            "block gen_amp_m module=mul_f {\n",
            "block gen_amp_m module=mul_f {\n    size 120 60\n",
        ),
    ];
    for (path, old, new) in edits {
        let text = String::from_utf8(files[path].clone()).expect("file is a text");
        assert_eq!(text.matches(old).count(), 1, "{old}");
        files.insert(path.to_owned(), text.replace(old, new).into_bytes());
    }
    let mut w = open(&files, "bench.nfproj");
    let command =
        r#"{"op": "move_block", "in": "system.nfgraph", "name": "gen_amp_m", "at": [360, 80]}"#;
    let found = lines(&mut w, command);
    assert!(found.contains(&"-    size 120 60".to_owned()), "{found:?}");
}

#[test]
fn wires_and_arguments_change_at_their_place() {
    let mut w = bench();
    let system = "system.nfgraph";
    let g = r#""in": "system.nfgraph""#;
    // The side stays, the bends go.
    assert_lines(
        &mut w,
        &format!(
            r#"{{"op": "set_input_side", {g}, "block": "lp_err", "input": "neg", "side": "bottom"}}"#
        ),
        &[
            system,
            "-    input neg from=\"lp.out\" {",
            "+    input neg from=\"lp.out\" side=bottom {",
        ],
    );
    let found = lines(
        &mut w,
        &format!(
            r#"{{"op": "connect", {g}, "block": "lp_err", "input": "neg", "from": "tf.out"}}"#
        ),
    );
    assert_eq!(
        found.last().map(String::as_str),
        Some("+    input neg from=\"tf.out\" side=bottom")
    );
    assert_lines(
        &mut w,
        &format!(r#"{{"op": "set_via", {g}, "block": "lp_err", "input": "neg", "via": [[1, 2]]}}"#),
        &[
            system,
            "-    input neg from=\"tf.out\" side=bottom",
            "+    input neg from=\"tf.out\" side=bottom {",
            "+        via 1 2",
            "+    }",
        ],
    );
    assert_lines(
        &mut w,
        &format!(
            r#"{{"op": "bind_input", {g}, "block": "lp_err", "input": "neg", "param": "gen_amp"}}"#
        ),
        &[
            system,
            "-    input neg from=\"tf.out\" side=bottom {",
            "-        via 1 2",
            "-    }",
            "+    input neg param=gen_amp",
        ],
    );
    assert_lines(
        &mut w,
        &format!(r#"{{"op": "disconnect", {g}, "block": "lp_err", "input": "pos"}}"#),
        &[system, "-    input pos from=\"gen.out\""],
    );
    // A new input goes to its place in the order of the module.
    assert_lines(
        &mut w,
        &format!(
            r#"{{"op": "connect", {g}, "block": "lp_err", "input": "pos", "from": "gen.out"}}"#
        ),
        &[system, "+    input pos from=\"gen.out\""],
    );
    let new = text(&w, system);
    assert!(
        new.contains("    input pos from=\"gen.out\"\n    input neg param=gen_amp\n"),
        "{new}"
    );
    assert_lines(
        &mut w,
        &format!(r#"{{"op": "clear_arg", {g}, "block": "filt", "arg": "schedule"}}"#),
        &[
            system,
            "-    arg schedule=slow every=10",
            "+    arg every=10",
        ],
    );
    assert_lines(
        &mut w,
        &format!(
            r#"{{"op": "set_arg", {g}, "block": "filt", "arg": "schedule", "value": "fast"}}"#
        ),
        &[
            system,
            "-    arg every=10",
            "+    arg schedule=fast every=10",
        ],
    );
    for arg in ["schedule", "every"] {
        let json = format!(r#"{{"op": "clear_arg", {g}, "block": "filt", "arg": "{arg}"}}"#);
        apply(&mut w, Origin::User, &json).expect("argument is set");
    }
    let new = text(&w, system);
    assert!(
        new.contains("block filt module=print_f {\n    at 1240 67\n    input"),
        "{new}"
    );
}

/// The names have the order of the description, whatever the order of the commands.
#[test]
fn shown_names_change_in_place() {
    let mut w = bench();
    let system = "system.nfgraph";
    let show = |block: &str, name: &str, shown: bool| {
        format!(
            r#"{{"op": "set_shown", "in": "{system}", "block": "{block}", "name": "{name}", "shown": {shown}}}"#
        )
    };
    let steps: &[(String, &[&str])] = &[
        (show("filt", "every", true), &[system, "+    show every"]),
        // A name of the same state changes nothing.
        (show("filt", "every", true), &[]),
        (show("filt", "in", false), &[]),
        (
            show("filt", "in", true),
            &[system, "-    show every", "+    show in every"],
        ),
        (
            show("filt", "every", false),
            &[system, "-    show in every", "+    show in"],
        ),
        (show("filt", "in", false), &[system, "-    show in"]),
        (
            format!("{}, {}", show("gen", "b", true), show("gen", "a", true)),
            &[system, "+    show a b"],
        ),
    ];
    for (json, expected) in steps {
        assert_lines(&mut w, json, expected);
    }
    let undone = text(&w, system).replace("    show a b\n", "");
    w.undo(Origin::User).expect("step can be undone");
    assert_eq!(text(&w, system), undone);
}

#[test]
fn a_block_keeps_its_shown_names_in_a_subsystem() {
    let mut w = bench();
    let show = r#"{"op": "set_shown", "in": "system.nfgraph", "block": "filt", "name": "every", "shown": true}"#;
    apply(&mut w, Origin::User, show).expect("block has the argument");
    let json = r#"{"op": "create_subsystem", "in": "system.nfgraph", "blocks": ["filt"], "name": "sub", "graph": "sub"}"#;
    apply(&mut w, Origin::User, json).expect("block can move");
    assert!(text(&w, "sub.nfgraph").contains("    show every\n"));
    assert!(!text(&w, "system.nfgraph").contains("show"));
}

/// A name without a meaning stays through edits of other items, and comes last.
#[test]
fn an_unknown_shown_name_stays_until_it_is_removed() {
    let shown = "arg run=fast; show gone c lost;";
    let mut w = open(
        &edited(&[("top.nfgraph", "arg run=fast;", shown)]),
        flat::NAME,
    );
    let mut show = |json: &str| {
        apply(&mut w, Origin::User, json).unwrap_or_else(|error| panic!("{json}: {error}"));
        let text = text(&w, "top.nfgraph");
        let (_, rest) = text.split_once("block solo").expect("block exists");
        let (_, rest) = rest.split_once("show ").expect("block has the node");
        rest[..rest.find([';', '\n']).expect("node has an end")].to_owned()
    };
    let set = |name: &str, shown: bool| {
        format!(
            r#"{{"op": "set_shown", "in": "top.nfgraph", "block": "solo", "name": "{name}", "shown": {shown}}}"#
        )
    };
    let place = r#"{"op": "move_block", "in": "top.nfgraph", "name": "solo", "at": [1, 1]}"#;
    assert_eq!(show(place), "gone c lost");
    assert_eq!(show(&set("k", true)), "k c gone lost");
    assert_eq!(show(&set("gone", false)), "k c lost");
}

/// The name follows its param or inport, and never one of the other kind.
#[test]
fn shown_names_follow_a_rename() {
    let with = |names: &str| {
        let shown = format!("arg run=fast; show {names};");
        edited(&[
            ("top.nfgraph", "arg run=fast;", &shown),
            (
                "sub/inner.nfgraph",
                "inport u",
                "inport c { at 9 9; }\ninport u",
            ),
        ])
    };
    let rename = |names: &str, kind: &str, from: &str, to: &str| {
        let mut w = open(&with(names), flat::NAME);
        let json =
            format!(r#"{{"op": "rename_{kind}", "in": "inner", "name": "{from}", "to": "{to}"}}"#);
        apply(&mut w, Origin::User, &json)?;
        let text = text(&w, "top.nfgraph");
        let shown = text.split_once("show ").map_or("", |(_, rest)| rest);
        let shown = shown.split(';').next().unwrap_or_default().to_owned();
        w.undo(Origin::User).expect("rename is one step");
        Ok::<_, String>(shown)
    };
    for (names, kind, from, to, expected) in [
        ("u k", "param", "k", "z", "u z"),
        ("u k", "inport", "u", "z", "z k"),
        // `c` is a param and an inport, and stands for the param.
        ("c", "inport", "c", "z", "c"),
        ("c", "param", "c", "z", "z"),
        // The inport `u` gets the name of a param, which hides it.
        ("u c", "inport", "u", "k", "c"),
        ("u k", "param", "k", "u", "u"),
        // A name without a meaning gets one, and the block has it once.
        ("k lost", "param", "k", "lost", "lost"),
        ("u k lost", "inport", "u", "lost", "lost k"),
        ("c gone k lost", "param", "k", "lost", "lost c gone"),
        ("lost", "param", "k", "lost", "lost"),
    ] {
        let found = rename(names, kind, from, to);
        assert_eq!(found.as_deref(), Ok(expected), "{names} {from} {to}");
    }
}

/// Projects whose block `solo` shows names of `inner`, which has both an inport and a
/// param `c`. Nothing reads the inport, and `is_read` tells whether a block of the graph
/// reads the param.
fn shows(names: &str, is_read: bool) -> Memory {
    let shown = format!("arg run=fast; show {names};");
    let param = if is_read {
        "input c param=c"
    } else {
        "input c param=k"
    };
    let files = edited(&[
        ("top.nfgraph", "arg run=fast;", &shown),
        ("sub/inner.nfgraph", "input c param=c", param),
        (
            "sub/inner.nfgraph",
            "inport u",
            "inport c { at 9 9; }\ninport u",
        ),
    ]);
    open(&files, flat::NAME)
}

/// A shown name goes with its item, in one step, and never keeps the item.
#[test]
fn a_shown_name_goes_with_its_item() {
    let shown = |w: &Memory| {
        let text = text(w, "top.nfgraph");
        let (_, rest) = text.split_once("block solo").expect("block exists");
        let block = rest.split("\nblock ").next().unwrap_or_default();
        let names = block.split_once("show ").map_or("", |(_, rest)| rest);
        names.split(';').next().unwrap_or_default().to_owned()
    };
    let remove = |kind: &str| format!(r#"{{"op": "remove_{kind}", "in": "inner", "name": "c"}}"#);
    let mut w = shows("k c", false);
    let start = support::texts(&w);

    // The name stands for the item of the other kind while there is one.
    apply(&mut w, Origin::User, &remove("inport")).expect("inport has no use");
    assert_eq!(shown(&w), "k c");
    apply(&mut w, Origin::User, &remove("param")).expect("param has no use");
    assert_eq!(shown(&w), "k");
    w.undo(Origin::User).expect("removal is one step");
    w.undo(Origin::User).expect("removal is one step");
    assert_eq!(support::texts(&w), start);
    apply(&mut w, Origin::User, &remove("param")).expect("param has no use");
    assert_eq!(shown(&w), "k c");
    apply(&mut w, Origin::User, &remove("inport")).expect("inport has no use");
    assert_eq!(shown(&w), "k");

    // An empty node goes.
    let mut w = shows("c", false);
    let both = format!("{}, {}", remove("param"), remove("inport"));
    apply(&mut w, Origin::User, &both).expect("items have no use");
    assert_eq!(shown(&w), "");
    assert!(!text(&w, "top.nfgraph").contains("show;"));

    let mut w = shows("c", true);
    let start = support::texts(&w);
    let expected = "[edit error]: Cannot remove param c, used by block s";
    assert_error(&mut w, &remove("param"), expected);
    assert_eq!(support::texts(&w), start);
}

#[test]
fn interface_changes_in_place() {
    let mut w = three();
    assert_lines(
        &mut w,
        r#"{"op": "add_param", "in": "inner", "name": "p", "type": "int", "quantity": "1", "default": 3, "min": 0, "max": 5, "doc": "P.", "index": 1}"#,
        &[
            "sub/inner.nfgraph",
            "+param p type=int quantity=\"1\" default=3 min=0 max=5 {",
            "+    doc \"P.\"",
            "+}",
        ],
    );
    let new = text(&w, "sub/inner.nfgraph");
    let params: Vec<_> = new
        .lines()
        .filter_map(|l| l.strip_prefix("param "))
        .map(|l| &l[..2])
        .collect();
    assert_eq!(params, ["k ", "p ", "c "]);
    assert_lines(
        &mut w,
        r#"{"op": "change_param", "in": "inner", "name": "p", "type": "bool", "quantity": null, "default": true, "min": null, "max": null, "doc": null}"#,
        &[
            "sub/inner.nfgraph",
            "-param p type=int quantity=\"1\" default=3 min=0 max=5 {",
            "-    doc \"P.\"",
            "-}",
            "+param p type=bool default=#true",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "change_inport", "in": "inner", "name": "u", "quantity": null, "at": [5, 6], "doc": "In."}"#,
        &[
            "sub/inner.nfgraph",
            "-inport u quantity=\"1\" { at 0 0; }",
            "+inport u { at 5 6;",
            "+    doc \"In.\"",
            "+ }",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "change_schedule", "in": "top.nfgraph", "name": "slow", "priority": 5, "index": 0}"#,
        &[
            "top.nfgraph",
            "-schedule slow priority=1",
            "+schedule slow priority=5",
        ],
    );
    assert!(
        text(&w, "top.nfgraph").contains("schedule slow priority=5\nschedule fast priority=2\n")
    );
    // The side of an outport on an instance goes with it.
    apply(
        &mut w,
        Origin::User,
        r#"{"op": "add_outport", "in": "inner", "name": "w", "from": "s.out", "at": [0, 0]}"#,
    )
    .expect("outport is new");
    apply(
        &mut w,
        Origin::User,
        r#"{"op": "set_output_side", "in": "outer", "block": "j", "output": "w", "side": "left"}"#,
    )
    .expect("instance has the outport");
    let files = apply(
        &mut w,
        Origin::User,
        r#"{"op": "remove_outport", "in": "inner", "name": "w"}"#,
    );
    assert_eq!(
        files.as_deref(),
        Ok(&["outer.nfgraph".to_owned(), "sub/inner.nfgraph".to_owned()][..])
    );
    assert!(!text(&w, "outer.nfgraph").contains("output w"));
}

/// `expect` is the text at the place of the command in the batch.
#[test]
fn a_note_is_named_by_its_index_and_its_present_text() {
    let mut w = three();
    let before = support::texts(&w);
    let batch = |last: &str| {
        support::commands(&format!(
            r#"[{{"op": "add_note", "in": "inner", "text": "First", "at": [0, 0], "index": 0}},
                {{"op": "change_note", "in": "inner", "note": 0, "expect": "First", "text": "Changed"}},
                {{"op": "remove_note", "in": "inner", {last}}}]"#
        ))
    };
    for (last, expected) in [
        // The text and the index from before the batch.
        (
            r#""note": 0, "expect": "Inner""#,
            "Unexpected text of note 0",
        ),
        (
            r#""note": 0, "expect": "First""#,
            "Unexpected text of note 0",
        ),
        (r#""note": 2, "expect": "Inner""#, "Unknown note 2"),
    ] {
        let error = w.apply(Origin::User, "Test", &batch(last));
        let error = error.expect_err(last).to_string();
        assert_eq!(error, format!("[edit error]: {expected}, command 2"));
        assert_eq!(support::texts(&w), before);
    }
    let last = r#""note": 1, "expect": "Inner""#;
    w.apply(Origin::User, "Test", &batch(last))
        .expect("note is the one expected");
    let text = support::text(&w, "sub/inner.nfgraph");
    assert!(
        text.contains("note \"Changed\"") && !text.contains("\"Inner\""),
        "{text}"
    );
}

#[test]
fn notes_and_values_change_in_place() {
    let mut w = three();
    assert_lines(
        &mut w,
        r#"{"op": "add_note", "in": "inner", "text": "New \"one\"", "at": [1, 2], "index": 0}"#,
        &[
            "sub/inner.nfgraph",
            "+note \"New \\\"one\\\"\" {",
            "+    at 1 2",
            "+}",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "change_note", "in": "inner", "note": 1, "expect": "Inner", "text": "Old"}"#,
        &[
            "sub/inner.nfgraph",
            "-note \"Inner\" { at 0 100; }",
            "+note \"Old\" { at 0 100; }",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "remove_note", "in": "inner", "note": 0, "expect": "New \"one\""}"#,
        &[
            "sub/inner.nfgraph",
            "-note \"New \\\"one\\\"\" {",
            "-    at 1 2",
            "-}",
        ],
    );
    // The file that has the value, then the last one.
    assert_lines(
        &mut w,
        r#"{"op": "set_value", "name": "one/gain", "value": 2.5}"#,
        &[
            "a.nfvars",
            "-value \"one/gain\" 4",
            "+value \"one/gain\" 2.5",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "set_value", "name": "solo/c", "value": 1}"#,
        &["b.nfvars", "+value \"solo/c\" 1"],
    );
    assert_lines(
        &mut w,
        r#"{"op": "remove_value", "name": "one/gain"}"#,
        &["a.nfvars", "-value \"one/gain\" 2.5"],
    );
    let mut w = open(&flat::files(), flat::NAME);
    assert_lines(
        &mut w,
        r#"{"op": "change_peripheral", "name": "ser", "instance": "uart3", "slot": {"pin_tx": null, "pin_rx": "pin_a03"}}"#,
        &[
            "flat.nfhw",
            "-peripheral ser instance=uart2 pin_tx=pin_a02",
            "+peripheral ser instance=uart3 pin_rx=pin_a03",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "add_peripheral", "name": "aux", "instance": "uart2", "slot": {"pin_tx": "pin_a02"}}"#,
        &["flat.nfhw", "+peripheral aux instance=uart2 pin_tx=pin_a02"],
    );
    assert_lines(
        &mut w,
        r#"{"op": "rename_peripheral", "name": "ser", "to": "serial"}"#,
        &[
            "flat.nfhw",
            "-peripheral ser instance=uart3 pin_rx=pin_a03",
            "+peripheral serial instance=uart3 pin_rx=pin_a03",
            "top.nfgraph",
            "-block port module=send { at 0 0; arg port=ser; }",
            "+block port module=send { at 0 0; arg port=serial; }",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "remove_peripheral", "name": "aux"}"#,
        &["flat.nfhw", "-peripheral aux instance=uart2 pin_tx=pin_a02"],
    );
}

/// Applies commands in turn, and checks each with its undo and redo.
#[track_caller]
fn assert_steps(workspace: &mut Memory, steps: &[(&str, &[&str])]) {
    for (json, expected) in steps {
        let before = texts(workspace);
        assert_lines(workspace, json, expected);
        let after = texts(workspace);
        workspace.undo(Origin::User).expect("step can be undone");
        assert_eq!(texts(workspace), before, "{json}");
        workspace.redo(Origin::User).expect("step can be redone");
        assert_eq!(texts(workspace), after, "{json}");
    }
}

#[test]
fn schedules_inports_and_notes_have_exact_steps() {
    assert_steps(
        &mut three(),
        &[
            (
                r#"{"op": "add_schedule", "in": "top.nfgraph", "name": "idle", "priority": 0, "doc": "Rest."}"#,
                &[
                    "top.nfgraph",
                    "+schedule idle priority=0 {",
                    "+    doc \"Rest.\"",
                    "+}",
                ],
            ),
            (
                r#"{"op": "add_schedule", "in": "outer", "name": "c", "index": 1}"#,
                &["outer.nfgraph", "+schedule c"],
            ),
            (
                r#"{"op": "change_schedule", "in": "top.nfgraph", "name": "idle", "priority": 7, "doc": null}"#,
                &[
                    "top.nfgraph",
                    "-schedule idle priority=0 {",
                    "-    doc \"Rest.\"",
                    "-}",
                    "+schedule idle priority=7",
                ],
            ),
            (
                r#"{"op": "change_schedule", "in": "outer", "name": "c", "doc": "Third.", "index": 2}"#,
                &[
                    "outer.nfgraph",
                    "-schedule c",
                    "+schedule c {",
                    "+    doc \"Third.\"",
                    "+}",
                ],
            ),
            (
                r#"{"op": "remove_schedule", "in": "top.nfgraph", "name": "idle"}"#,
                &["top.nfgraph", "-schedule idle priority=7"],
            ),
            (
                r#"{"op": "remove_schedule", "in": "outer", "name": "c"}"#,
                &[
                    "outer.nfgraph",
                    "-schedule c {",
                    "-    doc \"Third.\"",
                    "-}",
                ],
            ),
            (
                r#"{"op": "change_inport", "in": "outer", "name": "x", "quantity": "1", "at": [7, -8]}"#,
                &[
                    "outer.nfgraph",
                    "-inport x { at 0 0; }",
                    "+inport x quantity=\"1\" { at 7 -8; }",
                ],
            ),
            (
                r#"{"op": "change_inport", "in": "outer", "name": "x", "quantity": null}"#,
                &[
                    "outer.nfgraph",
                    "-inport x quantity=\"1\" { at 7 -8; }",
                    "+inport x { at 7 -8; }",
                ],
            ),
            (
                r#"{"op": "change_note", "in": "inner", "note": 0, "expect": "Inner", "text": "Two\nlines", "at": [3, 4]}"#,
                &[
                    "sub/inner.nfgraph",
                    "-note \"Inner\" { at 0 100; }",
                    "+note \"Two\\nlines\" { at 3 4; }",
                ],
            ),
        ],
    );
}

#[test]
fn peripherals_have_exact_steps() {
    assert_steps(
        &mut open(&flat::files(), flat::NAME),
        &[
            (
                r#"{"op": "add_peripheral", "name": "aux", "instance": "uart3", "slot": {"pin_tx": "pin_d08", "pin_rx": "pin_d09"}}"#,
                &[
                    "flat.nfhw",
                    "+peripheral aux instance=uart3 pin_rx=pin_d09 pin_tx=pin_d08",
                ],
            ),
            (
                r#"{"op": "change_peripheral", "name": "aux", "instance": "uart1", "slot": {"pin_rx": null, "pin_tx": "pin_a09"}}"#,
                &[
                    "flat.nfhw",
                    "-peripheral aux instance=uart3 pin_rx=pin_d09 pin_tx=pin_d08",
                    "+peripheral aux instance=uart1 pin_tx=pin_a09",
                ],
            ),
            (
                r#"{"op": "remove_peripheral", "name": "aux"}"#,
                &["flat.nfhw", "-peripheral aux instance=uart1 pin_tx=pin_a09"],
            ),
        ],
    );
}

/// Every use changes, in every file, and nothing else.
#[test]
fn renames_change_every_use() {
    for (json, expected) in [
        (
            r#"{"op": "rename_param", "in": "inner", "name": "k", "to": "factor"}"#,
            &[
                "a.nfvars",
                "-value \"solo/k\" 1",
                "+value \"solo/factor\" 1",
                "b.nfvars",
                "-value \"two/j/k\" 7 // tuned",
                "+value \"two/j/factor\" 7 // tuned",
                "outer.nfgraph",
                "-    param k from=gain",
                "+    param factor from=gain",
                "sub/inner.nfgraph",
                "-param k type=float quantity=\"1\" default=2 min=0 max=10 {",
                "-block g module=gain { at 250 0; arg s=run; input in from=\"s.out\"; input k param=k; }",
                "+param factor type=float quantity=\"1\" default=2 min=0 max=10 {",
                "+block g module=gain { at 250 0; arg s=run; input in from=\"s.out\"; input k param=factor; }",
            ][..],
        ),
        (
            r#"{"op": "rename_schedule", "in": "inner", "name": "run", "to": "tick"}"#,
            &[
                "outer.nfgraph",
                "-    arg run=a",
                "-block j graph=\"inner\" { at 400 0; arg run=b; input u from=\"i.y\"; }",
                "+    arg tick=a",
                "+block j graph=\"inner\" { at 400 0; arg tick=b; input u from=\"i.y\"; }",
                "sub/inner.nfgraph",
                "-schedule run",
                "-    arg s=run",
                "-block g module=gain { at 250 0; arg s=run; input in from=\"s.out\"; input k param=k; }",
                "+schedule tick",
                "+    arg s=tick",
                "+block g module=gain { at 250 0; arg s=tick; input in from=\"s.out\"; input k param=k; }",
                "top.nfgraph",
                "-block solo graph=\"inner\" { at 0 300; arg run=fast; input u from=\"sum.out\"; }",
                "+block solo graph=\"inner\" { at 0 300; arg tick=fast; input u from=\"sum.out\"; }",
            ],
        ),
        (
            // `label=run` is a text, not the schedule.
            r#"{"op": "rename_schedule", "in": "outer", "name": "b", "to": "run"}"#,
            &[
                "outer.nfgraph",
                "-schedule b",
                "-block j graph=\"inner\" { at 400 0; arg run=b; input u from=\"i.y\"; }",
                "-block end module=show { at 600 0; arg s=b label=run; input in from=\"j.y\"; }",
                "+schedule run",
                "+block j graph=\"inner\" { at 400 0; arg run=run; input u from=\"i.y\"; }",
                "+block end module=show { at 600 0; arg s=run label=run; input in from=\"j.y\"; }",
                "top.nfgraph",
                "-block one graph=\"outer\" { at 100 0; arg a=fast b=slow; input x from=\"two.one\"; }",
                "-block two graph=\"outer\" { at 300 0; arg a=slow b=fast; input x param=level; param gain from=level; }",
                "+block one graph=\"outer\" { at 100 0; arg a=fast run=slow; input x from=\"two.one\"; }",
                "+block two graph=\"outer\" { at 300 0; arg a=slow run=fast; input x param=level; param gain from=level; }",
            ],
        ),
        (
            r#"{"op": "rename_outport", "in": "inner", "name": "y", "to": "out"}"#,
            &[
                "outer.nfgraph",
                "-outport one from=\"i.y\" { at 900 0; }",
                "-    output y side=top",
                "-block j graph=\"inner\" { at 400 0; arg run=b; input u from=\"i.y\"; }",
                "-block end module=show { at 600 0; arg s=b label=run; input in from=\"j.y\"; }",
                "+outport one from=\"i.out\" { at 900 0; }",
                "+    output out side=top",
                "+block j graph=\"inner\" { at 400 0; arg run=b; input u from=\"i.out\"; }",
                "+block end module=show { at 600 0; arg s=b label=run; input in from=\"j.out\"; }",
                "sub/inner.nfgraph",
                "-outport y from=\"g.out\" { at 500 0; }",
                "+outport out from=\"g.out\" { at 500 0; }",
                "top.nfgraph",
                "-block sum module=sum { at 500 0; arg s=fast; input a from=\"one.one\"; input b from=\"solo.y\"; input c from=\"two.two\"; }",
                "+block sum module=sum { at 500 0; arg s=fast; input a from=\"one.one\"; input b from=\"solo.out\"; input c from=\"two.two\"; }",
            ],
        ),
        (
            r#"{"op": "rename_inport", "in": "inner", "name": "u", "to": "x"}"#,
            &[
                "outer.nfgraph",
                "-    input u from=\"x\"",
                "-block j graph=\"inner\" { at 400 0; arg run=b; input u from=\"i.y\"; }",
                "+    input x from=\"x\"",
                "+block j graph=\"inner\" { at 400 0; arg run=b; input x from=\"i.y\"; }",
                "sub/inner.nfgraph",
                "-inport u quantity=\"1\" { at 0 0; }",
                "-    input a from=\"u\"",
                "+inport x quantity=\"1\" { at 0 0; }",
                "+    input a from=\"x\"",
                "top.nfgraph",
                "-block solo graph=\"inner\" { at 0 300; arg run=fast; input u from=\"sum.out\"; }",
                "+block solo graph=\"inner\" { at 0 300; arg run=fast; input x from=\"sum.out\"; }",
            ],
        ),
        (
            r#"{"op": "rename_block", "in": "outer", "name": "i", "to": "first"}"#,
            &[
                "a.nfvars",
                "-value \"one/i/c\" 1.50",
                "+value \"one/first/c\" 1.50",
                "outer.nfgraph",
                "-outport one from=\"i.y\" { at 900 0; }",
                "-block i graph=\"inner\" {",
                "-block j graph=\"inner\" { at 400 0; arg run=b; input u from=\"i.y\"; }",
                "+outport one from=\"first.y\" { at 900 0; }",
                "+block first graph=\"inner\" {",
                "+block j graph=\"inner\" { at 400 0; arg run=b; input u from=\"first.y\"; }",
            ],
        ),
        (
            r#"{"op": "rename_block", "in": "top.nfgraph", "name": "view", "to": "eye"}"#,
            &[
                "flat.nfproj",
                "-stage first; stage second { include view; }",
                "+stage first; stage second { include eye; }",
                "top.nfgraph",
                "-block view module=show { at 700 0; arg s=slow; input in from=\"sum.out\"; }",
                "+block eye module=show { at 700 0; arg s=slow; input in from=\"sum.out\"; }",
            ],
        ),
    ] {
        assert_lines(&mut three(), json, expected);
    }
}

#[test]
fn removals_take_what_belongs_to_the_item() {
    let mut w = three();
    // `view` is the only block of its stage.
    assert_lines(
        &mut w,
        r#"{"op": "remove_block", "in": "top.nfgraph", "name": "view"}"#,
        &[
            "flat.nfproj",
            "-stage first; stage second { include view; }",
            "-}",
            "+stage first;}",
            "top.nfgraph",
            "-block view module=show { at 700 0; arg s=slow; input in from=\"sum.out\"; }",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "remove_block", "in": "top.nfgraph", "name": "solo"}"#,
        &[
            "a.nfvars",
            "-value \"solo/k\" 1",
            "top.nfgraph",
            "-block solo graph=\"inner\" { at 0 300; arg run=fast; input u from=\"sum.out\"; }",
            "-block sum module=sum { at 500 0; arg s=fast; input a from=\"one.one\"; input b from=\"solo.y\"; input c from=\"two.two\"; }",
            "+block sum module=sum { at 500 0; arg s=fast; input a from=\"one.one\"; input b; input c from=\"two.two\"; }",
        ],
    );
}

/// Top graph with a label at an output, with bends, and one at an outport.
const LABELS: &str = "label sum_label from=\"sum.out\" { at 0 0; via 1 2; tag t { at 0 0; }; }
label y_label from=\"part.y\" { at 0 0; tag t { at 0 0; }; }
block part graph=part { at 0 0; arg run=fast; input u from=\"sum_label.t\"; }
block sum module=sum { at 0 0; arg s=fast; input a from=\"y_label.t\"; }
block view module=show { at 0 0; arg s=fast; input in from=\"sum_label.t\"; }
";
const LABEL_PART: &str = "schedule run
inport u { at 0 0; }
outport y from=\"s.out\" { at 0 0; }
label u_label from=\"u\" { at 0 0; tag t { at 0 0; }; }
block s module=sum { at 0 0; arg s=run; input a from=\"u_label.t\"; }
";

fn with_labels() -> Memory {
    let files = nested::project(LABELS, &[("part", LABEL_PART)]);
    open(&files, flat::NAME)
}

#[test]
fn a_label_follows_the_name_of_its_source() {
    let mut w = with_labels();
    let part = "part.nfgraph";
    assert_lines(
        &mut w,
        r#"{"op": "rename_block", "in": "top.nfgraph", "name": "sum", "to": "total"}"#,
        &[
            "top.nfgraph",
            "-label sum_label from=\"sum.out\" { at 0 0; via 1 2; tag t { at 0 0; }; }",
            "-block sum module=sum { at 0 0; arg s=fast; input a from=\"y_label.t\"; }",
            "+label sum_label from=\"total.out\" { at 0 0; via 1 2; tag t { at 0 0; }; }",
            "+block total module=sum { at 0 0; arg s=fast; input a from=\"y_label.t\"; }",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "rename_outport", "in": "part.nfgraph", "name": "y", "to": "z"}"#,
        &[
            part,
            "-outport y from=\"s.out\" { at 0 0; }",
            "+outport z from=\"s.out\" { at 0 0; }",
            "top.nfgraph",
            "-label y_label from=\"part.y\" { at 0 0; tag t { at 0 0; }; }",
            "+label y_label from=\"part.z\" { at 0 0; tag t { at 0 0; }; }",
        ],
    );
    assert_lines(
        &mut w,
        r#"{"op": "rename_inport", "in": "part.nfgraph", "name": "u", "to": "v"}"#,
        &[
            part,
            "-inport u { at 0 0; }",
            "-label u_label from=\"u\" { at 0 0; tag t { at 0 0; }; }",
            "+inport v { at 0 0; }",
            "+label u_label from=\"v\" { at 0 0; tag t { at 0 0; }; }",
            "top.nfgraph",
            "-block part graph=part { at 0 0; arg run=fast; input u from=\"sum_label.t\"; }",
            "+block part graph=part { at 0 0; arg run=fast; input v from=\"sum_label.t\"; }",
        ],
    );
}

#[test]
fn a_label_loses_its_source_with_the_block() {
    let mut w = with_labels();
    assert_lines(
        &mut w,
        r#"{"op": "remove_block", "in": "top.nfgraph", "name": "sum"}"#,
        &[
            "top.nfgraph",
            "-label sum_label from=\"sum.out\" { at 0 0; via 1 2; tag t { at 0 0; }; }",
            "-block sum module=sum { at 0 0; arg s=fast; input a from=\"y_label.t\"; }",
            "+label sum_label { at 0 0; tag t { at 0 0; }; }",
        ],
    );
    let errors = w.compile().expect_err("the label has no source");
    let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(
        errors,
        [
            "top.nfgraph:6:7: error: [graph error]: Missing source of label sum_label",
            "top.nfgraph:7:7: info: [label info]: Unused label y_label",
        ]
    );
    w.undo(Origin::User).expect("step exists");
    assert!(w.compile().is_ok());
}

#[test]
fn labels_and_blocks_share_their_names() {
    let mut w = with_labels();
    for json in [
        r#"{"op": "rename_block", "in": "top.nfgraph", "name": "sum", "to": "y_label"}"#,
        r#"{"op": "add_block", "in": "top.nfgraph", "name": "y_label", "module": "sum", "at": [0, 0]}"#,
        r#"{"op": "create_subsystem", "in": "top.nfgraph", "blocks": ["view"], "name": "y_label", "graph": "new"}"#,
    ] {
        assert_error(
            &mut w,
            json,
            "[edit error]: Duplicate block y_label, used by label y_label",
        );
    }
    assert_error(
        &mut w,
        r#"{"op": "remove_inport", "in": "part.nfgraph", "name": "u"}"#,
        "[edit error]: Cannot remove inport u, used by block part in top.nfgraph",
    );
    assert_error(
        &mut w,
        r#"{"op": "remove_outport", "in": "part.nfgraph", "name": "y"}"#,
        "[edit error]: Cannot remove outport y, used by label y_label in top.nfgraph",
    );
}

#[test]
fn a_label_crosses_the_border_of_a_subsystem() {
    let mut w = with_labels();
    let json = r#"{"op": "create_subsystem", "in": "top.nfgraph", "blocks": ["sum", "view"], "name": "total", "graph": "inner"}"#;
    apply(&mut w, Origin::User, json).expect("blocks can move");
    assert!(w.compile().is_ok());
    // The bends led to the old source.
    let top = text(&w, "top.nfgraph");
    for part in [
        "\nlabel sum_label from=\"total.sum_label\" { at 0 0; tag t { at 0 0; }; }\n",
        "\n    input y_label from=\"y_label.t\"\n}\n",
    ] {
        assert!(top.contains(part), "{top}");
    }
}

const SUBSYSTEM: &str = r#"nodeflight-graph version=1

schedule fast
param lp_gain type=float quantity="1/time" default=10.0 min=0.0 max=500.0 {
    doc "Gain of the low-pass in 1/s; cut-off lp_gain / (2 pi) Hz, stable below 2000."
}
inport gen {
    at 600 67
}
outport lp from="lp.out" {
    at 1280 67
}

block lp module=int_f {
    at 1040 67
    arg schedule=fast
    input in from="lp_rate.out"
}
// The feedback of the low-pass, routed by hand below the forward path
block lp_err module=sub_f {
    at 720 67
    arg schedule=fast
    input pos from="gen"
    input neg from="lp.out" {
        via 1200 87
        via 1200 150
        via 680 150
        via 680 93
    }
}
block lp_rate module=mul_f {
    at 880 67
    arg schedule=fast
    input a from="lp_err.out"
    input b param=lp_gain
}
"#;

#[test]
fn a_subsystem_has_the_interface_of_its_blocks() {
    let mut w = bench();
    let json = r#"{"op": "create_subsystem", "in": "system.nfgraph", "blocks": ["lp", "lp_err", "lp_rate"], "name": "lowpass", "graph": "pass", "path": "graphs/lowpass.nfgraph"}"#;
    let files = apply(&mut w, Origin::User, json).expect("blocks can move");
    assert_eq!(
        files,
        ["bench.nfproj", "graphs/lowpass.nfgraph", "system.nfgraph"]
    );
    assert_eq!(text(&w, "graphs/lowpass.nfgraph"), SUBSYSTEM);
    let project = text(&w, "bench.nfproj");
    assert!(
        project.contains("\ngraph pass \"graphs/lowpass.nfgraph\"\n"),
        "{project}"
    );
    let top = text(&w, "system.nfgraph");
    let instance = "block lowpass graph=\"pass\" {
    at 720 67
    arg fast=fast
    param lp_gain from=lp_gain
    input gen from=\"gen.out\"
}
";
    assert!(top.contains(instance), "{top}");
    assert!(top.contains("    input in from=\"lowpass.lp\"\n"), "{top}");
    let unsaved: Vec<_> = w.unsaved().map(ToString::to_string).collect();
    assert_eq!(unsaved, files);
}

/// The file has nothing but its header, and the batch can go on with the graph.
#[test]
fn a_new_graph_is_empty() {
    let mut w = bench();
    let before = text(&w, "bench.nfproj");
    let json = r#"{"op": "add_graph", "name": "pi"}"#;
    let files = apply(&mut w, Origin::User, json).expect("name is free");
    assert_eq!(files, ["bench.nfproj", "pi.nfgraph"]);
    assert_eq!(text(&w, "pi.nfgraph"), "nodeflight-graph version=1\n");
    let project = text(&w, "bench.nfproj");
    let (start, end) = before
        .split_once("\noutput")
        .expect("project has an output");
    let expected = format!("{start}\ngraph pi \"pi.nfgraph\"\n\noutput{end}");
    assert_eq!(project, expected);
    assert!(w.compile().is_ok(), "{:?}", w.diagnostics());

    w.undo(Origin::User).expect("step can be undone");
    assert_eq!(text(&w, "bench.nfproj"), before);
    assert!(
        w.view(Origin::User)
            .expect("access is on")
            .read("pi.nfgraph")
            .is_err()
    );
    assert_eq!(w.unsaved().count(), 0);
    w.redo(Origin::User).expect("step can be redone");
    assert_eq!(text(&w, "bench.nfproj"), project);
    assert_eq!(text(&w, "pi.nfgraph"), "nodeflight-graph version=1\n");

    let batch = commands(
        r#"[{"op": "add_graph", "name": "deep", "path": "graphs/deep.nfgraph"},
            {"op": "add_schedule", "in": "deep", "name": "loop"},
            {"op": "add_block", "in": "system.nfgraph", "name": "d", "graph": "deep", "at": [0, 900], "arg": {"loop": "fast"}}]"#,
    );
    w.apply(Origin::User, "Test", &batch)
        .expect("graph is there for the next command");
    let expected = "nodeflight-graph version=1\nschedule loop\n";
    assert_eq!(
        text(&w, "graphs/deep.nfgraph").replace("\n\n", "\n"),
        expected
    );
}

#[test]
fn a_subsystem_takes_its_stage_and_values_along() {
    let mut w = three();
    let json = r#"{"op": "create_subsystem", "in": "top.nfgraph", "blocks": ["view"], "name": "view", "graph": "shown", "at": [9, 9]}"#;
    apply(&mut w, Origin::User, json).expect("block can move");
    assert!(text(&w, flat::NAME).contains("include view"));
    let json = r#"{"op": "create_subsystem", "in": "outer", "blocks": ["i", "j"], "name": "pair", "graph": "pair"}"#;
    apply(&mut w, Origin::User, json).expect("blocks can move");
    assert!(text(&w, "a.nfvars").contains("value \"one/pair/i/c\" 1.50\n"));
    assert!(text(&w, "b.nfvars").contains("value \"two/pair/j/k\" 7 // tuned\n"));
    let outer = text(&w, "outer.nfgraph");
    // Two outputs of `j` and one of `i` cross the border.
    for wire in ["from=\"pair.i\"", "from=\"pair.j_z\"", "from=\"pair.j_y\""] {
        assert!(outer.contains(wire), "{wire}\n{outer}");
    }
    assert!(w.compile().is_ok(), "{:?}", w.diagnostics());
}

#[test]
fn wires_can_come_before_their_source() {
    let mut w = open(&flat::files(), flat::NAME);
    let batch = commands(
        r#"[{"op": "connect", "in": "top.nfgraph", "block": "view", "input": "in", "from": "late.out"},
            {"op": "add_block", "in": "top.nfgraph", "name": "late", "module": "sum", "at": [0, 0], "arg": {"s": "fast"}}]"#,
    );
    w.apply(Origin::User, "Test", &batch)
        .expect("batch is complete");
    // The error is at the command of the wire, not at the last one.
    let batch = commands(
        r#"[{"op": "move_block", "in": "top.nfgraph", "name": "view", "at": [5, 5]},
            {"op": "connect", "in": "top.nfgraph", "block": "view", "input": "in", "from": "never.out"},
            {"op": "move_block", "in": "top.nfgraph", "name": "view", "at": [6, 6]}]"#,
    );
    let before = texts(&w);
    let error = w
        .apply(Origin::User, "Test", &batch)
        .expect_err("source is missing");
    assert_eq!(
        error.to_string(),
        "[edit error]: Unknown source never.out, command 1"
    );
    assert!(matches!(error, BatchError::Command { index: 1, .. }));
    assert_eq!(texts(&w), before);
    // A later rename in the batch keeps the wire.
    let batch = commands(
        r#"[{"op": "connect", "in": "top.nfgraph", "block": "view", "input": "in", "from": "late.out"},
            {"op": "rename_block", "in": "top.nfgraph", "name": "late", "to": "early"}]"#,
    );
    w.apply(Origin::User, "Test", &batch)
        .expect("wire follows the name");
    assert!(text(&w, "top.nfgraph").contains("from=\"early.out\""));
}

#[test]
fn errors_name_the_cause() {
    for (json, expected) in [
        (
            r#""op": "remove_block", "in": "none", "name": "a""#,
            "Unknown graph none",
        ),
        (
            r#""op": "remove_block", "in": "../top.nfgraph", "name": "a""#,
            "Unknown graph ../top.nfgraph",
        ),
        (
            r#""op": "remove_block", "in": "a.nfvars", "name": "a""#,
            "Unknown graph a.nfvars",
        ),
        (
            r#""op": "remove_block", "in": "outer", "name": "a""#,
            "Unknown block a",
        ),
        (
            r#""op": "rename_param", "in": "outer", "name": "z", "to": "y""#,
            "Unknown param z",
        ),
        (
            r#""op": "rename_block", "in": "outer", "name": "i", "to": "j""#,
            "Duplicate block j, used by block j",
        ),
        (
            r#""op": "add_block", "in": "outer", "name": "i", "module": "sum", "at": [0, 0]"#,
            "Duplicate block i, used by block i",
        ),
        (
            r#""op": "add_block", "in": "outer", "name": "x", "module": "none", "at": [0, 0]"#,
            "Unknown module none",
        ),
        (
            r#""op": "add_block", "in": "outer", "name": "x", "graph": "lib/none", "at": [0, 0]"#,
            "Unknown graph lib/none",
        ),
        (
            r#""op": "add_block", "in": "outer", "name": "x", "module": "sum", "at": [0, 0], "arg": {"a": 1}"#,
            "Unknown argument a of sum",
        ),
        (
            r#""op": "add_block", "in": "outer", "name": "x", "module": "sum", "at": [0, 0], "input": {"s": {"from": "x"}}"#,
            "Unknown input s of sum",
        ),
        (
            r#""op": "add_block", "in": "outer", "name": "x", "module": "sum", "at": [0, 0], "output": {"s": {"side": "top"}}"#,
            "Unknown output s of sum",
        ),
        (
            r#""op": "add_block", "in": "outer", "name": "x", "graph": "inner", "at": [0, 0], "param": {"s": {"from": "gain"}}"#,
            "Unknown param s of inner",
        ),
        (
            r#""op": "connect", "in": "outer", "block": "i", "input": "v", "from": "x""#,
            "Unknown input v of inner",
        ),
        (
            r#""op": "connect", "in": "outer", "block": "i", "input": "u", "from": "j.x""#,
            "Unknown source j.x",
        ),
        (
            r#""op": "bind_input", "in": "outer", "block": "i", "input": "u", "param": "x""#,
            "Unknown param x",
        ),
        (
            r#""op": "disconnect", "in": "inner", "block": "s", "input": "d""#,
            "Unconnected input d of block s",
        ),
        (
            r#""op": "set_via", "in": "inner", "block": "s", "input": "c", "via": [[1, 1]]"#,
            "Unexpected via on input c, reads param",
        ),
        (
            r#""op": "set_input_side", "in": "inner", "block": "s", "input": "c", "side": "top""#,
            "Unexpected side on input c, reads param",
        ),
        (
            r#""op": "set_shown", "in": "inner", "block": "s", "name": "x", "shown": true"#,
            "Unknown argument x of sum",
        ),
        (
            r#""op": "set_shown", "in": "inner", "block": "s", "name": "x", "shown": false"#,
            "Unknown argument x of sum",
        ),
        (
            r#""op": "set_shown", "in": "inner", "block": "s", "name": "s", "shown": true"#,
            "Cannot show schedule s",
        ),
        (
            r#""op": "set_shown", "in": "outer", "block": "i", "name": "y", "shown": true"#,
            "Unknown argument y of inner",
        ),
        (
            r#""op": "add_block", "in": "outer", "name": "x", "module": "sum", "at": [0, 0], "show": ["a", "x"]"#,
            "Unknown argument x of sum",
        ),
        (
            r#""op": "clear_arg", "in": "inner", "block": "s", "arg": "x""#,
            "Unknown argument x in block s",
        ),
        (
            r#""op": "bind_param", "in": "inner", "block": "s", "param": "x", "from": "k""#,
            "Unexpected param on block s",
        ),
        (
            r#""op": "unbind_param", "in": "outer", "block": "j", "param": "k""#,
            "Unbound param k in block j",
        ),
        (
            r#""op": "add_param", "in": "inner", "name": "k", "type": "bool", "default": true"#,
            "Duplicate param k",
        ),
        (
            r#""op": "add_param", "in": "inner", "name": "x", "type": "bool", "default": true, "index": 3"#,
            "Invalid index 3 of param, range 0 to 2",
        ),
        (
            r#""op": "change_param", "in": "inner", "name": "k", "type": "bool""#,
            "Invalid change of sub/inner.nfgraph, Unexpected quantity on bool parameter k",
        ),
        (
            r#""op": "change_param", "in": "inner", "name": "k", "min": null"#,
            "Invalid change of sub/inner.nfgraph, Expected both min and max",
        ),
        (
            r#""op": "remove_block", "in": "outer", "name": "x""#,
            "Unknown block x",
        ),
        (
            r#""op": "remove_param", "in": "inner", "name": "k""#,
            "Cannot remove param k, used by block i in outer.nfgraph",
        ),
        (
            r#""op": "remove_param", "in": "outer", "name": "gain""#,
            "Cannot remove param gain, used by block i",
        ),
        (
            r#""op": "remove_schedule", "in": "outer", "name": "b""#,
            "Cannot remove schedule b, used by block j",
        ),
        (
            r#""op": "remove_inport", "in": "inner", "name": "u""#,
            "Cannot remove inport u, used by block i in outer.nfgraph",
        ),
        (
            r#""op": "remove_outport", "in": "outer", "name": "two""#,
            "Cannot remove outport two, used by block sum in top.nfgraph",
        ),
        (
            r#""op": "remove_note", "in": "inner", "note": 1, "expect": "Inner""#,
            "Unknown note 1",
        ),
        (
            r#""op": "remove_note", "in": "inner", "note": 0, "expect": "inner""#,
            "Unexpected text of note 0",
        ),
        (
            r#""op": "change_note", "in": "inner", "note": 0, "expect": "", "text": "Inner""#,
            "Unexpected text of note 0",
        ),
        (
            r#""op": "set_value", "in": "c.nfvars", "name": "a", "value": 1"#,
            "Unknown variables file c.nfvars",
        ),
        (r#""op": "remove_value", "name": "a""#, "Unknown value a"),
        (
            r#""op": "add_peripheral", "name": "a", "instance": "uart2""#,
            "Missing hardware file",
        ),
        (
            r#""op": "create_subsystem", "in": "outer", "blocks": [], "name": "a", "graph": "a""#,
            "Missing block in blocks",
        ),
        (
            r#""op": "create_subsystem", "in": "outer", "blocks": ["i", "i"], "name": "a", "graph": "a""#,
            "Duplicate block i in blocks",
        ),
        (
            r#""op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "j", "graph": "a""#,
            "Duplicate block j, used by block j",
        ),
        (
            r#""op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "a", "graph": "inner""#,
            "Duplicate graph inner",
        ),
        (
            r#""op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "a", "graph": "a", "path": "SUB/Inner.nfgraph""#,
            "Duplicate file SUB/Inner.nfgraph",
        ),
        (
            r#""op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "a", "graph": "a", "path": "a.nfvars""#,
            "Expected suffix nfgraph, found a.nfvars",
        ),
        (
            r#""op": "create_subsystem", "in": "outer", "blocks": ["i"], "name": "a", "graph": "a", "path": "catalog/a.nfgraph""#,
            "Invalid path catalog/a.nfgraph, in catalog directory",
        ),
        (
            r#""op": "add_graph", "name": "inner""#,
            "Duplicate graph inner",
        ),
        (
            r#""op": "add_graph", "name": "top""#,
            "Duplicate file top.nfgraph",
        ),
        (
            r#""op": "add_graph", "name": "a", "path": "SUB/Inner.nfgraph""#,
            "Duplicate file SUB/Inner.nfgraph",
        ),
        (
            r#""op": "add_graph", "name": "a", "path": "a.kdl""#,
            "Expected suffix nfgraph, found a.kdl",
        ),
        (
            r#""op": "add_graph", "name": "a", "path": "catalog/a.nfgraph""#,
            "Invalid path catalog/a.nfgraph, in catalog directory",
        ),
        (
            r#""op": "create_subsystem", "in": "top.nfgraph", "blocks": ["clock"], "name": "a", "graph": "a""#,
            "Cannot move block clock, source of schedule",
        ),
        (
            r#""op": "create_subsystem", "in": "top.nfgraph", "blocks": ["sum", "view"], "name": "a", "graph": "a""#,
            "Cannot move blocks of several stages",
        ),
    ] {
        let expected = format!("[edit error]: {expected}");
        assert_error(&mut three(), &format!("{{{json}}}"), &expected);
    }
    let mut w = open(&flat::files(), flat::NAME);
    for (json, expected) in [
        (
            r#""op": "remove_peripheral", "name": "ser""#,
            "Cannot remove peripheral ser, used by block port in top.nfgraph",
        ),
        (
            r#""op": "remove_peripheral", "name": "a""#,
            "Unknown peripheral a",
        ),
        (
            r#""op": "add_peripheral", "name": "ser", "instance": "uart2""#,
            "Duplicate peripheral ser",
        ),
        (
            r#""op": "change_peripheral", "name": "ser", "slot": {"pin_rx": null}"#,
            "Unknown slot pin_rx of peripheral ser",
        ),
        (
            r#""op": "change_peripheral", "name": "ser", "slot": {"instance": "a"}"#,
            "Invalid slot instance",
        ),
        (
            r#""op": "create_subsystem", "in": "top.nfgraph", "blocks": ["port"], "name": "a", "graph": "a""#,
            "Cannot move block port, hardware block",
        ),
    ] {
        assert_error(
            &mut w,
            &format!("{{{json}}}"),
            &format!("[edit error]: {expected}"),
        );
    }
}

fn edited(edits: &[flat::Edit<'_>]) -> Files {
    let mut files = levels();
    for (path, from, to) in edits {
        projects::edit(&mut files, path, from, to);
    }
    files
}

#[test]
fn values_of_one_batch_go_to_their_own_files() {
    let mut w = three();
    let batch = r#"[
        {"op": "set_value", "name": "one/gain", "value": 5},
        {"op": "set_value", "name": "two/j/k", "value": 6},
        {"op": "set_value", "name": "two/i/c", "value": 7},
        {"op": "set_value", "in": "a.nfvars", "name": "one/j/c", "value": 8},
        {"op": "set_value", "name": "one/j/c", "value": 9}
    ]"#;
    let applied = w.apply(Origin::User, "Set", &commands(batch));
    applied.expect("params exist");
    let first = text(&w, "a.nfvars");
    let last = text(&w, "b.nfvars");
    for (line, is_first) in [
        ("\"one/gain\" 5", true),
        ("\"one/j/c\" 9", true),
        ("\"two/j/k\" 6", false),
        ("\"two/i/c\" 7", false),
    ] {
        assert_eq!(first.contains(line), is_first, "{line}: {first}");
        assert_eq!(last.contains(line), !is_first, "{line}: {last}");
    }
}

#[test]
fn values_need_a_variables_file() {
    let mut files = levels();
    for name in ["a", "b"] {
        projects::edit(
            &mut files,
            flat::NAME,
            &format!("variables \"{name}.nfvars\"\n"),
            "",
        );
    }
    assert_error(
        &mut open(&files, flat::NAME),
        r#"{"op": "set_value", "name": "level", "value": 1}"#,
        "[edit error]: Missing variables file",
    );
}

#[test]
fn uncertain_renames_are_refused() {
    // A value that no param has yet.
    let files = edited(&[("b.nfvars", "two/j/k", "two/j/new")]);
    assert_error(
        &mut open(&files, flat::NAME),
        r#"{"op": "rename_param", "in": "inner", "name": "k", "to": "new"}"#,
        "[edit error]: Cannot rename param k, new used by value two/j/new",
    );
    let files = edited(&[("outer.nfgraph", "module=show", "module=unknown")]);
    assert_error(
        &mut open(&files, flat::NAME),
        r#"{"op": "rename_schedule", "in": "outer", "name": "b", "to": "new"}"#,
        "[edit error]: Uncertain use of schedule b, unknown module unknown of block end",
    );
    assert_error(
        &mut open(&files, flat::NAME),
        r#"{"op": "create_subsystem", "in": "outer", "blocks": ["end"], "name": "a", "graph": "a"}"#,
        "[edit error]: Cannot move block end, unknown module unknown",
    );
    // The delay of the loop between `g` and `s` depends on their order.
    let reason = "changed delay of feedback loop";
    let mut files = support::nested::project(
        r#"block a module=sum { at 0 0; arg s=fast; input a from="b.out"; }
block b module=sum { at 0 0; arg s=fast; input a from="a.out"; }
block c module=show { at 0 0; arg s=fast; input in from="b.out"; }"#,
        &[],
    );
    assert_error(
        &mut open(&files, flat::NAME),
        r#"{"op": "rename_block", "in": "top.nfgraph", "name": "a", "to": "z"}"#,
        &format!("[edit error]: Cannot rename block a, {reason}"),
    );
    assert_error(
        &mut open(&files, flat::NAME),
        r#"{"op": "create_subsystem", "in": "top.nfgraph", "blocks": ["a"], "name": "z", "graph": "z"}"#,
        &format!("[edit error]: Cannot create graph z, {reason}"),
    );
    // Without a netlist there is nothing to compare.
    projects::edit(&mut files, "top.nfgraph", "f=1000", "f=0");
    let json = r#"{"op": "rename_block", "in": "top.nfgraph", "name": "a", "to": "z"}"#;
    apply(&mut open(&files, flat::NAME), Origin::User, json).expect("project does not compile");
}

#[test]
fn library_files_do_not_change() {
    let mut files = projects::project("bench-lib");
    let mut w = open(&files, "bench-lib.nfproj");
    for target in ["wave/lowpass1", "lib/nf-wave/lowpass1.nfgraph"] {
        assert_error(
            &mut w,
            &format!(r#"{{"op": "set_graph_doc", "in": "{target}", "doc": null}}"#),
            "[edit error]: Cannot change lib/nf-wave/lowpass1.nfgraph, file of library wave",
        );
    }
    assert_error(
        &mut w,
        r#"{"op": "create_subsystem", "in": "system.nfgraph", "blocks": ["lp"], "name": "a", "graph": "a", "path": "lib/nf-wave/a.nfgraph"}"#,
        "[edit error]: Cannot change lib/nf-wave/a.nfgraph, file of library wave",
    );
    assert_error(
        &mut w,
        r#"{"op": "add_graph", "name": "a", "path": "lib/nf-wave/a.nfgraph"}"#,
        "[edit error]: Cannot change lib/nf-wave/a.nfgraph, file of library wave",
    );
    // The same file as a graph of the project.
    projects::edit(
        &mut files,
        "bench-lib.nfproj",
        "\noutput",
        "\ngraph mine \"lib/nf-wave/lowpass1.nfgraph\"\noutput",
    );
    assert_error(
        &mut open(&files, "bench-lib.nfproj"),
        r#"{"op": "set_graph_doc", "in": "mine", "doc": null}"#,
        "[edit error]: Cannot change lib/nf-wave/lowpass1.nfgraph, file of library wave",
    );
}

#[test]
fn a_file_with_two_paths_does_not_change() {
    let mut files = levels();
    let alias = files["sub/inner.nfgraph"].clone();
    files.insert("../project/sub/inner.nfgraph".to_owned(), alias);
    projects::edit(
        &mut files,
        flat::NAME,
        "graph outer",
        "graph twin \"../project/sub/inner.nfgraph\"\ngraph outer",
    );
    let mut w = open(&files, flat::NAME);
    let batch = commands(r#"[{"op": "set_graph_doc", "in": "inner", "doc": "x"}]"#);
    let error = w
        .apply(Origin::User, "Test", &batch)
        .expect_err("file has two paths");
    assert_eq!(
        error.to_string(),
        "[edit error]: Cannot edit project, ../project/sub/inner.nfgraph and sub/inner.nfgraph name one file"
    );
    let error = w
        .apply(Origin::User, "Test", &[])
        .expect_err("batch is empty");
    assert_eq!(error.to_string(), "[edit error]: Missing command in batch");
}

/// Names that are words of KDL, or look like a number.
#[test]
fn names_keep_their_meaning_in_the_text() {
    for name in ["_", "e1", "at", "block"] {
        let mut w = three();
        for json in [
            format!(r#"{{"op": "rename_block", "in": "outer", "name": "i", "to": "{name}"}}"#),
            format!(r#"{{"op": "rename_param", "in": "inner", "name": "k", "to": "{name}"}}"#),
            format!(r#"{{"op": "rename_schedule", "in": "inner", "name": "run", "to": "{name}"}}"#),
        ] {
            match apply(&mut w, Origin::User, &json) {
                Ok(_) => assert!(w.compile().is_ok(), "{json}"),
                Err(error) => assert_eq!(
                    error,
                    format!("[edit error]: Invalid name {name}"),
                    "{json}"
                ),
            }
        }
    }
}

/// Returns commands that set the place of every item of a graph and the bends
/// of every wire, and turn and resize blocks. Some wires lose their bends, and some
/// items move twice.
fn placements(path: &str, graph: &Graph, catalog: &Export) -> Vec<Command> {
    let at = |index: usize| Point {
        x: index as i32 * 37 - 50,
        y: index as i32 * -11,
    };
    let mut commands = Vec::new();
    for (index, block) in graph.blocks.iter().enumerate() {
        let place = |at| Command::MoveBlock {
            graph: path.to_owned(),
            name: block.name.value.clone(),
            at,
        };
        commands.push(place(at(index)));
        let (graph, name) = (path.to_owned(), block.name.value.clone());
        commands.push(match index % 3 {
            0 => Command::OrientBlock {
                graph,
                name,
                orient: [Orientation::Down, Orientation::Left][index % 2],
            },
            1 => Command::ResizeBlock {
                graph,
                name,
                size: match catalog.symbol_of(block) {
                    Some(_) => None,
                    None => Size::new(80, 40 + index as i32),
                },
            },
            _ => Command::ResizeBlock {
                graph,
                name,
                size: None,
            },
        });
        for (turn, input) in block.inputs.iter().enumerate() {
            if let Source::Wire { .. } = &input.source {
                commands.push(Command::SetInputSide {
                    graph: path.to_owned(),
                    block: block.name.value.clone(),
                    input: input.name.value.clone(),
                    side: Side::ALL[(index + turn) % 4],
                });
                commands.push(Command::SetVia {
                    graph: path.to_owned(),
                    block: block.name.value.clone(),
                    input: input.name.value.clone(),
                    via: (0..(index + turn) % 3).map(at).collect(),
                });
            }
        }
        if let BlockKind::Module(module) = &block.kind
            && let Some(module) = catalog.modules.get(&module.value)
        {
            // Against the order of the description.
            let names: Vec<&str> = module
                .showable(block.input_names())
                .map(|a| a.name)
                .collect();
            commands.extend(names.iter().rev().filter_map(|name| {
                Some(Command::SetShown {
                    graph: path.to_owned(),
                    block: block.name.value.clone(),
                    name: Name::new(name)?,
                    shown: true,
                })
            }));
        }
        if index % 4 == 1 {
            commands.push(place(at(index + 100)));
        }
    }
    commands.extend(graph.inports.iter().map(|port| Command::ChangeInport {
        graph: path.to_owned(),
        name: port.name.value.clone(),
        quantity: Setting::Keep,
        at: Some(at(7)),
        doc: Setting::Keep,
        index: None,
    }));
    commands.extend(graph.outports.iter().map(|port| Command::ChangeOutport {
        graph: path.to_owned(),
        name: port.name.value.clone(),
        from: Setting::Keep,
        at: Some(at(8)),
        doc: Setting::Keep,
        index: None,
    }));
    let notes = graph.notes.iter().enumerate();
    commands.extend(notes.map(|(note, content)| Command::ChangeNote {
        graph: path.to_owned(),
        note,
        expect: content.text.clone(),
        text: None,
        at: Some(at(9)),
    }));
    commands
}

/// The commands of a batch that set places share one reading of the text.
#[test]
fn places_set_in_one_batch_equal_places_set_one_by_one() {
    let mut count = 0;
    for (name, files) in support::all() {
        let mut together = open(&files, name);
        let mut single = open(&files, name);
        let project = together.loaded().expect("project loads").clone();
        let graphs = [project.top()].into_iter();
        for graph in graphs.chain(project.graphs().map(|(_, file)| file)) {
            let commands = placements(graph.path(), graph.content(), project.catalog());
            count += commands.len();
            let applied = together.apply(Origin::User, "Move", &commands);
            applied.unwrap_or_else(|error| panic!("{name}: {error}"));
            for command in commands {
                let applied = single.apply(Origin::User, "Move", &[command]);
                applied.unwrap_or_else(|error| panic!("{name}: {error}"));
            }
        }
        assert_eq!(texts(&together), texts(&single), "{name}");
        assert_ne!(texts(&together), texts(&open(&files, name)), "{name}");
    }
    assert!(count > 50, "{count} commands");
}

/// A rename loads the project for its check, before the last command.
#[test]
fn the_project_has_the_changes_after_a_rename() {
    let mut w = open(&support::levels(), flat::NAME);
    let batch = r#"[
        {"op": "rename_block", "in": "outer", "name": "i", "to": "first"},
        {"op": "move_block", "in": "outer", "name": "first", "at": [7, 9]}
    ]"#;
    w.apply(Origin::User, "Edit", &commands(batch))
        .expect("batch applies");
    let project = w.loaded().expect("project loads");
    let mut graphs = project.graphs().map(|(_, graph)| graph.content());
    let block = graphs.find_map(|graph| graph.blocks.get("first"));
    let position = block.expect("block has the new name").position;
    assert_eq!(position, Point { x: 7, y: 9 });
}

#[test]
fn a_refused_place_names_its_command_and_changes_nothing() {
    let mut w = open(&support::levels(), flat::NAME);
    let before = texts(&w);
    let batch = commands(
        r#"[
        {"op": "move_block", "in": "outer", "name": "i", "at": [1, 1]},
        {"op": "move_block", "in": "outer", "name": "j", "at": [2, 2]},
        {"op": "move_block", "in": "outer", "name": "none", "at": [3, 3]},
        {"op": "move_block", "in": "outer", "name": "end", "at": [4, 4]}
    ]"#,
    );
    let error = w.apply(Origin::User, "Move", &batch).expect_err("no block");
    let expected = "[edit error]: Unknown block none, command 2";
    assert_eq!(error.to_string(), expected);
    assert_eq!(texts(&w), before);
}

#[test]
fn the_name_of_a_recorder_follows_a_rename() {
    let files = support::common::recorders::project(support::common::recorders::BLOCKS, "", &[]);
    let mut w = open(&files, flat::NAME);
    let rename = |name: &str, to: &str| {
        format!(r#"{{"op": "rename_block", "in": "top.nfgraph", "name": "{name}", "to": "{to}"}}"#)
    };
    apply(&mut w, Origin::User, &rename("quick", "gyro")).expect("name is free");
    let top = text(&w, "top.nfgraph");
    assert!(
        top.contains("block gyro ") && top.contains("recorder=gyro"),
        "{top}"
    );
    assert!(
        top.contains("recorder=slow_rec") && !top.contains("quick"),
        "{top}"
    );

    // A recorder goes into a subsystem with its values, not alone.
    let subsystem = |blocks: &str| {
        format!(
            r#"{{"op": "create_subsystem", "in": "top.nfgraph", "blocks": [{blocks}], "name": "log", "graph": "log"}}"#
        )
    };
    let alone = apply(&mut w, Origin::User, &subsystem(r#""gyro""#));
    alone.expect_err("its value names it");
    apply(&mut w, Origin::User, &subsystem(r#""gyro", "a_t""#)).expect("names stay in the graph");
    let inner = text(&w, "log.nfgraph");
    assert!(inner.contains("recorder=gyro"), "{inner}");
}
