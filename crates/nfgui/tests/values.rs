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

//! Values of the variables files that follow blocks through the clipboard, in the editor
//! without a display.

mod support;

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, Pos2, vec2};
use egui_kittest::kittest::Queryable;
use support::{Editor, PROJECT, Place, TOP, changes, common::projects};

const VALUES: &str = "variables.nfvars";
const OTHER_VALUE: &str = r#"[{"op": "set_value", "name": "gen/amp", "value": 0.5}]"#;

/// Project whose low-pass has another gain than the default.
fn tuned() -> Place {
    let place = Place::new();
    place.edit(VALUES, "\"lp/gain\" 10.0", "\"lp/gain\" 25.0");
    place
}

/// Returns a place of the canvas without an item.
fn empty(editor: &Editor) -> Pos2 {
    editor.center("slow_src") + vec2(200.0, 0.0)
}

fn cut(editor: &mut Editor) -> String {
    let text = editor.clipboard(|harness| harness.event(Event::Cut));
    text.expect("blocks are cut")
}

#[test]
fn a_cut_and_a_paste_keep_a_tuned_value() {
    let place = tuned();
    let before = place.read(VALUES);
    let mut editor = place.open();
    editor.select("lp");
    let text = cut(&mut editor);
    editor.settle();
    assert!(!editor.has("lp"));
    editor.pointer(empty(&editor));
    editor.paste(&text);
    assert!(editor.has("lp") && !editor.has_part("Values not"));
    editor.save();
    assert_eq!(place.read(VALUES), before);
    // One step of undo each.
    editor.press("Undo");
    editor.settle();
    editor.save();
    let lines = changes(&before, &place.read(VALUES));
    assert_eq!(lines, ["-value \"lp/gain\" 25.0"]);
    editor.press("Undo");
    editor.settle();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(place.read(VALUES), before);
}

#[test]
fn a_duplicate_has_the_value_of_its_original() {
    let place = tuned();
    let before = place.read(VALUES);
    let mut editor = place.open();
    editor.select("lp");
    editor.key(Modifiers::COMMAND, Key::D);
    editor.settle();
    assert!(editor.has("lp_2"));
    editor.save();
    let lines = changes(&before, &place.read(VALUES));
    assert_eq!(lines, ["+value \"lp_2/gain\" 25.0"]);
    editor.press("Undo");
    editor.settle();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(place.read(VALUES), before);
}

#[test]
fn a_value_goes_to_another_project() {
    let place = tuned();
    let mut editor = place.open();
    editor.select_all(&["gen", "lp"]);
    let text = editor.copy().expect("blocks are copied");
    let other = Place::with(&projects::servo_wave());
    let mut second = other.start(Some(&other.path("servo-wave.nfproj")));
    let free = second.center("servo_1") + vec2(0.0, 80.0);
    second.pointer(free);
    second.paste(&text);
    assert!(second.has("gen_2") && second.has("lp"));
    second.save();
    let values = other.read(VALUES);
    assert!(values.contains("value \"lp/gain\" 25.0\n"), "{values}");
    assert!(values.contains("value \"gen_2/amp\" 1.0\n"), "{values}");
}

#[test]
fn a_value_that_is_not_set_is_named_until_the_user_has_read_it() {
    let place = tuned();
    let mut editor = place.open();
    editor.select("lp");
    let text = editor.copy().expect("block is copied");
    editor.pointer(empty(&editor));
    editor.paste(&text.replace("25.0 type", "900.0 type"));
    editor.wait(30.0);
    assert!(editor.has("lp_2"));
    assert!(editor.has_part("Values not set: lp_2/gain 900.0 (outside limits)"));
}

