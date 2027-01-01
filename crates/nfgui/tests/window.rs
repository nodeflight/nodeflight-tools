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

//! The editor without a display.

mod support;

use std::fs;
use std::process::Command;

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, TouchPhase,
    ViewportCommand, pos2, vec2,
};
use egui_kittest::kittest::{NodeT, Queryable};
use nfgui::ViewCommand;
use support::{Editor, PROJECT, Place, TOP};

/// Returns the lines of a graph file without the places and the bends.
fn without_places(text: &str) -> Vec<&str> {
    let is_place = |line: &&str| {
        let line = line.trim_start();
        line.starts_with("at ") || line.starts_with("via ")
    };
    text.lines().filter(|line| !is_place(line)).collect()
}

/// Returns the line with the place of a block.
fn place_of(text: &str, block: &str) -> String {
    let mut lines = text.lines();
    let start = format!("block {block} ");
    lines.find(|line| line.starts_with(&start));
    let place = lines.next().unwrap_or_default();
    place.trim().to_owned()
}

/// Returns whether the last frames asked the window to close.
fn closes(editor: &Editor) -> bool {
    let output = editor.harness.output();
    let commands = output.viewport_output.values();
    commands
        .flat_map(|viewport| &viewport.commands)
        .any(|command| *command == ViewportCommand::Close)
}

#[test]
fn a_window_without_a_project_opens_one() {
    let place = Place::new();
    let mut editor = place.start(None);
    assert!(editor.has("No open project"));
    assert!(!editor.is_enabled("Save") && !editor.is_enabled("Undo"));
    // The user cancels the dialog.
    editor.key(Modifiers::COMMAND, Key::O);
    assert!(!editor.has("gen"));
    *editor.choice.borrow_mut() = Some(place.path(PROJECT));
    editor.key(Modifiers::COMMAND, Key::O);
    editor.settle();
    for block in ["fast_src", "filt", "gen", "lp", "sine", "slow_src"] {
        assert!(editor.has(block), "{block}");
    }
    assert!(editor.has("bench-lib"));
    // The next window offers the project.
    drop(editor);
    let mut editor = place.start(None);
    editor.click(PROJECT);
    editor.settle();
    assert!(editor.has("gen"));
}

#[test]
fn a_file_that_does_not_open_shows_an_error() {
    let place = Place::new();
    let mut editor = place.start(Some(&place.path("none.nfproj")));
    assert!(editor.has_part("error]:"));
    editor.click("Dismiss");
    assert!(!editor.has_part("error]:"));
    assert!(editor.has("No open project"));
}

#[test]
fn a_move_changes_only_places() {
    let place = Place::new();
    let before = place.read(TOP);
    let mut editor = place.open();
    assert!(!editor.is_enabled("Save"));
    editor.drag("gen", vec2(-60.0, 40.0));
    assert!(editor.has_part("Unsaved changes"));
    // Only a save writes.
    assert_eq!(place.read(TOP), before);
    editor.save();
    assert!(editor.has("Saved 1 file"));
    assert!(!editor.has_part("Unsaved changes"));
    let after = place.read(TOP);
    assert_ne!(place_of(&after, "gen"), place_of(&before, "gen"));
    assert_eq!(without_places(&after), without_places(&before));
    for block in ["fast_src", "filt", "lp", "sine", "slow_src"] {
        assert_eq!(place_of(&after, block), place_of(&before, block));
    }
}

#[test]
fn a_move_goes_to_the_grid() {
    let place = Place::new();
    let mut editor = place.open();
    editor.drag("gen", vec2(-33.0, 47.0));
    editor.save();
    let line = place_of(&place.read(TOP), "gen");
    let numbers = line.split(' ').skip(1).map(|number| number.parse());
    let numbers: Vec<i32> = numbers.map(|n| n.expect("place is whole")).collect();
    assert_eq!(numbers.len(), 2, "{line}");
    assert!(numbers.iter().all(|number| number % 10 == 0), "{line}");
}

