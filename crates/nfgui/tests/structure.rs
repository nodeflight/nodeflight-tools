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

//! Changes of the structure of a graph in the editor without a display.

mod support;

use eframe::egui::{Key, Modifiers, Pos2, vec2};
use egui_kittest::kittest::Queryable;
use support::{Editor, Place, changes};

/// Path of the graph that the tests edit.
const PATH: &str = "mine.nfgraph";

/// Ports and settings of `lowpass1` of the library, without its blocks.
const EMPTY: &str = r#"nodeflight-graph version=1
schedule loop
param gain type=float quantity="1/time" default=10.0 min=0.0 max=500.0
inport in quantity="x" {
    at 0 60
}
outport out from="in" {
    at 620 60
}
"#;

const BLOCKS: &str = r#"nodeflight-graph version=1
schedule loop
inport in quantity="x" {
    at 0 60
}
outport out from="int.out" {
    at 620 60
}
block err module=sub_f {
    at 100 50
    arg schedule=loop
    input pos from="in"
    input neg from="int.out" side=bottom {
        via 580 70
        via 580 130
        via 120 130
    }
}
block int module=int_f {
    at 420 50
    arg schedule=loop
    input in from="rate.out"
}
block rate module=mul_f {
    at 260 50
    arg schedule=loop
    input a from="err.out"
}
block test module=nfcp {
    at 420 200
}
note "Feedback" {
    at 260 200
}
"#;

/// Creates a project with a graph `mine` of its own.
fn place(graph: &str) -> Place {
    let place = Place::new();
    let library = "library wave path";
    let list = format!("graph mine \"{PATH}\"\n{library}");
    std::fs::write(place.path(PATH), graph).expect("file is writable");
    place.edit(support::PROJECT, library, &list);
    place
}

fn open(place: &Place) -> Editor {
    let mut editor = place.open();
    // An earlier run can have left another tab in front.
    editor.click("Project");
    editor.click("Graph mine");
    editor.settle();
    editor
}

/// Returns the place on the screen of a place in the graph.
fn at(editor: &Editor, x: f32, y: f32) -> Pos2 {
    let corner = |name| editor.harness.get_by_label(name).rect().min;
    let (left, right) = (corner("in"), corner("out"));
    let scale = (right.x - left.x) / 620.0;
    left + vec2(x, y - 60.0) * scale
}

/// Runs one action of the user and returns the lines that it changes in the file.
/// Checks that it is one step whose undo gives the bytes back.
fn changed(graph: &str, action: impl FnOnce(&mut Editor)) -> Vec<String> {
    let place = place(graph);
    let mut editor = open(&place);
    action(&mut editor);
    editor.save();
    let after = place.read(PATH);
    editor.undo();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(place.read(PATH), graph);
    changes(graph, &after)
}

/// Checks that an action changes nothing and shows a reason.
#[track_caller]
fn refused(editor: &mut Editor, reason: &str, action: impl FnOnce(&mut Editor)) {
    let could_undo = editor.is_enabled("Undo");
    action(editor);
    editor.settle();
    assert!(editor.has_part(reason), "{reason}");
    assert_eq!(editor.is_enabled("Undo"), could_undo);
}

#[test]
fn a_wire_is_connected_and_moved_and_taken_away() {
    let port = |editor: &Editor, name: &str| editor.center(name);
    // An input can feed on an output that has a wire.
    let connect = changed(BLOCKS, |editor| {
        let ends = (port(editor, "err: out"), port(editor, "rate: b"));
        editor.drag_at(ends.0, ends.1);
    });
    // The symbol of the module has the input below.
    assert_eq!(connect, ["+input b from=\"err.out\" side=bottom"]);
    // The other end of the wire at an outport.
    let outport = changed(BLOCKS, |editor| {
        let ends = (port(editor, "rate: out"), port(editor, "out: out"));
        editor.drag_at(ends.0, ends.1);
    });
    assert_eq!(
        outport,
        [
            "-outport out from=\"int.out\" {",
            "+outport out from=\"rate.out\" {",
        ]
    );
    let reconnect = changed(BLOCKS, |editor| {
        let ends = (port(editor, "rate: a"), port(editor, "rate: b"));
        editor.drag_at(ends.0, ends.1);
    });
    assert_eq!(
        reconnect,
        [
            "-input a from=\"err.out\"",
            "+input b from=\"err.out\" side=bottom",
        ]
    );
    let away = changed(BLOCKS, |editor| {
        let start = port(editor, "rate: a");
        editor.drag_at(start, start + vec2(0.0, 200.0));
    });
    assert_eq!(away, ["-input a from=\"err.out\""]);
}

