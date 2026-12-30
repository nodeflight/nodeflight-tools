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

use nf_app::command::from_json;

use super::*;

use crate::support::{self, Memory, PATH, apply, draw, open, open_with_symbols};

const TEXT: &str = r#"schedule s
inport u {
    at 0 0
}
outport y from="b.out" {
    at 500 5
}
block a module=gain {
    at 100 0
    arg s=s
    input in from="u" {
        via 50 20
        via 50 40
    }
}
block b module=gain {
    at 300 -20
    size 100 60
    arg s=s
    input in from="a.out" {
        via 250 7
        via 250 9
    }
    input k from="u" side=bottom
}
note "One" {
    at 0 190
}
note "Two" {
    at 7 295
}
"#;

fn block(name: &str) -> ItemId {
    ItemId::Block(name.into())
}

fn input(block_name: &str, name: &str) -> WireId {
    WireId::new(block(block_name), PortId::Input(name.into()))
}

fn output(block_name: &str, name: &str) -> WireId {
    WireId::new(block(block_name), PortId::Output(name.into()))
}

fn inport() -> WireId {
    WireId::new(ItemId::Inport("u".into()), PortId::Output("u".into()))
}

fn outport() -> WireId {
    WireId::new(ItemId::Outport("y".into()), PortId::Input("y".into()))
}

/// Translates an action, applies it and returns its label and the changed lines.
fn act(action: &Action) -> (String, Vec<String>) {
    edited(|picture| translate(picture, action))
}

fn edited(translate: impl Fn(&Picture) -> Translated) -> (String, Vec<String>) {
    let mut workspace = open(TEXT);
    let edit = translate(&draw(&workspace)).expect("action is possible");
    let edit = edit.expect("action has an effect");
    let lines = apply(&mut workspace, &edit).unwrap_or_else(|error| panic!("{error}"));
    (edit.label, lines)
}

fn refused(action: &Action) -> String {
    let refusal = translate(&draw(&open(TEXT)), action).expect_err("action is refused");
    refusal.to_string()
}

fn check((label, lines): (String, Vec<String>), expected: &str, changes: &[&str]) {
    assert_eq!(label, expected);
    assert_eq!(lines, changes, "{label}");
}

fn moved(items: &[ItemId], x: f32, y: f32, routes: &[RouteChange<WireId>]) -> Option<Edit> {
    Writer(&draw(&open(TEXT))).move_items(items, Vec2::new(x, y), routes)
}

#[test]
fn a_move_places_every_kind_of_item_in_one_batch() {
    let items = [
        ItemId::Note(1),
        ItemId::Inport("u".into()),
        block("b"),
        ItemId::Outport("y".into()),
    ];
    let route = RouteChange {
        wire: input("b", "in"),
        bends: vec![Point::new(160.4, 2.5), Point::new(160.5, -2.5)],
    };
    let edit = moved(&items, 10.0, -5.0, &[route]).expect("items are in the picture");
    assert_eq!(edit.label, "Move 4 items");
    let expected = r#"[
        {"op": "change_note", "in": "g.nfgraph", "note": 1, "expect": "Two", "at": [17, 290]},
        {"op": "change_inport", "in": "g.nfgraph", "name": "u", "at": [10, -5]},
        {"op": "move_block", "in": "g.nfgraph", "name": "b", "at": [310, -25]},
        {"op": "change_outport", "in": "g.nfgraph", "name": "y", "at": [510, 0]},
        {"op": "set_via", "in": "g.nfgraph", "block": "b", "input": "in",
         "via": [[160, 3], [161, -2]]}
    ]"#;
    assert_eq!(edit.commands, from_json(expected).expect("text is valid"));
    assert!(edit.revisions.contains_key(PATH));
}

/// Snapping to the middle of a block gives halves.
#[test]
fn items_keep_their_distances() {
    let edit = moved(&[block("a"), block("b")], 2.5, -2.5, &[]);
    let expected = r#"[
        {"op": "move_block", "in": "g.nfgraph", "name": "a", "at": [103, -2]},
        {"op": "move_block", "in": "g.nfgraph", "name": "b", "at": [303, -22]}
    ]"#;
    let commands = edit.expect("items are in the picture").commands;
    assert_eq!(commands, from_json(expected).expect("text is valid"));
}

#[test]
fn labels_name_a_single_item() {
    let label = |item: ItemId| moved(&[item], 1.0, 0.0, &[]).map(|edit| edit.label);
    assert_eq!(label(block("a")).as_deref(), Some("Move a"));
    assert_eq!(label(ItemId::Note(0)).as_deref(), Some("Move note"));
}

#[test]
fn a_move_without_effect_or_of_an_unknown_item_is_no_edit() {
    assert_eq!(moved(&[block("a")], 0.4, -0.5, &[]), None);
    assert_eq!(moved(&[block("a"), block("none")], 10.0, 0.0, &[]), None);
    assert_eq!(moved(&[ItemId::Note(2)], 10.0, 0.0, &[]), None);
}

