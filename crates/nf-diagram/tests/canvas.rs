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
use egui_flowgraph::egui::epaint::ColorMode;
use egui_flowgraph::egui::{
    Color32, Event, Key, Modifiers, PointerButton, Pos2, Shape, Theme, Vec2, ViewportCommand, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use nf_app::Workspace;
use nf_diagram::{
    ARRANGE, Canvas, CanvasEvent, DISMISS, Edit, ItemId, Mode, Picture, Point, PortId, WireId,
    WireValue, WireValues,
};
use nf_layout::{ArmingWire, Background, Ink};
use support::common::flat;
use support::common::nested::project;
use support::{
    Memory, draw, open, open_with_arming, open_with_inport, open_with_lists, open_with_symbols,
    text,
};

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
    values: WireValues,
    /// Places of the values in the last frame.
    places: Vec<egui_flowgraph::egui::Rect>,
    describes_value: bool,
}

impl Window {
    fn take(&mut self, events: Vec<CanvasEvent>) {
        for event in &events {
            if let CanvasEvent::Rename { item, at } = event {
                let item = item.clone();
                let refused = self.canvas.rename(&self.picture, self.mode, item, *at);
                self.events.extend(refused);
            }
            if *event == CanvasEvent::SelectAll {
                self.canvas.select_all(&self.picture);
            }
            if *event == CanvasEvent::SelectNone {
                self.canvas.deselect();
            }
            // The program asks for the name.
            if let CanvasEvent::Label(labelling) = event {
                let edit = labelling.edit("made").expect("name is valid");
                self.apply(&edit.expect("source exists"), Point::new(0.0, 0.0));
            }
            if let CanvasEvent::Edit { edit, at }
            | CanvasEvent::Cut { edit, at, .. }
            | CanvasEvent::Paste { edit, at, .. } = event
            {
                self.apply(edit, *at);
            }
        }
        let is_other = |event: &CanvasEvent| !matches!(event, CanvasEvent::Rename { .. });
        self.events.extend(events.into_iter().filter(is_other));
    }