/// The wire is one step like any other one. It has the reason of the compiler.
#[test]
fn a_wire_that_does_not_fit_is_drawn_with_its_error() {
    let graph = BLOCKS.replace("module=nfcp {", "module=not_b {\n    arg schedule=loop");
    let connect = changed(&graph, |editor| {
        let ends = (editor.center("err: out"), editor.center("test: in"));
        editor.drag_at(ends.0, ends.1);
        // The block `rate` has an open input from the start.
        assert!(editor.has_part("Does not build: 2 errors"));
        let end = editor.center("test: in");
        editor.pointer(end - vec2(12.0, 0.0));
        editor.wait(1.0);
        let error = "Expected bool for in, found float of err.out";
        assert!(editor.has_part(&format!("error: {error}\nquantity ")));
        editor.click_at(end - vec2(12.0, 0.0));
        assert_eq!(editor.value("Target"), "test.in");
        assert!(editor.has(&format!("error: {error}")));
    });
    assert_eq!(connect, ["+input in from=\"err.out\""]);
}

#[test]
fn a_wire_goes_only_from_an_output_to_an_input() {
    let place = place(BLOCKS);
    let mut editor = open(&place);
    for (from, to) in [("rate: b", "int: in"), ("err: out", "rate: out")] {
        let ends = (editor.center(from), editor.center(to));
        editor.drag_at(ends.0, ends.1);
        assert!(!editor.is_enabled("Undo"), "{from} {to}");
    }
}

#[test]
fn the_wire_of_an_outport_is_dragged_away() {
    let lines = changed(BLOCKS, |editor| {
        let start = editor.center("out: out");
        editor.drag_at(start, start + vec2(0.0, 150.0));
        assert!(editor.is_enabled("Undo"));
    });
    assert!(lines.contains(&"+outport out {".to_owned()), "{lines:?}");
}

#[test]
fn a_route_is_drawn_and_moved_and_cleared() {
    let moved = changed(BLOCKS, |editor| {
        let ends = (at(editor, 370.0, 130.0), at(editor, 370.0, 160.0));
        editor.drag_at(ends.0, ends.1);
    });
    assert_eq!(
        moved,
        [
            "-via 580 130",
            "-via 120 130",
            "+via 580 160",
            "+via 120 160"
        ]
    );
    let cleared = changed(BLOCKS, |editor| {
        let wire = at(editor, 370.0, 130.0);
        editor.choose(wire, "Route automatically");
    });
    assert_eq!(cleared.len(), 5 + 1, "{cleared:?}");
    assert!(cleared.contains(&"+input neg from=\"int.out\" side=bottom".to_owned()));
    let disconnected = changed(BLOCKS, |editor| {
        let wire = at(editor, 370.0, 130.0);
        editor.choose(wire, "Disconnect err.neg");
    });
    assert_eq!(disconnected.len(), 5, "{disconnected:?}");
}

#[test]
fn a_port_changes_its_side() {
    let input = changed(BLOCKS, |editor| {
        let port = editor.center("rate: a");
        editor.choose(port, "Port on side top");
    });
    assert_eq!(
        input,
        [
            "-input a from=\"err.out\"",
            "+input a from=\"err.out\" side=top",
        ]
    );
    let output = changed(BLOCKS, |editor| {
        let port = editor.center("rate: out");
        editor.choose(port, "Port on side bottom");
    });
    assert_eq!(output, ["+output out side=bottom"]);
}

