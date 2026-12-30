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

use std::sync::Arc;

use egui_flowgraph::geom::CanConnect;

use super::*;
use crate::act::{Labelled, Labelling};
use crate::support::{self, Memory, apply, draw, open};

/// Label `l` with two tags, of which `t1` feeds two inputs, the label `free` without a
/// source, and the output `a.out` with two direct wires.
const TEXT: &str = r#"schedule s
inport u {
    at 0 0
}
outport y from="b.out" {
    at 700 5
}
label free {
    at 100 300
}
label l from="u" {
    at 130 10
    via 120 60
    via 125 60
    tag t1 {
        at 80 110
    }
    tag t2 {
        at 280 110
    }
}
block a module=gain {
    at 100 100
    arg s=s
    input in from="l.t1"
    input k from="l.t1"
}
block b module=gain {
    at 300 100
    arg s=s
    input in from="l.t2"
    input k from="a.out" side=bottom
}
block e module=every {
    at 300 220
    arg count=3
}
block f module=every {
    at 500 220
    arg count=3
    input on from="e.high"
}
"#;

fn block(name: &str) -> ItemId {
    ItemId::Block(name.into())
}

fn label(name: &str) -> ItemId {
    ItemId::Label(name.into())
}

fn tag(label: &str, tag: &str) -> ItemId {
    ItemId::Tag {
        label: label.into(),
        tag: tag.into(),
    }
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

/// Translates an action, applies it and returns its label and the changed lines.
fn act(text: &str, action: &Action) -> (String, Vec<String>) {
    edited(text, |picture| {
        translate(picture, action).expect("action is possible")
    })
}

fn edited(text: &str, translate: impl Fn(&Arc<Picture>) -> Option<Edit>) -> (String, Vec<String>) {
    let mut workspace = open(text);
    let edit = translate(&draw(&workspace)).expect("action has an effect");
    let lines = apply(&mut workspace, &edit).unwrap_or_else(|error| panic!("{error}"));
    (edit.label, lines)
}

fn check((label, lines): (String, Vec<String>), expected: &str, changes: &[&str]) {
    assert_eq!(label, expected);
    assert_eq!(lines, changes, "{label}");
}

fn delete(blocks: &[ItemId], wires: &[WireId]) -> Action {
    Event::Delete {
        blocks: blocks.to_vec(),
        wires: wires.to_vec(),
    }
}

fn lost(action: &Action) -> Vec<String> {
    let edit = translate(&draw(&open(TEXT)), action).expect("action is possible");
    edit.expect("action has an effect").lost
}

fn named(picture: &Arc<Picture>, subject: Labelled, name: &str) -> Option<Edit> {
    let labelling = Labelling::new(picture, subject);
    labelling.edit(name).expect("name is valid")
}

/// Returns the rectangles of the graph by item.
fn rects(workspace: &Memory) -> Vec<(ItemId, Rect)> {
    let picture = draw(workspace);
    let blocks = picture.blocks.iter();
    blocks.map(|block| (block.id.clone(), block.rect)).collect()
}

fn assert_apart(workspace: &Memory) {
    let rects = rects(workspace);
    for (index, (a, first)) in rects.iter().enumerate() {
        for (b, second) in &rects[index + 1..] {
            let is_apart = first.max().x <= second.min().x
                || second.max().x <= first.min().x
                || first.max().y <= second.min().y
                || second.max().y <= first.min().y;
            assert!(is_apart, "{a:?} {first:?} is on {b:?} {second:?}");
        }
    }
}

#[test]
fn a_picture_has_labels_and_tags_with_their_own_wires() {
    let picture = draw(&open(TEXT));
    let items: Vec<&ItemId> = picture.blocks.iter().map(|block| &block.id).collect();
    assert_eq!(
        items[..6],
        [
            &ItemId::Inport("u".into()),
            &label("free"),
            &label("l"),
            &tag("l", "t1"),
            &tag("l", "t2"),
            &block("a"),
        ]
    );
    let place = |id: &ItemId| picture.block(id).map(|block| block.position);
    assert_eq!(
        place(&tag("l", "t2")),
        Some(model::Point { x: 280, y: 110 })
    );
    assert_eq!(place(&block("a")), Some(model::Point { x: 100, y: 100 }));
    assert_eq!(
        picture.block(&tag("l", "t1")).expect("tag exists").name,
        "l"
    );

    let (source, bends) = picture.wire(&label_end("l")).expect("wire exists");
    assert_eq!((source, bends.len()), (&inport(), 2));
    let source = picture.source(&input("a", "in")).expect("wire exists");
    assert_eq!(source.block, tag("l", "t1"));
    // A tag stands for the source of its label, which is in the list already.
    assert!(
        picture
            .starts()
            .all(|start| !start.to_string().starts_with("l."))
    );
    let readers = picture.readers("l").into_iter();
    let readers = readers.map(|(_, readers)| readers.iter().map(ToString::to_string).collect());
    let readers: Vec<Vec<String>> = readers.collect();
    assert_eq!(readers, [vec!["a.in", "a.k"], vec!["b.in"]]);
}

#[test]
fn a_move_writes_the_ends_of_the_wires() {
    let action = Event::Move {
        blocks: vec![label("l"), tag("l", "t1")],
        offset: Vec2::new(10.0, -20.0),
        routes: vec![RouteChange {
            wire: label_end("l"),
            bends: vec![Point::new(130.0, 40.0)],
        }],
    };
    let lines = [
        "-at 130 10",
        "-via 120 60",
        "-via 125 60",
        "+at 140 -10",
        "+via 130 40",
        "-at 80 110",
        "+at 90 90",
    ];
    check(act(TEXT, &action), "Move 2 items", &lines);
    let one = Event::Move {
        blocks: vec![tag("l", "t2")],
        offset: Vec2::new(0.0, 5.0),
        routes: Vec::new(),
    };
    let lines = ["-at 280 110", "+at 280 115"];
    check(act(TEXT, &one), "Move tap of label l", &lines);
}

/// A length of 30 has its centre beside the grid.
#[test]
fn a_rotation_keeps_the_port_and_a_flip_the_area() {
    let text = TEXT.replace("label free", "label abc");
    let block = |workspace: &Memory, id: &ItemId| {
        let picture = draw(workspace);
        let block = picture.block(id).expect("item exists");
        (block.position, block.rect)
    };
    for id in [label("abc"), label("l"), tag("l", "t2")] {
        let mut workspace = open(&text);
        let before = support::text(&workspace);
        let start = block(&workspace, &id);
        let blocks = vec![id.clone()];
        for _ in 0..4 {
            let action = Event::Rotate {
                blocks: blocks.clone(),
            };
            let edit = translate(&draw(&workspace), &action).expect("action is possible");
            apply(&mut workspace, &edit.expect("item turns")).expect("edit applies");
            assert_eq!(block(&workspace, &id).0, start.0, "{id:?}");
        }
        assert_eq!(block(&workspace, &id), start);
        let without_bends = |text: &str| {
            let lines = text.lines().filter(|line| !line.contains("via "));
            lines.map(str::to_owned).collect::<Vec<_>>()
        };
        let after = support::text(&workspace);
        assert_eq!(without_bends(&after), without_bends(&before));

        let action = Event::Flip { blocks };
        let edit = translate(&draw(&workspace), &action).expect("action is possible");
        let edit = edit.expect("item turns");
        assert!(edit.label.starts_with("Flip "), "{}", edit.label);
        apply(&mut workspace, &edit).expect("edit applies");
        let (position, rect) = block(&workspace, &id);
        assert_eq!(rect, start.1, "{id:?}");
        assert_eq!((position.x % 10, position.y % 10), (0, 0));
        assert!(support::text(&workspace).contains("orient=left"));
    }
}

/// Block `a` at a place, with wires to and from `b`.
fn with_sides(at: &str) -> String {
    format!(
        "schedule s
block a module=gain {{
    at {at}
    arg s=s
    input in from=\"b.out\" side=left
    input k from=\"b.out\" side=top
}}
block b module=gain {{
    at 600 600
    arg s=s
    input in from=\"a.out\"
}}
"
    )
}

fn place_of(workspace: &Memory, id: &ItemId) -> model::Point {
    let picture = draw(workspace);
    picture.block(id).expect("item exists").position
}

fn anchor(workspace: &Memory, end: &WireId) -> (model::Point, geom::Side) {
    let picture = draw(workspace);
    let anchor = Scene::new(&*picture).anchor(end).expect("port exists");
    (whole(anchor.position), anchor.side)
}

fn is_on_grid(place: model::Point) -> bool {
    place.x % 10 == 0 && place.y % 10 == 0
}

/// The wire between the port and the flag is straight, and the end of the flag is on the
/// grid along the wire, also when the block is beside it.
#[test]
fn a_new_flag_is_in_line_with_its_port_on_every_side() {
    for at in ["0 0", "3 7", "-14 -26"] {
        for side in Side::ALL {
            let text = with_sides(at).replace("side=left", &format!("side={side}"));
            let mut workspace = open(&text);
            let edit = label_output(&draw(&workspace), &output("b", "out"), &name("l"));
            apply(&mut workspace, &edit.expect("output exists")).expect("edit applies");
            let edit = connect_label(&draw(&workspace), "l", &input("a", "in"));
            apply(&mut workspace, &edit.expect("input exists")).expect("edit applies");
            check_line(&workspace, &input("a", "in"), &tag("l", "t1"), side);

            let mut workspace = open(&text);
            let edit = set_side(&draw(&workspace), &output("a", "out"), side);
            if let Some(edit) = edit.filter(|_| side != Side::OUTPUT) {
                apply(&mut workspace, &edit).expect("edit applies");
            }
            let wires = Labelled::Wires(output("a", "out"));
            let edit = named(&draw(&workspace), wires, "m").expect("wire exists");
            apply(&mut workspace, &edit).expect("edit applies");
            check_line(&workspace, &output("a", "out"), &label("m"), side);
            assert!(is_on_grid(place_of(&workspace, &tag("m", "t1"))));
        }
    }
}

fn name(text: &str) -> Name {
    Name::new(text).expect("name is valid")
}

fn shown_side(side: Side) -> geom::Side {
    match side {
        Side::Left => geom::Side::Left,
        Side::Right => geom::Side::Right,
        Side::Top => geom::Side::Top,
        Side::Bottom => geom::Side::Bottom,
    }
}

fn check_line(workspace: &Memory, port: &WireId, flag: &ItemId, side: Side) {
    let (port, own) = anchor(workspace, port);
    let place = place_of(workspace, flag);
    let is_across = matches!(side, Side::Left | Side::Right);
    let of = |point: model::Point| match is_across {
        true => (point.x, point.y),
        false => (point.y, point.x),
    };
    let ((along, across), (start, line)) = (of(place), of(port));
    assert_eq!(own, shown_side(side), "{flag:?}");
    assert_eq!(across, line, "{side} {port:?} {place:?}");
    assert_eq!(along % 10, 0, "{side} {port:?} {place:?}");
    assert!((20..30).contains(&(along - start).abs()), "{side} {along}");
}

/// Takes the source from a label, so that another one can name the signal.
fn open_label(workspace: &mut Memory, name: &str) {
    let edit = draw(workspace).feed_label(name, None);
    let edit = edit.expect("label exists").expect("label has a source");
    apply(workspace, &edit).expect("edit applies");
}

#[test]
fn a_flag_that_moves_away_gets_on_the_grid() {
    for side in Side::ALL {
        let port = output("a", "out");
        let mut workspace = open(&with_sides("3 7"));
        if side != Side::OUTPUT {
            let edit = set_side(&draw(&workspace), &port, side).expect("block exists");
            apply(&mut workspace, &edit).expect("edit applies");
        }
        // The second and the third one find the place of the first one taken.
        for (index, text) in ["one", "two", "three"].into_iter().enumerate() {
            let edit = label_output(&draw(&workspace), &port, &name(text));
            apply(&mut workspace, &edit.expect("output exists")).expect("edit applies");
            assert_apart(&workspace);
            let place = place_of(&workspace, &label(text));
            assert!(index == 0 || is_on_grid(place), "{side} {text} {place:?}");
            open_label(&mut workspace, text);
        }
    }
}

/// One label for each direction, on the grid or beside it.
fn four(at: [&str; 4]) -> String {
    let directions = ["right", "left", "up", "down"];
    let labels = directions.into_iter().zip(at);
    let labels = labels.map(|(to, at)| format!("label {to} {{\n    at {at} orient={to}\n}}\n"));
    labels.collect()
}

const FOUR: [&str; 4] = ["right", "left", "up", "down"];

#[test]
fn an_arrangement_puts_flags_on_the_grid() {
    let block = "schedule s\nblock a module=gain {\n    at 0 0\n    arg s=s\n}\n";
    let text = format!(
        "{block}{}",
        four(["203 7", "404 111", "511 318", "622 427"])
    );
    let labels = FOUR.map(label);
    let all: Vec<ItemId> = { labels.iter().cloned() }
        .chain([self::block("a")])
        .collect();
    for act in Act::ALL.into_iter().filter(|act| act.is_arrangement()) {
        for items in [&labels[..], &all] {
            let mut workspace = open(&text);
            let edit = arrange(&draw(&workspace), items, act).expect("items move");
            apply(&mut workspace, &edit).expect("edit applies");
            assert_eq!(arrange(&draw(&workspace), items, act), None, "{act:?}");
            // The block is the first item on both axes, so nothing takes it off the grid.
            if matches!(act, Act::Align(Alignment::Left | Alignment::Top)) {
                let place = place_of(&workspace, &self::block("a"));
                assert_eq!(place, model::Point { x: 0, y: 0 }, "{act:?}");
            }
            let axis = match act {
                Act::Align(Alignment::Left | Alignment::CenterX | Alignment::Right)
                | Act::Distribute(Axis::X) => Axis::X,
                _ => Axis::Y,
            };
            for command in &edit.commands {
                let Command::ChangeLabel(change) = command else {
                    continue;
                };
                let place = change.at.expect("label moves");
                let moved = match axis {
                    Axis::X => place.x,
                    Axis::Y => place.y,
                };
                assert_eq!(moved % 10, 0, "{act:?} {command:?}");
            }
        }
    }
    let items = [label("right"), label("left")];
    let mut workspace = open(&text);
    let top = Act::Align(Alignment::Top);
    let edit = arrange(&draw(&workspace), &items, top).expect("items move");
    apply(&mut workspace, &edit).expect("edit applies");
    let line = items.map(|id| place_of(&workspace, &id).y);
    assert_eq!(line, [10, 10]);
}

#[test]
fn a_paste_keeps_blocks_and_flags_on_the_grid() {
    // The last label is beside the grid, at the left of and above all others.
    let labels = four(["200 0", "200 40", "240 200", "-33 -17"]);
    let block = "schedule s\nblock a module=gain {\n    at 0 0\n    arg s=s\n}\n";
    let mut workspace = open(&format!("{block}{labels}"));
    let near = Point::new(613.0, 408.0);
    let selections = [
        vec![label("right")],
        vec![label("up"), label("left")],
        vec![self::block("a"), label("up"), label("right")],
        vec![label("down"), self::block("a"), label("left")],
        vec![label("right"), label("down")],
    ];
    for items in selections {
        let picture = draw(&workspace);
        let copied = copy(&picture, &items).expect("items exist");
        let (edit, _) = paste(&picture, &copied.text, near).expect("is a copy");
        apply(&mut workspace, &edit).expect("edit applies");
        assert_apart(&workspace);
        for id in &edit.select {
            let is_beside = format!("{id:?}").contains("down");
            let place = place_of(&workspace, id);
            assert_eq!(is_on_grid(place), !is_beside, "{items:?} {id:?} {place:?}");
        }
    }
}

#[test]
fn a_label_takes_its_tags_and_their_wires_along() {
    let whole = delete(&[label("l")], &[]);
    let (name, lines) = act(TEXT, &whole);
    assert_eq!(name, "Delete label l");
    assert!(lines.contains(&"-label l from=\"u\" {".to_owned()));
    assert!(
        lines.contains(&"-input k from=\"l.t1\"".to_owned()),
        "{lines:?}"
    );
    assert_eq!(lost(&whole), ["a.in", "a.k", "b.in"]);
    // The tags of the same label are no items of their own then.
    let both = delete(&[tag("l", "t1"), label("l")], &[]);
    assert_eq!(act(TEXT, &both).1, lines);

    let one = delete(&[tag("l", "t2")], &[]);
    let expected = [
        "-tag t2 {",
        "-at 280 110",
        "-}",
        "-input in from=\"l.t2\"",
        "+input in",
    ];
    check(act(TEXT, &one), "Delete tap of label l", &expected);
    assert_eq!(lost(&one), ["b.in"]);
}

#[test]
fn a_question_names_only_what_stays_without_a_source() {
    let none = Vec::<String>::new();
    assert_eq!(lost(&delete(&[label("l"), block("a")], &[])), ["b.in"]);
    let wires = [input("b", "in"), input("a", "k")];
    assert_eq!(
        lost(&delete(&[label("l")], &wires)),
        ["a.in", "a.k", "b.in"]
    );
    assert_eq!(lost(&delete(&[label("free")], &[])), none);
    assert_eq!(lost(&delete(&[block("a")], &[])), none);
    assert_eq!(lost(&delete(&[], &[label_end("l")])), none);
}

#[test]
fn a_label_stays_without_its_source() {
    let removed = ["-inport u {", "-at 0 0", "-}"];
    let cleared = ["-label l from=\"u\" {", "+label l {"];
    let (name, lines) = act(TEXT, &delete(&[ItemId::Inport("u".into())], &[]));
    assert_eq!(name, "Delete u");
    for line in removed.iter().chain(&cleared) {
        assert!(lines.contains(&(*line).to_owned()), "{line}: {lines:?}");
    }
    assert!(!lines.iter().any(|line| line.contains("input ")));

    let wire = label_end("l");
    let (name, lines) = act(TEXT, &Event::Disconnect { wire });
    assert_eq!(name, "Disconnect label l");
    assert_eq!(lines[0], cleared[0]);
}

#[test]
fn an_outport_stays_without_the_label_that_it_reads() {
    let text = TEXT.replace("outport y from=\"b.out\"", "outport y from=\"l.t2\"");
    let opened = "+outport y {".to_owned();
    for (item, is_opened) in [
        (label("l"), true),
        (tag("l", "t2"), true),
        (tag("l", "t1"), false),
        // The label is the one without a source.
        (ItemId::Inport("u".into()), false),
    ] {
        let action = delete(&[item], &[]);
        let (_, lines) = act(&text, &action);
        assert_eq!(lines.contains(&opened), is_opened, "{lines:?}");
        let edit = translate(&draw(&open(&text)), &action).expect("action is possible");
        let lost = edit.expect("action has an effect").lost;
        assert_eq!(lost.contains(&"y".to_owned()), is_opened, "{lost:?}");
    }
    let all = [label("l"), ItemId::Outport("y".into())];
    let edit = translate(&draw(&open(&text)), &delete(&all, &[])).expect("action is possible");
    let lost = edit.expect("action has an effect").lost;
    assert_eq!(lost, ["a.in", "a.k", "b.in"]);
    // The wire can go to another end.
    let picture = draw(&open(&text));
    let u = WireId::new(ItemId::Inport("u".into()), PortId::Output("u".into()));
    let picture = &*picture;
    let scene = Scene::new(picture);
    let port = |end: &WireId| scene.port(end).expect("port exists");
    let ends = (port(&u), port(&label_end("free")));
    let answer = picture.can_connect(ends.0, ends.1, Some(&label_end("l")));
    assert_eq!(answer, CanConnect::Yes);
}

#[test]
fn wires_of_labels_are_drawn_and_moved() {
    let connect = |source: WireId, target: WireId| Event::Connect { source, target };
    let to_free = connect(output("a", "out"), label_end("free"));
    let lines = ["-label free {", "+label free from=\"a.out\" {"];
    check(act(TEXT, &to_free), "Connect a.out to label free", &lines);
    let of_tag = WireId::new(tag("l", "t2"), PortId::Output("t2".into()));
    let from_tag = connect(of_tag, input("b", "k"));
    let lines = [
        "-input k from=\"a.out\" side=bottom",
        "+input k from=\"l.t2\" side=bottom",
    ];
    check(act(TEXT, &from_tag), "Connect label l to b.k", &lines);
    let moved = Event::Reconnect {
        wire: label_end("l"),
        source: inport(),
        target: label_end("free"),
    };
    let (name, lines) = act(TEXT, &moved);
    assert_eq!(name, "Connect u to label free");
    assert!(lines.contains(&"+label l {".to_owned()));
    assert!(lines.contains(&"+label free from=\"u\" {".to_owned()));
    let route = Event::ClearRoute {
        wire: label_end("l"),
    };
    let lines = ["-via 120 60", "-via 125 60"];
    check(act(TEXT, &route), "Route wire to label l", &lines);
}

#[test]
fn a_label_takes_the_types_of_its_readers() {
    let picture = draw(&open(TEXT));
    let high = output("e", "high");
    assert!(!picture.can_wire(&high, &label_end("l")));
    assert!(picture.can_wire(&high, &label_end("free")));
    assert!(picture.can_wire(&output("b", "out"), &label_end("l")));
    let of_tag = WireId::new(tag("l", "t1"), PortId::Output("t1".into()));
    assert!(!picture.can_wire(&of_tag, &label_end("free")));
    assert!(!picture.can_wire(&of_tag, &input("f", "on")));
}

#[test]
fn a_named_signal_feeds_no_other_label() {
    let text = TEXT.replace("label free", "label free from=\"b.out\"");
    let picture = draw(&open(&text));
    let b = output("b", "out");
    assert!(!picture.can_wire(&b, &label_end("l")));
    assert!(picture.can_wire(&b, &label_end("free")));
    let of_b = WireReference::Output {
        block: Name::new("b").expect("name is valid"),
        output: Name::new("out").expect("name is valid"),
    };
    assert!(picture.label_sources("free").contains(&of_b));
    assert!(!picture.label_sources("l").contains(&of_b));

    let connect = Event::Connect {
        source: b,
        target: label_end("l"),
    };
    let edit = translate(&picture, &connect).expect("wire can be drawn");
    let error = apply(&mut open(&text), &edit.expect("wire is new"));
    let error = error.expect_err("signal has a label");
    assert_eq!(
        error.to_string(),
        "[edit error]: Duplicate label l of b.out, has label free"
    );
}

/// A tap and a direct wire carry the same signal.
#[test]
fn a_wire_has_the_label_of_its_signal() {
    let text = TEXT.replace("label free", "label free from=\"a.out\"");
    let picture = draw(&open(&text));
    assert_eq!(picture.wire_label(&input("a", "in")), Some("l"));
    assert_eq!(picture.wire_label(&label_end("l")), Some("l"));
    assert_eq!(picture.wire_label(&input("b", "k")), Some("free"));
    assert_eq!(picture.wire_label(&input("f", "on")), None);
}

#[test]
fn a_rename_reaches_every_reader() {
    for (item, selected) in [
        (label("l"), label("level")),
        (tag("l", "t1"), tag("level", "t1")),
    ] {
        let mut workspace = open(TEXT);
        let edit = draw(&workspace)
            .rename(&item, "level")
            .expect("name is valid");
        let edit = edit.expect("name is new");
        assert_eq!(edit.label, "Rename label l to level");
        assert_eq!(edit.select, [selected]);
        let lines = apply(&mut workspace, &edit).expect("edit applies");
        let inputs = lines.iter().filter(|line| line.starts_with("+input"));
        assert_eq!(inputs.count(), 3);
        assert_eq!(draw(&workspace).rename(&label("level"), "level"), Ok(None));
    }
    let mut workspace = open(TEXT);
    let edit = draw(&workspace)
        .rename(&label("l"), "a")
        .expect("name is valid");
    let error = apply(&mut workspace, &edit.expect("name is new")).expect_err("name is taken");
    assert_eq!(
        error.to_string(),
        "[edit error]: Duplicate label a, used by block a"
    );
}

#[test]
fn a_wire_becomes_a_label() {
    let text = TEXT.replace("input in from=\"l.t2\"", "input in from=\"a.out\"");
    let (source, target) = (output("a", "out"), input("b", "in"));
    let wire = Labelled::Wire {
        source: source.clone(),
        target,
    };
    let picture = draw(&open(&text));
    let labelling = Labelling::new(&picture, wire.clone());
    assert_eq!(labelling.free_name(), "a_out");
    let error = labelling.edit("1 x").expect_err("name is invalid");
    assert_eq!(error.to_string(), "[edit error]: Invalid name 1 x");
    let of_inport = Labelling::new(&picture, Labelled::Output(inport()));
    assert_eq!(of_inport.free_name(), "u");
    let place = Labelled::Place(Point::new(0.0, 0.0));
    assert_eq!(Labelling::new(&picture, place).free_name(), "label");

    let mut workspace = open(&text);
    let edit = named(&draw(&workspace), wire, "level").expect("wire exists");
    assert_eq!(edit.label, "Replace wire by label level");
    assert_eq!(edit.select, [label("level")]);
    apply(&mut workspace, &edit).expect("edit applies");
    let changed = support::text(&workspace);
    assert!(changed.contains("label level from=\"a.out\""));
    assert!(changed.contains("input in from=\"level.t1\""));
    assert!(changed.contains("input k from=\"a.out\""));
    assert_apart(&workspace);

    let mut workspace = open(&text);
    let edit = named(&draw(&workspace), Labelled::Wires(source), "level").expect("wires exist");
    assert_eq!(edit.label, "Replace wires by label level");
    apply(&mut workspace, &edit).expect("edit applies");
    assert_eq!(
        support::text(&workspace).matches("from=\"level.t").count(),
        2
    );
    assert_apart(&workspace);
}

#[test]
fn a_new_label_takes_the_name_of_its_signal() {
    let suggested = |text: &str, source: WireId| {
        let picture = draw(&open(text));
        Labelling::new(&picture, Labelled::Output(source)).free_name()
    };
    assert_eq!(suggested(TEXT, inport()), "u");
    assert_eq!(suggested(TEXT, output("e", "high")), "high");
    // Many modules have an output `out`.
    assert_eq!(suggested(TEXT, output("a", "out")), "a_out");
    // Blocks and labels share their names.
    let text = TEXT.replace("label free", "label high");
    assert_eq!(suggested(&text, output("e", "high")), "high_2");
    let text = TEXT.replace("block f ", "block high ");
    assert_eq!(suggested(&text, output("e", "high")), "high_2");
}

/// The signal `u` has the label `l`, whose tag `t2` feeds `b.in`.
#[test]
fn a_wire_of_a_named_signal_gets_a_tag() {
    let text = TEXT
        .replace("from=\"a.out\" side=bottom", "from=\"u\" side=bottom")
        .replace("outport y from=\"b.out\"", "outport y from=\"u\"");
    let y = outport_end("y");
    for (reader, expected) in [
        (Some(input("b", "k")), vec!["b.k"]),
        (Some(y), vec!["y"]),
        (None, vec!["b.k", "y"]),
    ] {
        let mut workspace = open(&text);
        let edit = wires_to_tags(&draw(&workspace), &inport(), reader.as_ref());
        let edit = edit.expect("signal has a label and wires");
        let wires = if reader.is_some() { "wire" } else { "wires" };
        assert_eq!(edit.label, format!("Replace {wires} by label l"));
        let new: Vec<_> = (3..3 + expected.len())
            .map(|number| tag("l", &format!("t{number}")))
            .collect();
        assert_eq!(edit.select, new);
        apply(&mut workspace, &edit).expect("edit applies");
        assert_apart(&workspace);
        let picture = draw(&workspace);
        let readers = picture.readers("l").into_iter();
        let readers = readers.filter(|(tag, _)| new.contains(tag));
        let readers = readers.flat_map(|(_, readers)| readers);
        let readers: Vec<String> = readers.map(|reader| reader.to_string()).collect();
        assert_eq!(readers, expected);
        assert_eq!(picture.graph().expect("graph exists").labels.len(), 2);
        // The rest keeps its wire.
        let direct = picture.wires().filter(|(_, source)| **source == inport());
        assert_eq!(direct.count(), 1 + 2 - expected.len());
    }
    let picture = draw(&open(TEXT));
    assert_eq!(wires_to_tags(&picture, &inport(), None), None);
    assert_eq!(wires_to_tags(&picture, &output("a", "out"), None), None);
}

#[test]
fn a_new_label_has_a_free_place() {
    let mut workspace = open(TEXT);
    let place = Labelled::Place(Point::new(143.0, 122.0));
    let edit = named(&draw(&workspace), place, "other").expect("place is in the graph");
    assert_eq!(edit.label, "Add label other");
    assert_eq!(edit.select, [label("other")]);
    apply(&mut workspace, &edit).expect("edit applies");
    assert_apart(&workspace);
    let picture = draw(&workspace);
    let at = picture
        .block(&label("other"))
        .expect("label exists")
        .position;
    assert_eq!((at.x % 10, at.y % 10), (0, 0));

    // The first one is beside the output, the second one on the nearest free place.
    for name in ["first", "second"] {
        let source = Labelled::Output(output("b", "out"));
        let edit = named(&draw(&workspace), source, name).expect("output exists");
        apply(&mut workspace, &edit).expect("edit applies");
        assert_apart(&workspace);
        open_label(&mut workspace, name);
    }
    let picture = draw(&workspace);
    let first = picture.block(&label("first")).expect("label exists");
    let anchor = Scene::new(&*picture).anchor(&output("b", "out"));
    let anchor = anchor.expect("port exists").position;
    let expected = whole(Point::new(anchor.x + 20.0, anchor.y));
    assert_eq!(first.position, expected);
}

/// Connects `b.on` to a label where the wire to `d.on` has the bends `via`. Returns the
/// place of the port and the one of the tag, and whether the tag is on the wire.
fn tag_at_wire(via: &str) -> (model::Point, model::Point, bool) {
    let text = format!(
        "schedule s
label l {{
    at 0 500
}}
block a module=every {{
    at 0 0
    arg count=3
}}
block b module=every {{
    at 400 100
    arg count=3
}}
block d module=every {{
    at 400 400
    arg count=3
    input on from=\"a.high\" {{
        {via}
    }}
}}
"
    );
    let mut workspace = open(&text);
    let port = input("b", "on");
    let edit = connect_label(&draw(&workspace), "l", &port).expect("input exists");
    apply(&mut workspace, &edit).expect("edit applies");
    assert_apart(&workspace);
    let flag = &edit.select[0];
    let picture = draw(&workspace);
    let wires = passing_wires(&Scene::new(&*picture), std::slice::from_ref(flag));
    let rect = picture.block(flag).expect("tag exists").rect;
    let is_covered = wires.iter().any(|wire| wire.overlaps(&rect));
    (
        anchor(&workspace, &port).0,
        place_of(&workspace, flag),
        is_covered,
    )
}

