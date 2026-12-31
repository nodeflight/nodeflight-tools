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

//! Settings that every run of the editor shares: the theme, the view of the catalog and the
//! places of the panels.

#[path = "support/ai.rs"]
mod ai;
mod support;

use std::fs;
use std::path::PathBuf;

use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, Pos2, Rect, Theme, ThemePreference,
    TouchPhase, vec2,
};
use egui_kittest::kittest::{NodeT, Queryable};
use nfgui::{Action, PanelKind};
use serde_json::{Value, json};
use support::{Editor, Place, TOP};

const SHORTCUTS: &str = "Keyboard shortcuts";
const RESTORE: &str = "Restore default places";

fn file(place: &Place) -> PathBuf {
    place.state.path().join("settings.json")
}

/// Returns the content of the file with the settings; `Null` without a file.
fn stored(place: &Place) -> Value {
    let text = fs::read_to_string(file(place)).ok();
    text.map_or(Value::Null, |text| {
        serde_json::from_str(&text).expect("file has the form")
    })
}

fn store(place: &Place, settings: &Value) {
    fs::write(file(place), settings.to_string()).expect("file is writable");
}

fn open_settings(editor: &mut Editor) {
    editor.click("Menu");
    editor.press("Settings");
}

/// Returns whether the window with the settings is open.
fn has_settings(editor: &Editor) -> bool {
    editor.has(RESTORE)
}

fn is_chosen(editor: &Editor, name: &str) -> bool {
    let button = editor
        .harness
        .get_by_role_and_label(Role::RadioButton, name);
    button.accesskit_node().toggled() == Some(Toggled::True)
}

fn theme(editor: &Editor) -> (ThemePreference, Theme) {
    let ctx = &editor.harness.ctx;
    (ctx.options(|options| options.theme_preference), ctx.theme())
}

/// Opens or closes a panel through the menu.
fn switch(editor: &mut Editor, panel: &str) {
    editor.open_panel_menu();
    editor.press(&format!("Panel {panel}"));
    editor.steps(3);
}

/// Returns the panels with a tab in the window.
fn panels(editor: &Editor) -> Vec<&'static str> {
    let titles = PanelKind::ALL.map(PanelKind::title).into_iter();
    titles.filter(|title| editor.has(title)).collect()
}

/// Returns the place of the graph.
fn canvas(editor: &Editor) -> Rect {
    editor.harness.get_by_role(Role::Canvas).rect()
}

/// Returns a place on the divider at the left of the graph.
fn divider(editor: &Editor) -> Pos2 {
    canvas(editor).left_center() - vec2(1.0, 0.0)
}

/// Returns the greatest distance between the edges of two places.
fn distance(a: Rect, b: Rect) -> f32 {
    let (min, max) = ((a.min - b.min).abs(), (a.max - b.max).abs());
    min.max(max).max_elem()
}

#[test]
fn the_panels_survive_a_restart() {
    let place = Place::new();
    let mut editor = place.open();
    let before = canvas(&editor);
    let start = divider(&editor);
    editor.drag_at(start, start + vec2(90.0, 0.0));
    let wide = canvas(&editor);
    assert!((wide.left() - before.left() - 90.0).abs() < 3.0, "{wide}");
    switch(&mut editor, "Pins");
    assert!(!editor.has("Pins"));
    editor.click("Stages");
    // To the right half of the graph.
    let right = canvas(&editor).center() + vec2(canvas(&editor).width() / 4.0, 0.0);
    editor.drag("Variables", right - editor.center("Variables"));
    editor.settle();
    let (moved, tab) = (canvas(&editor), editor.center("Variables"));
    assert!(moved.right() < tab.x && moved.width() < 0.7 * wide.width());
    let expected = panels(&editor);
    let settings = stored(&place);
    drop(editor);

    // The places are for every project.
    for project in [Some(place.path(support::PROJECT)), None] {
        let editor = place.start(project.as_deref());
        assert_eq!(panels(&editor), expected);
        assert!(editor.center("Variables").distance(tab) < 1.5);
        if project.is_some() {
            assert!(distance(canvas(&editor), moved) < 1.5);
            assert!(editor.has("Add stage"), "the active tab is Stages");
        }
        drop(editor);
        assert_eq!(stored(&place), settings);
    }
}