#[test]
fn a_resize_writes_place_and_size() {
    let resize = |x, y| Event::Resize {
        block: block("b"),
        rect: Rect::from_min_size(Point::new(x, y), Vec2::new(120.0, 80.0)),
        routes: Vec::new(),
    };
    let size = ["-size 100 60", "+size 120 80"];
    check(act(&resize(300.0, -20.0)), "Resize b", &size);
    let both = ["-at 300 -20", "-size 100 60", "+at 280 -40", "+size 120 80"];
    check(act(&resize(280.0, -40.0)), "Resize b", &both);
}

#[test]
fn a_rotation_turns_about_the_centre_and_swaps_a_stored_size() {
    let rotate = |blocks: Vec<ItemId>| act(&Event::Rotate { blocks });
    check(
        rotate(vec![block("b")]),
        "Rotate b",
        &[
            "-at 300 -20",
            "-size 100 60",
            "+at 320 -40 orient=down",
            "+size 60 100",
        ],
    );
    // Only blocks have an orientation.
    let (label, lines) = rotate(vec![block("b"), ItemId::Note(0), block("a")]);
    assert_eq!(label, "Rotate 2 blocks");
    let turned = lines.iter().filter(|line| line.ends_with("orient=down"));
    assert_eq!(turned.count(), 2, "{lines:?}");
    assert!(!lines.iter().any(|line| line.contains("note")));
    let blocks = vec![ItemId::Note(0), ItemId::Inport("u".into())];
    let text = "[edit error]: Cannot turn selection, expected block or label";
    assert_eq!(refused(&Event::Rotate { blocks }), text);
}

/// The place and the size stay. The bends led to the other side.
#[test]
fn a_flip_changes_the_orientation() {
    let blocks = vec![block("b")];
    let lines = [
        "-at 300 -20",
        "+at 300 -20 orient=left",
        "-input in from=\"a.out\" {",
        "-via 250 7",
        "-via 250 9",
        "-}",
        "+input in from=\"a.out\"",
    ];
    check(act(&Event::Flip { blocks }), "Flip b", &lines);
}

/// A bend that the new place of the port makes superfluous goes in the same step.
#[test]
fn obsolete_bends_go_with_the_edit() {
    let mut workspace = open(
        r#"schedule s
block a module=elapsed { at 0 0; arg s=s; }
block b module=wait {
    at 200 100
    arg s=s
    input t from="a.t" side=top {
        via 230 10
    }
}
"#,
    );
    let picture = draw(&workspace);
    let edit = set_side(&picture, &input("b", "t"), Side::Left).expect("port exists");
    assert_eq!(edit.label, "Move port b.t");
    let lines = apply(&mut workspace, &edit).expect("edit applies");
    assert!(
        lines.contains(&"+input t from=\"a.t\"".to_owned()),
        "{lines:?}"
    );
    let bends = |picture: &Picture| {
        let (_, bends) = picture.wire(&input("b", "t")).expect("wire exists");
        bends.to_vec()
    };
    assert_ne!(bends(&draw(&workspace)), bends(&picture), "{lines:?}");
    // Without the simplification the bend would stay.
    assert_eq!(edit.commands.len(), 2, "{:?}", edit.commands);
}

/// The ports of the other inputs move when a bound input gives its port up, and
/// their obsolete bends go in the same step.
#[test]
fn an_input_is_bound_to_a_param_and_released() {
    let text = format!("param p type=float quantity=\"1\" default=1.0\n{TEXT}");
    let mut workspace = open(&text);
    let picture = draw(&workspace);
    let bind = picture.bind_input("b", "k", Some("p")).expect("names fit");
    assert_eq!(bind.label, "Bind b.k to p");
    let lines = apply(&mut workspace, &bind).expect("edit applies");
    assert!(lines.contains(&"-input k from=\"u\" side=bottom".to_owned()));
    assert!(lines.contains(&"+input k param=p".to_owned()), "{lines:?}");
    let picture = draw(&workspace);
    let release = picture.bind_input("b", "k", None).expect("names fit");
    let lines = apply(&mut workspace, &release).expect("edit applies");
    assert_eq!(lines, ["-input k param=p"]);
}

#[test]
fn an_input_is_wired_to_a_source_that_fits() {
    let mut workspace = open(TEXT);
    let picture = draw(&workspace);
    let sources = picture.input_sources("b", "k");
    let texts: Vec<String> = sources.iter().map(ToString::to_string).collect();
    assert!(texts.contains(&"a.out".to_owned()), "{texts:?}");
    let from = sources.iter().find(|from| from.to_string() == "a.out");
    let from = from.expect("output is a source");
    let edit = picture.feed_input("b", "k", from).expect("wire is new");
    assert_eq!(edit.label, "Connect a.out to b.k");
    let lines = apply(&mut workspace, &edit).expect("edit applies");
    let is_there = |start: &str| lines.iter().any(|line| line.starts_with(start));
    assert!(is_there("+input k from=\"a.out\""), "{lines:?}");
    assert!(draw(&workspace).feed_input("b", "k", from).is_none());
}

