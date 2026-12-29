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

//! The two views of the panel Catalog in the editor without a display.

mod support;

use std::fs;

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, Modifiers, Shape, pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use support::common::projects::{complete, project, servo_wave};
use support::{Editor, Place, TOP};

const SEARCH: &str = "Search catalog";
/// File with the settings in the state directory.
const SETTINGS: &str = "settings.json";

fn open(place: &Place) -> Editor {
    let mut editor = place.open();
    editor.click("Catalog");
    editor
}

fn open_blocks(place: &Place) -> Editor {
    let mut editor = open(place);
    editor.click("Blocks");
    editor
}

fn search(editor: &mut Editor, text: &str) {
    editor.type_into(SEARCH, text);
}

/// Returns the accessible names of the parts in their order, with their state.
fn offers(editor: &Editor) -> Vec<(String, bool)> {
    let nodes = editor.harness.query_all_by_label_contains("Block ");
    let nodes = nodes.map(|node| {
        let node = node.accesskit_node();
        (node.label().unwrap_or_default(), node.is_disabled())
    });
    nodes
        .filter(|(name, _)| name.starts_with("Block "))
        .collect()
}

fn is_chosen(editor: &Editor, view: &str) -> bool {
    let button = editor
        .harness
        .get_by_role_and_label(Role::RadioButton, view);
    button.accesskit_node().toggled() == Some(eframe::egui::accesskit::Toggled::True)
}

/// Returns whether the window shows a text with exactly this content.
fn is_painted(editor: &Editor, text: &str) -> bool {
    let mut shapes = editor.harness.output().shapes.iter();
    shapes.any(|clipped| match &clipped.shape {
        Shape::Text(own) => {
            own.galley.text() == text && clipped.clip_rect.intersects(own.visual_bounding_rect())
        }
        _ => false,
    })
}

#[test]
fn both_views_offer_the_same_parts() {
    let place = Place::new();
    let mut editor = open(&place);
    // One graph contains the open one.
    editor.click("Project");
    editor.click("Graph wave/lowpass1");
    editor.settle();
    editor.click("Catalog");
    for (text, headings) in [
        ("", &["Modules", "Library wave"][..]),
        ("mul", &["Modules"]),
        ("wave/low", &["Library wave"]),
        ("two float", &["Modules"]),
        ("nothing like this", &[]),
    ] {
        search(&mut editor, text);
        let mut found = Vec::new();
        for view in ["List", "Blocks"] {
            editor.click(view);
            assert!(is_chosen(&editor, view));
            assert_eq!(
                editor.has("No match"),
                headings.is_empty(),
                "{view}: {text}"
            );
            for heading in ["Modules", "Library wave"] {
                let is_there = headings.contains(&heading);
                assert_eq!(editor.has(heading), is_there, "{view}: {text}");
            }
            found.push(offers(&editor));
        }
        assert_eq!(found[0], found[1], "{text}");
        assert_eq!(found[0].is_empty(), headings.is_empty());
    }
}

#[test]
fn a_double_click_on_a_block_adds_it() {
    let place = Place::new();
    let mut editor = open_blocks(&place);
    for name in ["mul_f", "map_f"] {
        search(&mut editor, name);
        editor.double_click(&format!("Block {name}"));
        assert_eq!(editor.value("Name"), name);
    }
    editor.save();
    let graph = place.read(TOP);
    assert!(graph.contains("block mul_f module=mul_f {"));
    assert!(graph.contains("block map_f module=map_f {"));
}

#[test]
fn a_block_is_dragged_to_the_graph() {
    let place = Place::new();
    let mut editor = open_blocks(&place);
    for (name, block, y) in [
        ("sub_f", "sub_f", 480.0),
        ("wave/sine_gen", "sine_gen", 180.0),
    ] {
        search(&mut editor, name);
        let end = pos2(700.0, y);
        editor.drag_at(editor.center(&format!("Block {name}")), end);
        let center = editor.center(block);
        assert!((center - end).length() < 20.0, "{center} {end}");
    }
}

