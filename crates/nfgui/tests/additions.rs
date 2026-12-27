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

//! Question about blocks of modules with a warning, and their marks.

mod support;

use eframe::egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use support::common::{arming, flat};
use support::{Editor, Place};

const TOP: &str = "top.nfgraph";
const TITLE: &str = "Add blocks with a warning?";
const WARNING: &str = "Permit without an arming sequence";

const FULL_WARNING: &str = "Permit without an arming sequence: motors and other outputs can start as soon as the netlist is loaded.";

const PART: &str = "schedule run
block always module=arming_always { at 0 0; arg schedule=run; }
block again module=arming_always { at 0 100; arg schedule=run; }
";
const OUTER: &str = "schedule run
block in graph=part { at 0 0; arg run=run; }
";
/// Blocks that the project has before a test.
const BLOCKS: &str = "block own module=arming_always { at 0 400; arg schedule=fast; }
block m module=motor { at 200 400; arg schedule=fast; input armed from=\"own.out\"; }
block inside graph=part { at 400 400; arg run=fast; }
";

fn place() -> Place {
    let graphs = [("part", PART), ("outer", OUTER)];
    Place::with(&arming::project(
        &format!("{}{BLOCKS}", arming::GATE),
        &graphs,
    ))
}

fn open(place: &Place) -> Editor {
    place.start(Some(&place.path(flat::NAME)))
}

fn is_asking(editor: &Editor) -> bool {
    editor.has_part(TITLE)
}

fn show_catalog(editor: &mut Editor, search: &str) {
    let gate = editor.center("gate");
    editor.choose(gate + vec2(0.0, 80.0), "Add block from catalog");
    editor.steps(5);
    editor.click("Search catalog");
    editor.write(search);
}

/// Checks one way in: the action asks, a cancel leaves no trace, and the same action
/// again adds the block, selects it and is one step.
#[track_caller]
fn added(name: &str, listed: &str, action: impl Fn(&mut Editor)) -> Editor {
    let place = place();
    let mut editor = open(&place);
    let before = place.read(TOP);
    for end in ["Escape", "Enter", "Cancel"] {
        action(&mut editor);
        assert!(is_asking(&editor), "{name} {end}");
        assert!(editor.has(listed), "{listed}");
        assert!(editor.has_part(WARNING));
        assert!(!editor.has(name) && !editor.is_enabled("Undo"));
        match end {
            "Escape" => editor.key(Modifiers::NONE, Key::Escape),
            // The button for a cancel has the focus.
            "Enter" => editor.key(Modifiers::NONE, Key::Enter),
            _ => editor.click(end),
        }
        editor.settle();
        assert!(!is_asking(&editor), "{end}");
        assert!(!editor.has(name) && !editor.is_enabled("Undo"), "{end}");
        assert!(!editor.has_part("error]"));
    }
    action(&mut editor);
    editor.click("Add");
    editor.settle();
    assert!(!is_asking(&editor));
    assert_eq!(editor.value("Name"), name);
    editor.save();
    assert_ne!(place.read(TOP), before);
    editor.undo();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(place.read(TOP), before);
    editor.redo();
    assert!(!is_asking(&editor) && editor.has(name));
    editor
}

#[test]
fn every_way_in_asks() {
    let always = "Block arming_always, dangerous";
    let new = "- arming_always in top.nfgraph";
    added("arming_always", new, |editor| {
        show_catalog(editor, "arming_always");
        editor.double_click(always);
    });
    added("arming_always", new, |editor| {
        show_catalog(editor, "arming_always");
        let end = editor.center("gate") + vec2(0.0, 120.0);
        editor.drag_at(editor.center(always), end);
    });
    added("own_2", "- own_2 in top.nfgraph", |editor| {
        editor.select("own");
        editor.key(Modifiers::COMMAND, Key::D);
        editor.settle();
    });
    added("own_2", "- own_2 in top.nfgraph", |editor| {
        editor.select("own");
        let text = editor.copy().expect("block is copied");
        editor.paste(&text);
    });
    // At any depth. Blocks with the same warning have it once.
    let editor = added("outer", "- outer/in/always in top.nfgraph", |editor| {
        show_catalog(editor, "outer");
        editor.double_click("Block outer, dangerous");
        assert!(editor.has("- outer/in/again in top.nfgraph"));
        let found = editor.harness.get_all_by_label(FULL_WARNING);
        assert_eq!(found.count(), 1);
    });
    drop(editor);
}

#[test]
fn a_warning_without_the_class_is_asked_about() {
    let place = place();
    let mut editor = open(&place);
    show_catalog(&mut editor, "notice");
    editor.double_click("Block notice");
    assert!(is_asking(&editor) && editor.has("Needs a \"cooled\" board."));
    editor.click("Add");
    editor.settle();
    // The inspector shows the text without the sign.
    assert!(editor.has("Needs a \"cooled\" board."));
}

#[test]
fn a_cut_and_a_subsystem_do_not_ask_and_a_paste_brings_the_wires_back() {
    let place = place();
    let mut editor = open(&place);
    editor.select("own");
    let text = editor.clipboard(|harness| harness.event(eframe::egui::Event::Cut));
    let text = text.expect("block is cut");
    assert!(!is_asking(&editor) && !editor.has("own"));
    editor.paste(&text);
    assert!(is_asking(&editor));
    assert!(!editor.has_part("Added 1 item"));
    editor.click("Add");
    editor.settle();
    assert!(editor.has("own") && !editor.has_part("error]"));
    editor.save();
    assert!(place.read(TOP).contains("own.out"));

    editor.select("own");
    editor.choose(editor.center("own"), "Create subsystem");
    editor.write("sub");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(!is_asking(&editor));
    assert_eq!(editor.value("Name"), "sub");
}

fn duplicate(editor: &mut Editor, block: &str) {
    editor.select(block);
    editor.key(Modifiers::COMMAND, Key::D);
    editor.settle();
    assert!(is_asking(editor));
}

/// The selection follows an edit of the user, and one without confirmation is none.
#[test]
fn a_cancel_leaves_the_selection_to_the_user() {
    let place = place();
    let mut editor = open(&place);
    duplicate(&mut editor, "own");
    editor.click("Cancel");
    editor.settle();
    editor.apply(
        r#"[{"op": "add_block", "in": "top.nfgraph", "name": "own_2", "module": "motor", "at": [600, 600]}]"#,
    );
    editor.settle();
    assert!(editor.has("own_2"));
    assert_eq!(editor.value("Name"), "own");
}

#[test]
fn a_change_of_the_project_during_the_question_is_a_conflict() {
    let place = place();
    let mut editor = open(&place);
    duplicate(&mut editor, "own");
    editor
        .apply(r#"[{"op": "move_block", "in": "top.nfgraph", "name": "gate", "at": [210, 210]}]"#);
    editor.click("Add");
    editor.settle();
    assert!(!is_asking(&editor) && !editor.has("own_2"));
    assert!(editor.has_part("[conflict error]: Changed file top.nfgraph"));
}

/// The files of the edit are the same, and a graph further down has changed.
#[test]
fn another_list_is_a_new_question() {
    let place = place();
    // The edit depends on the graphs of the blocks that are there.
    let inside = "block inside graph=part { at 400 400; arg run=fast; }";
    place.edit(TOP, inside, "");
    let mut editor = open(&place);
    show_catalog(&mut editor, "outer");
    editor.double_click("Block outer, dangerous");
    let again = "- outer/in/again in top.nfgraph";
    assert!(is_asking(&editor) && editor.has(again));
    editor.apply(r#"[{"op": "remove_block", "in": "part", "name": "again"}]"#);
    editor.click("Add");
    editor.settle();
    assert!(is_asking(&editor), "asks again");
    assert!(!editor.has(again) && editor.has("- outer/in/always in top.nfgraph"));
    editor.click("Add");
    editor.settle();
    assert!(!is_asking(&editor));
    assert_eq!(editor.value("Name"), "outer");
}

/// Nobody is there to answer.
#[test]
fn commands_without_a_widget_are_refused() {
    let place = place();
    let mut editor = open(&place);
    let batch = r#"[{"op": "add_block", "in": "top.nfgraph", "name": "n", "module": "notice", "at": [0, 0]}]"#;
    let batch = nf_app::command::from_json(batch).expect("commands are valid");
    let app = editor.harness.state_mut();
    let error = app.apply("Other", &batch, 0.0).expect_err("adds a block");
    assert!(error.starts_with("[confirmation error]"), "{error}");
    editor.settle();
    assert!(!is_asking(&editor));
}

#[test]
fn dangerous_blocks_have_marks() {
    let place = place();
    let mut editor = open(&place);
    assert!(editor.has("permit to arm") && editor.has("dangerous block"));
    show_catalog(&mut editor, "");
    // The class counts without a warning, and a warning without the class does not.
    for name in ["Block experiment, dangerous", "Block notice", "Block motor"] {
        editor.reveal(name);
    }
    editor.reveal("Block arming_always, dangerous");
    editor.pointer(editor.center("Block arming_always, dangerous"));
    editor.wait(1.0);
    assert!(editor.has_part(WARNING));
    editor.select("inside");
    // The inspector names the blocks in the instance.
    assert!(editor.has_part("always (arming_always): Permit without"));
    editor.pointer(editor.center("inside") + vec2(0.0, 3.0));
    editor.wait(1.0);
    let mut found = editor
        .harness
        .get_all_by_label_contains("inside: graph part");
    assert!(found.any(|node| {
        let label = node.accesskit_node().label().unwrap_or_default();
        label.starts_with("again (arming_always): Permit")
    }));
    drop(found);
    editor.select("gate");
    assert!(!editor.has_part("always (arming_always)"));
}

/// As for every wire between other types, the port is no target.
#[test]
fn a_bool_does_not_go_to_an_input_for_a_permit() {
    let place = place();
    let wire = "; input armed from=\"own.out\"; }";
    place.edit(TOP, wire, "; }");
    let mut editor = open(&place);
    let (start, end) = (editor.center("switch: high"), editor.center("m: armed"));
    editor.drag_at(start, end);
    assert!(!editor.is_enabled("Undo") && !editor.has("Dismiss"));
    let start = editor.center("gate: out");
    editor.drag_at(start, end);
    assert!(editor.is_enabled("Undo"));
    editor.undo();
    // Other commands can make the wire, and the panel Problems names the way out.
    editor.apply(
        r#"[{"op": "connect", "in": "top.nfgraph", "block": "m", "input": "armed", "from": "switch.high"}]"#,
    );
    editor.settle();
    assert!(editor.has_part("arming_gate"));
}