#[test]
fn a_damaged_arrangement_gives_the_default_places() {
    let place = Place::new();
    let default = canvas(&place.open());
    let pins = json!({"tabs": {"before": [], "active": "pins", "after": []}});
    for damaged in [
        json!(null),
        json!([1, 2]),
        pins.clone(),
        json!({"row": [{"share": 1, "part": "graphs"}, {"share": 0, "part": pins}]}),
        json!({"row": [{"share": 1, "part": "graphs"}, {"share": 1, "part": "graphs"}]}),
    ] {
        let settings = json!({"catalog": "blocks", "theme": "light", "panels": damaged});
        store(&place, &settings);
        let mut editor = place.open();
        assert_eq!(panels(&editor).len(), PanelKind::ALL.len(), "{settings}");
        assert!(distance(canvas(&editor), default) < 0.1);
        assert_eq!(theme(&editor).0, ThemePreference::Light);
        assert_eq!(stored(&place), settings);
        editor.click("Catalog");
        assert!(is_chosen(&editor, "Blocks"));
    }
}

/// The arrangement of an editor without the panel Device stays as it is, and the panel opens
/// beside the inspector.
#[test]
fn an_arrangement_without_a_panel_loads() {
    let place = Place::new();
    let tabs = |before: &[&str], active: &str| json!({"tabs": {"before": before, "active": active, "after": []}});
    let settings = json!({"panels": {"row": [
        {"share": 2000, "part": tabs(&["project"], "pins")},
        {"share": 5500, "part": "graphs"},
        {"share": 2500, "part": tabs(&[], "inspector")},
    ]}});
    store(&place, &settings);
    let mut editor = place.open();
    assert_eq!(panels(&editor), ["Project", "Pins", "Inspector"]);
    editor.steps(10);
    assert_eq!(stored(&place), settings);

    let before = canvas(&editor);
    switch(&mut editor, "Device");
    let [inspector, device] = ["Inspector", "Device"].map(|title| editor.center(title));
    assert!(device.x > inspector.x && (device.y - inspector.y).abs() < 1.0);
    assert!(distance(canvas(&editor), before) < 0.1);
    assert!(editor.has("Connect..."), "the panel is in front");
    let stored = stored(&place);
    let part = &stored["panels"]["row"][2]["part"];
    assert_eq!(*part, tabs(&["inspector"], "device"));
}

/// A file that a person has changed can have parts without space.
#[test]
fn parts_without_space_do_no_harm() {
    let place = Place::new();
    let tabs = |kind| json!({"tabs": {"before": [], "active": kind, "after": []}});
    for (graphs, others) in [(1, 65535), (65535, 1)] {
        let cell = |share, part| json!({"share": share, "part": part});
        let kinds = [
            "project",
            "catalog",
            "stages",
            "pins",
            "inspector",
            "device",
        ];
        let mut row = vec![cell(graphs, json!("graphs"))];
        row.extend(kinds.map(|kind| cell(others, tabs(kind))));
        let column = ["problems", "variables", "changes"].map(|kind| cell(others, tabs(kind)));
        let mut column = column.to_vec();
        column.push(cell(graphs, json!({ "row": row })));
        store(&place, &json!({"panels": {"column": column}}));
        let mut editor = place.open();
        for size in [vec2(720.0, 440.0), vec2(720.0, 100.0), vec2(1200.0, 760.0)] {
            editor.harness.set_size(size);
            editor.steps(5);
        }
        open_settings(&mut editor);
        editor.click(RESTORE);
        editor.settle();
        assert!(canvas(&editor).width() > 300.0);
    }
}