#[test]
fn a_new_tag_moves_off_a_wire_that_passes() {
    let (port, tag, is_covered) = tag_at_wire("via 300 0");
    assert_eq!((port.x - tag.x, port.y - tag.y, is_covered), (20, 0, false));
    // In line with the port, on the other side of the wire.
    let (port, tag, is_covered) = tag_at_wire("via 370 0");
    assert!(!is_covered);
    assert_eq!(tag.y, port.y);
    assert!((40..=140).contains(&(port.x - tag.x)), "{port:?} {tag:?}");
    // No place is near, so the tag stays beside the port.
    let turns = (0..42).map(|turn| {
        let (y, back) = (-60 + 8 * turn, turn % 2 == 0);
        let (from, to) = if back { (120, 390) } else { (390, 120) };
        format!("via {from} {y}\n        via {to} {y}")
    });
    let turns = turns.collect::<Vec<_>>().join("\n        ");
    let (port, tag, is_covered) = tag_at_wire(&turns);
    assert_eq!((port.x - tag.x, port.y - tag.y, is_covered), (20, 0, true));
}

/// Between blocks that are close, the tag moves off the label and keeps a distance.
#[test]
fn flags_between_close_blocks_do_not_touch() {
    let text = "schedule s
block a module=every {
    at 0 0
    arg count=3
}
block b module=every {
    at 200 0
    arg count=3
    input on from=\"a.high\"
}
";
    let mut workspace = open(text);
    let wires = Labelled::Wires(output("a", "high"));
    let edit = named(&draw(&workspace), wires, "signal").expect("edit has an effect");
    apply(&mut workspace, &edit).expect("edit applies");
    let rects = rects(&workspace);
    let mut flags = rects.iter().filter(|(id, _)| id.label().is_some());
    let (one, two) = (flags.next().expect("label"), flags.next().expect("tag"));
    let (one, two) = (one.1, two.1);
    let apart = (one.center().y - two.center().y).abs() - one.size().y;
    assert!(apart >= 8.0, "{one:?} {two:?}");
}