#[test]
fn a_deletion_is_one_step() {
    let block = changed(BLOCKS, |editor| {
        editor.choose(editor.center("err"), "Delete err");
    });
    assert_eq!(block.iter().filter(|line| line.contains("via")).count(), 3);
    assert!(block.contains(&"-input a from=\"err.out\"".to_owned()));
    let note = changed(BLOCKS, |editor| {
        editor.click_at(editor.center("Feedback"));
        editor.key(Modifiers::NONE, Key::Delete);
    });
    assert_eq!(note, ["-note \"Feedback\" {", "-at 260 200", "-}"]);
    let port = changed(BLOCKS, |editor| {
        editor.choose(editor.center("in"), "Delete in");
    });
    assert!(port.contains(&"-inport in quantity=\"x\" {".to_owned()));
    assert!(port.contains(&"-input pos from=\"in\"".to_owned()));
}

#[test]
fn a_name_changes_in_place() {
    let block = changed(BLOCKS, |editor| {
        editor.click_at(editor.center("rate"));
        editor.key(Modifiers::NONE, Key::F2);
        editor.write("speed");
        editor.key(Modifiers::NONE, Key::Enter);
        editor.settle();
        assert!(editor.has("speed") && !editor.has("rate"));
    });
    assert_eq!(block.len(), 4, "{block:?}");
    let port = changed(BLOCKS, |editor| {
        editor.choose(editor.center("in"), "Rename");
        editor.write("value");
        editor.key(Modifiers::NONE, Key::Enter);
        editor.settle();
    });
    assert_eq!(port.len(), 4, "{port:?}");
    let note = changed(BLOCKS, |editor| {
        editor.double_click("Feedback");
        editor.write("Loop");
        // A click beside the field ends it.
        let free = at(editor, 100.0, 250.0);
        editor.click_at(free);
    });
    assert_eq!(note, ["-note \"Feedback\" {", "+note \"Loop\" {"]);
    let place = place(BLOCKS);
    let mut editor = open(&place);
    refused(&mut editor, "error]: ", |editor| {
        editor.choose(editor.center("rate"), "Rename");
        editor.write("err");
        editor.key(Modifiers::NONE, Key::Enter);
    });
}

/// Runs the graph `mine`.
const SCENARIO: &str = r#"nodeflight-scenario version=1
project "../bench-lib.nfproj"
catalog "../catalog"
test "mine"
duration 1.0
schedule loop frequency=1000 priority=4
stimulus "in" {
    constant 1.0
}
record "rate.out" "err.out"
"#;

#[test]
fn a_rename_names_the_scenarios_with_the_old_name() {
    const TITLE: &str = "Scenarios with old name, not changed";
    let place = place(BLOCKS);
    let scenarios = [
        ("scenarios/mine.nfscen", SCENARIO.to_owned()),
        ("scenarios/open.nfscen", format!("{SCENARIO}check {{\n")),
    ];
    std::fs::create_dir(place.path("scenarios")).expect("directory is new");
    for (path, text) in &scenarios {
        std::fs::write(place.path(path), text).expect("file is writable");
    }
    let mut editor = open(&place);
    let message = |label: &str| {
        format!(
            "{label}\n{TITLE}: scenarios/mine.nfscen\n\
             Scenarios not checked, errors in file: scenarios/open.nfscen"
        )
    };
    let count = |editor: &Editor| {
        let messages = editor.harness.query_all_by_label_contains(TITLE);
        messages.count()
    };
    // In the graph.
    editor.click_at(editor.center("rate"));
    editor.key(Modifiers::NONE, Key::F2);
    editor.write("speed");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    // The search runs beside the window.
    editor.wait_for(&message("Rename rate to speed"));
    assert_eq!(count(&editor), 1);
    // The message stays with other edits, and goes with its step.
    editor.wait(10.0);
    assert_eq!(count(&editor), 1);
    editor.undo();
    editor.settle();
    assert!(editor.has("rate"));
    assert_eq!(count(&editor), 0);
    editor.redo();
    editor.settle();
    assert_eq!(count(&editor), 0);
    // In the inspector.
    editor.select("err");
    editor.enter("Name", "error");
    editor.settle();
    // The search runs beside the window.
    editor.wait_for(&message("Rename err to error"));
    assert_eq!(count(&editor), 1);
    // No scenario has the name.
    editor.undo();
    editor.select("int");
    editor.enter("Name", "sum");
    editor.settle();
    assert!(editor.has("sum"));
    assert_eq!(count(&editor), 0);
    editor.save();
    for (path, text) in scenarios {
        assert_eq!(place.read(path), text);
    }
}