#[test]
fn a_block_that_the_graph_cannot_have_is_dimmed_with_the_reason() {
    let place = Place::new();
    let mut editor = open_blocks(&place);
    editor.click("Project");
    editor.click("Graph wave/lowpass1");
    editor.settle();
    editor.click("Catalog");
    search(&mut editor, "wave/lowpass1");
    let reason = "Not available: is the open graph";
    let name = format!("Block wave/lowpass1, {reason}");
    assert!(!editor.is_enabled(&name) && !editor.has(reason));
    editor.pointer(editor.center(&name));
    editor.wait(1.0);
    assert!(editor.has(reason));
    editor.double_click(&name);
    editor.drag_at(editor.center(&name), pos2(700.0, 480.0));
    assert!(!editor.is_enabled("Undo") && !editor.has_part("[access error]"));
}

/// The top graph can have the module, and a graph below it shows why it cannot.
#[test]
fn a_module_of_the_top_graph_is_dimmed_below_it_with_the_reason() {
    for view in ["List", "Blocks"] {
        let place = Place::new();
        // A graph of the project, which can be edited.
        let library = "library wave path";
        let list = format!("graph mine \"mine.nfgraph\"\n{library}");
        place.edit(support::PROJECT, library, &list);
        let text = "nodeflight-graph version=1\nschedule loop\n";
        fs::write(place.path("mine.nfgraph"), text).expect("file is writable");
        let mut editor = open(&place);
        editor.click(view);
        assert!(!offers(&editor).iter().any(|(_, is_disabled)| *is_disabled));
        editor.click("Project");
        editor.click("Graph mine");
        editor.settle();
        editor.click("Catalog");
        for (module, reason) in [
            ("servo", "Not available: hardware block, top graph only"),
            (
                "sch_decim",
                "Not available: schedule source, top graph only",
            ),
        ] {
            search(&mut editor, module);
            let name = format!("Block {module}, {reason}");
            assert!(!editor.is_enabled(&name) && !editor.has(reason), "{view}");
            editor.pointer(editor.center(&name));
            editor.wait(1.0);
            assert!(editor.has(reason), "{view}");
            editor.double_click(&name);
            editor.drag_at(editor.center(&name), pos2(700.0, 480.0));
            let node = editor.harness.get_by_label(&name);
            node.focus();
            node.click_accesskit();
            editor.key(Modifiers::NONE, Key::Enter);
            assert!(!editor.is_enabled("Undo") && !editor.has_part("[edit error]"));
        }
        search(&mut editor, "mul_f");
        editor.double_click("Block mul_f");
        assert!(editor.is_enabled("Undo"));
    }
}

#[test]
fn the_description_of_a_block_is_under_the_pointer() {
    let place = Place::new();
    let mut editor = open_blocks(&place);
    search(&mut editor, "add_f");
    let text = "Adds any number of float links on each run of a schedule.";
    assert!(!editor.has_part(text));
    editor.pointer(editor.center("Block add_f"));
    editor.wait(1.0);
    assert!(editor.has_part(text));
}

#[test]
fn a_narrow_panel_has_every_part() {
    for view in ["List", "Blocks"] {
        let place = Place::new();
        let mut editor = open(&place);
        editor.click(view);
        let count = offers(&editor).len();
        let edge = editor.harness.get_by_label("Search catalog").rect().left() + 282.0;
        let start = pos2(edge, 400.0);
        editor.drag_at(start, pos2(5.0, 400.0));
        let limit = 80.0;
        for name in [SEARCH, "List", "Blocks"] {
            let rect = editor.harness.get_by_label(name).rect();
            assert!(
                rect.width() > 15.0 && rect.right() <= limit,
                "{view} {name}: {rect}"
            );
        }
        let blocks = offers(&editor);
        assert_eq!(blocks.len(), count);
        // A line of the list keeps the width of a name with a sign, and the panel cuts it.
        for (name, _) in blocks.iter().filter(|_| view == "Blocks") {
            let rect = editor.harness.get_by_label(name).rect();
            assert!(
                rect.is_positive() && rect.right() <= limit,
                "{name}: {rect}"
            );
        }
    }
}

