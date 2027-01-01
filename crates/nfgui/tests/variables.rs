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

//! Panel with the values of all params, in the editor without a display.

mod support;

use std::fmt::Write;

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, Rect, TouchPhase, vec2,
};
use egui_kittest::kittest::{NodeT, Queryable};
use nf_core::model::SourceFile;
use nfgui::{PanelKind, ViewCommand};
use support::common::flat;
use support::common::projects::model_text;
use support::{Editor, Files, Place, changes};

const TOP: &str = "top.nfgraph";
const PART: &str = "part.nfgraph";
const VALUES: &str = "b.nfvars";

const GRAPH: &str = r#"nodeflight-graph version=1
schedule fast priority=4
param hertz type=float quantity="angle/time" unit="Hz" default=628.31854 min=6.283185307 max=6283.1855 { doc "Rate of the loop."; }
param level type=float quantity="1" default=2 min=0 max=10
param state type=bool default=#true
param count type=int quantity="1" default=5
block clock module=clock { at 0 0; arg s=fast f=1000.0; }
block time module=elapsed { at 0 200; arg s=fast; }
block part graph=part { at 400 0; arg loop=fast; param other from=level; input in from="time.t"; }
"#;

const INNER: &str = r#"nodeflight-graph version=1
schedule loop
param gain type=float quantity="1" default=1.5
param other type=float quantity="1" default=2.5
inport in quantity="time" { at 0 0; }
outport out from="keep.out" { at 400 0; }
block keep module=gain { at 200 0; arg s=loop; input in from="in"; input k param=gain; }
"#;

fn canonical(name: &str, text: &str) -> Vec<u8> {
    let file = SourceFile {
        name: name.to_owned(),
        bytes: text.as_bytes().to_vec(),
    };
    model_text(&file).expect("text is valid").into_bytes()
}

/// Returns a project with a variables file that has `values`.
fn files(values: &str) -> Files {
    let graph = "graph part \"part.nfgraph\"\ntop \"top.nfgraph\"";
    let mut files = flat::edited(&[(flat::NAME, "top \"top.nfgraph\"", graph)]);
    files.insert(TOP.to_owned(), canonical(TOP, GRAPH));
    files.insert(PART.to_owned(), canonical(PART, INNER));
    let values = format!("nodeflight-vars version=1\n{values}");
    files.insert(VALUES.to_owned(), canonical(VALUES, &values));
    let empty = "nodeflight-vars version=1\n";
    files.insert("a.nfvars".to_owned(), empty.into());
    files
}

/// Opens the project with the panel in front.
fn open(place: &Place) -> Editor {
    let mut editor = place.start(Some(&place.path(flat::NAME)));
    // The panel has a fifth of the height, for more rows than the project has.
    editor.harness.set_size(vec2(1200.0, 1200.0));
    editor.steps(3);
    editor.click("Variables");
    editor
}

/// Returns the place of a widget on the window.
fn rect(editor: &Editor, name: &str) -> Rect {
    editor.harness.get_by_label(name).rect()
}

/// Returns the place of the open graph.
fn graph(editor: &Editor) -> Rect {
    editor.harness.get_by_role(Role::Canvas).rect()
}

/// Runs one action of the user and returns the lines that it changes in the variables
/// file. Checks that it is one step whose undo gives the bytes of every file back.
#[track_caller]
fn changed(values: &str, action: impl FnOnce(&mut Editor)) -> Vec<String> {
    let place = Place::with(&files(values));
    let mut editor = open(&place);
    let read = || [TOP, PART, "a.nfvars", VALUES].map(|path| place.read(path));
    let before = read();
    action(&mut editor);
    assert!(!editor.has_part(" error]"));
    editor.save();
    let after = read();
    assert_eq!(before[..3], after[..3]);
    editor.push("Undo");
    assert!(!editor.is_enabled("Undo"));
    editor.save();
    assert_eq!(read(), before);
    changes(&before[3], &after[3])
}