#[test]
fn an_input_gets_a_tag_beside_it() {
    let mut workspace = open(TEXT);
    let edit = connect_label(&draw(&workspace), "l", &input("b", "k")).expect("input exists");
    assert_eq!(edit.label, "Connect label l to b.k");
    assert_eq!(edit.select, [tag("l", "t3")]);
    apply(&mut workspace, &edit).expect("edit applies");
    let text = support::text(&workspace);
    // The present wire gives the side, below which the tag points up.
    assert!(text.contains("input k from=\"l.t3\" side=bottom"));
    assert!(text.contains("orient=up"));
    assert_apart(&workspace);

    let y = WireId::new(ItemId::Outport("y".into()), PortId::Input("y".into()));
    let edit = connect_label(&draw(&workspace), "l", &y).expect("outport exists");
    assert_eq!(edit.label, "Connect label l to y");
    apply(&mut workspace, &edit).expect("edit applies");
    assert!(support::text(&workspace).contains("outport y from=\"l.t4\""));
}

#[test]
fn a_label_becomes_wires_again() {
    let (name, lines) = edited(TEXT, |picture| label_to_wires(picture, "l"));
    assert_eq!(name, "Replace label l by wires");
    let inputs = lines.iter().filter(|line| line.starts_with("+input"));
    assert!(inputs.clone().all(|line| line.contains("from=\"u\"")));
    assert_eq!(inputs.count(), 3);
}