    fn apply(&mut self, edit: &Edit, at: Point) {
        match support::apply(&mut self.workspace, edit) {
            Ok(_) => {
                self.picture = draw(&self.workspace);
                self.canvas.applied(edit, &self.picture);
            }
            Err(error) => self.canvas.report_error(&error, at),
        }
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
            values: WireValues::new(),
            places: Vec::new(),
            describes_value: false,
        };
        let harness = Harness::builder()
            .with_size(vec2(600.0, 400.0))
            // Fast enough for a double click.
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, window: &mut Window| {
                    let picture = window.picture.clone();
                    let (canvas, values) = (&mut window.canvas, &window.values);
                    let shown = canvas.show_with(ui, &picture, window.mode, values);
                    window.places = shown.places;
                    window.describes_value = shown.describes_value;
                    window.take(shown.events);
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

    /// Returns the size of a step of the canvas on the window.
    fn scale(&self) -> f32 {
        (self.center("j").x - self.center("i").x) / 200.0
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
fn a_wire_connects_ports_whether_they_fit_or_not() {
    let text = WIRES.replace(" {\n        via 150 100\n        via 170 100\n    }", "");
    let text = text.replace("    input t from=\"t.t\"\n", "");
    let mut test = Test::new(&text);
    let from = |test: &Test, name: &str| test.center("w: t") - test.center(name);
    let offset = from(&test, "e: high");
    let end = test.drag("e: high", offset);
    // A tooltip is invisible in its first frame.
    test.0.step();
    // A truth value is no time.
    assert!(test.has("Expected float for w.t, found bool"));
    test.press(end, false);
    assert!(test.text().contains("input t from=\"e.high\""));
    let offset = from(&test, "t: t");
    let end = test.drag("t: t", offset);
    test.press(end, false);
    assert_eq!(
        test.labels(),
        ["Connect e.high to w.t", "Connect t.t to w.t"]
    );
    assert!(test.text().contains("input t from=\"t.t\""));
}

#[test]
fn a_wire_to_the_free_port_of_a_list_adds_an_input() {
    let nodes = "schedule a
block t module=elapsed { at 0 0; arg s=a; }
block x module=total { at 300 0; arg s=a; }
";
    let mut test = Test::of(open_with_lists(nodes), Mode::Edit);
    for (free, next) in [("a", "b"), ("b", "c")] {
        assert!(!test.has(&format!("x: {next}")));
        let offset = test.center(&format!("x: {free}")) - test.center("t: t");
        let end = test.drag("t: t", offset);
        test.press(end, false);
        test.0.run();
        assert!(test.text().contains(&format!("input {free} from=\"t.t\"")));
        assert!(test.has(&format!("x: {next}")));
    }
    assert_eq!(test.labels(), ["Connect t.t to x.a", "Connect t.t to x.b"]);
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
        "Simulate",
        "Delete e",
    ];
    let sides = ["left", "right", "top", "bottom"].map(|side| format!("Port on side {side}"));
    let mut of_port = sides.to_vec();
    of_port.push("Connect to label".to_owned());
    of_port.push("Disconnect w.t".to_owned());
    for (position, mut expected) in [
        (
            empty,
            [
                "Add block from catalog",
                "Add label",
                "Add note",
                "Paste",
                "Fit graph",
                "Add tap",
            ]
            .map(str::to_owned)
            .to_vec(),
        ),
        (test.center("e"), of_block.map(str::to_owned).to_vec()),
        (test.center("w: t"), of_port),
        (
            wire,
            vec![
                "Route automatically".to_owned(),
                "Replace by label".to_owned(),
                "Plot signal".to_owned(),
                "Record in simulation".to_owned(),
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
fn a_plot_names_the_start_of_the_wire() {
    let mut test = Test::with_mode(WIRES, Mode::ReadOnly);
    test.menu(test.center("t: t"));
    test.choose("Plot signal");
    let events = std::mem::take(&mut test.window().events);
    let [CanvasEvent::Plot(start)] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(start.to_string(), "t.t");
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
    test.menu(test.center("t"));
    test.choose("Delete t");
    // The input has no source now, and can go.
    assert!(test.text().contains("    input t\n"));
    test.menu(test.center("w: t"));
    test.choose("Remove input w.t");
    assert!(!test.text().contains("input t"));
    test.menu(test.center("w"));
    test.choose("Delete w");
    assert!(!test.text().contains("block w"));
    assert_eq!(
        test.labels(),
        [
            "Resize e",
            "Move port w.t",
            "Delete t",
            "Remove input w.t",
            "Delete w"
        ]
    );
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

fn count(test: &Test, event: &CanvasEvent) -> usize {
    let events = test.0.state().events.iter();
    events.filter(|own| *own == event).count()
}

/// The pointer is outside of the window.
#[test]
fn the_keys_belong_to_the_graph_with_the_focus() {
    let mut test = Test::new(TEXT);
    test.window().canvas.focus();
    test.0.run();
    test.key(Key::Tab);
    assert_eq!(test.selected(), [block("i")]);
    test.key(Key::Tab);
    assert_eq!(test.selected(), [ItemId::Note(0)]);
    test.0.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    test.0.run();
    assert_eq!(test.selected(), [block("i")]);
    let (from, scale) = (test.center("i"), test.scale());
    test.key(Key::ArrowRight);
    test.key(Key::ArrowUp);
    assert_eq!(test.labels(), ["Move i", "Move i"]);
    let moved = test.center("i") - from;
    assert!(
        (moved - vec2(10.0, -10.0) * scale).length() < 0.1,
        "{moved}"
    );
    test.0.key_press_modifiers(Modifiers::COMMAND, Key::A);
    test.0.run();
    assert_eq!(test.selected().len(), 4);
    let both = Modifiers::COMMAND | Modifiers::SHIFT;
    test.0.key_press_modifiers(both, Key::A);
    test.0.run();
    assert!(test.selected().is_empty());
    assert_eq!(count(&test, &CanvasEvent::Inspect), 0);
    test.key(Key::Enter);
    assert_eq!(count(&test, &CanvasEvent::Inspect), 1);
}

#[test]
fn the_focus_comes_back_from_a_menu_and_a_field() {
    let mut test = Test::new(TEXT);
    test.window().canvas.focus();
    test.0.run();
    test.key(Key::Tab);
    test.0.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    test.0.run();
    assert!(test.has("Rename"));
    // The arrows go through the entries, and Enter chooses one.
    for _ in 0..20 {
        if test.0.get_by_label("Rename").is_focused() {
            break;
        }
        test.key(Key::ArrowDown);
    }
    test.key(Key::Enter);
    assert!(test.has("Name of i") && test.labels().is_empty());
    test.write("first");
    test.key(Key::Enter);
    assert_eq!(test.labels(), ["Rename i to first"]);
    assert_eq!(count(&test, &CanvasEvent::Inspect), 0);
    test.key(Key::Enter);
    assert_eq!(count(&test, &CanvasEvent::Inspect), 1);

    test.0.key_press_modifiers(Modifiers::SHIFT, Key::F10);
    test.0.run();
    test.key(Key::Escape);
    assert!(!test.has("Rename"));
    test.key(Key::R);
    assert_eq!(
        test.labels().last().map(String::as_str),
        Some("Rotate first")
    );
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
        (Theme::Light, [[0x2d, 0x5a, 0xd2], [0xc3, 0x87, 0x3c]]),
        (Theme::Dark, [[0x78, 0x87, 0xff], [0xb4, 0x78, 0x5a]]),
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

/// Graph with every kind of end that has no wire.
const OPEN: &str = "schedule a
outport away { at 700 0; }
outport kept from=\"g.out\" { at 700 100; }
label idle { at 0 300; }
label bare { at 200 300; tag t { at 400 300; }; }
block g module=gain { at 200 0; arg s=a; input in from=\"bare.t\"; }
block list module=all { at 200 100; arg s=a; }
block more module=all { at 400 100; arg s=a; input a param=on; input b; }
block free module=total { at 400 200; arg s=a; }
param on type=bool default=#true
";

/// Lines of a port are its arrow, and dots of its stub.
#[test]
fn a_missing_wire_is_red_at_once() {
    for theme in [Theme::Light, Theme::Dark] {
        let mut test = Test::of(open_with_lists(OPEN), Mode::Edit);
        test.0.ctx.set_theme(theme);
        test.0.run();
        let red = test.0.ctx.global_style().visuals.error_fg_color;
        let shapes = test.0.output().shapes.iter();
        let lines: Vec<Vec<Pos2>> = shapes
            .filter_map(|shape| match &shape.shape {
                Shape::Path(path) if path.stroke.color == ColorMode::Solid(red) => {
                    Some(path.points.clone())
                }
                Shape::LineSegment { points, stroke } if stroke.color == red => {
                    Some(points.to_vec())
                }
                _ => None,
            })
            .collect();
        // The outport, the label with a reader, the needed input of `g`, the first input of a
        // list that needs one, and the input that the file has without a source.
        let arrows = lines.iter().filter(|points| points.len() == 3).count();
        assert_eq!(arrows, 5, "{theme:?}");
        let dots = lines.len() - arrows;
        assert!(dots >= 5 * 3, "{theme:?} {dots}");
    }
}

/// The list `one` has an input and needs no other, while `need` has none and needs one.
const SPARE: &str = "schedule a
block time module=elapsed { at 0 0; arg s=a; }
block one module=all { at 200 0; arg s=a; input a param=on; }
block need module=all { at 200 120; arg s=a; }
param on type=bool default=#true
";

/// A finished block looks like one without a free input until the pointer is over it.
#[test]
fn a_spare_input_has_its_mark_under_the_pointer_only() {
    let mut test = Test::of(open_with_lists(SPARE), Mode::Edit);
    // An arrow begins or ends at the port, and is 6 points long.
    let has_mark = |test: &Test, port: Pos2| {
        let mut shapes = test.0.output().shapes.iter();
        shapes.any(|shape| match &shape.shape {
            Shape::Path(path) => {
                path.points.len() == 3 && !path.closed && path.points[1].distance(port) < 7.0
            }
            _ => false,
        })
    };
    let has_ring = |test: &Test, port: Pos2| {
        let mut shapes = test.0.output().shapes.iter();
        shapes.any(|shape| match &shape.shape {
            Shape::Circle(ring) => ring.center.distance(port) < ring.radius.max(1.0),
            _ => false,
        })
    };
    let (spare, needed) = (test.center("one: b"), test.center("need: a"));
    let output = test.center("time: t");
    let block = test.0.get_by_label("one").rect();
    assert!(!has_mark(&test, spare));
    assert!(has_mark(&test, needed) && has_mark(&test, output));

    for place in [block.center(), spare] {
        test.pointer(place);
        test.0.run_steps(3);
        assert!(has_mark(&test, spare), "{place:?}");
        assert_eq!(test.0.get_by_label("one").rect(), block);
        assert_eq!(test.center("one: b"), spare);
    }
    test.pointer(test.center("need"));
    test.0.run_steps(3);
    assert!(!has_mark(&test, spare) && has_mark(&test, needed));

    // The wire can end at the port, so it has a ring wherever the pointer is.
    let source = test.center("one: out");
    test.pointer(output);
    test.press(output, true);
    test.pointer(source + vec2(40.0, 60.0));
    assert!(has_ring(&test, spare));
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
    // The graph takes a text while it has the focus.
    test.key(Key::Escape);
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
fn a_port_name_without_room_is_whole_under_the_pointer() {
    const NAME: &str = "angular_rate_of_the_front_left_wheel_from_its_encoder";
    let count = |test: &Test, name: &str| {
        let texts = painted(test).into_iter();
        texts.filter(|text| text == name).count()
    };
    for (name, is_whole) in [("rate", true), (NAME, false)] {
        let mut test = Test::of(open_with_inport(TEXT, name), Mode::Edit);
        // The blocks `i` and `j` have the port.
        assert_eq!(count(&test, name), if is_whole { 2 } else { 0 });
        let ellipses = painted(&test).into_iter();
        let ellipses = ellipses.filter(|text| text.ends_with('\u{2026}')).count();
        assert_eq!(ellipses, if is_whole { 0 } else { 2 });
        let before = count(&test, name);
        test.pointer(test.center(&format!("i: {name}")));
        test.0.run_steps(60);
        let shown = count(&test, name) - before;
        assert_eq!(shown, usize::from(!is_whole), "{name}");
    }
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
    let blue = Color32::from_rgb(0x2d, 0x5a, 0xd2);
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

/// Label `l` at the left, whose first tag feeds two inputs and whose second one turns
/// upwards, and a label without a source.
const LABELS: &str = r#"schedule a
outport y from="g.out" {
    at 340 200
}
label empty {
    at 0 200
}
label l from="g.out" {
    at 200 100
    tag t1 {
        at -20 10
    }
    tag t2 {
        at 340 60 orient=up
    }
}
block g module=gain {
    at 0 0
    arg s=a
    input in from="l.t1"
    input k from="l.t1"
}
block h module=gain {
    at 300 0
    arg s=a
    input in from="l.t2"
}
block w module=wait {
    at 200 160
    arg s=a
}
"#;

fn label(name: &str) -> ItemId {
    ItemId::Label(name.into())
}

fn tag(tag: &str) -> ItemId {
    ItemId::Tag {
        label: "l".into(),
        tag: tag.into(),
    }
}

/// Returns the centres of the flags of a name: the label, then its tags.
fn flags(test: &Test, name: &str) -> Vec<Pos2> {
    let found = test.0.query_all_by_label(name);
    found.map(|node| node.rect().center()).collect()
}

fn dimmed(test: &Test, entry: &str) -> bool {
    use egui_kittest::kittest::NodeT;
    let button = test.0.get_by_role_and_label(Role::Button, entry);
    button.accesskit_node().is_disabled()
}

#[test]
fn a_flag_is_selected_moved_and_deleted_as_a_block() {
    let mut test = Test::new(LABELS);
    let places = flags(&test, "l");
    assert_eq!(places.len(), 3);
    test.click(places[1]);
    assert_eq!(test.selected(), [tag("t1")]);
    test.pointer(places[1]);
    test.press(places[1], true);
    for part in [0.3, 0.6, 1.0] {
        test.pointer(places[1] + vec2(-30.0, 60.0) * part);
    }
    test.press(places[1] + vec2(-30.0, 60.0), false);
    test.0.run();
    assert_eq!(test.labels(), ["Move tap of label l"]);

    let places = flags(&test, "l");
    test.click(places[0]);
    test.key(Key::Delete);
    assert!(!test.text().contains("label l"));
    let edits = test.edits();
    assert_eq!(edits[1].label, "Delete label l");
    assert_eq!(edits[1].lost, ["g.in", "g.k", "h.in"]);
}

/// The edges of the note `k` are beside the grid, and a block aligns with them.
#[test]
fn a_dragged_note_stays_on_the_grid_beside_others() {
    for (item, start, expected) in [("n", "0 200", "at 200 300"), ("i", "0 200", "at 203 303")] {
        let text = format!(
            "schedule a\nschedule b\nblock i graph=two {{\n    at {}\n    arg x=a y=b\n}}\n\
             block j graph=two {{\n    at 200 0\n    arg x=a\n}}\n\
             note \"n\" {{\n    at {}\n}}\nnote \"k\" {{\n    at 203 303\n}}\n",
            if item == "i" { start } else { "0 0" },
            if item == "n" { start } else { "0 400" },
        );
        let mut test = Test::new(&text);
        let (from, scale) = (test.center(item), test.scale());
        let end = from + vec2(202.0, 102.0) * scale;
        test.pointer(from);
        test.press(from, true);
        for part in [0.3, 0.6, 1.0] {
            test.pointer(from + (end - from) * part);
        }
        test.press(end, false);
        test.0.run();
        assert!(test.text().contains(expected), "{item}: {}", test.text());
    }
}

/// The end of the wires snaps, not the corner. Beside the grid before, it gets on it.
#[test]
fn a_dragged_flag_has_its_port_on_the_grid_in_every_direction() {
    for to in ["right", "left", "up", "down"] {
        for start in ["120 80", "117 84"] {
            let text = format!(
                "schedule a\nlabel l {{\n    at 0 0\n    tag t1 {{\n        at {start} orient={to}\n    \
                 }}\n}}\nnote \"i\" {{\n    at 0 200\n}}\nnote \"j\" {{\n    at 200 200\n}}\n"
            );
            let mut test = Test::new(&text);
            let (from, scale) = (flags(&test, "l")[1], test.scale());
            let end = from + vec2(43.0, 38.0) * scale;
            test.pointer(from);
            test.press(from, true);
            for part in [0.3, 0.6, 1.0] {
                test.pointer(from + (end - from) * part);
            }
            test.press(end, false);
            test.0.run();
            assert_eq!(test.labels(), ["Move tap of label l"]);
            let place = format!(
                "at 160 120{}",
                match to {
                    "right" => String::new(),
                    to => format!(" orient={to}"),
                }
            );
            assert!(
                test.text().contains(&place),
                "{to} {start}: {}",
                test.text()
            );
        }
    }
}

#[test]
fn a_frame_from_an_empty_place_selects_flags() {
    let mut test = Test::new(LABELS);
    let places = flags(&test, "empty");
    let (from, to) = (places[0] - vec2(60.0, 25.0), places[0] + vec2(40.0, 25.0));
    test.pointer(from);
    test.press(from, true);
    test.pointer(from + (to - from) * 0.5);
    test.pointer(to);
    test.press(to, false);
    test.0.run();
    assert_eq!(test.selected(), [label("empty")]);
}

#[test]
fn a_double_click_on_a_tag_goes_to_its_label() {
    let mut test = Test::with_mode(LABELS, Mode::ReadOnly);
    test.double_click(flags(&test, "l")[1]);
    assert_eq!(test.selected(), [label("l")]);
    assert_eq!(test.window().events, []);

    let mut test = Test::new(LABELS);
    test.double_click(flags(&test, "l")[0]);
    assert!(test.has("Name of label l"));
    test.write("level");
    test.key(Key::Enter);
    assert_eq!(test.labels(), ["Rename label l to level"]);
    assert_eq!(test.selected(), [label("level")]);
    assert_eq!(test.text().matches("from=\"level.t").count(), 3);
    // The field of a tag has the name of the label too.
    test.click(flags(&test, "level")[2]);
    test.key(Key::F2);
    assert!(test.has("Name of label level"));
}

#[test]
fn menus_of_flags_lead_to_the_other_ends() {
    let mut test = Test::new(LABELS);
    let mut entries = test.menu(flags(&test, "l")[0]);
    entries.sort();
    let mut expected = [
        "Rename",
        "Add tap",
        "Readers",
        "Replace by wires",
        "Rotate",
        "Flip",
        "Copy",
        "Cut",
        "Duplicate",
        "Delete label l",
    ];
    expected.sort_unstable();
    assert_eq!(entries, expected);
    test.0.get_by_label_contains("Readers").click();
    test.0.run();
    test.choose("h.in");
    assert_eq!(test.selected(), [tag("t2")]);
    test.menu(flags(&test, "l")[2]);
    assert!(test.has("Rename label") && test.has("Delete tap of label l"));
    test.choose("Go to label");
    assert_eq!(test.selected(), [label("l")]);
    test.menu(flags(&test, "l")[0]);
    test.choose("Replace by wires");
    assert_eq!(test.labels(), ["Replace label l by wires"]);
    assert_eq!(test.text().matches("from=\"g.out\"").count(), 4);
}

#[test]
fn an_entry_that_is_not_possible_is_dimmed_with_a_reason() {
    let mut test = Test::new(LABELS);
    test.menu(flags(&test, "empty")[0]);
    for entry in ["Readers", "Replace by wires"] {
        assert!(dimmed(&test, entry), "{entry}");
    }
    assert!(!dimmed(&test, "Delete label empty"));
    let place = test
        .0
        .get_by_role_and_label(Role::Button, "Replace by wires");
    let place = place.rect().center();
    test.pointer(place);
    test.0.run_steps(60);
    assert!(painted(&test).contains(&"Missing source".to_owned()));
    test.click(place);
    test.key(Key::Escape);

    test.menu(test.center("g"));
    // An outport reads the block.
    for entry in ["Copy", "Cut", "Delete g"] {
        assert!(!dimmed(&test, entry), "{entry}");
    }
    test.key(Key::Escape);
    test.menu(test.center("h: out"));
    assert!(dimmed(&test, "Replace wires by label"));
    test.key(Key::Escape);
    assert_eq!(test.labels(), Vec::<String>::new());
}

#[test]
fn an_input_offers_the_labels_that_fit() {
    let mut test = Test::new(LABELS);
    test.menu(test.center("h: k"));
    test.0.get_by_label_contains("Connect to label").click();
    test.0.run();
    let entries = test.buttons();
    assert!(entries.contains(&"l".to_owned()) && entries.contains(&"empty".to_owned()));
    test.choose("l");
    assert_eq!(test.labels(), ["Connect label l to h.k"]);
    assert_eq!(test.selected(), [tag("t3")]);

    // The input takes a time, which `l` does not carry.
    let mut test = Test::new(&LABELS.replace("label empty {", "label empty from=\"y2.high\" {"));
    test.menu(test.center("w: t"));
    test.0.get_by_label_contains("Connect to label").click();
    test.0.run();
    let entries = test.buttons();
    assert!(entries.contains(&"empty".to_owned()) && !entries.contains(&"l".to_owned()));
}

#[test]
fn labels_come_from_outputs_wires_and_empty_places() {
    let mut test = Test::new(LABELS);
    test.menu(test.center("h: out"));
    test.choose("Add label");
    assert!(test.text().contains("label made from=\"h.out\""));
    assert_eq!(test.selected(), [label("made")]);

    let mut test = Test::new(LABELS);
    test.menu(flags(&test, "empty")[0] - vec2(30.0, 60.0));
    test.choose("Add label");
    assert!(test.text().contains("label made {"));

    let mut test = Test::new(&LABELS.replace("label l from=\"g.out\"", "label l"));
    test.menu(test.center("g: out"));
    test.choose("Replace wires by label");
    assert!(test.text().contains("outport y from=\"made.t1\""));
}

/// The output `g.out` has the label `l` and a direct wire to the outport.
#[test]
fn an_output_with_a_label_gets_no_second_one() {
    let mut test = Test::new(LABELS);
    test.menu(test.center("g: out"));
    assert!(!test.has("Add label"));
    test.choose("Add tap");
    assert_eq!(test.selected(), [tag("t3")]);
    test.menu(test.center("g: out"));
    test.choose("Go to label");
    assert_eq!(test.selected(), [label("l")]);
    test.click(test.center("w"));
    test.menu(test.center("g: out"));
    test.choose("Rename label");
    assert!(test.has("Name of label l"));
    test.write("level");
    test.key(Key::Enter);
    test.menu(test.center("g: out"));
    test.choose("Replace wires by label");
    assert_eq!(
        test.labels(),
        [
            "Add tap of label l",
            "Rename label l to level",
            "Replace wires by label level"
        ]
    );
    assert!(test.text().contains("outport y from=\"level.t4\""));
    assert_eq!(test.text().matches("from=\"g.out\"").count(), 1);
    test.menu(test.center("g: out"));
    assert!(dimmed(&test, "Replace wires by label"));
}

/// The drop of a wire says why it has no effect, and leads to the label of the signal.
#[test]
fn a_wire_to_a_second_label_is_refused() {
    let mut test = Test::new(LABELS);
    let before = test.text();
    let start = test.center("g: out");
    let end = test.drag("g: out", flags(&test, "empty")[0] - start - vec2(16.0, 0.0));
    // A tooltip is invisible in its first frame.
    test.0.step();
    assert!(test.has("Signal has label l"));
    test.press(end, false);
    test.0.run();
    assert_eq!(test.text(), before);
    assert!(test.has_part("Duplicate label empty of g.out, has label l"));
    test.choose("Show label l");
    assert_eq!(test.selected(), [label("l")]);
}

#[test]
fn the_text_of_a_wire_names_the_label() {
    // From the tap at the input, and the direct wire to the outport.
    let mut test = Test::new(LABELS);
    let place = test.center("g: in") - vec2(12.0, 0.0);
    test.pointer(place);
    test.0.run_steps(60);
    let texts = painted(&test);
    let named = |text: &String| text.starts_with("label l\nquantity ");
    assert!(texts.iter().any(named), "{texts:?}");
}

#[test]
fn an_outdated_menu_gives_a_wire_no_other_label() {
    let mut test = Test::new(LABELS);
    test.menu(test.center("g: out"));
    let other = LABELS.replace("label l from=\"g.out\"", "label l from=\"h.out\"");
    test.window().set(&other);
    test.0.run();
    test.choose("Replace wires by label");
    assert!(test.has_part("[conflict error]"));
    assert!(test.text().ends_with(&other));
}

#[test]
fn a_tap_without_readers_comes_from_three_menus() {
    let mut test = Test::new(LABELS);
    test.menu(flags(&test, "empty")[0] - vec2(30.0, 60.0));
    test.0.get_by_label_contains("Add tap").click();
    test.0.run();
    assert!(test.has("Tap label empty"));
    test.choose("Tap label l");
    assert_eq!(test.selected(), [tag("t3")]);
    test.menu(flags(&test, "l")[0]);
    test.choose("Add tap");
    assert_eq!(test.selected(), [tag("t4")]);
    test.menu(flags(&test, "l")[2]);
    test.choose("Add tap");
    assert_eq!(test.selected(), [tag("t5")]);
    assert_eq!(test.labels(), ["Add tap of label l"; 3]);
    let edits = test.edits();
    assert!(edits.iter().all(|edit| edit.commands.len() == 1));

    // A graph without a label has none to tap.
    let mut test = Test::new("schedule a\n");
    test.menu(Pos2::new(200.0, 200.0));
    assert!(dimmed(&test, "Add tap"));
}

#[test]
fn a_label_tells_how_many_read_it() {
    let mut test = Test::new(LABELS);
    for (name, expected) in [
        ("l", "l: label of g.out\n2 taps, 3 readers"),
        ("empty", "empty: label without source\n0 taps, 0 readers"),
    ] {
        test.pointer(flags(&test, name)[0]);
        test.0.run_steps(60);
        let texts = painted(&test);
        assert!(texts.contains(&expected.to_owned()), "{texts:?}");
    }
}

#[test]
fn a_message_leads_to_the_item_with_the_name() {
    let mut test = Test::new(LABELS);
    test.double_click(flags(&test, "l")[0]);
    test.write("h");
    test.key(Key::Enter);
    assert!(test.has("[edit error]: Duplicate label h, used by block h"));
    test.choose("Show block h");
    assert_eq!(test.selected(), [ItemId::Block("h".into())]);
    assert!(!test.has_part("used by"));

    // The item can go while the message is open.
    test.double_click(flags(&test, "l")[0]);
    test.write("empty");
    test.key(Key::Enter);
    assert!(!dimmed(&test, "Show label empty"));
    let other = LABELS.replace("label empty", "label other");
    test.window().set(&other);
    test.0.run();
    assert!(dimmed(&test, "Show label empty"));
}

#[test]
fn a_read_only_graph_takes_no_labels() {
    let mut test = Test::with_mode(LABELS, Mode::ReadOnly);
    let before = test.text();
    test.menu(flags(&test, "l")[0]);
    test.choose("Replace by wires");
    test.menu(test.center("h: out"));
    test.choose("Add label");
    test.menu(flags(&test, "l")[0]);
    test.choose("Add tap");
    let events = std::mem::take(&mut test.window().events);
    assert_eq!(events.len(), 3);
    let is_refused = |event: &CanvasEvent| matches!(event, CanvasEvent::Refused { .. });
    assert!(events.iter().all(is_refused));
    assert_eq!(test.text(), before);
}

#[test]
fn an_outdated_menu_leaves_a_label_of_the_same_name() {
    let mut test = Test::new(LABELS);
    test.menu(flags(&test, "l")[0]);
    let other = LABELS.replace("label l from=\"g.out\"", "label l from=\"h.out\"");
    test.window().set(&other);
    test.0.run();
    test.choose("Replace by wires");
    assert!(test.has_part("[conflict error]"));
    assert!(test.text().ends_with(&other));
}

/// Lines and names of the flags in both themes, at every zoom of the view.
#[test]
fn flags_have_the_look_of_their_wires() {
    let nodes = "schedule a
label permit from=\"gate.out\" { at 200 50; tag t { at 340 160 orient=up; }; }
label plain { at 0 200; tag t { at 200 200; }; }
block s module=every { at -200 0; arg count=3; }
block gate module=arming_gate { at 0 0; arg schedule=a; input pre_arm from=\"s.high\"; input arm from=\"s.high\"; input arm_criteria from=\"s.high\"; input run_criteria from=\"s.high\"; }
block m module=motor { at 380 80; arg schedule=a; input armed from=\"permit.t\"; }
";
    for theme in [Theme::Light, Theme::Dark] {
        let mut test = Test::of(open_with_arming(nodes), Mode::Edit);
        test.0.ctx.set_theme(theme);
        test.0.run();
        let background = match theme {
            Theme::Light => Background::Light,
            Theme::Dark => Background::Dark,
        };
        let [red, green, blue] = ArmingWire::colour(background);
        let colour = Color32::from_rgb(red, green, blue);
        let shapes: Vec<&Shape> = test.0.output().shapes.iter().map(|s| &s.shape).collect();
        let is_dash = |shape: &&&Shape| match shape {
            Shape::Path(path) => path.stroke.color == ColorMode::Solid(colour),
            _ => false,
        };
        assert!(shapes.iter().filter(is_dash).count() > 10, "{theme:?}");
        let angles = |name: &str| -> Vec<f32> {
            let texts = shapes.iter().filter_map(|shape| match shape {
                Shape::Text(text) if text.galley.text() == name => Some(text.angle),
                _ => None,
            });
            texts.collect()
        };
        assert_eq!(angles("permit"), [0.0, -std::f32::consts::FRAC_PI_2]);
        assert_eq!(angles("plain"), [0.0, 0.0]);

        // The selection of one flag shows the others of the label.
        let frames = |test: &Test| {
            let shapes = test.0.output().shapes.iter();
            let is_wide = |shape: &Shape| matches!(shape, Shape::Path(p) if p.closed && p.points.len() == 5 && p.stroke.width >= 4.0);
            shapes.filter(|shape| is_wide(&shape.shape)).count()
        };
        assert_eq!(frames(&test), 0);
        test.click(flags(&test, "plain")[1]);
        assert_eq!(frames(&test), 2, "{theme:?}");
    }
}

/// The mark has the form of the severity, a least size, and no part in a drag of its own.
#[test]
fn a_block_with_an_error_has_a_mark() {
    let nodes = WIRES.replace("arg count=3", "arg count=3 zz=1");
    let mut test = Test::of(open(&nodes), Mode::Edit);
    let red = Color32::from_rgb(0xd3, 0x2f, 0x2f);
    let marks = |test: &Test| {
        let shapes = test.0.output().shapes.iter();
        let circles = shapes.filter_map(|shape| match &shape.shape {
            Shape::Circle(circle) if circle.fill == red => Some((circle.center, circle.radius)),
            _ => None,
        });
        circles.collect::<Vec<_>>()
    };
    assert_eq!(marks(&test), []);
    let window = test.window();
    let project = window.workspace.snapshot().expect("project loads");
    let faults = project.analyse().faults;
    let picture = Picture::new(&project, support::PATH, &Default::default());
    let picture = picture.expect("graph exists").with_faults(&faults);
    window.picture = Arc::new(picture);
    test.0.run();
    let [(center, radius)] = marks(&test)[..] else {
        panic!("one block has a mark");
    };
    let block = test.0.get_by_label("e").rect();
    assert!(!block.contains(center) && block.right_top().distance(center) < 20.0);
    assert!(radius >= 5.5);
    test.pointer(center);
    test.0.run_steps(60);
    assert!(test.has_part("error: Unknown argument zz"));

    // The mark stays at its block during a drag.
    test.button(block.center(), PointerButton::Primary, true);
    test.pointer(block.center() + vec2(-60.0, -30.0));
    test.0.step();
    let moved = test.0.get_by_label("e").rect();
    assert!(moved.center().distance(block.center()) > 20.0);
    let offset = marks(&test)[0].0 - center;
    assert!((offset - (moved.right_top() - block.right_top())).length() < 0.5);
}

#[test]
fn an_outport_with_an_error_has_a_mark() {
    let mut test = Test::new("outport away {\n    at 100 0\n}\n");
    let window = test.window();
    let project = window.workspace.snapshot().expect("project loads");
    let faults = project.analyse().faults;
    let picture = Picture::new(&project, support::PATH, &Default::default());
    let picture = picture.expect("graph exists").with_faults(&faults);
    window.picture = Arc::new(picture);
    test.0.run();
    let red = Color32::from_rgb(0xd3, 0x2f, 0x2f);
    let mut shapes = test.0.output().shapes.iter();
    let center = shapes.find_map(|shape| match &shape.shape {
        Shape::Circle(circle) if circle.fill == red => Some(circle.center),
        _ => None,
    });
    test.pointer(center.expect("outport has a mark"));
    test.0.run_steps(60);
    assert!(test.has_part("error: Missing source of outport away"));
}

#[test]
fn a_wire_is_selected_from_outside() {
    let mut test = Test::new(WIRES);
    let wire = {
        let picture = &test.window().picture;
        let wire = ItemId::Block("w".into());
        let wire = WireId::new(wire, PortId::Input("t".into()));
        assert!(picture.source(&wire).is_some());
        wire
    };
    test.window().canvas.select(ItemId::Block("e".into()));
    let picture = test.window().picture.clone();
    let canvas = &mut test.window().canvas;
    canvas.select_in(&picture, Vec::new(), vec![wire.clone()]);
    test.0.run();
    let canvas = &test.window().canvas;
    assert_eq!(
        (canvas.selected(), canvas.selected_wires()),
        (vec![], vec![&wire])
    );
    test.window().canvas.deselect();
    assert!(test.window().canvas.selected_wires().is_empty());
}

#[test]
fn a_value_stands_at_the_start_of_its_wire() {
    let mut test = Test::new(WIRES);
    let start = WireId::new(ItemId::Block("t".into()), PortId::Output("t".into()));
    let value = |text: Option<&str>| WireValue {
        text: text.map(str::to_owned),
        widest: "-0.0e-0",
        unit: "ms".to_owned(),
    };
    let own = test.0.get_by_label("t").rect();
    test.window().values = [(start.clone(), value(Some("1.234")))].into();
    test.0.run();
    let [place] = test.window().places[..] else {
        panic!("wire has one value");
    };
    assert!(!place.intersects(own));
    assert!(place.left() - own.right() < 60.0 && place.left() >= own.right());
    assert!(painted(&test).iter().any(|text| text == "1.234"));
    assert!(painted(&test).iter().any(|text| text == "ms"));

    // Another text has the same place, and none leaves the wire free.
    test.window().values = [(start.clone(), value(Some("-5")))].into();
    test.0.run();
    assert_eq!(test.window().places, [place]);
    test.window().values = [(start.clone(), value(None))].into();
    test.0.run();
    assert_eq!(test.window().places, []);

    // A text that nobody can read is not there.
    test.window().values = [(start, value(Some("1.234")))].into();
    test.pointer(own.center());
    test.0.event(Event::Zoom(0.3));
    test.0.run();
    assert_eq!(test.window().places, []);
    assert!(!painted(&test).iter().any(|text| text == "1.234"));
}

/// Returns the canvas of a graph with a time from `clock` to `view`, and the start of the wire.
fn timed() -> (Test, WireId) {
    const TIMED: &str = r#"schedule s
block clock module=elapsed { at 0 0; arg s=s; }
block view module=show { at 240 0; arg s=s; input in from="clock.t"; }
"#;
    let files = project("block i graph=g { at 0 0; arg s=fast; }\n", &[("g", TIMED)]);
    let workspace = Workspace::open(files, flat::NAME).expect("project opens");
    let snapshot = workspace.snapshot().expect("project loads");
    let annotations = snapshot.annotations(support::PATH, &snapshot.analyse().computed);
    let picture = Picture::new(&snapshot, support::PATH, &annotations).expect("graph exists");
    let mut test = Test::of(workspace, Mode::Edit);
    test.window().picture = Arc::new(picture);
    test.0.run();
    let start = WireId::new(ItemId::Block("clock".into()), PortId::Output("t".into()));
    (test, start)
}

fn timed_value(text: Option<&str>, unit: &str) -> WireValue {
    WireValue {
        text: text.map(str::to_owned),
        widest: "-0.0e-0",
        unit: unit.to_owned(),
    }
}

#[test]
fn a_value_with_a_unit_replaces_the_quantity() {
    let (mut test, start) = timed();
    let mut shows = |values: &[(&WireId, WireValue)]| {
        let values = values.iter().cloned();
        test.window().values = values
            .map(|(start, value)| (start.clone(), value))
            .collect();
        test.0.run();
        painted(&test).iter().any(|text| text == "time")
    };
    assert!(shows(&[]));
    assert!(!shows(&[(&start, timed_value(Some("1.234"), "s"))]));
    // An old value has its unit.
    assert!(!shows(&[(&start, timed_value(None, "s"))]));
    assert!(shows(&[(&start, timed_value(Some("1.234"), ""))]));
    let other = WireId::new(ItemId::Block("view".into()), PortId::Output("t".into()));
    assert!(shows(&[(&other, timed_value(Some("1.234"), "s"))]));
    assert!(shows(&[]));
}

#[test]
fn a_value_can_have_the_place_of_the_quantity() {
    let (mut test, start) = timed();
    // Both stand above the middle of a short wire.
    let quantity = |test: &Test| {
        let shapes = test.0.output().shapes.iter();
        let mut places = shapes.filter_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.galley.text() == "time" => Some(text.visual_bounding_rect()),
            _ => None,
        });
        places.next()
    };
    let before = quantity(&test).expect("wire has its quantity");
    let long = WireValue {
        widest: "-0000000000000000000000.0e-0",
        ..timed_value(Some("1.234"), "s")
    };
    test.window().values = [(start, long)].into();
    test.0.run();
    let [place] = test.window().places[..] else {
        panic!("wire has one value");
    };
    assert!(place.intersects(before), "{place} {before}");
    assert!(place.bottom() <= before.bottom() + 3.0, "{place} {before}");
}

#[test]
fn the_text_of_a_wire_has_its_value_at_every_zoom() {
    let (mut test, start) = timed();
    test.window().values = [(start.clone(), timed_value(Some("1.234"), "s"))].into();
    let [from, to] = ["clock", "view"].map(|name| test.0.get_by_label(name).rect());
    let wire = from.right_center().lerp(to.left_center(), 0.5);
    let told = |test: &mut Test| {
        test.0.run_steps(60);
        let texts = painted(test).into_iter();
        let mut texts = texts.filter(|text| text.starts_with("quantity "));
        (texts.next(), test.window().describes_value)
    };
    test.pointer(wire);
    let full = Some("quantity time\nvalue 1.234 s".to_owned());
    assert_eq!(told(&mut test), (full.clone(), true));

    // The point under the pointer stays there. The quantity is back at the wire.
    test.0.event(Event::Zoom(0.3));
    assert_eq!(told(&mut test), (full, true));
    assert_eq!(test.window().places, []);
    assert!(painted(&test).iter().any(|text| text == "time"));

    let none = Some("quantity time".to_owned());
    test.window().values = [(start.clone(), timed_value(None, "s"))].into();
    assert_eq!(told(&mut test), (none.clone(), false));
    test.window().values = [(start, timed_value(Some("7"), ""))].into();
    let bare = Some("quantity time\nvalue 7".to_owned());
    assert_eq!(told(&mut test), (bare, true));
    test.window().values = WireValues::new();
    assert_eq!(told(&mut test), (none, false));
}