#[test]
fn undo_and_redo_restore_the_texts() {
    let place = Place::new();
    let before = place.read(TOP);
    let mut editor = place.open();
    editor.drag("gen", vec2(-60.0, 40.0));
    editor.drag("sine", vec2(0.0, 60.0));
    editor.save();
    let after = place.read(TOP);
    editor.undo();
    editor.undo();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(place.read(TOP), before);
    editor.redo();
    editor.click("Redo");
    editor.save();
    assert_eq!(place.read(TOP), after);
}

#[test]
fn several_blocks_move_in_one_step() {
    let place = Place::new();
    let before = place.read(TOP);
    let mut editor = place.open();
    let position = editor.center("gen");
    editor.pointer(position);
    for pressed in [true, false] {
        editor.button(position, pressed, Modifiers::NONE);
    }
    let position = editor.center("sine");
    editor.pointer(position);
    for pressed in [true, false] {
        editor.button(position, pressed, Modifiers::SHIFT);
    }
    editor.drag("gen", vec2(-60.0, 40.0));
    editor.save();
    let after = place.read(TOP);
    for block in ["gen", "sine"] {
        assert_ne!(place_of(&after, block), place_of(&before, block));
    }
    editor.undo();
    editor.save();
    assert_eq!(place.read(TOP), before);
}

/// The block ends up to the left of the bends of its wire.
#[test]
fn a_move_drops_obsolete_bends_in_the_same_step() {
    let place = Place::new();
    let bent = "input in from=\"lp.out\" {\n        via 400 70\n        via 400 0\n    }";
    place.edit(TOP, "input in from=\"lp.out\"", bent);
    let before = place.read(TOP);
    let mut editor = place.open();
    editor.drag("filt", vec2(-60.0, 40.0));
    editor.save();
    let after = place.read(TOP);
    assert!(!after.contains("via "), "{after}");
    assert_eq!(place_of(&after, "filt"), "at 380 90");
    editor.undo();
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(place.read(TOP), before);
}

#[test]
fn an_instance_opens_read_only_and_leads_back() {
    let place = Place::new();
    let library = place.read("lib/nf-wave/lowpass1.nfgraph");
    let mut editor = place.open();
    editor.double_click("lp");
    assert!(editor.has("err") && editor.has("rate") && !editor.has("gen"));
    assert!(editor.has_part("Read-only"));
    editor.drag("err", vec2(0.0, 60.0));
    assert!(editor.has_part("[access error]: Cannot edit graph of library"));
    assert!(!editor.has_part("Unsaved changes"));
    editor
        .harness
        .get_by_role_and_label(Role::Link, "system")
        .click();
    editor.settle();
    assert!(editor.has("gen") && !editor.has("err"));
    assert!(!editor.has_part("Read-only"));
    // The way back also has a key.
    editor.double_click("lp");
    editor.key(Modifiers::ALT, Key::ArrowUp);
    assert!(editor.has("gen"));
    // A module has no graph.
    editor.double_click("filt");
    assert!(editor.has("gen"));
    assert_eq!(place.read("lib/nf-wave/lowpass1.nfgraph"), library);
}

/// The open instance leads to another graph after the reload.
#[test]
fn a_reload_leaves_an_instance_that_is_gone() {
    let place = Place::new();
    let mut editor = place.open();
    editor.double_click("lp");
    assert!(editor.has("err"));
    place.edit(
        TOP,
        "block lp graph=\"wave/lowpass1\"",
        "block other graph=\"wave/lowpass1\"",
    );
    place.edit(TOP, "from=\"lp.out\"", "from=\"other.out\"");
    editor.signal();
    editor.press("Reload");
    editor.settle();
    assert!(editor.has("other") && !editor.has("err"));
    assert!(!editor.is_enabled("Graph above"));
}