#[test]
fn a_block_turns_and_changes_its_size() {
    for (key, orientation) in [(Key::R, "down"), (Key::F, "left")] {
        let lines = changed(BLOCKS, |editor| {
            editor.click_at(editor.center("test"));
            editor.key(Modifiers::NONE, key);
            editor.settle();
        });
        let end = format!("orient={orientation}");
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].starts_with("+at ") && lines[1].ends_with(&end));
    }
    let lines = changed(BLOCKS, |editor| {
        editor.click_at(editor.center("test"));
        let corner = editor.harness.get_by_label("test").rect().max;
        editor.drag_at(corner, corner + vec2(40.0, 30.0));
    });
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("+size "), "{lines:?}");
}

/// Shows the panel, which is behind another one at first.
fn show_catalog(editor: &mut Editor) {
    let empty = at(editor, 100.0, 280.0);
    editor.choose(empty, "Add block from catalog");
    editor.steps(5);
    assert!(editor.has("Search catalog"));
}

fn search(editor: &mut Editor, text: &str) {
    editor.click("Search catalog");
    editor.write(text);
}

#[test]
fn the_catalog_lists_what_a_graph_can_have() {
    let place = place(BLOCKS);
    let mut editor = open(&place);
    show_catalog(&mut editor);
    assert!(editor.has("Modules"));
    search(&mut editor, "mul");
    assert!(editor.has("Block mul_f") && !editor.has("Block sub_f"));
    search(&mut editor, "wave/low");
    assert!(editor.has("Library wave") && editor.has("Block wave/lowpass1"));
    search(&mut editor, "nothing like this");
    assert!(editor.has("No match"));
    // The keys for a text belong to the field.
    editor.drag("test", vec2(0.0, 30.0));
    search(&mut editor, "mul");
    editor.undo();
    assert!(editor.is_enabled("Undo"));
    // They belong to the graph again after a drag there.
    editor.drag("test", vec2(0.0, 30.0));
    editor.undo();
    editor.undo();
    assert!(!editor.is_enabled("Undo"));
}

#[test]
fn a_double_click_adds_a_block_with_a_free_name() {
    let lines = changed(BLOCKS, |editor| {
        show_catalog(editor);
        search(editor, "mul_f");
        editor.double_click("Block mul_f");
        assert!(editor.has("mul_f"));
        // The new block is selected.
        assert_eq!(editor.value("Name"), "mul_f");
    });
    let place = lines.iter().find(|line| line.starts_with("+at"));
    let place = place.expect("block has a place");
    assert_eq!(
        lines,
        [
            "+block mul_f module=mul_f {",
            place,
            // The only schedule of the graph.
            "+arg schedule=loop",
            "+}",
        ]
    );
}

#[test]
fn a_block_is_dragged_from_the_catalog() {
    let lines = changed(BLOCKS, |editor| {
        show_catalog(editor);
        search(editor, "wave/lowpass1");
        let end = at(editor, 150.0, 220.0);
        editor.drag_at(editor.center("Block wave/lowpass1"), end);
        assert!(editor.has("lowpass1"));
        let center = editor.center("lowpass1");
        assert!((center - end).length() < 12.0, "{center} {end}");
    });
    assert_eq!(lines[0], "+block lowpass1 graph=\"wave/lowpass1\" {");
}