/// Returns the names of the params in the rows, from the top to the bottom.
fn rows(editor: &Editor) -> Vec<String> {
    let found = editor.harness.query_all_by_label_contains("Show param ");
    let mut found: Vec<(f32, String)> = found
        .filter_map(|node| {
            let label = node.accesskit_node().label()?;
            Some((
                node.rect().top(),
                label.strip_prefix("Show param ")?.to_owned(),
            ))
        })
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn the_panel_shows_the_params_of_the_project() {
    let place = Place::with(&files("value level 3\n"));
    let mut editor = open(&place);
    // `part/other` follows `level`.
    let graph = ["hertz", "level", "state", "count", "part/gain"];
    assert_eq!(rows(&editor), graph);
    assert_eq!(editor.value("Variable hertz"), "100");
    assert_eq!(editor.value("Variable level"), "3");
    assert_eq!(editor.value("Variable state"), "true");
    for row in [
        "hertz: default 100 Hz, float, 1 to 1000, default",
        "level: default 2, float, 0 to 10, b.nfvars",
        "state: default true, bool, default",
        "part/gain: default 1.5, float, default",
    ] {
        assert!(editor.has(row), "{row}");
    }
    let is_there = |editor: &Editor, name: &str| editor.has(&format!("Use default of {name}"));
    assert!(is_there(&editor, "level") && !is_there(&editor, "hertz"));

    editor.click("Changed only");
    assert_eq!(rows(&editor), ["level"]);
    editor.click("Changed only");
    editor.type_into("Search variables", "loop rate");
    assert_eq!(rows(&editor), ["hertz"]);
    editor.write("none");
    assert!(rows(&editor).is_empty() && editor.has("No match"));
    editor.write(" ");
    for sorted in [
        ["count", "hertz", "level", "part/gain", "state"],
        ["state", "part/gain", "level", "hertz", "count"],
        graph,
    ] {
        editor.click("Sort by name");
        assert_eq!(rows(&editor), sorted);
    }
}

#[test]
fn an_entry_changes_the_value() {
    let enter = |name: &'static str, text: &'static str| {
        changed("", move |editor: &mut Editor| {
            editor.enter(&format!("Variable {name}"), text)
        })
    };
    assert_eq!(enter("hertz", "50"), ["+", "+value hertz 314.15927"]);
    assert_eq!(enter("hertz", "3000 rpm"), ["+", "+value hertz 314.15927"]);
    assert_eq!(enter("count", "7"), ["+", "+value count 7"]);
    assert_eq!(
        enter("part/gain", "2.50"),
        ["+", "+value \"part/gain\" 2.5"]
    );
    let lines = changed("", |editor| editor.pick("Variable state", "false"));
    assert_eq!(lines, ["+", "+value state #false"]);
    let lines = changed("value level 3\n", |editor| {
        editor.push("Use default of level");
        assert_eq!(editor.value("Variable level"), "2");
    });
    assert_eq!(lines, ["-", "-value level 3"]);

    // The present value in another unit changes nothing.
    let place = Place::with(&files(""));
    let mut editor = open(&place);
    editor.enter("Variable hertz", "6000 rpm");
    assert!(!editor.is_enabled("Undo"));
    assert_eq!(editor.value("Variable hertz"), "100");
}

#[test]
fn a_refused_entry_stays_with_the_reason() {
    let place = Place::with(&files(""));
    let mut editor = open(&place);
    let reason = "[range error]: Invalid value 2000 Hz of hertz, range 1 to 1000 Hz";
    let next = editor.center("Variable level");
    editor.type_into("Variable hertz", "2000");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(editor.has(reason) && !editor.is_enabled("Undo"));
    assert_eq!(editor.value("Variable hertz"), "2000");
    // The reason is over the graph, and the rows keep their places.
    assert!(graph(&editor).contains_rect(rect(&editor, reason)));
    assert_eq!(editor.center("Variable level"), next);
    // The field has the focus again.
    editor.write("200");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(!editor.has(reason) && editor.is_enabled("Undo"));
    assert_eq!(editor.value("Variable hertz"), "200");

    editor.type_into("Variable hertz", "2000");
    editor.key(Modifiers::NONE, Key::Tab);
    editor.settle();
    assert!(editor.has(reason));
    // Another order leaves the text at its param.
    editor.click("Sort by name");
    assert_eq!(editor.value("Variable hertz"), "2000");
    // Without the row, a message has the reason.
    editor.type_into("Search variables", "level");
    let message = format!("{reason}\nNot applied: Set value of hertz");
    let place = rect(&editor, &message);
    assert!(graph(&editor).contains_rect(place));
    for button in ["Fit", "Zoom out", "Zoom in"] {
        assert!(!rect(&editor, button).intersects(place), "{button}");
    }
}

/// A message covers no control of an open dialog, and waits while there is no place beside it.
#[test]
fn a_message_keeps_clear_of_a_dialog() {
    let place = Place::with(&files(""));
    let message = "[range error]: Invalid value 2000 Hz of hertz, range 1 to 1000 Hz\nNot applied: Set value of hertz";
    for dialog in ["New graph", "AI client"] {
        for (size, has_room) in [
            (vec2(1200.0, 900.0), true),
            (vec2(1200.0, 420.0), false),
            (vec2(700.0, 800.0), true),
            (vec2(480.0, 360.0), false),
        ] {
            let mut editor = open(&place);
            editor.type_into("Variable hertz", "2000");
            editor.key(Modifiers::NONE, Key::Enter);
            editor.type_into("Search variables", "level");
            editor.settle();
            if dialog == "AI client" {
                editor.click("Menu");
            }
            editor.press(dialog);
            editor.harness.set_size(size);
            editor.steps(6);
            let own = editor.harness.ctx.memory(|memory| {
                let layer = memory.top_modal_layer().expect("dialog is open");
                memory.area_rect(layer.id).expect("dialog has a place")
            });
            let shown = editor
                .harness
                .query_by_label(message)
                .map(|node| node.rect());
            if let Some(shown) = shown {
                assert!(!own.intersects(shown), "{dialog} {size}: {own} {shown}");
                let window = Rect::from_min_size(Pos2::ZERO, size);
                assert!(window.contains_rect(shown), "{dialog} {size}: {shown}");
            }
            assert!(shown.is_some() || !has_room, "{dialog} {size}: {own}");
            editor.key(Modifiers::NONE, Key::Escape);
            editor.steps(6);
            assert!(editor.has(message), "{dialog} {size}");
        }
    }
}

/// Without room over the graph, the reason is in the window, beside the field. A window without
/// the row has the message.
#[test]
fn a_small_window_shows_the_reason_of_a_refusal() {
    let place = Place::with(&files(""));
    for (size, has_field) in [
        (vec2(1200.0, 300.0), false),
        (vec2(700.0, 500.0), true),
        (vec2(360.0, 900.0), true),
    ] {
        let mut editor = open(&place);
        editor.type_into("Variable hertz", "2000");
        editor.key(Modifiers::NONE, Key::Enter);
        editor.settle();
        editor.harness.set_size(size);
        editor.steps(4);
        let window = Rect::from_min_size(Pos2::ZERO, size);
        let shown = editor
            .harness
            .get_by_label_contains("[range error]: ")
            .rect();
        assert!(window.contains_rect(shown), "{size} {shown}");
        let field = editor.harness.query_by_label("Variable hertz");
        assert_eq!(field.is_some(), has_field, "{size}");
        assert!(
            field.is_none_or(|field| !field.rect().intersects(shown)),
            "{size}"
        );
    }
}

/// A press on a header or on the search field ends the entry, whose param then moves.
#[test]
fn an_entry_goes_to_its_param_when_the_order_changes() {
    let lines = changed("value level 3\n", |editor| {
        editor.click("Sort by value");
        assert_eq!(rows(editor)[..2], ["part/gain", "level"]);
        editor.type_into("Variable part/gain", "7");
        editor.click("Sort by value");
        editor.settle();
        let order = ["state", "hertz", "part/gain", "count", "level"];
        assert_eq!(rows(editor), order);
        assert_eq!(editor.value("Variable part/gain"), "7");
    });
    assert_eq!(lines, ["+value \"part/gain\" 7"]);

    let lines = changed("value level 3\n", |editor| {
        editor.type_into("Variable count", "9");
        editor.type_into("Search variables", "level");
        editor.settle();
        assert_eq!(rows(editor), ["level"]);
        assert_eq!(editor.value("Variable level"), "3");
    });
    assert_eq!(lines, ["+value count 9"]);
}

#[test]
fn a_change_of_the_order_by_others_refuses_an_entry() {
    let place = Place::with(&files("value level 3\n"));
    let mut editor = open(&place);
    editor.click("Sort by value");
    editor.type_into("Variable level", "1");
    let first = editor.center("Variable level");
    editor.apply(r#"[{"op": "set_value", "name": "part/gain", "value": 90.0}]"#);
    // The row moves to the place of another one, and the entry goes along.
    assert_eq!(rows(&editor)[..2], ["level", "count"]);
    assert_ne!(editor.center("Variable level"), first);
    editor.harness.event(Event::Text("0".to_owned()));
    editor.steps(3);
    assert_eq!(editor.value("Variable level"), "10");
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(editor.has("[conflict error]: Changed file b.nfvars, read it again"));
    assert_eq!(editor.value("Variable level"), "10");
    assert_eq!(editor.value("Variable count"), "5");
    editor.save();
    let values = place.read(VALUES);
    assert!(values.contains("value level 3\n") && !values.contains("10"));
}

#[test]
fn a_param_that_goes_away_takes_its_entry_along() {
    let place = Place::with(&files(""));
    let mut editor = open(&place);
    editor.type_into("Variable count", "9");
    editor.apply(r#"[{"op": "remove_param", "in": "top.nfgraph", "name": "count"}]"#);
    editor.settle();
    assert_eq!(rows(&editor), ["hertz", "level", "state", "part/gain"]);
    let reason = "[conflict error]: Changed file top.nfgraph, read it again";
    assert!(editor.has(&format!("{reason}\nNot applied: Set value of count")));
    editor.save();
    assert!(!place.read(VALUES).contains("value"));
}

/// The unit of an entry is the one that the row had when it began.
#[test]
fn a_change_of_the_unit_refuses_an_entry() {
    let place = Place::with(&files(""));
    let mut editor = open(&place);
    editor.type_into("Variable hertz", "60");
    editor
        .apply(r#"[{"op": "change_param", "in": "top.nfgraph", "name": "hertz", "unit": "rpm"}]"#);
    editor.key(Modifiers::NONE, Key::Enter);
    editor.settle();
    assert!(editor.has("[conflict error]: Changed file top.nfgraph, read it again"));
    assert_eq!(editor.value("Variable hertz"), "60");
    editor.key(Modifiers::NONE, Key::Escape);
    assert_eq!(editor.value("Variable hertz"), "6000");
}

/// The next row comes to the place of the button.
#[test]
fn a_repeated_click_takes_one_value() {
    let place = Place::with(&files("value count 7\nvalue hertz 50\nvalue level 3\n"));
    let mut editor = open(&place);
    editor.click("Changed only");
    assert_eq!(rows(&editor), ["hertz", "level", "count"]);
    editor.wait(0.6);
    let button = editor.center("Use default of hertz");
    editor.click_at(button);
    assert_eq!(rows(&editor), ["level", "count"]);
    assert_eq!(editor.center("Use default of level"), button);
    editor.click_at(button);
    assert_eq!(rows(&editor), ["level", "count"]);
    // The user sees the other row by then.
    editor.wait(0.6);
    editor.click_at(button);
    assert_eq!(rows(&editor), ["count"]);
}

#[test]
fn a_name_leads_to_the_inspector() {
    let place = Place::with(&files(""));
    let mut editor = open(&place);
    let view = |editor: &mut Editor, command| {
        let app = editor.harness.state_mut();
        app.view(command).expect("command is possible");
        editor.settle();
    };
    editor.select("time");
    view(&mut editor, ViewCommand::ClosePanel(PanelKind::Inspector));
    editor.click("Show param level");
    editor.settle();
    assert!(editor.has("Graph top.nfgraph") && editor.has("Default of param level"));

    // From another graph.
    view(&mut editor, ViewCommand::OpenGraph(PART.to_owned()));
    assert!(editor.has("keep"));
    editor.click("Show param part/gain");
    editor.settle();
    assert!(!editor.has("keep") && editor.has("Instance of part"));
    let node = editor.harness.get_by_label("Value of part/gain");
    assert!(editor.harness.ctx.content_rect().contains_rect(node.rect()));
    let command = ViewCommand::ShowParam("part/none".to_owned());
    let error = editor.harness.state_mut().view(command);
    assert_eq!(
        error,
        Err("[view error]: Unknown param part/none".to_owned())
    );
}

/// The two panels have one entry at a time, whose end belongs to the action that follows.
#[test]
fn an_entry_ends_with_a_press_in_the_inspector() {
    let place = Place::with(&files("value level 3\n"));
    let mut editor = open(&place);
    let command = ViewCommand::OpenGraph(PART.to_owned());
    let app = editor.harness.state_mut();
    app.view(command).expect("graph exists");
    editor.settle();
    editor.type_into("Variable level", "4");
    // The button belongs to a picture of another graph.
    let button = editor.center("Add note");
    editor.click_at(button);
    assert!(!editor.has_part("error]"));
    assert_eq!(editor.value("Variable level"), "4");
    editor.save();
    assert!(place.read(VALUES).contains("value level 4\n"));
    assert!(place.read(PART).contains("note"));

    // The fields of the same value follow each other.
    editor.click("Show param level");
    editor.settle();
    editor.type_into("Variable level", "5");
    editor.enter("Value of level", "6");
    assert!(!editor.has_part("error]"));
    assert_eq!(editor.value("Variable level"), "6");
}

#[test]
fn values_without_a_param_can_be_removed() {
    let values = "value old 1\nvalue \"part/other\" 2\n";
    let place = Place::with(&files(values));
    let editor = open(&place);
    assert!(editor.has("old: 1, no param, b.nfvars"));
    assert!(editor.has("part/other: 2, follows level, b.nfvars"));
    drop(editor);
    let lines = changed(values, |editor| editor.push("Remove value part/other"));
    assert_eq!(lines, ["-value \"part/other\" 2"]);
    let lines = changed(values, |editor| editor.push("Remove value old"));
    assert_eq!(lines, ["-value old 1"]);
}

/// The rules are those of the inspector.
#[test]
fn values_are_fixed_without_a_file_or_with_errors() {
    let role = |editor: &Editor| {
        let node = editor.harness.get_by_label("Variable level");
        let node = node.accesskit_node();
        (node.role(), node.is_read_only())
    };
    let mut files = files("");
    let project = files.get_mut(flat::NAME).expect("file exists");
    let text = String::from_utf8(project.clone()).expect("file is UTF-8");
    let lines = text.lines().filter(|line| !line.starts_with("variables"));
    *project = lines.collect::<Vec<_>>().join("\n").into_bytes();
    let place = Place::with(&files);
    let editor = open(&place);
    assert_eq!(role(&editor), (Role::TextInput, true));

    let place = Place::with(&self::files("value level 3\n"));
    let mut editor = open(&place);
    assert_eq!(role(&editor), (Role::TextInput, false));
    place.edit(TOP, "param level", "param level level");
    editor.signal();
    editor.press("Reload");
    editor.settle();
    assert_eq!(role(&editor), (Role::TextInput, true));
    assert!(!editor.is_enabled("Use default of level"));
}

/// The panel lays out the rows in view only. A row that leaves the view ends its entry.
#[test]
fn a_long_table_shows_a_part() {
    let mut files = files("");
    let mut graph = String::from_utf8(files[TOP].clone()).expect("file is UTF-8");
    for index in 0..100 {
        writeln!(
            graph,
            "param p{index} type=float quantity=\"1\" default={index}.0"
        )
        .expect("a string takes any text");
    }
    files.insert(TOP.to_owned(), canonical(TOP, &graph));
    let place = Place::with(&files);
    let mut editor = open(&place);
    let is_part = |editor: &Editor| (3..40).contains(&rows(editor).len());
    assert!(is_part(&editor));
    editor.select("time");
    editor.type_into("Variable level", "4");
    editor.pointer(editor.center("Variable level"));
    editor.harness.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -4000.0),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    editor.wait(1.0);
    editor.settle();
    assert!(!editor.has("Variable level") && is_part(&editor));
    assert!(editor.is_enabled("Undo"));
    editor.save();
    assert!(place.read(VALUES).contains("value level 4\n"));

    // A click on a name brings the param into view.
    editor.type_into("Search variables", "p90");
    editor.click("Show param p90");
    editor.settle();
    editor.wait(1.0);
    let row = editor.harness.get_by_label("Param p90").rect();
    assert!(
        editor.harness.ctx.content_rect().contains_rect(row),
        "{row:?}"
    );
}