#[test]
fn a_view_command_for_an_unknown_graph_fails() {
    let place = Place::new();
    let mut editor = place.open();
    let command = ViewCommand::OpenGraph("none.nfgraph".to_owned());
    let result = editor.harness.state_mut().view(command);
    assert_eq!(
        result,
        Err("[view error]: Unknown graph none.nfgraph".to_owned())
    );
    editor.steps(3);
    assert!(editor.has("gen"));
}

#[test]
fn graphs_open_in_tabs() {
    let place = Place::new();
    let mut editor = place.open();
    editor.click("Graph wave/sine_gen");
    assert!(!editor.has("gen"));
    assert!(editor.has("Close wave/sine_gen") && editor.has("Close system"));
    editor.press("system");
    assert!(editor.has("gen"));
    editor.click("Close system");
    assert!(!editor.has("gen") && !editor.has("Close system"));
    editor.click("Close wave/sine_gen");
    assert!(editor.has("Open a graph from the panel Project"));
    editor.click("Graph system");
    assert!(editor.has("gen"));
}

#[test]
fn panels_close_and_open() {
    let place = Place::new();
    let mut editor = place.open();
    for (panel, content) in [("Panel Project", "Graph system"), ("Panel Problems", "")] {
        let shows = |editor: &Editor| {
            let title = panel.trim_start_matches("Panel ");
            editor.has(title) && (content.is_empty() || editor.has(content))
        };
        assert!(shows(&editor), "{panel}");
        for expected in [false, true] {
            editor.open_panel_menu();
            editor.click(panel);
            editor.steps(10);
            assert_eq!(shows(&editor), expected, "{panel}");
        }
    }
}

#[test]
fn fit_shows_the_whole_graph() {
    let place = Place::new();
    let mut editor = place.open();
    let before = editor.center("gen");
    let canvas = editor.harness.get_by_role(Role::Canvas).rect();
    editor.pointer(canvas.center());
    let event = Event::Zoom(3.0);
    editor.harness.event(event);
    editor.steps(5);
    assert!(editor.center("gen").distance(before) > 50.0);
    editor.click("Fit graph");
    editor.steps(5);
    assert!(editor.center("gen").distance(before) < 1.0);
}

/// Turns the mouse wheel by a number of notches at a place, away from the user above 0.
fn wheel(editor: &mut Editor, position: Pos2, modifiers: Modifiers, notches: f32) {
    editor.pointer(position);
    editor.harness.event_modifiers(
        Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, notches),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers,
        },
        modifiers,
    );
    editor.wait(1.0);
}

#[test]
fn the_wheel_zooms_the_graph_at_the_pointer() {
    let place = Place::new();
    let mut editor = place.open();
    let width = |editor: &Editor| editor.center("lp").x - editor.center("gen").x;
    let (fixed, before) = (editor.center("gen"), width(&editor));
    wheel(&mut editor, fixed, Modifiers::NONE, 2.0);
    let near = width(&editor);
    assert!(near > before * 1.1, "{near} after {before}");
    assert!(editor.center("gen").distance(fixed) < 1.0);
    wheel(&mut editor, fixed, Modifiers::NONE, -2.0);
    assert!((width(&editor) - before).abs() < 1.0);

    wheel(&mut editor, fixed, Modifiers::SHIFT, 2.0);
    let moved = editor.center("gen") - fixed;
    assert!(moved.x.abs() > 10.0 && moved.y.abs() < 1.0, "{moved}");
    assert!((width(&editor) - before).abs() < 1.0);
}