/// A graph that would make the open graph contain itself has the reason beside it.
#[test]
fn the_catalog_dims_the_graphs_that_contain_the_open_one() {
    let place = place(EMPTY);
    let listed = format!("graph mine \"{PATH}\"");
    let more = format!(
        "{listed}\ngraph far \"far.nfgraph\"\ngraph near \"near.nfgraph\"\ngraph other \"other.nfgraph\""
    );
    place.edit(support::PROJECT, &listed, &more);
    let instance = |name: &str, block: &str| {
        let text = format!("nodeflight-graph version=1\nschedule loop\n{block}\n");
        std::fs::write(place.path(&format!("{name}.nfgraph")), text).expect("file is writable");
    };
    instance("near", "block m graph=mine { at 0 0; }");
    instance("far", "block n graph=near { at 0 0; }");
    instance("other", "");
    let mut editor = open(&place);
    show_catalog(&mut editor);
    for (search_text, entry, reason) in [
        ("mine", "mine", "Not available: is the open graph"),
        (
            "near",
            "near",
            "Not available: contains the open graph mine",
        ),
        ("far", "far", "Not available: contains the open graph mine"),
    ] {
        search(&mut editor, search_text);
        let name = format!("Block {entry}, {reason}");
        assert!(editor.has(reason), "text of {entry} is visible");
        assert!(!editor.is_enabled(&name) && !editor.has(&format!("Block {entry}")));
        editor.double_click(&name);
        let end = at(&editor, 150.0, 220.0);
        let start = editor.center(&name);
        editor.drag_at(start, end);
        // Neither the keyboard nor a screen reader gets further.
        let node = editor.harness.get_by_label(&name);
        node.focus();
        node.click_accesskit();
        editor.key(Modifiers::NONE, Key::Enter);
        assert!(!editor.is_enabled("Undo"), "{entry}");
    }
    search(&mut editor, "other");
    assert!(!editor.has_part("the open graph"));
    editor.double_click("Block other");
    assert!(editor.is_enabled("Undo"));
    // `far` can have further instances of `near`.
    editor.click("Project");
    editor.click("Graph far");
    editor.settle();
    editor.click("Catalog");
    editor.click("Search catalog");
    editor.write("near");
    assert!(editor.has("Block near"));
}

/// The problems name what the block misses, and the graph can be saved and opened.
#[test]
fn an_unfinished_block_can_be_saved() {
    let two = BLOCKS.replace("schedule loop\n", "schedule loop\nschedule slow\n");
    let place = place(&two);
    let mut editor = open(&place);
    show_catalog(&mut editor);
    search(&mut editor, "print_f");
    editor.double_click("Block print_f");
    assert!(editor.has_part("of print_f"));
    editor.save();
    assert!(!editor.has_part("Unsaved changes"));
    assert!(place.read(PATH).contains("block print_f module=print_f {"));
    drop(editor);
    let mut editor = open(&place);
    assert!(editor.has("print_f"));
    editor.drag("print_f", vec2(0.0, 30.0));
    assert!(editor.is_enabled("Undo"));
}

const OTHER: &str =
    r#"[{"op": "move_block", "in": "mine.nfgraph", "name": "test", "at": [420, 260]}]"#;

type Step<'a> = &'a dyn Fn(&mut Editor);

/// Changes the graph between the start and the end of an action of the user, and
/// checks that the action has no effect.
fn interrupted(begin: Step<'_>, end: Step<'_>) -> Editor {
    let place = place(BLOCKS);
    let mut editor = open(&place);
    show_catalog(&mut editor);
    search(&mut editor, "mul_f");
    begin(&mut editor);
    editor.apply(OTHER);
    end(&mut editor);
    editor.settle();
    editor.save();
    let expected = BLOCKS.replace("at 420 200", "at 420 260");
    assert_eq!(place.read(PATH), expected);
    editor
}

#[test]
fn an_action_in_an_outdated_view_changes_nothing() {
    let conflict = "[conflict error]: Changed file mine.nfgraph";
    let menu = interrupted(&|editor| editor.menu(editor.center("rate")), &|editor| {
        editor.press("Delete rate");
    });
    assert!(menu.has_part(conflict));
    let field = interrupted(
        &|editor| {
            editor.choose(editor.center("rate"), "Rename");
            editor.write("speed");
        },
        &|editor| editor.key(Modifiers::NONE, Key::Enter),
    );
    assert!(field.has_part(conflict));
    let addition = interrupted(
        &|editor| editor.grab_at(editor.center("Block mul_f"), at(editor, 150.0, 220.0)),
        &|editor| editor.release(at(editor, 150.0, 220.0)),
    );
    assert!(addition.has_part(conflict));
    // The drag of a wire ends with the change.
    let wire = interrupted(
        &|editor| editor.grab_at(editor.center("err: out"), editor.center("rate: b")),
        &|editor| editor.release(editor.center("rate: b")),
    );
    assert!(!wire.has_part("[conflict error]"));
}

