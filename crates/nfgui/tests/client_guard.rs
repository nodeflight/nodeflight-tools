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

//! Actions of the user just after a change by an AI client, in the editor without a display.

mod support;

#[path = "support/ai.rs"]
mod ai;

use eframe::egui::{Event, Key, Modifiers, ViewportId, vec2};
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use support::{Editor, Place, TOP};

use ai::client::Client;
use ai::items::{PROJECT, free, let_go, place};

const NAME: &str = "Name of the project";
const REMOVE: &str = "Remove param level";
const PROJECT_CHANGED: &str = "[conflict error]: Changed project, not applied: ";
const SELECTION_CHANGED: &str = "[conflict error]: Changed selection, not applied: ";

fn open() -> (Place, Editor, Client) {
    let place = place();
    let mut editor = place.start(Some(&place.path(PROJECT)));
    editor.harness.set_size(vec2(1500.0, 1300.0));
    editor.settle();
    let client = ai::admit(&mut editor, "Edit");
    (place, editor, client)
}

/// Lets the client select a block. The next frame is the first one that shows it.
fn show(editor: &mut Editor, client: &Client, block: &str) {
    let revision = json!({TOP: ai::revision(client, TOP)});
    let items = json!([{"block": block}]);
    let arguments = json!({"graph": TOP, "items": items, "revision": revision});
    let answer = ai::call_with(editor, client, "show", &arguments, |editor| editor.steps(1));
    answer.expect("server answers").expect("block is there");
}