#[test]
fn a_new_port_and_a_new_note_have_a_free_place_and_name() {
    let overlaps = |edit: Edit| {
        let mut workspace = open(TEXT);
        apply(&mut workspace, &edit).expect("edit applies");
        let picture = draw(&workspace);
        let new = edit.select.first().cloned().expect("item is selected");
        let rect = picture.block(&new).expect("item exists").rect;
        let others = picture.blocks_by_id.iter().filter(|(id, _)| **id != new);
        let others: Vec<Rect> = others.map(|(_, i)| picture.blocks[*i].rect).collect();
        let is_over = |other: &Rect| {
            let (min, max) = (rect.min(), rect.max());
            min.x < other.max().x
                && other.min().x < max.x
                && min.y < other.max().y
                && other.min().y < max.y
        };
        (new, others.iter().any(is_over))
    };
    let picture = draw(&open(TEXT));
    let edit = picture.add_inport().expect("place exists");
    assert_eq!(overlaps(edit), (ItemId::Inport("in".into()), false));
    let source = reference(&output("a", "out")).expect("output has a name");
    let edit = picture.add_outport(source).expect("place exists");
    assert_eq!(overlaps(edit), (ItemId::Outport("out".into()), false));
    let edit = picture.add_note(None).expect("place exists");
    assert_eq!(overlaps(edit), (ItemId::Note(2), false));
    // The place of the pointer is that of a block.
    let edit = picture.add_note(Some(Point::new(320.0, 0.0)));
    let edit = edit.expect("place exists");
    assert_eq!(overlaps(edit), (ItemId::Note(2), false));
    let starts: Vec<String> = picture.starts().map(|start| start.to_string()).collect();
    assert_eq!(starts, ["u", "a.out", "b.out"]);
}

#[test]
fn a_deleted_item_takes_its_wires_along() {
    let delete = |blocks: &[ItemId], wires: &[WireId]| Event::Delete {
        blocks: blocks.to_vec(),
        wires: wires.to_vec(),
    };
    // Both readers of the inport stay without a source.
    let (label, lines) = act(&delete(&[ItemId::Inport("u".into())], &[]));
    assert_eq!(label, "Delete u");
    assert!(lines.contains(&"-input k from=\"u\" side=bottom".to_owned()));
    assert!(lines.contains(&"-input in from=\"u\" {".to_owned()));
    let added: Vec<_> = lines.iter().filter(|line| line.starts_with('+')).collect();
    assert_eq!(added, ["+input in", "+input k"]);
    // A selected wire of a deleted source leaves its input as well.
    let wires = [input("b", "in"), input("b", "k")];
    let (_, lines) = act(&delete(&[block("a")], &wires));
    let added: Vec<_> = lines.iter().filter(|line| line.starts_with('+')).collect();
    assert_eq!(added, ["+input in"]);

    let outport = ["-outport y from=\"b.out\" {", "-at 500 5", "-}"];
    let of_outport = act(&delete(&[ItemId::Outport("y".into())], &[]));
    check(of_outport, "Delete y", &outport);

    // Everything, in an order in which each command is possible.
    let all = [
        ItemId::Note(0),
        ItemId::Inport("u".into()),
        block("a"),
        block("b"),
        ItemId::Outport("y".into()),
        ItemId::Note(1),
    ];
    let wires = [
        input("a", "in"),
        input("b", "in"),
        input("b", "k"),
        self::outport(),
    ];
    let (label, lines) = act(&delete(&all, &wires));
    assert_eq!(label, "Delete 6 items");
    assert_eq!(lines.len(), TEXT.lines().count() - 1);

    let wires = [input("b", "in"), input("b", "k")];
    let (label, lines) = act(&delete(&[], &wires));
    assert_eq!(label, "Disconnect 2 wires");
    assert_eq!(lines.len(), 5, "{lines:?}");
}

#[test]
fn a_removed_note_names_its_text() {
    let blocks = vec![ItemId::Note(0), ItemId::Note(1)];
    let wires = Vec::new();
    let picture = draw(&open(TEXT));
    let edit = translate(&picture, &Event::Delete { blocks, wires });
    let expected = r#"[
        {"op": "remove_note", "in": "g.nfgraph", "note": 1, "expect": "Two"},
        {"op": "remove_note", "in": "g.nfgraph", "note": 0, "expect": "One"}
    ]"#;
    let commands = edit
        .expect("action is possible")
        .expect("notes exist")
        .commands;
    assert_eq!(commands, from_json(expected).expect("text is valid"));
}