#[test]
fn the_wheel_scrolls_a_panel_beside_the_graph() {
    let place = Place::new();
    let mut editor = place.open();
    editor.click("Catalog");
    editor.steps(3);
    let names = ["gen", "lp"];
    let graph = |editor: &Editor| names.map(|name| editor.center(name));
    let canvas = editor.harness.get_by_role(Role::Canvas).rect();
    let entries = |editor: &Editor| -> Vec<(String, f32)> {
        let nodes = editor.harness.get_all_by_role(Role::Button);
        let nodes = nodes.filter(|node| {
            let rect = node.rect();
            rect.right() < canvas.left() && rect.top() > canvas.center().y
        });
        let label = |node: &egui_kittest::Node<'_>| node.accesskit_node().label();
        nodes
            .filter_map(|node| Some((label(&node)?, node.rect().top())))
            .collect()
    };
    let (blocks, before) = (graph(&editor), entries(&editor));
    assert!(!before.is_empty());
    // Close to the border of the graph.
    let position = pos2(canvas.left() - 12.0, canvas.center().y);
    wheel(&mut editor, position, Modifiers::NONE, -3.0);
    assert_ne!(entries(&editor), before);
    assert_eq!(graph(&editor), blocks);

    let scrolled = entries(&editor);
    let position = pos2(canvas.left() + 4.0, canvas.center().y);
    wheel(&mut editor, position, Modifiers::NONE, -3.0);
    assert_eq!(entries(&editor), scrolled);
    assert_ne!(graph(&editor), blocks);
}

#[test]
fn closing_without_unsaved_changes_asks_nothing() {
    let place = Place::new();
    let mut editor = place.open();
    let frame = editor.harness.input_mut();
    let viewport = frame.viewports.entry(frame.viewport_id).or_default();
    viewport.events.push(eframe::egui::ViewportEvent::Close);
    editor.harness.step();
    assert!(closes(&editor));
}

#[test]
fn closing_with_unsaved_changes_asks() {
    let place = Place::new();
    let before = place.read(TOP);
    let mut editor = place.open();
    editor.drag("gen", vec2(-60.0, 40.0));
    editor.wait(3.5);
    assert_eq!(place.recovery().len(), 1);

    editor.close();
    assert!(editor.has("Save changes of bench-lib?") && !closes(&editor));
    editor.press("Cancel");
    assert!(!editor.has("Save changes of bench-lib?"));
    assert!(editor.has_part("Unsaved changes"));
    // Escape is a cancel as well.
    editor.close();
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!editor.has("Save changes of bench-lib?"));
    assert!(editor.has_part("Unsaved changes"));

    editor.close();
    editor.harness.get_by_label("Discard").click();
    assert!(runs_until_close(&mut editor));
    assert_eq!(place.read(TOP), before);
    assert!(place.recovery().is_empty());

    let mut editor = place.open();
    assert!(!editor.has("Restore"));
    editor.drag("gen", vec2(-60.0, 40.0));
    editor.close();
    let dialog = editor
        .harness
        .get_all_by_role_and_label(Role::Button, "Save");
    dialog.last().expect("dialog has the button").click();
    assert!(runs_until_close(&mut editor));
    assert_ne!(place.read(TOP), before);
}

fn runs_until_close(editor: &mut Editor) -> bool {
    (0..5).any(|_| {
        editor.harness.step();
        closes(editor)
    })
}

#[test]
fn another_project_waits_for_unsaved_changes() {
    let place = Place::new();
    let other = Place::new();
    let mut editor = place.open();
    editor.drag("gen", vec2(-60.0, 40.0));
    // The open project stays as it is.
    *editor.choice.borrow_mut() = Some(place.path(PROJECT));
    editor.key(Modifiers::COMMAND, Key::O);
    assert!(editor.has("Project is already open"));
    assert!(editor.has_part("Unsaved changes"));
    *editor.choice.borrow_mut() = Some(other.path(PROJECT));
    editor.key(Modifiers::COMMAND, Key::O);
    editor.press("Cancel");
    assert!(editor.has_part("Unsaved changes"));
    *editor.choice.borrow_mut() = Some(other.path(PROJECT));
    editor.key(Modifiers::COMMAND, Key::O);
    editor.press("Discard");
    editor.settle();
    assert!(editor.has("gen") && !editor.has_part("Unsaved changes"));
}

const OLD_GEN: &str = "at 40 50";
const NEW_GEN: &str = "at 40 -150";