/// Lets the client move a block.
fn edit(editor: &mut Editor, client: &Client, x: i32) {
    let commands =
        format!(r#"[{{"op": "move_block", "in": "{TOP}", "name": "decim", "at": [{x}, 360]}}]"#);
    let arguments = ai::batch(client, &[TOP], &commands);
    ai::edit_with(editor, client, &arguments, |editor| editor.steps(1));
}

fn is_refused(editor: &Editor, start: &str) -> bool {
    editor.has_part(start)
}

/// Closes every message.
fn dismiss(editor: &mut Editor) {
    while editor.has("Dismiss") {
        ai::items::click_last(editor, "Dismiss");
    }
}

fn step_count(client: &Client) -> usize {
    let steps = client.json("get_steps", &json!({}));
    steps["undo"].as_array().expect("steps are a list").len()
}

fn text(client: &Client) -> String {
    let answer = client.call("read_file", &json!({"path": TOP}));
    answer.expect("server answers").expect("file is readable")
}

#[test]
fn keys_after_a_changed_selection() {
    let (_place, mut editor, client) = open();
    editor.select("gen");
    let copied = editor.copy().expect("block is copied");
    let key = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let press = |editor: &mut Editor, event: &Event| {
        let mut events = vec![event.clone()];
        let mut release = event.clone();
        if let Event::Key { pressed, .. } = &mut release {
            *pressed = false;
            events.push(release);
        }
        editor.harness.input_mut().events.extend(events);
        editor.steps(1);
    };
    let none = Modifiers::NONE;
    let cases = [
        (key(Key::Delete, none), "Delete servo_1"),
        (key(Key::Backspace, none), "Delete servo_1"),
        (key(Key::R, none), "Rotate"),
        (key(Key::F, none), "Flip"),
        (key(Key::F2, none), "Rename"),
        (key(Key::D, Modifiers::COMMAND), "Duplicate"),
        (key(Key::A, Modifiers::COMMAND), "Select all"),
        (Event::Cut, "Cut"),
        (Event::Paste(copied), "Paste"),
    ];
    for (event, action) in cases {
        println!("{event:?}");
        ai::notice(&mut editor);
        let place = free(&editor);
        editor.click_at(place);
        editor.select("gen");
        editor.pointer(place);
        let before = text(&client);
        show(&mut editor, &client, "servo_1");
        editor.wait(0.1);
        press(&mut editor, &event);
        assert!(is_refused(&editor, &format!("{SELECTION_CHANGED}{action}")));
        editor.steps(3);
        assert_eq!(text(&client), before);
        assert!(!editor.is_enabled("Undo"));
        let selection = client.json("get_view", &json!({}))["active"]["selection"].clone();
        assert_eq!(selection, json!([{"block": "servo_1"}]));
        dismiss(&mut editor);

        // The user has seen the item by now.
        editor.pointer(place);
        ai::notice(&mut editor);
        press(&mut editor, &event);
        editor.steps(3);
        assert!(!editor.has_part("[conflict error]"));
        match action {
            "Select all" => {
                let view = client.json("get_view", &json!({}));
                let selection = view["active"]["selection"].as_array().cloned();
                assert!(selection.expect("selection is a list").len() > 3);
            }
            "Rename" => {
                editor.write("tail");
                editor.key(Modifiers::NONE, Key::Enter);
                assert!(text(&client).contains("block tail "));
                editor.undo();
            }
            _ => {
                editor.settle();
                assert!(editor.is_enabled("Undo"));
                let is_there = text(&client).contains("block servo_1 ");
                assert_eq!(is_there, !action.starts_with("Delete") && action != "Cut");
                assert!(text(&client).contains("block gen "));
                editor.undo();
            }
        }
        editor.settle();
        assert_eq!(text(&client), before);
    }
}

/// A copy changes nothing, and an undo does not depend on the selection.
#[test]
fn other_keys_after_a_changed_selection() {
    let (_place, mut editor, client) = open();
    editor.drag("gen", vec2(-20.0, 40.0));
    let place = free(&editor);
    editor.pointer(place);
    show(&mut editor, &client, "servo_1");
    editor.wait(0.1);
    let copied = editor.copy().expect("block is copied");
    assert!(copied.contains("servo_1"));
    show(&mut editor, &client, "gen");
    editor.wait(0.1);
    editor.undo();
    editor.settle();
    assert!(!editor.is_enabled("Undo") && !editor.has_part("[conflict error]"));

    // The same selection again is no change for the keys.
    show(&mut editor, &client, "gen");
    ai::notice(&mut editor);
    show(&mut editor, &client, "gen");
    editor.wait(0.1);
    editor.key(Modifiers::NONE, Key::Delete);
    editor.settle();
    assert!(!editor.has("gen") && !editor.has_part("[conflict error]"));
}

#[test]
fn an_undo_and_a_save_after_an_edit() {
    let (place, mut editor, client) = open();
    let on_disk = place.read(TOP);
    let check = |editor: &mut Editor, is_late: bool, steps: usize| {
        editor.undo();
        editor.save();
        for action in ["Undo", "Save"] {
            let refused = is_refused(editor, &format!("{PROJECT_CHANGED}{action}"));
            assert_eq!(refused, !is_late, "{action}");
        }
        dismiss(editor);
        assert_eq!(step_count(&client), steps);
        assert_eq!(place.read(TOP) == on_disk, !is_late);
    };
    edit(&mut editor, &client, 60);
    editor.wait(0.1);
    check(&mut editor, false, 1);
    // The time begins again with the second edit.
    editor.wait(0.1);
    edit(&mut editor, &client, 80);
    editor.wait(0.35);
    check(&mut editor, false, 2);
    ai::notice(&mut editor);
    check(&mut editor, true, 1);
}

/// The button is down since before the edit, or since the guard time.
#[test]
fn a_held_button_extends_the_time() {
    let (_place, mut editor, client) = open();
    edit(&mut editor, &client, 60);
    let button = editor.center("Undo");
    for is_first in [true, false] {
        ai::notice(&mut editor);
        let steps = step_count(&client);
        editor.pointer(button);
        if is_first {
            editor.button(button, true, Modifiers::NONE);
            edit(&mut editor, &client, 80);
        } else {
            edit(&mut editor, &client, 100);
            editor.button(button, true, Modifiers::NONE);
        }
        // Longer than the guard, and short enough for a click.
        editor.wait(0.6);
        let_go(&mut editor);
        editor.steps(2);
        assert!(is_refused(&editor, &format!("{PROJECT_CHANGED}Undo")));
        assert_eq!(step_count(&client), steps + 1);
        dismiss(&mut editor);
    }
    ai::notice(&mut editor);
    editor.click_at(button);
    assert_eq!(step_count(&client), 2);
}

/// An edit can take the active graph or a selected item away.
#[test]
fn a_key_after_an_edit_that_changes_the_selection() {
    let (_place, mut editor, client) = open();
    editor.select_all(&["gen", "servo_1"]);
    let place = free(&editor);
    editor.pointer(place);
    let remove = format!(r#"[{{"op": "remove_block", "in": "{TOP}", "name": "servo_1"}}]"#);
    let arguments = ai::batch(&client, &[TOP], &remove);
    ai::edit_with(&mut editor, &client, &arguments, |editor| editor.steps(1));
    editor.wait(0.1);
    editor.key(Modifiers::NONE, Key::Delete);
    assert!(is_refused(&editor, SELECTION_CHANGED) && editor.has("gen"));
}

/// Time passes for a hidden window as well, but the user sees nothing of it.
#[test]
fn a_hidden_window_keeps_the_guard() {
    let (_place, mut editor, client) = open();
    let set_hidden = |editor: &mut Editor, is_hidden: bool| {
        let viewports = &mut editor.harness.input_mut().viewports;
        let viewport = viewports.get_mut(&ViewportId::ROOT);
        viewport.expect("window has a state").minimized = Some(is_hidden);
    };
    let place = free(&editor);
    editor.pointer(place);
    set_hidden(&mut editor, true);
    editor.steps(3);
    show(&mut editor, &client, "servo_1");
    edit(&mut editor, &client, 60);
    editor.wait(2.0);
    set_hidden(&mut editor, false);
    editor.wait(0.1);
    editor.key(Modifiers::NONE, Key::Delete);
    editor.undo();
    assert!(is_refused(&editor, SELECTION_CHANGED));
    assert!(is_refused(&editor, PROJECT_CHANGED));
    dismiss(&mut editor);
    editor.pointer(place);
    ai::notice(&mut editor);
    editor.key(Modifiers::NONE, Key::Delete);
    editor.settle();
    assert!(!editor.has("servo_1") && editor.has("gen"));
}

/// A panel that opens moves the others, and another selection changes the rows of the
/// inspector.
#[test]
fn a_click_on_a_panel() {
    let (_place, mut editor, client) = open();
    let panel = |editor: &mut Editor, panel: &str, is_open: bool| {
        let arguments = json!({"panel": panel, "open": is_open});
        let answer = ai::call_with(editor, &client, "set_panel", &arguments, |e| e.steps(1));
        answer.expect("server answers").expect("panel is there");
    };
    editor.reveal(REMOVE);
    let click = |editor: &mut Editor| {
        let position = editor.center(REMOVE);
        editor.click_at(position);
        let is_refused = editor.has_part("[conflict error]: Changed panels, not applied: Click");
        dismiss(editor);
        (is_refused, editor.is_enabled("Undo"))
    };
    panel(&mut editor, "variables", true);
    editor.wait(0.1);
    assert_eq!(click(&mut editor), (true, false));
    // The tab of a panel is part of it.
    panel(&mut editor, "problems", true);
    editor.wait(0.1);
    editor.click("Stages");
    assert!(is_refused(&editor, "[conflict error]: Changed panels") && !editor.has("Add stage"));
    dismiss(&mut editor);
    // The call changes nothing, so nothing is refused.
    ai::notice(&mut editor);
    panel(&mut editor, "problems", true);
    assert_eq!(click(&mut editor), (false, true));
    editor.undo();
    editor.settle();

    // A field takes no click either, and the graph does.
    show(&mut editor, &client, "servo_1");
    editor.wait(0.1);
    editor.click("Name");
    assert!(is_refused(&editor, &format!("{SELECTION_CHANGED}Click")));
    assert!(!editor.harness.ctx.text_edit_focused());
    dismiss(&mut editor);
    show(&mut editor, &client, "servo_2");
    editor.wait(0.1);
    editor.select("gen");
    assert!(!editor.has_part("[conflict error]"));
    assert_eq!(editor.value("Name"), "gen");
    ai::notice(&mut editor);
    editor.type_into("Name", "wave");
    assert!(editor.harness.ctx.text_edit_focused());
}

/// The dialog has the texts of the user, also while one of the system is open for it.
#[test]
fn the_dialog_for_a_new_project_stays() {
    let (place, mut editor, client) = open();
    editor.press("Menu");
    editor.press("New project");
    editor.type_into(NAME, "alpha");
    let revision = json!({TOP: ai::revision(&client, TOP)});
    let items = json!([{"block": "servo_1"}]);
    let calls = [
        (
            "show",
            json!({"graph": TOP, "items": items, "revision": revision}),
        ),
        ("set_panel", json!({"panel": "inspector", "open": false})),
    ];
    let before = client.json("get_view", &json!({}));
    let refuse = |editor: &mut Editor| {
        for (tool, arguments) in &calls {
            let answer = ai::during(editor, || client.call(tool, arguments));
            let error = "[view error]: Cannot change view, dialog open in editor";
            assert_eq!(ai::error(answer), error, "{tool}");
        }
        assert_eq!(client.json("get_view", &json!({})), before);
    };
    refuse(&mut editor);
    assert_eq!(editor.value(NAME), "alpha");

    let directory = place.path("new");
    editor.is_choosing.set(true);
    *editor.choice.borrow_mut() = Some(directory.clone());
    editor.press("Choose directory of the project");
    assert!(!editor.has(NAME));
    refuse(&mut editor);
    editor.is_choosing.set(false);
    editor.settle();
    let value = |editor: &Editor| editor.value("Directory of the project");
    assert_eq!(value(&editor), directory.display().to_string());
    assert_eq!(editor.value(NAME), "alpha");

    // An edit is no change of the view, and the texts stay as well.
    let commands: Value = json!([
        {"op": "move_block", "in": TOP, "name": "decim", "at": [60, 360]}
    ]);
    ai::edit(&mut editor, &client, &[TOP], &commands.to_string());
    refuse_after_edit(&mut editor, &client);
    assert_eq!(editor.value(NAME), "alpha");
    assert_eq!(value(&editor), directory.display().to_string());
}

/// Shows a block of the present files, which the open dialog refuses.
fn refuse_after_edit(editor: &mut Editor, client: &Client) {
    let revision = json!({TOP: ai::revision(client, TOP)});
    let items = json!([{"block": "gen"}]);
    let arguments = json!({"graph": TOP, "items": items, "revision": revision});
    let answer = ai::during(editor, || client.call("show", &arguments));
    let error = "[view error]: Cannot change view, dialog open in editor";
    assert_eq!(ai::error(answer), error);
}

/// The wires fade over to their new routes for 0.15 s after a drag.
#[test]
fn a_selection_while_the_wires_fade() {
    let (_place, mut editor, client) = open();
    let end = editor.grab("servo_1", vec2(60.0, 60.0));
    editor.button(end, false, Modifiers::NONE);
    let items = json!([{"input": {"block": "servo_2", "input": "value"}}, {"block": "gen"}]);
    let revision = json!({TOP: ai::revision(&client, TOP)});
    let arguments = json!({"graph": TOP, "items": items, "revision": revision});
    // The call arrives 0.1 s after the release.
    let answer = ai::call_with(&mut editor, &client, "show", &arguments, |e| e.steps(1));
    answer.expect("server answers").expect("items are there");
    let selection = |client: &Client| {
        let view = client.json("get_view", &json!({}));
        view["active"]["selection"].clone()
    };
    let shown = selection(&client);
    assert_eq!(shown.as_array().map(Vec::len), Some(2), "{shown}");
    let place = editor.center("servo_1");
    ai::notice(&mut editor);
    assert_eq!(selection(&client), shown);
    assert_eq!(editor.center("servo_1"), place);
    assert!(editor.is_enabled("Undo") && !editor.has_part("[conflict error]"));
    let free = free(&editor);
    editor.pointer(free);
    editor.key(Modifiers::NONE, Key::Delete);
    editor.settle();
    assert!(!editor.has("gen") && editor.has("servo_1") && editor.has("servo_2"));
}

/// A param before the others moves their buttons to other rows.
#[test]
fn a_click_on_a_row_that_an_edit_moves() {
    let (_place, mut editor, client) = open();
    editor.reveal(REMOVE);
    let button = editor.center(REMOVE);
    let add = |name: &str| {
        format!(
            r#"[{{"op": "add_param", "in": "{TOP}", "name": "{name}", "type": "float",
                "quantity": "1", "default": 1.0, "index": 0}}]"#
        )
    };
    let arguments = ai::batch(&client, &[TOP], &add("first"));
    editor.pointer(button);
    ai::edit_with(&mut editor, &client, &arguments, |editor| editor.steps(1));
    assert_ne!(editor.center(REMOVE), button);
    editor.wait(0.1);
    let before = text(&client);
    editor.click_at(button);
    let error = format!("{PROJECT_CHANGED}Click");
    assert!(is_refused(&editor, &error));
    assert_eq!(text(&client), before);
    dismiss(&mut editor);

    // A button with the keyboard does not hand it to the one that takes its place.
    let focus = editor.harness.get_by_label(REMOVE);
    focus.focus();
    editor.steps(2);
    let focused = |editor: &Editor| editor.harness.ctx.memory(|memory| memory.focused());
    assert!(focused(&editor).is_some());
    let arguments = ai::batch(&client, &[TOP], &add("second"));
    ai::edit_with(&mut editor, &client, &arguments, |editor| editor.steps(1));
    assert!(focused(&editor).is_none());

    ai::notice(&mut editor);
    let button = editor.center(REMOVE);
    editor.click_at(button);
    assert!(!is_refused(&editor, &error) && !editor.has(REMOVE));
}