#[test]
fn a_new_wire_goes_to_an_input_or_an_outport() {
    let connect = |source, target| Event::Connect { source, target };
    check(
        act(&connect(inport(), input("a", "k"))),
        "Connect u to a.k",
        &["+input k from=\"u\""],
    );
    check(
        act(&connect(output("a", "out"), outport())),
        "Connect a.out to y",
        &["-outport y from=\"b.out\" {", "+outport y from=\"a.out\" {"],
    );
    // The bends belonged to the other wire.
    let (_, lines) = act(&connect(inport(), input("b", "in")));
    assert!(lines.contains(&"-via 250 7".to_owned()), "{lines:?}");
    let same = connect(output("a", "out"), input("b", "in"));
    assert_eq!(translate(&draw(&open(TEXT)), &same), Ok(None));
}

/// Only the first wire of an input takes the side. The file decides afterwards.
#[test]
fn a_new_wire_takes_the_side_of_the_symbol() {
    let connected = |mut workspace: Memory, action: &Action| {
        let edit = translate(&draw(&workspace), action).expect("action is possible");
        let edit = edit.expect("action has an effect");
        apply(&mut workspace, &edit).expect("edit applies")
    };
    let connect = |target| Event::Connect {
        source: inport(),
        target,
    };
    let to_k = connect(input("a", "k"));
    assert_eq!(
        connected(open_with_symbols(TEXT), &to_k),
        ["+input k from=\"u\" side=bottom"]
    );
    assert_eq!(connected(open(TEXT), &to_k), ["+input k from=\"u\""]);

    let wired = TEXT.replace("input k from=\"u\" side=bottom", "input k from=\"u\"");
    let present = Event::Connect {
        source: output("a", "out"),
        target: input("b", "k"),
    };
    assert_eq!(
        connected(open_with_symbols(&wired), &present),
        [
            "-size 100 60",
            "-input k from=\"u\"",
            "+input k from=\"a.out\""
        ]
    );

    let free = wired.replace("    input k from=\"u\"\n", "");
    let moved = Event::Reconnect {
        wire: input("b", "in"),
        source: output("a", "out"),
        target: input("b", "k"),
    };
    let lines = connected(open_with_symbols(&free), &moved);
    let side = "+input k from=\"a.out\" side=bottom".to_owned();
    assert!(lines.contains(&side), "{lines:?}");
}

/// The symbol has a size for each direction.
#[test]
fn a_rotation_of_a_symbol_writes_no_size() {
    let text = format!("param p type=float quantity=\"1\" default=1.0\n{TEXT}")
        .replace("input k from=\"u\" side=bottom", "input k param=p");
    let mut workspace = open_with_symbols(&text);
    let blocks = vec![block("b")];
    let edit = translate(&draw(&workspace), &Event::Rotate { blocks });
    let edit = edit.expect("action is possible").expect("block turns");
    let lines = apply(&mut workspace, &edit).expect("edit applies");
    // About the centre of 80 by 40.
    assert_eq!(lines[..2], ["-at 300 -20", "-size 100 60"]);
    assert_eq!(lines[2], "+at 320 -40 orient=down");
    assert!(
        !lines.iter().any(|line| line.starts_with("+size")),
        "{lines:?}"
    );
}

#[test]
fn an_end_of_a_wire_moves_in_one_step() {
    let reconnect = |wire, source, target| Event::Reconnect {
        wire,
        source,
        target,
    };
    check(
        act(&reconnect(input("b", "k"), inport(), input("a", "k"))),
        "Connect u to a.k",
        &["+input k from=\"u\"", "-input k from=\"u\" side=bottom"],
    );
    check(
        act(&reconnect(
            input("b", "k"),
            output("a", "out"),
            input("b", "k"),
        )),
        "Connect a.out to b.k",
        &[
            "-input k from=\"u\" side=bottom",
            "+input k from=\"a.out\" side=bottom",
        ],
    );
    // An outport keeps its place without the wire.
    let cleared = ["-outport y from=\"b.out\" {", "+outport y {"];
    check(
        act(&reconnect(outport(), output("b", "out"), input("a", "k"))),
        "Connect b.out to a.k",
        &[cleared[0], cleared[1], "+input k from=\"b.out\""],
    );
    check(
        act(&Event::Disconnect { wire: outport() }),
        "Disconnect y",
        &cleared,
    );
    let (blocks, wires) = (Vec::new(), vec![outport()]);
    let (_, lines) = act(&Event::Delete { blocks, wires });
    assert_eq!(lines, cleared);
}

