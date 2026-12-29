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

//! Use of the editor by keyboard, without a pointer.

mod support;

#[path = "support/ai.rs"]
mod ai;

use std::fs;

use eframe::egui::accesskit::Role;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Shape, vec2};
use egui_kittest::kittest::{By, NodeT, Queryable};
use serde_json::json;
use support::common::arming;
use support::{Editor, Place, TOP, changes};

const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;
const INSPECTOR: &str = "Inspector panel";
const SEARCH: &str = "Search catalog";

/// Returns the names of the widgets with the focus: at most one.
fn focused(editor: &Editor) -> String {
    let by = By::new().predicate(|node| node.is_focused());
    let nodes = editor.harness.query_all(by);
    let names: Vec<String> = nodes
        .map(|node| {
            let node = node.accesskit_node();
            let name = node.label().or_else(|| node.value());
            name.unwrap_or_else(|| format!("{:?}", node.role()))
        })
        .collect();
    assert!(names.len() < 2, "{names:?}");
    names.concat()
}

/// Returns whether the graph has the focus.
fn is_on_graph(editor: &Editor) -> bool {
    let by = By::new().predicate(|node| node.is_focused());
    let nodes: Vec<_> = editor.harness.query_all(by).collect();
    let canvas = editor.harness.get_by_role(Role::Canvas).rect();
    matches!(&nodes[..], [node] if canvas.contains_rect(node.rect().intersect(canvas)))
        && !focused(editor).contains("panel")
}

fn press(editor: &mut Editor, key: Key) {
    editor.key(NONE, key);
}

/// Returns whether a button has a frame around it.
fn has_frame(editor: &Editor, name: &str) -> bool {
    let button = editor.harness.get_by_role_and_label(Role::Button, name);
    let rect = button.rect().expand(2.0);
    let mut shapes = editor.harness.output().shapes.iter();
    shapes.any(|clipped| match &clipped.shape {
        Shape::Rect(own) => {
            !own.stroke.is_empty() && own.rect.is_positive() && rect.contains_rect(own.rect)
        }
        _ => false,
    })
}

/// Presses the key Tab until a widget has the focus.
#[track_caller]
fn tab_to(editor: &mut Editor, name: &str) {
    for _ in 0..80 {
        if focused(editor) == name {
            return;
        }
        press(editor, Key::Tab);
    }
    panic!("no way to {name}");
}

/// Presses the key F6 until a part has the focus.
#[track_caller]
fn step_to(editor: &mut Editor, name: &str) {
    for _ in 0..10 {
        if focused(editor) == name {
            return;
        }
        press(editor, Key::F6);
    }
    panic!("no way to {name}");
}

/// Gives the graph the focus.
fn go_to_graph(editor: &mut Editor) {
    for _ in 0..10 {
        press(editor, Key::F6);
        if editor.harness.get_by_role(Role::Canvas).is_focused() {
            return;
        }
    }
    panic!("no way to the graph");
}

/// Goes through the items of the graph until the inspector shows a block.
#[track_caller]
fn tab_to_item(editor: &mut Editor, name: &str) {
    for _ in 0..40 {
        press(editor, Key::Tab);
        if editor.has("Name") && editor.value("Name") == name {
            return;
        }
    }
    panic!("no way to {name}");
}

/// The first button opens the menu.
#[test]
fn every_kind_of_button_in_the_bar_shows_the_focus() {
    let place = Place::new();
    let mut editor = place.open();
    for name in ["Menu", "Open project"] {
        assert!(!has_frame(&editor, name), "{name}");
        tab_to(&mut editor, name);
        editor.settle();
        assert!(has_frame(&editor, name), "{name}");
    }
}

