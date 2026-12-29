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

//! Selection of all items, and the window with the shortcuts.

mod support;

use eframe::egui::{Key, Modifiers};
use support::{PROJECT, Place, TOP};

const TITLE: &str = "Keyboard shortcuts";

#[test]
fn all_items_are_selected_at_once() {
    let place = Place::new();
    let before = place.read(TOP);
    let mut editor = place.open();
    editor.pointer(editor.center("gen"));
    editor.key(Modifiers::COMMAND, Key::A);
    editor.steps(2);
    assert!(editor.has("6 items selected") && editor.has("6 blocks"));
    assert!(!editor.is_enabled("Undo"), "a selection is no change");
    // The menu does the same.
    editor.key(Modifiers::NONE, Key::Escape);
    editor.select("gen");
    assert!(!editor.has("6 items selected"));
    editor.click("Menu");
    editor.click("Select all");
    assert!(editor.has("6 items selected"));

    editor.pointer(editor.center("gen"));
    editor.key(Modifiers::NONE, Key::Delete);
    editor.settle();
    assert!(!editor.has("gen") && !editor.has("slow_src"));
    editor.undo();
    editor.settle();
    assert!(editor.has("gen") && editor.has("slow_src"));
    assert_eq!(place.read(TOP), before);
}

#[test]
fn a_text_field_keeps_the_key_for_all() {
    let place = Place::new();
    let mut editor = place.open();
    editor.select("gen");
    editor.type_into("Name", "abc");
    editor.key(Modifiers::COMMAND, Key::A);
    assert!(!editor.has("6 items selected"));
    // The new text takes the place of the whole one.
    editor.write("other");
    assert_eq!(editor.value("Name"), "other");
}

#[test]
fn the_key_for_all_needs_the_focus_or_the_pointer_over_the_graph() {
    let place = Place::new();
    let mut editor = place.open();
    editor.select("gen");
    // The key takes the focus from the graph.
    editor.key(Modifiers::NONE, Key::Escape);
    editor.pointer(editor.center("Catalog"));
    editor.key(Modifiers::COMMAND, Key::A);
    editor.steps(2);
    assert!(!editor.has("6 items selected") && editor.has("Name"));
    editor.select("gen");
    editor.pointer(editor.center("Catalog"));
    editor.key(Modifiers::COMMAND, Key::A);
    editor.steps(2);
    assert!(editor.has("6 items selected"));
}

#[test]
fn the_shortcuts_are_in_a_window() {
    let place = Place::new();
    // The window needs no project.
    let mut editor = place.start(None);
    assert!(!editor.has(TITLE));
    editor.key(Modifiers::NONE, Key::F1);
    editor.steps(3);
    for text in [TITLE, "Undo", "Duplicate", "Flip the selected blocks"] {
        assert!(editor.has(text), "{text}");
    }
    editor.key(Modifiers::NONE, Key::Escape);
    editor.steps(3);
    assert!(!editor.has(TITLE));

    let mut editor = place.start(Some(&place.path(PROJECT)));
    editor.key(Modifiers::NONE, Key::F1);
    editor.steps(3);
    // The graph stays usable beside the window, and a text field has the first Escape.
    editor.click("Menu");
    editor.press("Select all");
    assert!(editor.has("6 items selected") && editor.has(TITLE));
    editor.click("Catalog");
    editor.click("Search catalog");
    editor.key(Modifiers::NONE, Key::Escape);
    editor.steps(3);
    assert!(editor.has(TITLE));
}