#[test]
fn an_input_without_a_source_goes_or_gets_one() {
    let text = TEXT.replace("input k from=\"u\" side=bottom", "input k");
    let end = input("b", "k");
    let act = |action: &Action| {
        let mut workspace = open(&text);
        let edit = translate(&draw(&workspace), action).expect("action is possible");
        let edit = edit.expect("action has an effect");
        let lines = apply(&mut workspace, &edit).unwrap_or_else(|error| panic!("{error}"));
        (edit.label, lines)
    };
    check(
        act(&Event::Disconnect { wire: end.clone() }),
        "Remove input b.k",
        &["-input k"],
    );
    let (source, target) = (output("a", "out"), end);
    check(
        act(&Event::Connect { source, target }),
        "Connect a.out to b.k",
        &["-input k", "+input k from=\"a.out\""],
    );
}

#[test]
fn a_route_is_written_and_cleared() {
    let wire = input("b", "k");
    let route = |wire, bends| Event::SetRoute { wire, bends };
    check(
        act(&route(
            wire,
            vec![Point::new(350.0, 100.0), Point::new(20.0, 100.0)],
        )),
        "Route wire to b.k",
        &[
            "-input k from=\"u\" side=bottom",
            "+input k from=\"u\" side=bottom {",
            "+via 350 100",
            "+via 20 100",
            "+}",
        ],
    );
    let (label, lines) = act(&Event::ClearRoute {
        wire: input("b", "in"),
    });
    assert_eq!(label, "Route wire to b.in");
    assert_eq!(
        lines.iter().filter(|line| line.starts_with("-via")).count(),
        2
    );
    let text = "[edit error]: Cannot route wire of outport y, automatic only";
    assert_eq!(refused(&route(outport(), vec![Point::new(0.0, 0.0)])), text);
}

#[test]
fn a_port_gets_a_side() {
    check(
        edited(|picture| Ok(set_side(picture, &output("a", "out"), Side::Bottom))),
        "Move port a.out",
        &["+output out side=bottom"],
    );
}

#[test]
fn a_block_gets_its_default_size() {
    let resized = edited(|picture| Ok(default_size(picture, "b")));
    check(resized, "Resize b", &["-size 100 60"]);
}

#[test]
fn a_rename_follows_every_reference() {
    let rename_to = |item: ItemId, to: &str| edited(|picture| picture.rename(&item, to));
    check(
        rename_to(block("a"), "first"),
        "Rename a to first",
        &[
            "-block a module=gain {",
            "+block first module=gain {",
            "-input in from=\"a.out\" {",
            "+input in from=\"first.out\" {",
        ],
    );
    let (_, lines) = rename_to(ItemId::Inport("u".into()), "v");
    assert_eq!(lines.len(), 6, "{lines:?}");
    let (_, lines) = rename_to(ItemId::Outport("y".into()), "z");
    assert_eq!(lines.len(), 2, "{lines:?}");
    check(
        rename_to(ItemId::Note(1), "Other"),
        "Edit note",
        &["-note \"Two\" {", "+note \"Other\" {"],
    );
    let picture = draw(&open(TEXT));
    for (item, name) in [(block("a"), "a"), (ItemId::Note(0), "One")] {
        assert_eq!(picture.rename(&item, name), Ok(None));
    }
    let refusal = picture
        .rename(&block("a"), "1 x")
        .expect_err("name is invalid");
    assert!(
        refusal
            .to_string()
            .starts_with("[edit error]: Invalid name")
    );
    // The project knows which names are taken.
    let mut workspace = open(TEXT);
    let edit = draw(&workspace)
        .rename(&block("a"), "b")
        .expect("name is valid");
    apply(&mut workspace, &edit.expect("name differs")).expect_err("name is taken");
}

/// Returns the part of the catalog with a name.
fn addition(picture: &Picture, name: &str) -> Addition {
    let parts = picture.project().parts();
    let part = parts.iter().find(|part| part.name == name);
    Addition::new(picture, part.expect("part exists"))
}

#[test]
fn a_new_block_takes_a_free_place_and_a_free_name() {
    let mut workspace = open(TEXT);
    for (name, new) in [("gain", "gain"), ("gain", "gain_2"), ("two", "two")] {
        let picture = draw(&workspace);
        let center = Point::new(140.0, 30.0);
        let placed = addition(&picture, name).place(&picture, center, 10.0);
        let (edit, rect) = placed.expect("graph is the same");
        assert_eq!(edit.label, format!("Add {new}"));
        assert_eq!(edit.select, [block(new)]);
        for other in ["a", "b"] {
            let other = picture.block(&block(other)).expect("block exists");
            assert!(!other.rect.expanded(CLEARANCE - 1.0).overlaps(&rect));
        }
        let lines = apply(&mut workspace, &edit).expect("edit applies");
        assert!(lines.iter().all(|line| line.starts_with('+')), "{lines:?}");
        let added = draw(&workspace);
        let added = added.block(&block(new)).expect("block exists");
        assert_eq!(added.rect, rect);
    }
}