#[test]
fn copies_have_labels_and_tags() {
    let mut workspace = open(TEXT);
    let one = [tag("l", "t2")];
    let copied = copy(&draw(&workspace), &one).expect("tag exists");
    assert_eq!((copied.count, copied.ports), (1, 0));
    let near = Point::new(400.0, 400.0);
    let (edit, pasted) = paste(&draw(&workspace), &copied.text, near).expect("is a copy");
    assert_eq!(edit.label, "Paste tap of label l");
    assert_eq!(edit.select, [tag("l", "t3")]);
    assert_eq!((pasted.count, pasted.left_tags.len()), (1, 0));
    apply(&mut workspace, &edit).expect("edit applies");
    assert_apart(&workspace);
    let picture = draw(&workspace);
    let at = picture.block(&edit.select[0]).expect("tag exists").position;
    assert_eq!((at.x % 10, at.y % 10), (0, 0));

    let items = [label("l"), tag("l", "t2"), block("b")];
    // The signal of the inport keeps its label.
    let (edit, pasted) = duplicate(&draw(&workspace), &items).expect("items exist");
    let merged: Vec<_> = pasted.merged.iter().map(ToString::to_string).collect();
    assert_eq!((pasted.count, merged), (2, vec!["l".to_owned()]));
    assert_eq!(edit.select, [block("b_2"), tag("l", "t4")]);
    apply(&mut workspace, &edit).expect("edit applies");
    assert_eq!(
        support::text(&workspace).matches("from=\"l.t4\"").count(),
        1
    );
    assert_apart(&workspace);

    let text = TEXT.replace("label free", "label free from=\"a.out\"");
    let mut workspace = open(&text);
    let items = [label("free"), block("a")];
    let (edit, pasted) = duplicate(&draw(&workspace), &items).expect("items exist");
    assert_eq!((pasted.count, pasted.merged.len()), (2, 0));
    assert_eq!(edit.select, [block("a_2"), label("free_2")]);
    apply(&mut workspace, &edit).expect("edit applies");
    assert!(support::text(&workspace).contains("label free_2 from=\"a_2.out\""));
    assert_apart(&workspace);
}