#[test]
fn only_blocks_in_view_are_drawn() {
    let place = Place::new();
    let mut editor = open_blocks(&place);
    assert!(is_painted(&editor, "and_b") && !is_painted(&editor, "threshold_f"));
    editor.reveal("Block threshold_f");
    assert!(!is_painted(&editor, "and_b") && is_painted(&editor, "threshold_f"));
}

/// The focus moves through the blocks as through the lines, and into view.
#[test]
fn the_keyboard_reaches_every_part() {
    for view in ["List", "Blocks"] {
        let place = Place::new();
        let mut editor = open(&place);
        editor.click(view);
        let names: Vec<_> = offers(&editor).into_iter().map(|(name, _)| name).collect();
        editor.click(SEARCH);
        // The two buttons come first.
        editor.key(Modifiers::NONE, Key::Tab);
        editor.key(Modifiers::NONE, Key::Tab);
        for name in &names {
            editor.key(Modifiers::NONE, Key::Tab);
            assert!(
                editor.harness.get_by_label(name).is_focused(),
                "{view} {name}"
            );
        }
        editor.wait(1.0);
        let last = names.last().expect("catalog has parts");
        let rect = editor.harness.get_by_label(last).rect();
        assert!(rect.top() > 60.0 && rect.bottom() < 760.0, "{view}: {rect}");
        editor.key(Modifiers::NONE, Key::Enter);
        editor.settle();
        assert!(editor.is_enabled("Undo"), "{view}: Enter adds the part");
    }
}

#[test]
fn the_view_is_kept_for_the_next_run() {
    let place = Place::new();
    let path = place.state.path().join(SETTINGS);
    let mut editor = open(&place);
    assert!(is_chosen(&editor, "List") && !is_chosen(&editor, "Blocks"));
    editor.click("List");
    // The click on the tab has written the places of the panels.
    let settings = fs::read_to_string(&path).expect("file exists");
    assert!(!settings.contains("\"catalog\":"), "{settings}");
    editor.click("Blocks");
    assert!(is_chosen(&editor, "Blocks"));
    drop(editor);
    let editor = open(&place);
    assert!(is_chosen(&editor, "Blocks"));
    drop(editor);
    fs::write(&path, "{\"catalog\": ").expect("file is writable");
    let editor = open(&place);
    assert!(is_chosen(&editor, "List") && !editor.has_part("[state error]"));
}

#[test]
fn a_view_that_cannot_be_kept_is_reported() {
    let place = Place::new();
    fs::create_dir(place.state.path().join(SETTINGS)).expect("directory is writable");
    let mut editor = open_blocks(&place);
    assert!(is_chosen(&editor, "Blocks"));
    editor.steps(3);
    assert!(editor.has_part("[state error]: Cannot write "));
}

#[test]
fn every_catalog_is_drawn() {
    for (files, name) in [
        (project("bench-lib"), "bench-lib"),
        (servo_wave(), "servo-wave"),
        (complete("sim"), "sim"),
        (complete("free"), "free"),
    ] {
        let place = Place::with(&files);
        let mut editor = place.start(Some(&place.path(&format!("{name}.nfproj"))));
        editor.click("Catalog");
        editor.click("Blocks");
        let names = offers(&editor);
        assert!(names.len() > 5, "{name}");
        for (part, _) in names {
            editor.reveal(&part);
            let rect = editor.harness.get_by_label(&part).rect();
            assert!(rect.area() > 0.0, "{part}");
        }
    }
}