#[test]
fn a_change_from_outside_is_offered() {
    let place = Place::new();
    let mut editor = place.open();
    let before = editor.center("gen") - editor.center("lp");
    let on_window = editor.center("gen");
    place.edit(TOP, OLD_GEN, NEW_GEN);
    editor.signal();
    assert!(editor.has_part("Files changed on disk: system.nfgraph"));
    assert_eq!(editor.center("gen") - editor.center("lp"), before);
    // The offer lies over the graph and does not move it.
    assert_eq!(editor.center("gen"), on_window);
    // A click on it does not reach the graph, where one on an empty place deselects.
    editor.select("gen");
    let offer = editor
        .harness
        .get_by_label_contains("Files changed on disk: system.nfgraph")
        .rect()
        .center();
    editor.click_at(offer);
    assert!(editor.has("Name"));
    editor.press("Later");
    assert_eq!(editor.center("gen"), on_window);
    assert!(!editor.has_part("Files changed on disk: system.nfgraph"));
    // The state bar leads to the offer.
    editor
        .harness
        .get_by_label_contains("Files changed on disk")
        .click();
    editor.steps(3);
    editor.press("Reload");
    editor.settle();
    assert_ne!(editor.center("gen") - editor.center("lp"), before);
    assert!(!editor.has_part("Files changed on disk"));
    assert!(!editor.has_part("Unsaved changes"));
    // A reload is a step.
    editor.undo();
    assert!(editor.has_part("Unsaved changes"));
    editor.save();
    assert_eq!(place_of(&place.read(TOP), "gen"), OLD_GEN);
}

/// A watcher can miss a change.
#[test]
fn files_are_compared_when_the_window_gets_the_focus() {
    let place = Place::new();
    let mut editor = place.open();
    place.edit(TOP, OLD_GEN, NEW_GEN);
    editor.steps(5);
    assert!(!editor.has_part("Files changed on disk"));
    for focused in [false, true] {
        editor.harness.input_mut().focused = focused;
        editor.harness.event(Event::WindowFocused(focused));
        editor.steps(2);
    }
    assert!(editor.has_part("Files changed on disk"));
}

/// Opens the editor with a moved block, and another program changes the file.
fn conflict(place: &Place) -> Editor {
    let mut editor = place.open();
    editor.drag("sine", vec2(0.0, 60.0));
    place.edit(TOP, OLD_GEN, NEW_GEN);
    editor
}

#[test]
fn a_reload_beside_unsaved_changes_is_a_step() {
    let place = Place::new();
    let sine = place_of(&place.read(TOP), "sine");
    let mut editor = conflict(&place);
    editor.signal();
    assert!(editor.has("- system.nfgraph"));
    editor.press("Reload");
    editor.settle();
    assert!(!editor.has_part("Unsaved changes"));
    assert_eq!(place_of(&place.read(TOP), "gen"), NEW_GEN);
    // The own change comes back.
    editor.undo();
    editor.save();
    assert_eq!(place_of(&place.read(TOP), "gen"), OLD_GEN);
    assert_ne!(place_of(&place.read(TOP), "sine"), sine);
}

#[test]
fn kept_changes_overwrite_the_file_and_a_new_change_asks_again() {
    let place = Place::new();
    let mut editor = conflict(&place);
    editor.signal();
    editor.press("Keep mine");
    assert!(!editor.has_part("Files changed on disk"));
    place.edit(TOP, NEW_GEN, "at 40 -160");
    // The save compares the files by itself.
    editor.save();
    assert!(editor.has("Files changed on disk"));
    assert_eq!(place_of(&place.read(TOP), "gen"), "at 40 -160");
    editor.press("Keep mine");
    editor.save();
    assert!(!editor.has_part("Files changed on disk"));
    assert_eq!(place_of(&place.read(TOP), "gen"), OLD_GEN);
}

