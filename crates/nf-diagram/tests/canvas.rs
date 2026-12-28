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

//! Diagrams in a window without a display.

mod support;

use std::sync::Arc;

use egui_flowgraph::egui::accesskit::Role;
use egui_flowgraph::egui::{
    Color32, Event, Key, Modifiers, PointerButton, Pos2, Shape, Theme, Vec2, ViewportCommand, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use nf_diagram::{
    ARRANGE, Canvas, CanvasEvent, DISMISS, Edit, ItemId, Mode, Picture, PortId, WireId,
};
use nf_layout::{Background, Ink};
use support::{Memory, draw, open, open_with_symbols, text};

const TEXT: &str = r#"schedule a priority=1
schedule b priority=2
block i graph=two {
    at 0 0
    arg x=a y=b
}
block j graph=two {
    at 200 0
    arg x=a
}
note "One" {
    at 0 100
}
note "Two" {
    at 200 100
}
"#;

const WIRES: &str = r#"schedule a
block t module=elapsed {
    at 0 0
    arg s=a
}
block w module=wait {
    at 200 0
    arg s=a
    input t from="t.t" {
        via 150 100
        via 170 100
    }
}
block e module=every {
    at 200 160
    size 100 80
    arg count=3
}
"#;

/// Canvas with the project and the steps of the program around it.
struct Window {
    canvas: Canvas,
    workspace: Memory,
    picture: Arc<Picture>,
    mode: Mode,
    events: Vec<CanvasEvent>,
}

impl Window {
    fn take(&mut self, events: Vec<CanvasEvent>) {
        for event in &events {
            if let CanvasEvent::Edit { edit, at }
            | CanvasEvent::Cut { edit, at, .. }
            | CanvasEvent::Paste { edit, at, .. } = event
            {
                match support::apply(&mut self.workspace, edit) {
                    Ok(_) => self.picture = draw(&self.workspace),
                    Err(error) => self.canvas.report(error, *at),
                }
            }
        }
        self.events.extend(events);
    }

    /// Replaces the project, as a change from another place does.
    fn set(&mut self, text: &str) {
        self.workspace = open(text);
        self.picture = draw(&self.workspace);
    }
}

struct Test(Harness<'static, Window>);

impl Test {
    fn new(text: &str) -> Self {
        Self::with_mode(text, Mode::Edit)
    }

    fn with_mode(text: &str, mode: Mode) -> Self {
        Self::of(open(text), mode)
    }

    fn of(workspace: Memory, mode: Mode) -> Self {
        let window = Window {
            canvas: Canvas::default(),
            picture: draw(&workspace),
            workspace,
            mode,
            events: Vec::new(),
        };
        let harness = Harness::builder()
            .with_size(vec2(600.0, 400.0))
            // Fast enough for a double click.
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, window: &mut Window| {
                    let picture = window.picture.clone();
                    let events = window.canvas.show(ui, &picture, window.mode);
                    window.take(events);
                },
                window,
            );
        let mut test = Self(harness);
        test.0.run();
        test
    }

    fn window(&mut self) -> &mut Window {
        self.0.state_mut()
    }

    fn has(&self, label: &str) -> bool {
        self.0.query_all_by_label(label).next().is_some()
    }

    fn has_part(&self, part: &str) -> bool {
        self.0.query_all_by_label_contains(part).next().is_some()
    }

    fn center(&self, name: &str) -> Pos2 {
        self.0.get_by_label(name).rect().center()
    }

    fn pointer(&mut self, position: Pos2) {
        self.0.event(Event::PointerMoved(position));
        self.0.step();
    }

    fn button(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
        self.0.event(Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        self.0.step();
    }

    fn press(&mut self, position: Pos2, pressed: bool) {
        self.button(position, PointerButton::Primary, pressed);
    }

    fn click(&mut self, position: Pos2) {
        self.pointer(position);
        self.press(position, true);
        self.press(position, false);
        self.0.run();
    }

    fn double_click(&mut self, position: Pos2) {
        self.pointer(position);
        // An earlier click would make three.
        self.0.run_steps(30);
        for pressed in [true, false, true, false] {
            self.press(position, pressed);
        }
        self.0.run();
    }

    /// Opens the menu at a place and returns the names of its entries.
    fn menu(&mut self, position: Pos2) -> Vec<String> {
        let before = self.buttons();
        self.pointer(position);
        for pressed in [true, false] {
            self.button(position, PointerButton::Secondary, pressed);
        }
        self.0.run();
        let mut entries = self.buttons();
        entries.retain(|name| !before.contains(name));
        entries
    }

    fn buttons(&self) -> Vec<String> {
        let buttons = self.0.query_all_by_role(Role::Button);
        let names = buttons.filter_map(|button| {
            use egui_kittest::kittest::NodeT;
            button.accesskit_node().label()
        });
        names.collect()
    }

    fn choose(&mut self, entry: &str) {
        self.0.get_by_role_and_label(Role::Button, entry).click();
        self.0.run();
    }

    /// Presses the button on a block and moves the pointer in steps.
    fn drag(&mut self, name: &str, offset: Vec2) -> Pos2 {
        let start = self.center(name);
        self.pointer(start);
        self.press(start, true);
        for part in [0.3, 0.6, 1.0] {
            self.pointer(start + offset * part);
        }
        start + offset
    }

    fn key(&mut self, key: Key) {
        self.0.key_press(key);
        self.0.run();
    }

    /// Replaces the text of the field that has the focus.
    fn write(&mut self, text: &str) {
        self.0.key_press_modifiers(Modifiers::COMMAND, Key::A);
        self.0.event(Event::Text(text.to_owned()));
        self.0.run();
    }

    fn edits(&self) -> Vec<Edit> {
        let events = self.0.state().events.iter();
        let edits = events.filter_map(|event| match event {
            CanvasEvent::Edit { edit, .. } => Some(edit.clone()),
            _ => None,
        });
        edits.collect()
    }

    fn labels(&self) -> Vec<String> {
        self.edits().into_iter().map(|edit| edit.label).collect()
    }

    fn text(&self) -> String {
        text(&self.0.state().workspace)
    }

    fn selected(&self) -> Vec<ItemId> {
        let selected = self.0.state().canvas.selected();
        selected.into_iter().cloned().collect()
    }
}

#[test]
fn a_canvas_fills_its_space() {
    let test = Test::new(TEXT);
    let size = test.0.get_by_role(Role::Canvas).rect().size();
    assert!(size.x > 550.0 && size.y > 350.0, "{size}");
}

#[test]
fn a_drag_gives_one_edit_on_release() {
    let mut test = Test::new(TEXT);
    let end = test.drag("i", vec2(90.0, 60.0));
    assert!(test.edits().is_empty());
    test.press(end, false);
    assert_eq!(test.labels(), ["Move i"]);
    assert_eq!(test.edits()[0].commands.len(), 1);
}

/// The files are the same, so the values of the compiler can arrive.
#[test]
fn an_equal_picture_does_not_disturb_a_drag() {
    let mut test = Test::new(TEXT);
    let end = test.drag("i", vec2(90.0, 60.0));
    test.window().set(TEXT);
    test.0.step();
    test.press(end, false);
    assert_eq!(test.edits().len(), 1);
}

#[test]
fn a_drag_ends_when_the_items_change() {
    for text in [
        TEXT.replace("at 200 0\n", "at 210 0\n"),
        TEXT.replace("block i", "block k"),
        TEXT.replace("One", "Other"),
    ] {
        let mut test = Test::new(TEXT);
        let end = test.drag("i", vec2(90.0, 60.0));
        test.window().set(&text);
        test.pointer(end + vec2(10.0, 0.0));
        test.pointer(end + vec2(50.0, 0.0));
        test.press(end, false);
        test.0.run();
        assert!(test.edits().is_empty(), "{text}");
        // The next drag works.
        let end = test.drag("j", vec2(0.0, 60.0));
        test.press(end, false);
        assert_eq!(test.edits().len(), 1, "{text}");
    }
}

#[test]
fn a_wire_connects_the_ports_that_fit() {
    let text = WIRES.replace(" {\n        via 150 100\n        via 170 100\n    }", "");
    let text = text.replace("    input t from=\"t.t\"\n", "");
    let mut test = Test::new(&text);
    let from = |test: &Test, name: &str| test.center("w: t") - test.center(name);
    let offset = from(&test, "e: high");
    let end = test.drag("e: high", offset);
    test.press(end, false);
    // A truth value is no time.
    assert!(test.edits().is_empty() && test.text().ends_with(&text));
    let offset = from(&test, "t: t");
    let end = test.drag("t: t", offset);
    test.press(end, false);
    assert_eq!(test.labels(), ["Connect t.t to w.t"]);
    assert!(test.text().contains("input t from=\"t.t\""));
}

#[test]
fn a_drag_of_a_wire_ends_when_the_files_change() {
    let mut test = Test::new(WIRES);
    let offset = test.center("w: t") - test.center("t: t");
    let end = test.drag("t: t", offset);
    let other = WIRES.replace("count=3", "count=4");
    test.window().set(&other);
    test.pointer(end + vec2(1.0, 0.0));
    test.press(end, false);
    test.0.run();
    assert!(test.edits().is_empty() && test.text().ends_with(&other));
}

/// The index of a note names another one after a removal.
#[test]
fn the_selection_follows_the_text_of_a_note() {
    let mut test = Test::new(TEXT);
    test.click(test.center("One"));
    assert_eq!(test.selected(), [ItemId::Note(0)]);
    let text = TEXT.replace("note \"One\" {\n    at 0 100\n}\n", "");
    test.window().set(&text);
    test.0.run();
    assert!(test.selected().is_empty());
    test.click(test.center("j"));
    test.window().set(TEXT);
    test.0.run();
    assert_eq!(test.selected(), [ItemId::Block("j".into())]);
}

#[test]
fn a_menu_offers_what_its_target_can_do() {
    let mut test = Test::new(WIRES);
    let empty = test.center("e") - vec2(150.0, 0.0);
    let wire = {
        let (a, b) = (test.center("t"), test.center("w"));
        // The bends are 85 units below the ports, at the scale of the view.
        let scale = (b.x - a.x) / 200.0;
        let port = test.center("w: t");
        port + vec2(-40.0, 0.0) * scale + vec2(0.0, 100.0 * scale - (port.y - (a.y - 25.0 * scale)))
    };
    let of_block = [
        "Rename",
        "Default size",
        "Rotate",
        "Flip",
        "Copy",
        "Cut",
        "Duplicate",
        "Create subsystem",
        "Delete e",
    ];
    let sides = ["left", "right", "top", "bottom"].map(|side| format!("Port on side {side}"));
    let mut of_port = sides.to_vec();
    of_port.push("Disconnect w.t".to_owned());
    for (position, mut expected) in [
        (
            empty,
            ["Add block from catalog", "Add note", "Paste", "Fit graph"]
                .map(str::to_owned)
                .to_vec(),
        ),
        (test.center("e"), of_block.map(str::to_owned).to_vec()),
        (test.center("w: t"), of_port),
        (
            wire,
            vec![
                "Route automatically".to_owned(),
                "Disconnect w.t".to_owned(),
            ],
        ),
    ] {
        let mut entries = test.menu(position);
        entries.sort();
        expected.sort();
        assert_eq!(entries, expected);
        test.key(Key::Escape);
        assert!(!test.has(&expected[0]));
    }
}

#[test]
fn an_entry_of_a_menu_changes_its_target() {
    let mut test = Test::new(WIRES);
    test.menu(test.center("e"));
    test.choose("Default size");
    assert!(!test.text().contains("size "));
    test.menu(test.center("w: t"));
    test.choose("Port on side top");
    assert!(test.text().contains("from=\"t.t\" side=top"));
    test.menu(test.center("w"));
    test.choose("Delete w");
    assert!(!test.text().contains("block w"));
    assert_eq!(test.labels(), ["Resize e", "Move port w.t", "Delete w"]);
}

#[test]
fn an_entry_of_an_outdated_menu_changes_nothing() {
    let mut test = Test::new(TEXT);
    test.menu(test.center("One"));
    let other = TEXT.replace("note \"One\" {\n    at 0 100\n}\n", "");
    test.window().set(&other);
    test.0.run();
    test.choose("Delete note");
    assert!(test.has_part("[conflict error]"));
    assert!(test.text().ends_with(&other));
    // The message goes with the next click on the graph.
    test.click(test.center("j"));
    assert!(!test.has_part("[conflict error]"));
}

#[test]
fn a_field_renames_a_block() {
    let mut test = Test::new(TEXT);
    test.click(test.center("i"));
    test.key(Key::F2);
    assert!(test.has("Name of i"));
    // The keys of the graph belong to the field.
    test.write("first");
    test.key(Key::Backspace);
    test.key(Key::Enter);
    assert!(!test.has("Name of i"));
    assert!(test.text().contains("block firs graph="));
    assert_eq!(test.selected(), [ItemId::Block("firs".into())]);

    test.key(Key::F2);
    test.write("other");
    test.key(Key::Escape);
    assert!(!test.has("Name of firs"));
    assert_eq!(test.labels(), ["Rename i to firs"]);
}

/// A click beside the field ends it as Enter does.
#[test]
fn a_field_edits_a_note() {
    let mut test = Test::new(TEXT);
    test.double_click(test.center("Two"));
    assert!(test.has("Text of note"));
    test.write("Other");
    let free = test.0.get_by_role(Role::Canvas).rect().center_bottom() - vec2(0.0, 40.0);
    test.click(free);
    assert!(!test.has("Text of note"));
    assert_eq!(test.labels(), ["Edit note"]);
    assert!(test.text().contains("note \"Other\"") && test.text().contains("note \"One\""));
}

#[test]
fn an_outdated_field_changes_nothing() {
    let mut test = Test::new(TEXT);
    test.double_click(test.center("Two"));
    test.write("Other");
    let other = TEXT.replace("note \"One\" {\n    at 0 100\n}\n", "");
    test.window().set(&other);
    test.0.run();
    let free = test.0.get_by_role(Role::Canvas).rect().center_bottom() - vec2(0.0, 40.0);
    test.click(free);
    assert!(test.has_part("[conflict error]"));
    assert!(test.text().ends_with(&other));
}

#[test]
fn a_refused_name_shows_the_reason() {
    let mut test = Test::new(TEXT);
    for (name, reason) in [("1 x", "[edit error]: Invalid name"), ("j", "error]:")] {
        test.click(test.center("i"));
        test.key(Key::F2);
        test.write(name);
        test.key(Key::Enter);
        assert!(test.has_part(reason), "{name}");
        test.choose(DISMISS);
        assert!(!test.has_part(reason), "{name}");
    }
    assert!(test.text().ends_with(TEXT));
    // The next edit takes the message away.
    test.click(test.center("i"));
    test.key(Key::F2);
    test.write("j");
    test.key(Key::Enter);
    assert!(test.has_part("error]:"));
    test.key(Key::R);
    assert_eq!(test.labels().last().map(String::as_str), Some("Rotate i"));
    assert!(!test.has_part("error]:"));
}

#[test]
fn a_read_only_graph_refuses_changes_and_opens_instances() {
    let mut test = Test::with_mode(TEXT, Mode::ReadOnly);
    let end = test.drag("i", vec2(90.0, 60.0));
    test.press(end, false);
    test.key(Key::Delete);
    test.key(Key::R);
    test.key(Key::F2);
    for entry in ["Rename", "Flip", "Delete i"] {
        test.menu(test.center("i"));
        test.choose(entry);
    }
    let events = std::mem::take(&mut test.window().events);
    assert_eq!(events.len(), 7);
    let is_refused = |event| matches!(event, CanvasEvent::Refused { .. });
    assert!(events.into_iter().all(is_refused));
    assert!(!test.has("Name of i") && test.text().ends_with(TEXT));

    test.double_click(test.center("j"));
    test.menu(test.center("i"));
    test.choose("Open graph");
    let opened = ["j", "i"].map(|name| CanvasEvent::Open(name.to_owned()));
    assert_eq!(test.window().events, opened);
}

/// The stripes have the colours of `nf-layout` for the background.
#[test]
fn stripes_follow_the_theme() {
    for (theme, colours) in [
        (Theme::Light, [[0x1f, 0x5f, 0xa8], [0xd9, 0x6c, 0x06]]),
        (Theme::Dark, [[0x6c, 0xb0, 0xf5], [0xff, 0x9f, 0x45]]),
    ] {
        let mut test = Test::new(TEXT);
        test.0.ctx.set_theme(theme);
        test.0.run();
        let shapes = &test.0.output().shapes;
        let marks = colours.map(|[red, green, blue]| {
            let colour = Color32::from_rgb(red, green, blue);
            let has_colour = |shape: &Shape| matches!(shape, Shape::Rect(r) if r.fill == colour);
            shapes
                .iter()
                .filter(|shape| has_colour(&shape.shape))
                .count()
        });
        // A solid part in two blocks and in the legend, and a dashed one in one
        // block and in the legend.
        assert_eq!(marks[0], 3, "{theme:?}");
        assert!(marks[1] > 4, "{theme:?} {}", marks[1]);
    }
}

/// A default has the weak colour of `nf-layout` for the background, and a value of the
/// file the one of the name.
#[test]
fn shown_values_follow_the_theme() {
    let nodes = "block blk module=every { at 0 0; size 200 100; arg count=3; show real count; }\n";
    for (theme, background) in [
        (Theme::Light, Background::Light),
        (Theme::Dark, Background::Dark),
    ] {
        let mut test = Test::new(nodes);
        test.0.ctx.set_theme(theme);
        test.0.run();
        let colour = |wanted: &str| {
            let mut shapes = test.0.output().shapes.iter();
            let found = shapes.find_map(|shape| match &shape.shape {
                Shape::Text(text) if text.galley.text() == wanted => {
                    Some(text.galley.job.sections[0].format.color)
                }
                _ => None,
            });
            found.unwrap_or_else(|| panic!("{wanted} is not drawn"))
        };
        let [red, green, blue] = Ink::Weak.colour(background).expect("ink has a colour");
        assert_eq!(colour("real = 0.5"), Color32::from_rgb(red, green, blue));
        assert_eq!(colour("count = 3"), colour("blk"));
        assert_ne!(colour("count = 3"), colour("real = 0.5"));
    }
}

/// The widget places the port names, in its own font and larger than in the export.
#[test]
fn port_names_keep_clear_of_the_texts_of_a_low_block() {
    let nodes = r#"schedule a
block blk module=wait {
    at 0 0
    arg s=a
    input t from="blk.t" side=bottom
}
"#;
    let test = Test::new(nodes);
    let shapes = test.0.output().shapes.iter();
    let texts = shapes.filter_map(|shape| match &shape.shape {
        Shape::Text(text) => Some((text.galley.text(), text.visual_bounding_rect())),
        _ => None,
    });
    let texts: Vec<_> = texts.collect();
    let find = |name: &str| -> Vec<_> {
        let texts = texts.iter().filter(|(text, _)| *text == name);
        texts.map(|(_, place)| *place).collect()
    };
    let ports = find("t");
    assert!(!ports.is_empty(), "{texts:?}");
    for name in ["blk", "wait"] {
        let places = find(name);
        assert_eq!(places.len(), 1, "{texts:?}");
        for port in &ports {
            assert!(
                !places[0].expand(2.0).intersects(*port),
                "{name}: {texts:?}"
            );
        }
    }
}

#[test]
fn the_legend_names_the_schedules() {
    let test = Test::new(TEXT);
    let canvas = test.0.get_by_role(Role::Canvas).rect();
    for name in ["a", "b"] {
        let entry = test.0.get_by_label(name).rect();
        assert!(canvas.shrink(10.0).contains_rect(entry), "{entry}");
    }
}

/// Returns the texts that the user has copied or cut.
fn copies(test: &Test) -> Vec<String> {
    let events = test.0.state().events.iter();
    let copies = events.filter_map(|event| match event {
        CanvasEvent::Copy(copied) | CanvasEvent::Cut { copied, .. } => Some(copied.text.clone()),
        _ => None,
    });
    copies.collect()
}

fn block(name: &str) -> ItemId {
    ItemId::Block(name.into())
}

#[test]
fn the_keys_copy_and_paste_at_the_pointer() {
    let mut test = Test::new(TEXT);
    test.click(test.center("i"));
    test.0.event(Event::Copy);
    test.0.run_steps(10);
    let [copied] = &copies(&test)[..] else {
        panic!("one text is copied");
    };
    let free = test.center("j") + vec2(0.0, -90.0);
    test.pointer(free);
    test.0.event(Event::Paste(copied.clone()));
    test.0.run_steps(10);
    assert_eq!(test.selected(), [block("i_2")]);
    let place = test.center("i_2");
    assert!(place.distance(free) < 12.0, "{place} {free}");
    // The second one goes beside the first one, and the copy goes with neither.
    test.0.event(Event::Paste(copied.clone()));
    test.0.run_steps(10);
    assert_eq!(test.selected(), [block("i_3")]);
    assert!(test.center("i_3").distance(place) > 20.0);
    // A cut takes the selected block away.
    test.0.event(Event::Cut);
    test.0.run_steps(10);
    assert!(!test.has("i_3") && test.has("i_2") && test.has("i"));
    assert_eq!(copies(&test).len(), 2);
    // The values of an instance go with it, so they have to be those of the text.
    let Some(CanvasEvent::Cut { edit, .. }) = test.0.state().events.last() else {
        panic!("last event is a cut");
    };
    assert!(edit.revisions.contains_key("a.nfvars") && edit.revisions.contains_key("b.nfvars"));
    test.0.event(Event::Paste("Words of a letter".to_owned()));
    test.0.run_steps(10);
    assert!(test.has_part("[copy error]: Expected copied blocks or notes"));
}

#[test]
fn a_duplicate_lies_beside_the_original() {
    let mut test = Test::new(TEXT);
    test.click(test.center("i"));
    test.0.key_press_modifiers(Modifiers::COMMAND, Key::D);
    test.0.run();
    assert_eq!(test.selected(), [block("i_2")]);
    test.menu(test.center("One"));
    test.choose("Duplicate");
    assert_eq!(test.selected(), [ItemId::Note(2)]);
    assert!(copies(&test).is_empty());
}

/// Returns whether the last frame has asked for the text of the clipboard.
fn has_request(test: &Test) -> bool {
    let viewports = test.0.output().viewport_output.values();
    let mut commands = viewports.flat_map(|viewport| &viewport.commands);
    commands.any(|command| matches!(command, ViewportCommand::RequestPaste))
}

/// Chooses `Paste` in the menu of the place, up to the frame with the request.
fn request_paste(test: &mut Test, position: Pos2) {
    test.menu(position);
    test.0.get_by_role_and_label(Role::Button, "Paste").click();
    for _ in 0..5 {
        test.0.step();
        if has_request(test) {
            return;
        }
    }
    panic!("no request for the clipboard");
}

#[test]
fn a_menu_pastes_at_its_place_once() {
    let mut test = Test::new(TEXT);
    test.click(test.center("i"));
    test.0.event(Event::Copy);
    test.0.run();
    let copied = copies(&test).remove(0);
    let free = test.center("j") + vec2(0.0, -90.0);
    request_paste(&mut test, free);
    // The pointer is over the graph, where the widget would take the text as well.
    test.pointer(test.center("One"));
    test.0.event(Event::Paste(copied));
    test.0.run();
    assert_eq!(test.selected(), [block("i_2")]);
    assert!(test.center("i_2").distance(free) < 12.0);
    assert!(!test.has("i_3"));
}

#[test]
fn a_paste_belongs_to_the_picture_of_its_menu() {
    let mut test = Test::new(TEXT);
    test.click(test.center("i"));
    test.0.event(Event::Copy);
    test.0.run();
    let copied = copies(&test).remove(0);
    let place = test.center("j") + vec2(0.0, -90.0);
    request_paste(&mut test, place);
    let other = TEXT.replace("at 200 0\n", "at 210 0\n");
    test.window().set(&other);
    test.0.event(Event::Paste(copied));
    test.0.run();
    assert!(test.has_part("[conflict error]"));
    assert!(test.text().ends_with(&other));
}

#[test]
fn an_empty_clipboard_has_a_message() {
    let mut test = Test::new(TEXT);
    let place = test.center("j") + vec2(0.0, -90.0);
    request_paste(&mut test, place);
    test.0.run_steps(20);
    assert!(test.has_part("[copy error]: Missing text in clipboard"));
    // A text that comes later is one of another action.
    let before = test.text();
    test.0.get_by_label(DISMISS).click();
    test.0.run();
    test.pointer(Pos2::new(-10.0, -10.0));
    test.0.event(Event::Paste("a".to_owned()));
    test.0.run();
    assert!(!test.has_part("error]"));
    assert_eq!(test.text(), before);
}

#[test]
fn a_read_only_graph_gives_copies_and_takes_none() {
    let mut test = Test::with_mode(TEXT, Mode::ReadOnly);
    test.click(test.center("i"));
    test.0.event(Event::Copy);
    test.0.run();
    let copied = copies(&test);
    assert_eq!(copied.len(), 1);
    let refused = |test: &Test| {
        let events = test.0.state().events.iter();
        let refused = events.filter(|event| matches!(event, CanvasEvent::Refused { .. }));
        refused.count()
    };
    test.0.event(Event::Cut);
    test.0.run();
    test.0.event(Event::Paste(copied[0].clone()));
    test.0.run();
    test.0.key_press_modifiers(Modifiers::COMMAND, Key::D);
    test.0.run();
    assert_eq!(refused(&test), 3);
    for entry in ["Cut", "Duplicate", "Create subsystem"] {
        test.menu(test.center("i"));
        test.choose(entry);
    }
    test.menu(test.center("j") + vec2(0.0, -90.0));
    test.choose("Paste");
    assert_eq!(refused(&test), 7);
    assert_eq!(copies(&test).len(), 1);
    assert!(test.text().ends_with(TEXT));
}

#[test]
fn a_menu_arranges_the_selection_and_offers_a_subsystem() {
    let mut test = Test::new(TEXT);
    test.click(test.center("i"));
    let place = test.center("One");
    test.pointer(place);
    for pressed in [true, false] {
        let event = Event::PointerButton {
            pos: place,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::SHIFT,
        };
        test.0.event_modifiers(event, Modifiers::SHIFT);
        test.0.step();
    }
    test.0.run();
    assert_eq!(test.selected().len(), 2);
    let entries = test.menu(test.center("i"));
    assert!(!entries.contains(&"Align left".to_owned()));
    test.0.get_by_label_contains(ARRANGE).click();
    test.0.run();
    assert!(test.0.query_by_label("Align left").is_some());
    assert!(test.0.query_by_label("Distribute across").is_none());
    test.choose("Align bottom");
    assert!(test.0.query_by_label_contains(ARRANGE).is_none());
    assert_eq!(test.labels(), ["Align bottom of 2 items"]);
    test.menu(test.center("i"));
    test.choose("Create subsystem");
    let events = &test.0.state().events;
    let Some(CanvasEvent::Subsystem(subsystem)) = events.last() else {
        panic!("{events:?}");
    };
    assert_eq!(subsystem.blocks()[0].as_str(), "i");
}

const SYMBOLS: &str = r#"schedule a
param level type=float quantity="1" default=1
param a_name_without_room type=float quantity="1" default=1
block t module=elapsed {
    at 0 0
    arg s=a
}
block mul module=gain {
    at 200 0
    size 160 80
    arg s=a
}
block add module=sum {
    at 200 160
    size 160 80
    arg s=a
}
block amp module=gain {
    at 0 160
    arg s=a
    input k param=level
}
"#;

fn painted(test: &Test) -> Vec<String> {
    let shapes = test.0.output().shapes.iter();
    let texts = shapes.filter_map(|shape| match &shape.shape {
        Shape::Text(text) => Some(text.galley.text().to_owned()),
        _ => None,
    });
    texts.collect()
}

/// Screen readers and the text under the pointer have the name of the port.
#[test]
fn a_port_of_a_symbol_shows_its_sign_and_keeps_its_name() {
    let mut test = Test::of(open_with_symbols(SYMBOLS), Mode::Edit);
    let before = painted(&test);
    for sign in ["+", "\u{2212}", "level", "mul", "add", "amp"] {
        assert_eq!(
            before.iter().filter(|text| *text == sign).count(),
            1,
            "{sign}: {before:?}"
        );
    }
    for name in ["gain", "sum", "a", "b", "c", "k", "in", "out"] {
        // The legend has the schedule `a`.
        let expected = usize::from(name == "a");
        assert_eq!(
            before.iter().filter(|text| *text == name).count(),
            expected,
            "{before:?}"
        );
    }
    for name in [
        "add: a", "add: b", "add: c", "add: out", "mul: k", "amp: in",
    ] {
        assert!(test.has(name), "{name}");
    }
    test.pointer(test.center("add: b"));
    test.0.run_steps(60);
    let after = painted(&test);
    assert_eq!(
        after.iter().filter(|text| *text == "b").count(),
        1,
        "{after:?}"
    );
}

#[test]
fn a_block_with_a_symbol_has_no_handles() {
    let mut test = Test::of(open_with_symbols(SYMBOLS), Mode::Edit);
    // Two units of 200 are the distance of the blocks.
    let scale = (test.center("mul").x - test.center("t").x) / (220.0 - 60.0);
    let rect = test.0.get_by_label("mul").rect();
    assert!((rect.width() - 40.0 * scale).abs() < 0.5, "{rect} {scale}");
    assert!(
        !test
            .menu(test.center("mul"))
            .contains(&"Default size".to_owned())
    );
    test.key(Key::Escape);
    test.click(test.center("mul"));
    let corner = test.0.get_by_label("mul").rect().max;
    test.pointer(corner);
    test.press(corner, true);
    for part in [20.0, 40.0] {
        test.pointer(corner + vec2(part, part));
    }
    test.press(corner + vec2(40.0, 40.0), false);
    test.0.run();
    assert!(
        !test
            .labels()
            .iter()
            .any(|label| label.starts_with("Resize"))
    );

    let mut test = Test::of(open_with_symbols(SYMBOLS), Mode::Edit);
    let end = test.drag("mul", vec2(30.0, 30.0));
    test.press(end, false);
    assert_eq!(test.labels(), ["Move mul"]);
    assert_eq!(test.text().matches("size 160 80").count(), 1);
}

/// A param at an input changes the outline at once.
#[test]
fn the_outline_follows_the_params() {
    let test = Test::of(open_with_symbols(SYMBOLS), Mode::Edit);
    let count = |test: &Test| {
        let shapes = || test.0.output().shapes.iter().map(|shape| &shape.shape);
        let has_corners = |s: &&Shape| matches!(s, Shape::Path(p) if p.closed && p.points.len() == 3 && p.fill != Color32::TRANSPARENT);
        let circles = shapes().filter(|s| matches!(s, Shape::Circle(c) if c.radius > 15.0));
        (circles.count(), shapes().filter(has_corners).count())
    };
    let bound = SYMBOLS.replace(
        "size 160 80\n    arg s=a\n}\nblock add",
        "arg s=a\n    input k param=level\n}\nblock add",
    );
    let other = Test::of(open_with_symbols(&bound), Mode::Edit);
    let ((circles, corners), (fewer, more)) = (count(&test), count(&other));
    assert_eq!((circles, fewer), (1, 0));
    assert_eq!(more, corners + 1);
}

/// The dot is beside the outline, and the pointer on it finds the schedule.
#[test]
fn a_dot_names_its_schedule() {
    let mut test = Test::of(open_with_symbols(SYMBOLS), Mode::Edit);
    let block = test.0.get_by_label("mul").rect();
    let scale = block.width() / 40.0;
    // At 45 degrees, 5.5 units from the circle.
    let away = (20.0 + 5.5) * scale * std::f32::consts::FRAC_1_SQRT_2;
    let blue = Color32::from_rgb(0x1f, 0x5f, 0xa8);
    test.0.ctx.set_theme(Theme::Light);
    test.0.run();
    let place = block.center() + vec2(away, -away);
    let mut shapes = test.0.output().shapes.iter();
    let is_dot = |shape: &Shape| matches!(shape, Shape::Circle(c) if c.fill == blue && c.center.distance(place) < 1.0);
    assert!(shapes.any(|shape| is_dot(&shape.shape)));
    test.pointer(place);
    test.0.run_steps(60);
    assert!(
        painted(&test).contains(&"schedule a".to_owned()),
        "{:?}",
        painted(&test)
    );
}

/// The items after the labels in the diagram keep their places.
#[test]
fn a_picture_shows_the_wires_of_labels_as_direct_ones() {
    let picture = draw(&open(
        "inport u { at 0 0; }
label l from=\"u\" { at 60 10; tag t { at 150 10; }; }
block b module=neg_f { at 200 0; input in from=\"l.t\" { via 170 10; }; }",
    ));
    let end = |item, port| WireId::new(item, port);
    let input = end(block("b"), PortId::Input("in".into()));
    let output = end(ItemId::Inport("u".into()), PortId::Output("u".into()));
    assert_eq!(picture.source(&input), Some(&output));
    // The tag is no start of a wire. No catalog gives the block an output.
    assert_eq!(picture.starts().count(), 1);
}