#[test]
fn a_part_that_contains_the_graph_is_refused() {
    let workspace = open(TEXT);
    let picture = draw(&workspace);
    let placed = addition(&picture, "g").place(&picture, Point::new(0.0, 0.0), 10.0);
    let refusal = placed.expect_err("graph contains itself").to_string();
    let expected = "[edit error]: Cannot add block, recursive graph g";
    assert_eq!(refusal, expected);
}

#[test]
fn a_module_of_the_top_graph_is_refused_below_it() {
    let workspace = open(TEXT);
    let picture = draw(&workspace);
    let place = |picture: &Picture, name| {
        let placed = addition(picture, name).place(picture, Point::new(0.0, 0.0), 10.0);
        placed.map(|_| ()).map_err(|refusal| refusal.to_string())
    };
    for (name, block) in [
        ("send", "hardware block send"),
        ("clock", "schedule source clock"),
    ] {
        let expected = format!("[edit error]: Cannot add block, top graph only: {block}");
        assert_eq!(place(&picture, name), Err(expected));
    }
    let top = Picture::new(
        picture.project(),
        "top.nfgraph",
        &nf_layout::Annotations::default(),
    );
    let top = top.expect("graph exists");
    assert_eq!(place(&top, "send"), Ok(()));

    // The file can have such a block already. It leaves the graph, and gets no copy there.
    let text = format!("{TEXT}block port module=send {{\n    at 0 400\n}}\n");
    let picture = draw(&open(&text));
    let items = [block("port"), block("a")];
    let expected = "[edit error]: Cannot paste blocks, top graph only: hardware block send";
    let refusal = duplicate(&picture, &items).expect_err("graph is below the top graph");
    assert_eq!(refusal.to_string(), expected);
    let (_, copied) = cut(&picture, &items).expect("items are there");
    let near = Point::new(0.0, 0.0);
    let refusal = paste(&picture, &copied.text, near).expect_err("graph is below the top graph");
    assert_eq!(refusal.to_string(), expected);
    paste(&top, &copied.text, near).expect("top graph can have the block");
}

#[test]
fn a_part_belongs_to_the_graph_that_it_was_taken_for() {
    let workspace = open(TEXT);
    let picture = draw(&workspace);
    let gain = addition(&picture, "gain");
    let project = picture.project();
    let other = Picture::new(project, "two.nfgraph", &nf_layout::Annotations::default());
    let other = other.expect("graph exists");
    let placed = gain.place(&other, Point::new(0.0, 0.0), 10.0);
    assert_eq!(placed.map(|_| ()), Err(Refusal::OtherGraph));
}

/// Every edit names the files of the picture, so it fails after another change.
#[test]
fn an_edit_of_an_outdated_picture_does_not_apply() {
    let mut workspace: Memory = open(TEXT);
    let picture = draw(&workspace);
    let part = addition(&picture, "gain").place(&picture, Point::new(0.0, 0.0), 10.0);
    let wires = vec![input("b", "in")];
    let old = [
        translate(
            &picture,
            &Event::Delete {
                blocks: Vec::new(),
                wires,
            },
        ),
        picture.rename(&ItemId::Note(1), "Other"),
        Ok(set_side(&picture, &input("b", "in"), Side::Top)),
        Ok(default_size(&picture, "b")),
        part.map(|(edit, _)| Some(edit)),
    ];
    let change = picture.rename(&ItemId::Note(0), "First");
    let change = change.expect("text is valid").expect("text differs");
    apply(&mut workspace, &change).expect("edit applies");
    let present = support::text(&workspace);
    for edit in old {
        let edit = edit
            .expect("action is possible")
            .expect("action has an effect");
        let error = apply(&mut workspace, &edit).expect_err("file has changed");
        assert!(error.starts_with("[conflict error]"), "{error}");
        assert_eq!(support::text(&workspace), present);
    }
}

/// Three blocks and a note at uneven places, with a wire of two bends.
const UNEVEN: &str = r#"schedule s
block a module=gain {
    at 0 0
    arg s=s
}
block b module=gain {
    at 103 200
    arg s=s
    input in from="a.out" {
        via 90 10
        via 90 210
    }
}
block c module=gain {
    at 301 90
    arg s=s
}
note "Words" {
    at 500 77
}
"#;

fn arranged(items: &[ItemId], act: Act) -> Vec<String> {
    let mut workspace = open(UNEVEN);
    let Some(edit) = arrange(&draw(&workspace), items, act) else {
        return Vec::new();
    };
    let applied = apply(&mut workspace, &edit);
    let mut lines = vec![edit.label];
    lines.extend(applied.unwrap_or_else(|error| panic!("{error}")));
    // The items have their places, so there is nothing left to do.
    assert_eq!(arrange(&draw(&workspace), items, act), None, "{act:?}");
    lines
}