/// The cut has all tags of the label, so the paste brings it back with its name.
#[test]
fn a_cut_asks_as_a_removal_does() {
    let mut workspace = open(TEXT);
    let (edit, copied) = cut(&draw(&workspace), &[label("l")]).expect("label exists");
    assert_eq!(edit.label, "Cut label l");
    assert_eq!(edit.lost, ["a.in", "a.k", "b.in"]);
    assert_eq!(copied.count, 3);
    apply(&mut workspace, &edit).expect("edit applies");
    let near = Point::new(400.0, 400.0);
    let (edit, pasted) = paste(&draw(&workspace), &copied.text, near).expect("is a copy");
    assert_eq!(pasted.count, 3);
    apply(&mut workspace, &edit).expect("edit applies");
    assert!(support::text(&workspace).contains("label l from=\"u\""));

    let lonely = copy(&draw(&workspace), &[tag("l", "t1")]).expect("tag exists");
    let (edit, _) = cut(&draw(&workspace), &[label("l")]).expect("label exists");
    apply(&mut workspace, &edit).expect("edit applies");
    let error = paste(&draw(&workspace), &lonely.text, near).expect_err("label is gone");
    assert!(error.to_string().contains("unknown label l"), "{error}");
}

#[test]
fn a_new_graph_avoids_the_names_of_labels() {
    let text = TEXT.replace("label free", "label subsystem");
    let picture = draw(&open(&text));
    let subsystem = crate::act::Subsystem::new(&picture, &[block("a"), label("l")]);
    assert_eq!(subsystem.blocks().len(), 1);
    assert_eq!(subsystem.free_name(), "subsystem_2");
}