#[test]
fn a_whole_task_without_the_pointer() {
    let place = Place::new();
    let before = place.read(TOP);
    let mut editor = place.open();

    step_to(&mut editor, "Project panel");
    editor.key(SHIFT, Key::Tab);
    // The tab of the catalog is beside the present one.
    for _ in 0..6 {
        if focused(&editor) == "Catalog" {
            break;
        }
        editor.key(SHIFT, Key::Tab);
    }
    assert_eq!(focused(&editor), "Catalog");
    press(&mut editor, Key::Enter);
    tab_to(&mut editor, SEARCH);
    editor.write("print_f");
    tab_to(&mut editor, "Block print_f");
    press(&mut editor, Key::Enter);
    editor.settle();
    assert!(editor.is_enabled("Undo") && editor.has("print_f"));

    go_to_graph(&mut editor);
    press(&mut editor, Key::Enter);
    assert_eq!(focused(&editor), INSPECTOR);
    tab_to(&mut editor, "Input in");
    press(&mut editor, Key::Enter);
    for _ in 0..20 {
        if focused(&editor) == "wire gen.out" {
            break;
        }
        press(&mut editor, Key::ArrowDown);
    }
    press(&mut editor, Key::Enter);
    editor.settle();
    assert_eq!(editor.value("Input in"), "wire gen.out");
    assert_eq!(focused(&editor), "Input in", "the list gives it back");

    go_to_graph(&mut editor);
    let from = editor.center("print_f");
    press(&mut editor, Key::ArrowRight);
    editor.settle();
    assert!(editor.center("print_f").x > from.x);
    editor.undo();
    editor.settle();
    assert!((editor.center("print_f").x - from.x).abs() < 0.1);
    editor.save();
    let after = place.read(TOP);
    let lines = changes(&before, &after);
    assert!(
        lines.contains(&"+input in from=\"gen.out\"".to_owned()),
        "{lines:?}"
    );
    assert!(lines.iter().all(|line| line.starts_with('+')), "{lines:?}");
}

#[test]
fn the_keys_of_the_graph_need_no_pointer() {
    let place = Place::new();
    let mut editor = place.open();
    assert_eq!(focused(&editor), "");
    // The graph is the first part.
    press(&mut editor, Key::F6);
    assert!(is_on_graph(&editor));
    editor.pointer(editor.center("Catalog"));
    tab_to_item(&mut editor, "gen");
    let shown = |editor: &Editor| editor.value("Name");
    press(&mut editor, Key::Tab);
    assert!(!editor.has("Name") || shown(&editor) != "gen");
    editor.key(SHIFT, Key::Tab);
    assert_eq!(shown(&editor), "gen");

    let from = editor.center("gen");
    press(&mut editor, Key::ArrowDown);
    editor.settle();
    assert!(editor.center("gen").y > from.y);
    editor.undo();
    editor.settle();
    press(&mut editor, Key::F2);
    editor.write("tone");
    press(&mut editor, Key::Enter);
    editor.settle();
    assert!(editor.has("tone") && !editor.has("gen"));
    assert!(is_on_graph(&editor), "{}", focused(&editor));
    // The key that ends the field is not one of the graph.
    assert_ne!(focused(&editor), INSPECTOR);
    editor.key(Modifiers::COMMAND, Key::A);
    assert!(editor.has("6 items selected"));
    editor.key(Modifiers::COMMAND | SHIFT, Key::A);
    assert!(!editor.has("6 items selected") && !editor.has("Name"));
    tab_to_item(&mut editor, "sine");
    press(&mut editor, Key::Delete);
    editor.settle();
    assert!(!editor.has("sine"));
}

#[test]
fn a_text_field_keeps_the_key_delete() {
    let place = Place::new();
    let mut editor = place.open();
    press(&mut editor, Key::F6);
    tab_to_item(&mut editor, "gen");
    press(&mut editor, Key::Enter);
    tab_to(&mut editor, "Name");
    // Over the graph, whose keys the field has.
    editor.pointer(editor.center("gen"));
    press(&mut editor, Key::Delete);
    press(&mut editor, Key::Backspace);
    editor.settle();
    assert!(editor.has("gen") && editor.has("sine"));
}