#[test]
fn items_are_aligned_and_distributed() {
    use egui_flowgraph::geom::{Alignment, Axis};
    let blocks = [block("a"), block("b"), block("c")];
    // The wire goes through b by its bend, so the bends stay.
    assert_eq!(
        arranged(&blocks, Act::Align(Alignment::Right)),
        [
            "Align right of 3 items",
            "-at 0 0",
            "+at 301 0",
            "-at 103 200",
            "+at 301 200"
        ]
    );
    let lines = arranged(&blocks[1..], Act::Align(Alignment::Top));
    assert_eq!(
        lines[..3],
        ["Align top of 2 items", "-at 103 200", "+at 103 90"]
    );
    let across = arranged(&blocks, Act::Distribute(Axis::X));
    assert_eq!(across[1..3], ["-at 103 200", "+at 151 200"]);
    let down = arranged(&blocks, Act::Distribute(Axis::Y));
    assert_eq!(down[1..], ["-at 301 90", "+at 301 100"]);
    // A note takes part.
    let with_note = [block("c"), ItemId::Note(0)];
    let lines = arranged(&with_note, Act::Align(Alignment::Top));
    assert_eq!(lines[1..], ["-at 301 90", "+at 301 77"]);
}

#[test]
fn an_alignment_moves_the_bends_between_items_and_drops_obsolete_ones() {
    use egui_flowgraph::geom::Alignment;
    // Both ends go left by the same distance as the note, which is far away.
    let text =
        format!("{UNEVEN}note \"Far\" {{\n    at -500 0\n}}\n").replace("at 103 200", "at 0 200");
    let mut workspace = open(&text);
    let items = [block("a"), block("b"), ItemId::Note(1)];
    let edit = arrange(&draw(&workspace), &items, Act::Align(Alignment::Left));
    let lines = apply(&mut workspace, &edit.expect("items move")).expect("edit applies");
    let expected = [
        "-at 0 0",
        "+at -500 0",
        "-at 0 200",
        "+at -500 200",
        "-via 90 10",
        "-via 90 210",
        "+via -410 10",
        "+via -410 210",
    ];
    assert_eq!(lines, expected);

    // The bends are behind the output after the move of a alone.
    let text = UNEVEN.replace("at 103 200", "at 203 200");
    let mut workspace = open(&text.replace("via 90", "via 160"));
    let items = [block("a"), block("c")];
    let edit = arrange(&draw(&workspace), &items, Act::Align(Alignment::Right));
    let edit = edit.expect("items move");
    let lines = apply(&mut workspace, &edit).expect("edit applies");
    assert!(
        lines.iter().any(|line| line.starts_with("-via 160 10")),
        "{lines:?}"
    );
}

#[test]
fn a_paste_goes_to_a_free_place_on_the_grid() {
    let mut workspace = open(UNEVEN);
    let items = [block("a"), block("b"), ItemId::Note(0)];
    let copied = copy(&draw(&workspace), &items).expect("items are there");
    assert_eq!((copied.count, copied.ports), (3, 0));
    for round in 0..4 {
        let picture = draw(&workspace);
        let near = Point::new(203.0, 104.0);
        let (edit, pasted) = paste(&picture, &copied.text, near).expect("text is a copy");
        assert_eq!((edit.label.as_str(), pasted.count), ("Paste 3 items", 3));
        assert_eq!(edit.select.len(), 3);
        let old: Vec<Rect> = picture.rects().collect();
        apply(&mut workspace, &edit).expect("edit applies");
        let after = draw(&workspace);
        let new = edit
            .select
            .iter()
            .map(|id| after.block(id).expect("item is new"));
        let new: Vec<_> = new.collect();
        for block in &new {
            let (min, max) = (block.rect.min(), block.rect.max());
            let is_clear = |old: &Rect| {
                let (from, to) = (old.min(), old.max());
                let gap = (from.x - max.x).max(min.x - to.x);
                gap.max(from.y - max.y).max(min.y - to.y) >= CLEARANCE
            };
            assert!(old.iter().all(is_clear), "{round}: {:?}", block.rect);
        }
        // The distances stay, and the left upper corner is on the grid.
        let [note, a, b] = new.as_slice() else {
            panic!("three items are new");
        };
        assert_eq!(
            (b.position.x - a.position.x, b.position.y - a.position.y),
            (103, 200)
        );
        assert_eq!(
            (
                note.position.x - a.position.x,
                note.position.y - a.position.y
            ),
            (500, 77)
        );
        assert_eq!((a.position.x % 10, a.position.y % 10), (0, 0));
    }
    let text = support::text(&workspace);
    assert!(text.contains("block b_5") && text.contains("from=\"a_5.out\""));
}

