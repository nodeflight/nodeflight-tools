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

//! New graphs of the project in the editor without a display.

mod support;

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers, vec2};
use egui_kittest::kittest::Queryable;
use nf_app::Workspace;
use nf_core::diagnostic::Severity;
use nf_core::netlist::Directory;
use support::{Editor, PROJECT, Place, TOP, common};

const HEADER: &str = "nodeflight-graph version=1\n";

/// Asks for a new graph by the menu of the window.
fn ask(editor: &mut Editor) {
    editor.click("Menu");
    // The panel Project has a button of the same name behind the menu.
    let buttons = editor
        .harness
        .query_all_by_role_and_label(Role::Button, "New graph");
    let lowest = buttons.max_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    lowest.expect("menu has the entry").click();
    editor.steps(3);
}

/// From the menu to a saved project that compiles.
#[test]
fn a_new_graph_is_filled_and_saved() {
    // Without the mark of `print_f`, `system` has a rate warning.
    let mut files = common::projects::project("bench-lib");
    let monitor = "catalog/modules/monitor.nfmod";
    common::projects::edit(&mut files, monitor, " downsample=#true", "");
    let place = Place::with(&files);
    let before = place.read(PROJECT);
    let mut editor = place.open();
    editor.select("sine");
    let sine = editor.copy().expect("block is copied");
    // The inspector has a field for the name of a block as well.
    editor.click_at(editor.center("slow_src") + vec2(200.0, 0.0));

    ask(&mut editor);
    assert!(editor.has("Name of the graph"));
    assert_eq!(editor.value("Name"), "graph");
    editor.write("system");
    editor.key(Modifiers::NONE, Key::Enter);
    assert!(editor.has("[edit error]: Duplicate file system.nfgraph"));
    editor.write("a b");
    editor.key(Modifiers::NONE, Key::Enter);
    assert!(editor.has("[edit error]: Invalid name a b"));
    assert_eq!(editor.value("Name"), "a b");
    assert!(!editor.is_enabled("Undo"));
    editor.write("pi");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(!editor.has("Name of the graph"));
    // The new graph is in the active tab, without an item. The warning is about `system`.
    assert!(editor.has("Graph pi.nfgraph"), "inspector shows the graph");
    assert!(!editor.has("sine"));
    assert!(editor.has_part("0 errors, 1 warning"));
    editor.save();
    assert_eq!(place.read("pi.nfgraph"), HEADER);

    // It takes a block of the catalog and a paste.
    editor.click("Catalog");
    editor.type_into("Search catalog", "int_f");
    editor.double_click("Block int_f");
    editor.settle();
    assert!(editor.has("int_f"));
    let below = editor.center("int_f") + vec2(0.0, 150.0);
    editor.pointer(below);
    editor.paste(&sine);
    assert!(editor.has("sine") && editor.has("int_f"));
    editor.undo();
    editor.undo();
    editor.settle();
    assert!(!editor.has("sine") && !editor.has("int_f"));
    editor.save();

    let storage = Directory(place.project.path().to_owned());
    let workspace = Workspace::open(storage, PROJECT).expect("project is readable");
    assert!(workspace.compile().is_ok());
    let mut found = workspace.diagnostics().into_iter();
    assert!(!found.any(|found| found.severity == Severity::Error));

    // One undo takes the graph, its tab and its file away.
    editor.undo();
    editor.settle();
    assert!(!editor.has("Graph pi") && !editor.has("Graph pi.nfgraph"));
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert!(!place.path("pi.nfgraph").exists());
    assert_eq!(place.read(PROJECT), before);
}

#[test]
fn the_dialog_belongs_to_the_project_that_it_was_opened_for() {
    let place = Place::new();
    let before = place.read(PROJECT);
    std::fs::write(place.path("mine.nfgraph"), "mine").expect("file is writable");
    let mut editor = place.open();
    editor.press("New graph");
    editor
        .apply(r#"[{"op": "move_block", "in": "system.nfgraph", "name": "sine", "at": [0, 900]}]"#);
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(editor.has_part("[conflict error]: Changed file system.nfgraph"));
    assert!(!editor.has("Graph graph"));
    editor.press("Cancel");
    assert!(!editor.has("Name of the graph"));
    // A file that is no part of the project stays.
    editor.press("New graph");
    editor.write("mine");
    editor.press("Create");
    assert!(editor.has("[edit error]: Duplicate file mine.nfgraph"));
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!editor.has("Name of the graph"));
    editor.press("New graph");
    editor.press("Create");
    editor.settle();
    assert!(editor.has("Graph graph.nfgraph"));
    // The next proposal is free as well.
    editor.press("New graph");
    assert_eq!(editor.value("Name"), "graph_2");
    editor.press("Cancel");
    assert_eq!(place.read(PROJECT), before, "nothing is saved");
    assert_eq!(place.read("mine.nfgraph"), "mine");
}

#[test]
fn a_new_graph_needs_an_editable_project() {
    let place = Place::new();
    let mut editor = place.start(None);
    editor.click("Menu");
    assert!(!editor.is_enabled("New graph"));

    let mut editor = place.open();
    assert!(editor.is_enabled("New graph"));
    // The present texts do not load any more, and the window shows the last state.
    place.edit(TOP, "nodeflight-graph", "nodeflight-graph (");
    editor.signal();
    editor.settle();
    editor.press("Reload");
    editor.settle();
    assert!(!editor.is_enabled("New graph"));
}

/// The text of a field comes first, as for a save.
#[test]
fn a_refused_entry_stops_the_action() {
    let place = Place::new();
    let mut editor = place.open();
    editor.select("sine");
    editor.type_into("Name", "gen");
    // Here the text of the field and the action arrive in one frame.
    let button = editor
        .harness
        .get_by_role_and_label(Role::Button, "New graph");
    button.click_accesskit();
    editor.settle();
    assert!(!editor.has("Name of the graph"));
    assert!(editor.has("[edit error]: Duplicate block gen, used by block gen"));
    editor.type_into("Name", "gen_2");
    let button = editor
        .harness
        .get_by_role_and_label(Role::Button, "New graph");
    button.click_accesskit();
    editor.settle();
    assert!(editor.has("gen_2") && editor.has("Name of the graph"));
}