/// A tap on a touchpad can begin and end in one frame.
#[test]
fn a_short_click_gives_the_graph_the_focus() {
    let place = Place::new();
    let mut editor = place.open();
    let at = editor.center("gen") + vec2(0.0, 150.0);
    for button in [PointerButton::Primary, PointerButton::Secondary] {
        editor.click("Catalog");
        editor.click(SEARCH);
        assert!(!is_on_graph(&editor));
        editor.pointer(at);
        for pressed in [true, false] {
            editor
                .harness
                .input_mut()
                .events
                .push(Event::PointerButton {
                    pos: at,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
        }
        editor.steps(3);
        if button == PointerButton::Secondary {
            press(&mut editor, Key::Escape);
        }
        assert!(is_on_graph(&editor), "{button:?}");
    }
}

#[test]
fn enter_opens_the_inspector() {
    let place = Place::new();
    let mut editor = place.open();
    editor.open_panel_menu();
    editor.press("Panel Inspector");
    assert!(!editor.has("Inspector"));
    editor.select("gen");
    assert!(is_on_graph(&editor));
    press(&mut editor, Key::Enter);
    editor.steps(3);
    assert_eq!(focused(&editor), INSPECTOR);
    assert_eq!(editor.value("Name"), "gen");
    press(&mut editor, Key::Tab);
    assert_ne!(focused(&editor), INSPECTOR);
}

/// Returns the parts that a key goes through, up to the first one again.
fn round(editor: &mut Editor, modifiers: Modifiers) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for _ in 0..12 {
        editor.key(modifiers, Key::F6);
        let is_graph = editor.harness.get_by_role(Role::Canvas).is_focused();
        let name = if is_graph {
            "graph".to_owned()
        } else {
            focused(editor)
        };
        if names.first() == Some(&name) {
            return names;
        }
        names.push(name);
    }
    panic!("no way back: {names:?}");
}

#[test]
fn a_key_goes_through_the_parts() {
    let place = Place::new();
    let mut editor = place.open();
    let all = [
        "graph",
        "Button bar",
        "Project panel",
        "Problems panel",
        INSPECTOR,
    ];
    let forward = round(&mut editor, NONE);
    let mut sorted = forward.clone();
    sorted.sort_unstable();
    let mut expected = all.to_vec();
    expected.sort_unstable();
    assert_eq!(sorted, expected);
    assert_eq!(forward[..3], all[..3]);
    // The round ends at the graph.
    let back = round(&mut editor, SHIFT);
    let mut reversed = forward.clone();
    reversed[1..].reverse();
    reversed.rotate_left(1);
    assert_eq!(back, reversed);

    editor.open_panel_menu();
    editor.press("Panel Project");
    editor.open_panel_menu();
    editor.press("Panel Catalog");
    editor.open_panel_menu();
    editor.press("Panel Inspector");
    editor.key(NONE, Key::F1);
    let parts = round(&mut editor, NONE);
    assert!(!parts.contains(&INSPECTOR.to_owned()), "{parts:?}");
    assert!(!parts.contains(&"Project panel".to_owned()));
    let window = parts
        .iter()
        .position(|own| own == "Keyboard shortcuts window");
    let graph = parts.iter().position(|own| own == "graph");
    let window = window.expect("window takes part");
    assert_eq!(graph.map(|graph| (graph + 1) % parts.len()), Some(window));
}

/// The panel takes part in front of its place, and has its button by keyboard.
#[test]
fn the_panel_of_the_device_is_a_part() {
    let place = Place::new();
    let mut editor = place.open();
    editor.click("Device");
    let parts = round(&mut editor, NONE);
    assert!(parts.contains(&"Device panel".to_owned()), "{parts:?}");
    assert!(!parts.contains(&INSPECTOR.to_owned()), "{parts:?}");
    step_to(&mut editor, "Device panel");
    press(&mut editor, Key::Tab);
    assert_eq!(focused(&editor), "Connect...");
    press(&mut editor, Key::Enter);
    assert!(editor.has("Connect device"));
    press(&mut editor, Key::Escape);
    assert!(!editor.has("Connect device"));
    assert_eq!(focused(&editor), "Connect...");
}

/// The entry is applied as with the key Tab.
#[test]
fn a_key_leaves_a_text_field_and_a_menu() {
    let place = Place::new();
    let mut editor = place.open();
    editor.select("gen");
    editor.type_into("Name", "tone");
    press(&mut editor, Key::F6);
    editor.settle();
    assert!(editor.has("tone") && !editor.has("gen"));
    assert!(focused(&editor) != "Name");

    go_to_graph(&mut editor);
    editor.key(SHIFT, Key::F10);
    assert!(editor.has("Rename"));
    press(&mut editor, Key::F6);
    assert_eq!(focused(&editor), "Button bar");
    assert!(!editor.has("Rename"));
    tab_to(&mut editor, "Menu");
    press(&mut editor, Key::Enter);
    assert!(editor.has("Select all"));
    press(&mut editor, Key::F6);
    assert_eq!(focused(&editor), "Project panel");
    assert!(!editor.has("Select all"));
}

#[test]
fn a_dialog_keeps_the_focus_and_gives_it_back() {
    let place = Place::new();
    let mut editor = place.open();
    editor.select("gen");
    editor.key(SHIFT, Key::F10);
    let label = "Make subsystem";
    let entries = editor.harness.query_all_by_label_contains("ubsystem");
    let entries: Vec<_> = { entries }
        .filter_map(|node| node.accesskit_node().label())
        .collect();
    let entry = entries.first().map_or(label, String::as_str).to_owned();
    for _ in 0..20 {
        if focused(&editor) == entry {
            break;
        }
        press(&mut editor, Key::ArrowDown);
    }
    press(&mut editor, Key::Enter);
    editor.steps(3);
    assert!(editor.has("Cancel"));
    let before = focused(&editor);
    press(&mut editor, Key::F6);
    assert_eq!(focused(&editor), before);
    press(&mut editor, Key::Escape);
    editor.steps(5);
    assert!(
        !editor.has("Cancel") && is_on_graph(&editor),
        "{}",
        focused(&editor)
    );
}

#[test]
fn the_context_menu_works_by_keyboard() {
    let place = Place::new();
    let mut editor = place.open();
    press(&mut editor, Key::F6);
    tab_to_item(&mut editor, "gen");
    let before = focused(&editor);
    editor.key(SHIFT, Key::F10);
    editor.steps(3);
    assert!(editor.has("Rename") && focused(&editor) != before);
    press(&mut editor, Key::Escape);
    assert!(!editor.has("Rename"));
    assert_eq!(focused(&editor), before);
    editor.key(SHIFT, Key::F10);
    editor.steps(3);
    for _ in 0..20 {
        if focused(&editor) == "Rename" {
            break;
        }
        press(&mut editor, Key::ArrowDown);
    }
    press(&mut editor, Key::Enter);
    assert_eq!(focused(&editor), "Name of gen");
    press(&mut editor, Key::Escape);
    assert_eq!(focused(&editor), before);
}

#[test]
fn the_menu_of_the_window_works_by_keyboard() {
    let place = Place::new();
    let mut editor = place.open();
    step_to(&mut editor, "Button bar");
    press(&mut editor, Key::Tab);
    assert_eq!(focused(&editor), "Menu");
    press(&mut editor, Key::Enter);
    press(&mut editor, Key::Escape);
    assert!(!editor.has("Select all"));
    assert_eq!(focused(&editor), "Menu");
    press(&mut editor, Key::Enter);
    for _ in 0..60 {
        if focused(&editor) == "Settings" {
            break;
        }
        press(&mut editor, Key::ArrowDown);
    }
    press(&mut editor, Key::Enter);
    editor.steps(3);
    assert!(!editor.has("Select all"), "the menu closes");
    assert_eq!(focused(&editor), "Settings window");
    tab_to(&mut editor, "Theme Dark");
    press(&mut editor, Key::Space);
    editor.steps(3);
    let settings = place.state.path().join("settings.json");
    let settings = fs::read_to_string(settings).expect("file exists");
    assert!(settings.contains("dark"), "{settings}");
    press(&mut editor, Key::Escape);
    assert!(!editor.has("Theme Dark"));
    assert_eq!(focused(&editor), "Menu");
}

#[test]
fn a_window_gives_the_focus_back() {
    let place = Place::new();
    let mut editor = place.open();
    press(&mut editor, Key::F6);
    tab_to_item(&mut editor, "gen");
    let before = focused(&editor);
    press(&mut editor, Key::F1);
    editor.steps(3);
    assert_eq!(focused(&editor), "Keyboard shortcuts window");
    press(&mut editor, Key::Escape);
    assert!(!editor.has("Keyboard shortcuts"));
    assert_eq!(focused(&editor), before);
    // A widget beside the window keeps the focus.
    press(&mut editor, Key::F1);
    editor.steps(3);
    editor.key(SHIFT, Key::F6);
    assert_eq!(focused(&editor), before);
    press(&mut editor, Key::Escape);
    assert!(!editor.has("Keyboard shortcuts"));
    assert_eq!(focused(&editor), before);
}

#[test]
fn escape_ends_an_action_in_the_graph_before_a_window_closes() {
    const WINDOW: &str = "Settings window";
    let place = Place::new();
    let mut editor = place.open();
    editor.click("Menu");
    editor.press("Settings");
    editor.steps(3);
    assert!(editor.has(WINDOW));

    let from = editor.center("gen");
    let end = editor.grab("gen", vec2(-30.0, 40.0));
    press(&mut editor, Key::Escape);
    assert!(editor.has(WINDOW));
    editor.release(end);
    assert!(editor.center("gen").distance(from) < 1.0 && !editor.is_enabled("Undo"));

    editor.select("gen");
    let arrow = |pressed| Event::Key {
        key: Key::ArrowDown,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: NONE,
    };
    editor.harness.event(arrow(true));
    editor.steps(2);
    press(&mut editor, Key::Escape);
    assert!(editor.has(WINDOW));
    editor.harness.event(arrow(false));
    editor.settle();
    assert!(!editor.is_enabled("Undo"));

    editor.select("gen");
    editor.key(SHIFT, Key::F10);
    editor.steps(3);
    press(&mut editor, Key::Escape);
    assert!(editor.has(WINDOW) && !editor.has("Rename"));
    press(&mut editor, Key::F2);
    press(&mut editor, Key::Escape);
    assert!(editor.has(WINDOW) && !editor.has("Name of gen"));
    // The menu of the window is one as well.
    editor.click("Menu");
    press(&mut editor, Key::Escape);
    assert!(editor.has(WINDOW) && !editor.has("Select all"));
    press(&mut editor, Key::Escape);
    assert!(!editor.has(WINDOW));
}

#[test]
fn the_window_with_the_shortcuts_scrolls_by_keyboard() {
    let place = Place::new();
    let mut editor = place.open();
    press(&mut editor, Key::F1);
    editor.steps(3);
    let top = |editor: &Editor| editor.center("Flip the selected blocks").y;
    let before = top(&editor);
    press(&mut editor, Key::PageDown);
    editor.wait(1.0);
    assert!(top(&editor) < before - 50.0);
    press(&mut editor, Key::PageUp);
    editor.wait(1.0);
    assert!((top(&editor) - before).abs() < 1.0);
}

#[test]
fn a_list_of_the_inspector_gives_the_focus_back() {
    let place = Place::new();
    let mut editor = place.open();
    editor.select("filt");
    press(&mut editor, Key::Enter);
    tab_to(&mut editor, "Input in");
    press(&mut editor, Key::Enter);
    press(&mut editor, Key::ArrowDown);
    assert_ne!(focused(&editor), "Input in");
    press(&mut editor, Key::Escape);
    assert_eq!(focused(&editor), "Input in");
    assert!(!editor.is_enabled("Undo"));
}

/// A long list has a filter, which has the focus at first.
#[test]
fn a_long_list_is_filtered_and_chosen_by_keyboard() {
    let place = Place::with(&support::common::projects::project("bench"));
    let mut editor = place.start(Some(&place.path("bench.nfproj")));
    press(&mut editor, Key::F6);
    tab_to_item(&mut editor, "gen");
    press(&mut editor, Key::Enter);
    tab_to(&mut editor, "Input b");
    press(&mut editor, Key::Enter);
    editor.write("wire gen_amp_m");
    press(&mut editor, Key::Tab);
    assert_eq!(focused(&editor), "wire gen_amp_m.out");
    press(&mut editor, Key::Enter);
    editor.settle();
    assert_eq!(editor.value("Input b"), "wire gen_amp_m.out");
    assert_eq!(focused(&editor), "Input b");
}

/// Each graph has a widget of its own.
#[test]
fn another_graph_keeps_the_focus() {
    let place = Place::new();
    let mut editor = place.open();
    editor.double_click("gen");
    assert!(editor.is_enabled("Graph above") && is_on_graph(&editor));
    editor.key(Modifiers::ALT, Key::ArrowUp);
    editor.settle();
    assert!(!editor.is_enabled("Graph above") && is_on_graph(&editor));
}

/// The items after the last one in view are behind the edge of the list.
#[test]
fn a_list_scrolls_with_the_focus() {
    let place = Place::new();
    let mut editor = place.open();
    editor.click("Variables");
    editor.steps(3);
    step_to(&mut editor, "Variables panel");
    for _ in 0..60 {
        press(&mut editor, Key::Tab);
        let by = By::new().predicate(|node| node.is_focused());
        let Some(node) = editor.harness.query_all(by).next() else {
            continue;
        };
        let window = editor.harness.ctx.content_rect();
        assert!(window.contains_rect(node.rect()), "{}", focused(&editor));
    }
}

#[test]
fn the_keys_of_the_graph_wait_after_a_change_of_a_client() {
    let place = ai::items::place();
    let mut editor = place.start(Some(&place.path(ai::items::PROJECT)));
    let client = ai::admit(&mut editor, "Edit");
    let show = |editor: &mut Editor, block: &str| {
        let revision = json!({TOP: ai::revision(&client, TOP)});
        let items = json!([{"block": block}]);
        let arguments = json!({"graph": TOP, "items": items, "revision": revision});
        let answer = ai::call_with(editor, &client, "show", &arguments, |e| e.steps(1));
        answer.expect("server answers").expect("block is there");
    };
    let text = |editor: &mut Editor| {
        ai::during(editor, || client.call("read_file", &json!({"path": TOP})))
            .expect("server answers")
            .expect("file is readable")
    };
    ai::notice(&mut editor);
    editor.select("gen");
    assert!(is_on_graph(&editor));
    let before = text(&mut editor);
    for (key, action) in [
        (Key::Enter, "Go to panel Inspector"),
        (Key::ArrowDown, "Move"),
        (Key::Delete, "Delete"),
    ] {
        show(&mut editor, "servo_1");
        assert!(is_on_graph(&editor), "the graph keeps the focus");
        press(&mut editor, key);
        let refusal = format!("[conflict error]: Changed selection, not applied: {action}");
        assert!(editor.has_part(&refusal), "{action}");
        assert!(is_on_graph(&editor));
        while editor.has("Dismiss") {
            ai::items::click_last(&mut editor, "Dismiss");
        }
        ai::notice(&mut editor);
        go_to_graph(&mut editor);
        show(&mut editor, "gen");
        ai::notice(&mut editor);
    }
    // An arrow that is down longer than the time of the guard moves the item at its release.
    show(&mut editor, "servo_1");
    let arrow = |pressed| Event::Key {
        key: Key::ArrowDown,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: NONE,
    };
    editor.harness.event(arrow(true));
    editor.wait(1.0);
    editor.harness.event(arrow(false));
    editor.steps(3);
    assert!(editor.has_part("[conflict error]: Changed selection, not applied: Move"));
    assert_eq!(text(&mut editor), before);
}

#[test]
fn the_question_of_a_client_gives_the_focus_back_without_an_answer_by_enter() {
    const TITLE: &str = "Apply edit of AI client?";
    let place = ai::items::place();
    fs::write(place.path(arming::PATH), arming::MODULES).expect("file is writable");
    let mut editor = place.start(Some(&place.path(ai::items::PROJECT)));
    let client = ai::admit(&mut editor, "Edit");
    ai::notice(&mut editor);
    editor.select("gen");
    assert!(is_on_graph(&editor));
    let commands = format!(
        r#"[{{"op": "add_block", "in": "{TOP}", "name": "n", "module": "arming_always", "at": [0, 900]}}]"#
    );
    let edit = ai::batch(&client, &[TOP], &commands);
    let answer = ai::during(&mut editor, || client.call("apply_commands", &edit));
    ai::error(answer);
    editor.steps(2);
    ai::notice(&mut editor);
    assert!(editor.has_part(TITLE));
    for key in [Key::Enter, Key::F6, Key::Enter] {
        press(&mut editor, key);
        assert!(
            editor.has_part(TITLE) && !editor.has_part("Unsaved changes"),
            "{key:?}"
        );
    }
    press(&mut editor, Key::Escape);
    assert!(!editor.has_part(TITLE) && !editor.has_part("Unsaved changes"));
    assert!(is_on_graph(&editor));
}