#[test]
fn a_read_only_graph_refuses_every_change_with_one_message() {
    let place = place(BLOCKS);
    let mut editor = place.open();
    editor.double_click("lp");
    let library = "lib/nf-wave/lowpass1.nfgraph";
    let before = place.read(library);
    let reason = "[access error]: Cannot edit graph of library";
    let mut check = |action: Step<'_>| {
        refused(&mut editor, reason, action);
        editor.press("Dismiss");
        assert!(!editor.has_part(reason));
    };
    check(&|editor| editor.drag("err", vec2(0.0, 60.0)));
    check(&|editor| editor.choose(editor.center("err"), "Delete err"));
    check(&|editor| editor.choose(editor.center("err"), "Rename"));
    check(&|editor| editor.choose(editor.center("err"), "Rotate"));
    check(&|editor| editor.choose(editor.center("rate: a"), "Port on side top"));
    check(&|editor| {
        let wire = at(editor, 370.0, 130.0);
        editor.choose(wire, "Route automatically");
    });
    check(&|editor| {
        editor.click_at(editor.center("err"));
        editor.key(Modifiers::NONE, Key::Delete);
    });
    check(&|editor| {
        let start = editor.center("rate: a");
        editor.drag_at(start, start + vec2(0.0, 150.0));
    });
    check(&|editor| {
        show_catalog(editor);
        search(editor, "mul_f");
        editor.double_click("Block mul_f");
    });
    check(&|editor| {
        let end = at(editor, 150.0, 220.0);
        editor.drag_at(editor.center("Block mul_f"), end);
    });
    assert_eq!(place.read(library), before);
}

#[test]
fn lowpass1_is_built_with_the_pointer() {
    let place = place(EMPTY);
    let mut editor = open(&place);
    show_catalog(&mut editor);
    for (module, name, x, y) in [
        ("sub_f", "err", 100, 50),
        ("mul_f", "rate", 260, 50),
        ("int_f", "int", 420, 50),
    ] {
        search(&mut editor, module);
        let below = at(&editor, x as f32 + 40.0, 220.0);
        editor.drag_at(editor.center(&format!("Block {module}")), below);
        editor.click_at(editor.center(module));
        editor.key(Modifiers::NONE, Key::F2);
        editor.write(name);
        editor.key(Modifiers::NONE, Key::Enter);
        editor.settle();
        let corner = editor.harness.get_by_label(name).rect().min;
        let offset = at(&editor, x as f32, y as f32) - corner;
        editor.drag(name, offset);
    }
    for (from, to) in [
        ("in: in", "err: pos"),
        ("err: out", "rate: a"),
        ("rate: out", "int: in"),
        ("int: out", "out: out"),
        ("int: out", "err: neg"),
    ] {
        editor.drag_at(editor.center(from), editor.center(to));
    }
    // The symbol puts the end below. The feedback runs from (496, 70) over (496, 106)
    // and (120, 106) by itself.
    let ends = (at(&editor, 496.0, 90.0), at(&editor, 580.0, 90.0));
    editor.drag_at(ends.0, ends.1);
    let ends = (at(&editor, 370.0, 106.0), at(&editor, 370.0, 160.0));
    editor.grab_at(ends.0, ends.1);
    let end = at(&editor, 370.0, 134.0);
    editor.pointer(end);
    editor.release(end);
    editor.save();
    // An argument is not set with the pointer.
    let library = place.read("lib/nf-wave/lowpass1.nfgraph");
    let is_drawn = |line: &&str| !line.contains("//") && !line.contains("param=");
    let blocks = |text: &str| -> Vec<String> {
        let lines = text.lines().skip_while(|line| !line.starts_with("block"));
        lines.filter(is_drawn).map(str::to_owned).collect()
    };
    let built = place.read(PATH);
    assert_eq!(blocks(&built), blocks(&library));
    assert!(built.contains("outport out from=\"int.out\" {"));
    while editor.is_enabled("Undo") {
        editor.undo();
    }
    editor.save();
    assert_eq!(place.read(PATH), EMPTY);
}