#[test]
fn only_a_change_by_the_user_is_written() {
    let place = Place::new();
    let mut editor = place.open();
    let default = canvas(&editor);
    editor.select("gen");
    editor.harness.set_size(vec2(900.0, 500.0));
    editor.steps(5);
    editor.harness.set_size(vec2(1200.0, 760.0));
    editor.steps(5);
    // Panels that are open and active already.
    editor.click("Project");
    open_settings(&mut editor);
    editor.click("Theme System");
    editor.click("Catalog view List");
    editor.key(Modifiers::NONE, Key::Escape);
    editor.close();
    drop(editor);
    assert_eq!(stored(&place), Value::Null);

    // A drag is one change.
    let mut editor = place.open();
    let start = divider(&editor);
    let end = start + vec2(60.0, 0.0);
    editor.grab_at(start, end);
    editor.steps(5);
    assert!(canvas(&editor).left() > default.left() + 50.0);
    assert_eq!(stored(&place), Value::Null);
    editor.release(end);
    let written = stored(&place);
    assert!(written["panels"].is_object());
    assert_eq!(written.as_object().map(serde_json::Map::len), Some(1));
    fs::remove_file(file(&place)).expect("file exists");
    editor.steps(10);
    editor.close();
    assert_eq!(stored(&place), Value::Null);
}

#[test]
fn a_drag_of_a_tab_is_one_change() {
    let place = Place::new();
    let mut editor = place.open();
    let start = editor.center("Problems");
    let target = editor.center("Stages");
    editor.grab_at(start, target);
    editor.steps(5);
    assert_eq!(stored(&place), Value::Null);
    editor.release(target);
    assert!(editor.center("Problems").distance(target) < 100.0);
    let settings = stored(&place);
    assert!(settings["panels"].is_object());
    fs::remove_file(file(&place)).expect("file exists");
    editor.steps(10);
    assert_eq!(stored(&place), Value::Null);
}

/// The graph would be behind a tab otherwise.
#[test]
fn a_drop_in_front_of_a_row_has_no_effect() {
    let place = Place::new();
    let mut editor = place.open();
    let places = |editor: &Editor| {
        let titles = PanelKind::ALL.map(PanelKind::title);
        titles.map(|title| editor.center(title))
    };
    let before = places(&editor);
    // The centre of the row, below its tabs.
    let row = Rect::from_min_max([0.0, 36.0].into(), [1200.0, 734.0].into());
    let center = row.center() + vec2(0.0, 12.0);
    editor.drag("Stages", center - editor.center("Stages"));
    editor.steps(5);
    assert!(editor.has("gen"));
    assert_eq!(places(&editor), before);
}

#[test]
fn two_editors_keep_the_settings_of_each_other() {
    let place = Place::new();
    let mut first = place.start(None);
    let mut second = place.start(None);
    open_settings(&mut first);
    first.click("Theme Light");
    switch(&mut second, "Pins");
    open_settings(&mut second);
    second.click("Catalog view Blocks");
    first.click("Theme Dark");
    drop((first, second));
    let editor = place.open();
    assert_eq!(theme(&editor).0, ThemePreference::Dark);
    assert!(!editor.has("Pins") && editor.has("Stages"));
    assert_eq!(stored(&place)["catalog"], "blocks");
}

#[test]
fn the_theme_applies_at_once_and_survives_a_restart() {
    let place = Place::new();
    let mut editor = place.start(None);
    // No system reports a theme here.
    assert_eq!(theme(&editor), (ThemePreference::System, Theme::Dark));
    open_settings(&mut editor);
    assert!(is_chosen(&editor, "Theme System"));
    assert!(editor.has("The system reports no theme, System is dark"));
    for (name, stored_name, expected) in [
        (
            "Theme Light",
            "light",
            (ThemePreference::Light, Theme::Light),
        ),
        ("Theme Dark", "dark", (ThemePreference::Dark, Theme::Dark)),
        (
            "Theme System",
            "system",
            (ThemePreference::System, Theme::Dark),
        ),
        (
            "Theme Light",
            "light",
            (ThemePreference::Light, Theme::Light),
        ),
    ] {
        editor.click(name);
        assert_eq!(theme(&editor), expected, "{name}");
        assert!(is_chosen(&editor, name));
        assert_eq!(stored(&place), json!({"theme": stored_name}));
    }
    drop(editor);
    let mut editor = place.start(None);
    assert_eq!(theme(&editor), (ThemePreference::Light, Theme::Light));
    // A theme of the system ends the message.
    editor.harness.input_mut().system_theme = Some(Theme::Light);
    open_settings(&mut editor);
    assert!(is_chosen(&editor, "Theme Light"));
    assert!(!editor.has_part("The system reports no theme"));
}