#[test]
fn an_edit_of_a_label_needs_the_graph_that_the_user_saw() {
    let picture = draw(&open(TEXT));
    let mut other = open(&TEXT.replace("at 100 300", "at 100 310"));
    let labelled = draw(&open(
        &TEXT.replace("label free", "label free from=\"a.out\""),
    ));
    let subject = Labelled::Wires(output("a", "out"));
    let edits = [
        named(&picture, subject, "level"),
        connect_label(&picture, "l", &input("b", "k")),
        wires_to_tags(&labelled, &output("a", "out"), None),
        label_to_wires(&picture, "l"),
        translate(&picture, &delete(&[label("l")], &[])).expect("action is possible"),
    ];
    for edit in edits {
        let edit = edit.expect("action has an effect");
        let error = apply(&mut other, &edit).expect_err("files have changed");
        assert_eq!(error.code(), "conflict error");
    }
}

#[test]
fn a_tag_without_readers_has_a_free_place() {
    let mut workspace = open(TEXT);
    let before = draw(&workspace);
    // On the block `a`.
    let edit = add_tag(&before, "l", Point::new(120.0, 120.0)).expect("label exists");
    assert_eq!(edit.label, "Add tap of label l");
    assert_eq!(edit.select, [tag("l", "t3")]);
    let lines = apply(&mut workspace, &edit).expect("edit applies");
    assert!(lines.iter().all(|line| line.starts_with('+')), "{lines:?}");
    assert_apart(&workspace);
    for flag in [label("l"), tag("l", "t2"), label("free"), label("l")] {
        let picture = draw(&workspace);
        let edit = add_tag_beside(&picture, &flag).expect("flag exists");
        apply(&mut workspace, &edit).expect("edit applies");
        assert_apart(&workspace);
        let picture = draw(&workspace);
        let place = |id| picture.block(id).expect("item exists").rect.center();
        let distance = place(&edit.select[0]) - place(&flag);
        assert!(
            distance.x.hypot(distance.y) < 150.0,
            "{flag:?} {distance:?}"
        );
    }
    assert_eq!(add_tag(&before, "none", Point::new(0.0, 0.0)), None);
    assert_eq!(add_tag_beside(&before, &block("a")), None);

    // At an empty place, the point of the flag is where the user asked for it.
    let edit = add_tag(&before, "free", Point::new(602.0, 398.0)).expect("label exists");
    let [Command::AddTag { at, orient, .. }] = edit.commands.as_slice() else {
        panic!("{edit:?}");
    };
    assert_eq!(*at, Some(model::Point { x: 600, y: 400 }));
    assert_eq!(*orient, Some(Orientation::Right));
}

#[test]
fn an_outdated_picture_adds_no_tag() {
    let mut workspace = open(TEXT);
    let before = draw(&workspace);
    let edit = add_tag_beside(&before, &label("l")).expect("label exists");
    let other = before.rename(&label("l"), "level").expect("name is valid");
    apply(&mut workspace, &other.expect("name is new")).expect("edit applies");
    let error = apply(&mut workspace, &edit).expect_err("file has changed");
    assert_eq!(error.code(), "conflict error");
}