#[test]
fn an_open_choice_refuses_the_save() {
    let place = Place::new();
    let mut editor = conflict(&place);
    editor.signal();
    editor.press("Decide later");
    assert!(!editor.has("Decide later"));
    // The project stays editable.
    editor.drag("filt", vec2(0.0, -40.0));
    editor.signal();
    assert!(!editor.has("Decide later"));
    editor.save();
    assert!(editor.has("Decide later") && !editor.has_part("error]:"));
    assert_eq!(place_of(&place.read(TOP), "gen"), NEW_GEN);
    editor.key(Modifiers::NONE, Key::Escape);
    assert!(!editor.has("Decide later"));
    assert_eq!(place_of(&place.read(TOP), "gen"), NEW_GEN);
}

/// Leaves a run with unsaved changes as a crash does. Returns the unsaved place.
fn crash(place: &Place) {
    let mut editor = place.open();
    editor.drag("sine", vec2(0.0, 60.0));
    assert!(place.recovery().is_empty());
    editor.wait(3.5);
    assert_eq!(place.recovery().len(), 1);
}

#[test]
fn unsaved_changes_of_a_crash_come_back() {
    let place = Place::new();
    let before = place.read(TOP);
    crash(&place);
    let mut editor = place.open();
    assert!(editor.has("Restore unsaved changes?") && editor.has("- system.nfgraph"));
    assert!(!editor.has_part("have changed since"));
    // The question needs an answer, and nothing happens before.
    editor.key(Modifiers::NONE, Key::Escape);
    editor.wait(3.5);
    assert!(editor.has("Restore unsaved changes?"));
    assert!(!editor.has_part("Unsaved changes"));
    assert_eq!(place.recovery().len(), 1);
    editor.press("Restore");
    editor.settle();
    assert!(editor.has_part("Unsaved changes"));
    assert_eq!(place.read(TOP), before);
    // It is one step.
    editor.undo();
    assert!(!editor.has_part("Unsaved changes") && !editor.is_enabled("Undo"));
    editor.redo();
    editor.save();
    assert_ne!(
        place_of(&place.read(TOP), "sine"),
        place_of(&before, "sine")
    );
    assert!(place.recovery().is_empty());
}

#[test]
fn a_question_without_an_answer_keeps_the_recovery_file() {
    let place = Place::new();
    crash(&place);
    let mut editor = place.open();
    editor.close();
    drop(editor);
    assert_eq!(place.recovery().len(), 1);
    assert!(place.open().has("Restore unsaved changes?"));
}

#[test]
fn unsaved_changes_of_a_crash_can_go() {
    let place = Place::new();
    let before = place.read(TOP);
    crash(&place);
    let mut editor = place.open();
    editor.press("Discard");
    editor.settle();
    assert!(!editor.has_part("Unsaved changes"));
    assert!(place.recovery().is_empty());
    assert_eq!(place.read(TOP), before);
    assert!(!place.open().has("Restore unsaved changes?"));
}

#[test]
fn a_restore_names_files_that_changed_since() {
    let place = Place::new();
    crash(&place);
    place.edit(TOP, OLD_GEN, NEW_GEN);
    let mut editor = place.open();
    assert!(editor.has_part("have changed since"));
    editor.press("Restore");
    editor.settle();
    // The content on disk is a step away.
    editor.undo();
    assert!(!editor.has_part("Unsaved changes"));
    editor.redo();
    editor.save();
    assert_eq!(place_of(&place.read(TOP), "gen"), OLD_GEN);
}

#[test]
fn a_damaged_recovery_file_is_kept_aside() {
    let place = Place::new();
    crash(&place);
    let path = place.recovery().remove(0);
    fs::write(&path, "{").expect("file is writable");
    let editor = place.open();
    assert!(editor.has_part("[state error]: Invalid recovery file"));
    assert!(path.with_extension("damaged").exists());
}