#[test]
fn a_copy_and_a_cut_leave_the_ports() {
    let mut workspace = open(TEXT);
    let picture = draw(&workspace);
    let items = [ItemId::Inport("u".into()), block("a"), ItemId::Note(0)];
    let (edit, copied) = cut(&picture, &items).expect("items are there");
    assert_eq!((copied.count, copied.ports), (2, 1));
    assert!(copied.text.contains("input in from=\"u\""));
    assert_eq!(edit.label, "Cut 2 items");
    apply(&mut workspace, &edit).expect("edit applies");
    let text = support::text(&workspace);
    assert!(text.contains("inport u") && !text.contains("block a"));

    // The way back brings the items with the wire from the port.
    let picture = draw(&workspace);
    let (edit, pasted) = paste(&picture, &copied.text, Point::new(150.0, 20.0)).expect("is a copy");
    apply(&mut workspace, &edit).expect("edit applies");
    assert_eq!(pasted.open, Vec::<String>::new());
    let text = support::text(&workspace);
    assert!(text.contains("block a module=gain") && text.contains("note \"One\""));

    // An outport stays without the block that it reads, until the block is back.
    let (edit, copied) = cut(&draw(&workspace), &[block("b")]).expect("item is there");
    apply(&mut workspace, &edit).expect("edit applies");
    assert!(!support::text(&workspace).contains("from=\"b.out\""));
    assert!(copied.text.contains("wire from=\"b.out\" outport=\"y\""));
}

#[test]
fn a_subsystem_has_the_name_of_its_instance() {
    let mut workspace = open(UNEVEN);
    let picture = draw(&workspace);
    let items = [block("a"), ItemId::Note(0), block("b")];
    let subsystem = crate::act::Subsystem::new(&picture, &items);
    assert_eq!(subsystem.blocks().len(), 2);
    assert_eq!(subsystem.free_name(), "subsystem");
    let error = subsystem.edit("1 x").expect_err("name is invalid");
    assert_eq!(error.to_string(), "[edit error]: Invalid name 1 x");
    let edit = subsystem.edit("sub").expect("name is valid");
    assert_eq!(edit.select, [block("sub")]);
    apply(&mut workspace, &edit).expect("edit applies");
    assert!(support::text(&workspace).contains("block sub graph=\"sub\""));
}

#[test]
fn an_action_names_what_the_selection_lacks() {
    use egui_flowgraph::geom::{Alignment, Axis};
    let port = ItemId::Inport("u".into());
    let missing = |act: Act, items: &[ItemId]| act.missing(items);
    assert_eq!(missing(Act::Copy, &[]), Some(Missing::Content));
    assert_eq!(
        missing(Act::Cut, std::slice::from_ref(&port)),
        Some(Missing::Content)
    );
    assert_eq!(missing(Act::Duplicate, &[ItemId::Note(0)]), None);
    assert_eq!(
        missing(Act::Align(Alignment::Left), &[block("a")]),
        Some(Missing::Two)
    );
    assert_eq!(
        missing(Act::Align(Alignment::Left), &[block("a"), port.clone()]),
        None
    );
    assert_eq!(
        missing(Act::Distribute(Axis::X), &[block("a"), port]),
        Some(Missing::Three)
    );
    assert_eq!(
        missing(Act::Subsystem, &[ItemId::Note(0)]),
        Some(Missing::Block)
    );
    assert_eq!(missing(Act::Paste, &[]), None);
}

/// Only the blocks of the top graph have a stage of their own, and one stage alone tells
/// nothing.
#[test]
fn blocks_of_the_top_graph_have_a_stage_when_there_are_several() {
    let mut workspace = open(TEXT);
    let project = workspace.snapshot().expect("project loads");
    let top = project.project().top().path().to_owned();
    let mut change = |json: &str| {
        let commands = from_json(json).expect("commands are valid");
        let origin = nf_app::Origin::User;
        workspace
            .apply(origin, "Test", &commands)
            .expect("commands apply");
        let project = workspace.snapshot().expect("project loads");
        let stages = |path: &str| {
            let picture = Picture::new(&project, path, &nf_layout::Annotations::default());
            let blocks = picture.expect("graph exists").blocks;
            let stages = blocks.into_iter().filter_map(|block| block.stage);
            stages.collect::<Vec<String>>()
        };
        (stages(&top), stages(PATH))
    };
    let add = |name: &str| {
        format!(
            r#"{{"op": "add_block", "in": "{top}", "name": "{name}", "module": "gain", "at": [0, 0]}}"#
        )
    };
    let (own, _) = change(&format!("[{}, {}]", add("p"), add("q")));
    assert!(own.is_empty(), "{own:?}");
    let (own, below) = change(r#"[{"op": "add_stage", "name": "late", "blocks": ["q"]}]"#);
    assert!(own.contains(&"late".to_owned()) && own.len() > 1, "{own:?}");
    assert!(below.is_empty(), "{below:?}");
}