/// The loss belongs to the step of the paste, also with other steps after it.
#[test]
fn a_value_that_is_not_set_is_named_until_its_paste_is_undone() {
    let place = tuned();
    let mut editor = place.open();
    editor.select("lp");
    let text = editor.copy().expect("block is copied");
    let text = text.replace("25.0 type", "900.0 type");
    let message = "Values not set: lp_2/gain 900.0 (outside limits)";
    let free = empty(&editor);
    editor.pointer(free);
    editor.paste(&text);
    assert!(editor.has_part(message));
    editor.undo();
    editor.settle();
    assert!(!editor.has("lp_2") && !editor.has_part(message));
    // The step comes back, not the message.
    editor.redo();
    editor.settle();
    assert!(editor.has("lp_2") && !editor.has_part(message));
    editor.undo();
    editor.settle();

    editor.pointer(free);
    editor.paste(&text);
    editor.apply(OTHER_VALUE);
    editor.settle();
    assert!(editor.has_part(message));
    editor.undo();
    editor.settle();
    assert!(editor.has("lp_2") && editor.has_part(message));
    editor.undo();
    editor.settle();
    assert!(!editor.has("lp_2") && !editor.has_part(message));
}

#[test]
fn a_cut_names_the_values_that_differ_between_the_instances() {
    let place = tuned();
    let graph = "nodeflight-graph version=1\nschedule loop\nblock f graph=\"wave/lowpass1\" { at 0 0; arg loop=loop; }\n";
    std::fs::write(place.path("pair.nfgraph"), graph).expect("file is writable");
    let library = "library wave path";
    let listed = format!("graph pair \"pair.nfgraph\"\n{library}");
    place.edit(PROJECT, library, &listed);
    let instance = |name: &str, y: i32| {
        format!("block {name} graph=\"pair\" {{ at 600 {y}; arg loop=slow; }}\n")
    };
    let block = "block lp graph";
    let blocks = format!("{}{}{block}", instance("a", 0), instance("b", 100));
    place.edit(TOP, block, &blocks);
    let line = "value \"gen/amp\"";
    let values = format!("value \"a/f/gain\" 20.0\n{line}");
    place.edit(VALUES, line, &values);
    let mut editor = place.open();
    editor.click("Graph pair");
    editor.settle();
    let message = "Values not copied, different between instances: f/gain";
    editor.select("f");
    editor.key(Modifiers::COMMAND, Key::D);
    editor.settle();
    assert!(editor.has(&format!("Added 1 item\n{message}")));
    editor.select("f");
    cut(&mut editor);
    editor.wait(30.0);
    assert!(editor.has(&format!("Cut 1 item\n{message}")));
}

#[test]
fn a_changed_variables_file_is_respected() {
    let place = tuned();
    let mut editor = place.open();
    editor.select("lp");
    let text = editor.copy().expect("block is copied");

    // Nothing overwrites a change on the disk that the window has not read.
    place.edit(VALUES, "\"gen/amp\" 1.0", "\"gen/amp\" 2.0");
    let changed = place.read(VALUES);
    editor.pointer(empty(&editor));
    editor.paste(&text);
    editor.save();
    assert!(editor.has("Files changed on disk"));
    assert_eq!(place.read(VALUES), changed);
    editor.press("Reload");
    editor.settle();
    assert!(!editor.has("lp_2"));
    editor.pointer(empty(&editor));
    editor.paste(&text);
    editor.save();
    let values = place.read(VALUES);
    for line in ["value \"gen/amp\" 2.0\n", "value \"lp_2/gain\" 25.0\n"] {
        assert!(values.contains(line), "{values}");
    }

    // The place of the paste belongs to a state before the change.
    editor.click("Menu");
    let entry = editor.harness.get_by_role_and_label(Role::Button, "Paste");
    entry.click();
    editor.steps(1);
    let commands = nf_app::command::from_json(OTHER_VALUE).expect("command is valid");
    let app = editor.harness.state_mut();
    app.apply("Other", &commands, 0.0).expect("command applies");
    editor.paste(&text);
    assert!(!editor.has("lp_3"));
    assert!(editor.has_part("[conflict error]: Changed file variables.nfvars"));
}