#[test]
fn a_text_error_leaves_the_last_state_read_only() {
    let place = Place::new();
    let mut editor = place.open();
    place.edit(TOP, "block gen graph", "block gen {graph");
    editor.signal();
    editor.press("Reload");
    editor.settle();
    assert!(editor.has("gen") && editor.has_part("Read-only"));
    assert!(editor.has_part("shows the last state"));
    assert!(editor.has_part("system.nfgraph:"));
    let broken = place.read(TOP);
    editor.drag("lp", vec2(0.0, 60.0));
    assert!(editor.has_part("[project error]: Cannot edit project with errors"));
    assert_eq!(place.read(TOP), broken);
    // Editing goes on when the text is valid.
    place.edit(TOP, "block gen {graph", "block gen graph");
    editor.signal();
    editor.press("Reload");
    editor.settle();
    assert!(!editor.has_part("Read-only"));
    editor.drag("lp", vec2(0.0, 60.0));
    assert!(editor.has_part("Unsaved changes"));
}

#[test]
fn a_project_that_starts_with_a_text_error_opens_after_the_repair() {
    let place = Place::new();
    place.edit(TOP, "block gen graph", "block gen {graph");
    let mut editor = place.open();
    assert!(editor.has("The project has errors"));
    assert!(editor.has_part("system.nfgraph:"));
    place.edit(TOP, "block gen {graph", "block gen graph");
    editor.signal();
    editor.press("Reload");
    editor.settle();
    assert!(editor.has("gen"));
}

/// An undo with the keyboard changes the graph below a held block.
#[test]
fn a_change_of_the_project_ends_a_drag() {
    let place = Place::new();
    let mut editor = place.open();
    editor.drag("sine", vec2(0.0, 60.0));
    let end = editor.grab("gen", vec2(-60.0, 40.0));
    editor.undo();
    editor.pointer(end + vec2(30.0, 0.0));
    editor.release(end);
    assert!(!editor.has_part("Unsaved changes") && !editor.is_enabled("Undo"));
    // The next drag works.
    editor.drag("gen", vec2(-60.0, 40.0));
    assert!(editor.has_part("Unsaved changes"));
}

/// Both reach the window in one frame, so the picture of the drag is out of date
/// when the move applies.
#[test]
fn a_drop_together_with_an_undo_fails() {
    let place = Place::new();
    let mut editor = place.open();
    editor.drag("sine", vec2(0.0, 60.0));
    let end = editor.grab("gen", vec2(-60.0, 40.0));
    let undo = Event::Key {
        key: Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    let drop = Event::PointerButton {
        pos: end,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    };
    editor.harness.input_mut().events.extend([undo, drop]);
    editor.settle();
    assert!(editor.has_part("error]:"));
    assert!(!editor.has_part("Unsaved changes") && !editor.is_enabled("Undo"));
}

#[test]
fn a_question_ends_a_drag_and_the_reload_moves_nothing() {
    let place = Place::new();
    let mut editor = conflict(&place);
    let end = editor.grab("gen", vec2(-60.0, 40.0));
    editor.signal();
    editor.pointer(end + vec2(30.0, 0.0));
    editor.release(end);
    editor.press("Reload");
    editor.settle();
    assert!(!editor.has_part("Unsaved changes"));
    let text = place.read(TOP);
    editor.save();
    assert_eq!(place.read(TOP), text);
}

#[test]
fn problems_name_what_the_compiler_finds() {
    let place = Place::new();
    place.edit(TOP, "from=\"lp.out\"", "from=\"lp.none\"");
    let mut editor = place.open();
    assert!(editor.has_part("Does not build: 1 error"));
    assert!(editor.has_part("none"));
    editor.close();
}

#[test]
fn arguments_open_no_window() {
    let run = |argument: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_nfgui"))
            .arg(argument)
            .output();
        let output = output.expect("nfgui runs");
        let text = |bytes| String::from_utf8(bytes).expect("output is UTF-8");
        (
            output.status.code(),
            text(output.stdout),
            text(output.stderr),
        )
    };
    let (code, out, err) = run("--version");
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert_eq!(out, format!("nfgui {}\n", env!("CARGO_PKG_VERSION")));
    assert!(run("--help").1.contains("Usage: nfgui"));
    let error = "[usage error]: Unknown argument `--none`\n";
    assert_eq!(run("--none"), (Some(2), String::new(), error.to_owned()));
}
