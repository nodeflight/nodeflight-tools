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

//! Panel with the unsaved changes, in the editor without a display.

mod support;

use egui_kittest::kittest::{NodeT, Queryable};
use support::{Editor, Place};

const RENAME: &str =
    r#"[{"op": "rename_block", "in": "system.nfgraph", "name": "gen", "to": "source"}]"#;
const NONE: &str = "No unsaved changes";

/// Returns whether a line of the list is a button.
fn is_link(editor: &Editor, line: &str) -> bool {
    let node = editor.harness.get_by_label(line);
    node.accesskit_node().role() == eframe::egui::accesskit::Role::Button
}

fn open(place: &Place) -> Editor {
    let mut editor = place.open();
    editor.click("Changes");
    assert!(editor.has(NONE));
    editor
}

#[test]
fn the_list_follows_the_state() {
    let place = Place::new();
    let mut editor = open(&place);
    editor.apply(RENAME);
    editor.settle();
    assert!(!editor.has(NONE));
    assert!(editor.has("top (system.nfgraph)"));
    assert!(editor.has("block gen: renamed to source"));
    editor.undo();
    editor.settle();
    assert!(editor.has(NONE));
    editor.redo();
    editor.settle();
    assert!(editor.has("block gen: renamed to source"));
    editor.save();
    editor.settle();
    assert!(editor.has(NONE));
    // The saved files are the new ones.
    editor.undo();
    editor.settle();
    assert!(editor.has("block source: renamed to gen"));
}

#[test]
fn the_action_opens_the_panel() {
    let place = Place::new();
    let mut editor = place.open();
    editor.click("Menu");
    assert!(!editor.is_enabled("Show changes"));
    editor.key(eframe::egui::Modifiers::NONE, eframe::egui::Key::Escape);
    editor.apply(RENAME);
    editor.settle();
    assert!(!editor.has("block gen: renamed to source"));
    editor.click("Menu");
    editor.press("Show changes");
    editor.settle();
    assert!(editor.has("block gen: renamed to source"));
}

#[test]
fn a_click_shows_the_item() {
    let place = Place::new();
    let mut editor = open(&place);
    editor.apply(RENAME);
    editor.settle();
    assert!(!editor.has("Name of block source"));
    editor.click("block gen: renamed to source");
    editor.settle();
    assert_eq!(editor.value("Name"), "source");
    // The list stays for the next one.
    assert!(editor.has("block gen: renamed to source"));
}

#[test]
fn a_removed_item_is_no_link() {
    let place = Place::new();
    let mut editor = open(&place);
    editor.apply(r#"[{"op": "remove_block", "in": "system.nfgraph", "name": "slow_src"}]"#);
    editor.settle();
    let nodes = editor
        .harness
        .query_all_by_label_contains("slow_src: removed");
    let lines: Vec<String> = nodes
        // A text that is no button has its content as the value.
        .filter_map(|node| node.accesskit_node().value())
        .collect();
    assert!(!lines.is_empty());
    for line in &lines {
        assert!(!is_link(&editor, line), "{line}");
    }
    let position = editor.center(&lines[0]);
    editor.pointer(position);
    editor.wait(1.0);
    assert!(editor.has("Removed, not in the present state"));
}

#[test]
fn a_changed_input_shows_its_wire() {
    let place = Place::new();
    let mut editor = open(&place);
    editor.apply(
        r#"[{"op": "connect", "in": "system.nfgraph", "block": "sine", "input": "in", "from": "lp.out"}]"#,
    );
    editor.settle();
    editor.click("sine.in: gen.out -> lp.out");
    editor.settle();
    assert!(editor.has("Wire"));
    assert_eq!(editor.value("Target"), "sine.in");
}