#[test]
fn the_default_places_come_back_at_once() {
    let place = Place::new();
    let mut editor = place.open();
    let default = canvas(&editor);
    let start = divider(&editor);
    editor.drag_at(start, start + vec2(90.0, 0.0));
    switch(&mut editor, "Inspector");
    open_settings(&mut editor);
    editor.click(RESTORE);
    editor.settle();
    assert_eq!(panels(&editor).len(), PanelKind::ALL.len());
    assert!(distance(canvas(&editor), default) < 0.1);
    let restored = stored(&place);

    // Another editor has moved its panels, and the click counts for later runs.
    let mut other = place.start(None);
    switch(&mut other, "Inspector");
    assert_ne!(stored(&place), restored);
    editor.click(RESTORE);
    assert_eq!(stored(&place), restored);
    drop((editor, other));
    let editor = place.open();
    assert!(distance(canvas(&editor), default) < 1.0);
}

#[test]
fn both_choices_of_the_view_show_the_same() {
    let place = Place::new();
    let mut editor = place.open();
    editor.click("Catalog");
    open_settings(&mut editor);
    let shows = |editor: &Editor, view: &str| {
        for name in ["List", "Blocks"] {
            assert_eq!(is_chosen(editor, name), name == view);
            assert_eq!(
                is_chosen(editor, &format!("Catalog view {name}")),
                name == view
            );
        }
    };
    shows(&editor, "List");
    editor.click("Catalog view Blocks");
    shows(&editor, "Blocks");
    assert_eq!(stored(&place)["catalog"], "blocks");
    editor.click("List");
    shows(&editor, "List");
    assert_eq!(stored(&place)["catalog"], "list");
}

#[test]
fn escape_closes_one_window() {
    let place = Place::new();
    let mut editor = place.open();
    let escape = |editor: &mut Editor| {
        editor.key(Modifiers::NONE, Key::Escape);
        (has_settings(editor), editor.has("Flip the selected blocks"))
    };
    let open_shortcuts = |editor: &mut Editor| {
        editor.key(Modifiers::NONE, Key::F1);
        assert!(editor.has(SHORTCUTS));
    };
    open_settings(&mut editor);
    assert_eq!(escape(&mut editor), (false, false));
    // The front one goes first, in either order.
    open_settings(&mut editor);
    open_shortcuts(&mut editor);
    assert_eq!(escape(&mut editor), (true, false));
    open_shortcuts(&mut editor);
    // The entry brings an open window to the front.
    open_settings(&mut editor);
    assert_eq!(escape(&mut editor), (false, true));
    assert_eq!(escape(&mut editor), (false, false));

    open_settings(&mut editor);
    editor.click("Catalog");
    editor.click("Search catalog");
    assert_eq!(escape(&mut editor), (true, false), "the text field has it");
    editor.drag("gen", vec2(-60.0, 40.0));
    editor.close();
    assert!(editor.has("Save changes of bench-lib?"));
    assert_eq!(escape(&mut editor), (true, false), "the dialog has it");
    assert!(!editor.has("Save changes of bench-lib?"));
}

#[test]
fn a_setting_that_cannot_be_kept_is_reported() {
    let place = Place::new();
    fs::create_dir(file(&place)).expect("directory is writable");
    let mut editor = place.open();
    switch(&mut editor, "Inspector");
    assert!(editor.has_part("[state error]: Cannot write "));
    assert!(!editor.has("Inspector"));
    let mut editor = place.start(None);
    open_settings(&mut editor);
    editor.click("Theme Light");
    editor.steps(3);
    assert!(editor.has_part("[state error]: Cannot write "));
    assert_eq!(theme(&editor).0, ThemePreference::Light);
}

#[test]
fn an_ai_client_changes_only_the_panels() {
    let place = ai::place();
    let mut editor = place.open();
    let client = ai::admit(&mut editor, "Edit");
    ai::edit(
        &mut editor,
        &client,
        &[TOP],
        r#"[{"op": "move_block", "in": "system.nfgraph", "name": "sine", "at": [240, 300]}]"#,
    );
    editor.settle();
    assert!(editor.has_part("Unsaved changes"));
    let settings = stored(&place);
    for name in ["panels", "theme", "catalog"] {
        assert!(settings.get(name).is_none(), "{name}");
    }

    // The windows beside the work do not keep a client out.
    open_settings(&mut editor);
    editor.key(Modifiers::NONE, Key::F1);
    let arguments = json!({"panel": "pins", "open": false});
    ai::during(&mut editor, || client.json("set_panel", &arguments));
    assert!(!editor.has("Pins"));
    assert!(has_settings(&editor) && editor.has("Flip the selected blocks"));
    let settings = stored(&place);
    assert!(settings["panels"].is_object());
    for name in ["theme", "catalog"] {
        assert!(settings.get(name).is_none(), "{name}");
    }
    // The button does the same after each change of a client.
    editor.key(Modifiers::NONE, Key::Escape);
    editor.click(RESTORE);
    assert!(editor.has("Pins"));
    assert_ne!(stored(&place), settings);
}

#[test]
fn the_menu_fits_into_a_small_window() {
    let place = Place::new();
    let mut editor = place.open();
    editor.harness.set_size(vec2(1200.0, 680.0));
    editor.steps(5);
    let window = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 680.0));
    editor.click("Menu");
    let mut found = 0;
    for action in Action::ALL {
        let mut entries = editor
            .harness
            .query_all_by_role_and_label(Role::Button, action.label());
        // The button bar has some of the actions as well, as icons.
        if let Some(entry) = entries.find(|entry| entry.rect().width() > 200.0) {
            assert!(window.contains_rect(entry.rect()), "{}", action.label());
            found += 1;
        }
    }
    assert_eq!(found, Action::ALL.len() - 14 - PanelKind::ALL.len());
    editor.key(Modifiers::NONE, Key::Escape);
    editor.open_panel_menu();
    for kind in PanelKind::ALL {
        let name = format!("Panel {}", kind.title());
        let entry = editor.harness.get_by_role_and_label(Role::Button, &name);
        assert!(window.contains_rect(entry.rect()), "{name}");
    }
    editor.press("Panel Pins");
    editor.steps(3);
    editor.click("Menu");
    editor.press(SHORTCUTS);
    assert!(editor.has("Flip the selected blocks"));
}

/// Returns the entry of an open menu.
fn menu_entry<'a>(editor: &'a Editor, name: &'a str) -> egui_kittest::Node<'a> {
    let mut entries = editor
        .harness
        .query_all_by_role_and_label(Role::Button, name);
    let entry = entries.find(|entry| entry.rect().width() > 200.0);
    entry.expect("menu has the entry")
}

/// Scrolls the menu below `over` until the entry is in the window, and clicks there.
fn scroll_and_click(editor: &mut Editor, over: Pos2, name: &str) {
    let window = editor.harness.ctx.content_rect();
    editor.harness.hover_at(over);
    editor.steps(2);
    for _ in 0..40 {
        if window.contains_rect(menu_entry(editor, name).rect().expand(4.0)) {
            break;
        }
        editor.harness.event(Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, -30.0),
            phase: TouchPhase::Move,
            source: MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        editor.steps(3);
    }
    let place = menu_entry(editor, name).rect();
    assert!(window.contains_rect(place), "{name} at {place}");
    editor.harness.hover_at(place.center());
    editor.steps(2);
    editor.click_at(place.center());
    editor.steps(3);
}

#[test]
fn the_menu_scrolls_in_the_smallest_window() {
    let place = Place::new();
    let mut editor = place.open();
    editor.harness.set_size(vec2(720.0, 440.0));
    editor.steps(5);
    let window = editor.harness.ctx.content_rect();
    editor.click("Menu");
    let first = menu_entry(&editor, "New project").rect();
    assert!(window.contains_rect(first));
    assert!(!window.contains_rect(menu_entry(&editor, SHORTCUTS).rect()));
    scroll_and_click(&mut editor, first.center(), SHORTCUTS);
    assert!(editor.has("Flip the selected blocks"));
    editor.key(Modifiers::NONE, Key::Escape);

    assert!(editor.has("Changes"));
    editor.click("Menu");
    let label = format!("{}  Panels", egui_phosphor::regular::LAYOUT);
    scroll_and_click(&mut editor, first.center(), &label);
    let line = menu_entry(&editor, "Panel Project").rect();
    scroll_and_click(&mut editor, line.center(), "Panel Changes");
    assert!(!editor.has("Changes"));
}
