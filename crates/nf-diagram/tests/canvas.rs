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

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use egui_flowgraph::egui::accesskit::Role;
use egui_flowgraph::egui::{
    Color32, Event, Modifiers, PointerButton, Pos2, Shape, Theme, Vec2, vec2,
};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use nf_core::model::{Graph, SourceFile};
use nf_diagram::{Canvas, CanvasEvent, Edit, ItemId, Mode, Picture};
use nf_layout::{Annotations, GraphDiagram, Interface};

const TEXT: &str = r#"
schedule a priority=1
schedule b priority=2
block i graph=two { at 0 0; arg x=a y=b; }
block j graph=two { at 200 0; arg x=a; }
note "One" { at 0 100; }
note "Two" { at 200 100; }
"#;

fn graph(nodes: &str) -> Graph {
    let file = SourceFile {
        name: "a.nfgraph".to_owned(),
        bytes: format!("nodeflight-graph version=1\n{nodes}").into_bytes(),
    };
    Graph::parse(&file).unwrap_or_else(|errors| panic!("{errors:?}"))
}

fn picture(nodes: &str) -> Arc<Picture> {
    let target = graph("schedule x\nschedule y\n");
    let holder = graph(nodes);
    let diagram = GraphDiagram::new(&holder, |_| Interface::Graph(&target));
    Arc::new(Picture::new(&diagram, &Annotations::default()))
}

/// Canvas with what the program would keep beside it.
struct Window {
    canvas: Canvas,
    picture: Arc<Picture>,
    mode: Mode,
    events: Rc<RefCell<Vec<CanvasEvent>>>,
}

struct Test {
    harness: Harness<'static, Window>,
    events: Rc<RefCell<Vec<CanvasEvent>>>,
}

impl Test {
    fn new(mode: Mode) -> Self {
        let events = Rc::new(RefCell::new(Vec::new()));
        let window = Window {
            canvas: Canvas::default(),
            picture: picture(TEXT),
            mode,
            events: events.clone(),
        };
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 400.0))
            // Fast enough for a double click.
            .with_step_dt(1.0 / 60.0)
            .build_ui_state(
                |ui, window: &mut Window| {
                    let Window {
                        canvas,
                        picture,
                        mode,
                        events,
                    } = window;
                    let new = canvas.show(ui, "g", picture, *mode);
                    events.borrow_mut().extend(new);
                },
                window,
            );
        harness.run();
        Self { harness, events }
    }

    fn center(&self, name: &str) -> Pos2 {
        self.harness.get_by_label(name).rect().center()
    }

    fn pointer(&mut self, position: Pos2) {
        self.harness.event(Event::PointerMoved(position));
        self.harness.step();
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        self.harness.step();
    }

    /// Presses the button on a block and moves the pointer in steps.
    fn drag(&mut self, name: &str, offset: Vec2) -> Pos2 {
        let start = self.center(name);
        self.pointer(start);
        self.button(start, true);
        for part in [0.3, 0.6, 1.0] {
            self.pointer(start + offset * part);
        }
        start + offset
    }

    fn edits(&self) -> Vec<Edit> {
        let events = self.events.borrow();
        let edits = events.iter().filter_map(|event| match event {
            CanvasEvent::Edit(edit) => Some(edit.clone()),
            _ => None,
        });
        edits.collect()
    }

    fn selected(&self) -> Vec<ItemId> {
        let selected = self.harness.state().canvas.selected();
        selected.into_iter().cloned().collect()
    }
}

#[test]
fn a_canvas_fills_its_space() {
    let test = Test::new(Mode::Edit);
    let size = test.harness.get_by_role(Role::Canvas).rect().size();
    assert!(size.x > 550.0 && size.y > 350.0, "{size}");
}

#[test]
fn a_drag_gives_one_edit_on_release() {
    let mut test = Test::new(Mode::Edit);
    let end = test.drag("i", vec2(90.0, 60.0));
    assert!(test.edits().is_empty());
    test.button(end, false);
    let edits = test.edits();
    let labels: Vec<&str> = edits.iter().map(|edit| edit.label.as_str()).collect();
    assert_eq!(labels, ["Move i"]);
    assert_eq!(edits[0].commands.len(), 1);
}

/// The items are the same, so the values of the compiler can arrive.
#[test]
fn an_equal_picture_does_not_disturb_a_drag() {
    let mut test = Test::new(Mode::Edit);
    let end = test.drag("i", vec2(90.0, 60.0));
    test.harness.state_mut().picture = picture(TEXT);
    test.harness.step();
    test.button(end, false);
    assert_eq!(test.edits().len(), 1);
}

#[test]
fn a_drag_ends_when_the_items_change() {
    for text in [
        TEXT.replace("at 200 0;", "at 210 0;"),
        TEXT.replace("block i", "block k"),
        TEXT.replace("One", "Other"),
    ] {
        let mut test = Test::new(Mode::Edit);
        let end = test.drag("i", vec2(90.0, 60.0));
        test.harness.state_mut().picture = picture(&text);
        test.pointer(end + vec2(10.0, 0.0));
        test.pointer(end + vec2(50.0, 0.0));
        test.button(end, false);
        test.harness.run();
        assert!(test.edits().is_empty(), "{text}");
        // The next drag works.
        let end = test.drag("j", vec2(0.0, 60.0));
        test.button(end, false);
        assert_eq!(test.edits().len(), 1, "{text}");
    }
}

/// The index of a note names another one after a removal.
#[test]
fn the_selection_follows_the_text_of_a_note() {
    let mut test = Test::new(Mode::Edit);
    let click = |test: &mut Test, name: &str| {
        let position = test.center(name);
        test.pointer(position);
        test.button(position, true);
        test.button(position, false);
    };
    click(&mut test, "One");
    assert_eq!(test.selected(), [ItemId::Note(0)]);
    let text = TEXT.replace("note \"One\" { at 0 100; }\n", "");
    test.harness.state_mut().picture = picture(&text);
    test.harness.run();
    assert!(test.selected().is_empty());
    click(&mut test, "j");
    test.harness.state_mut().picture = picture(TEXT);
    test.harness.run();
    assert_eq!(test.selected(), [ItemId::Block("j".into())]);
}

#[test]
fn a_read_only_graph_refuses_a_move_and_opens_instances() {
    let mut test = Test::new(Mode::ReadOnly);
    let end = test.drag("i", vec2(90.0, 60.0));
    test.button(end, false);
    assert_eq!(*test.events.borrow(), [CanvasEvent::Refused]);
    test.harness.run();
    let position = test.center("j");
    test.pointer(position);
    for pressed in [true, false, true, false] {
        test.button(position, pressed);
    }
    let last = test.events.borrow().last().cloned();
    assert_eq!(last, Some(CanvasEvent::Open("j".to_owned())));
}

/// The stripes have the colours of `nf-layout` for the background.
#[test]
fn stripes_follow_the_theme() {
    for (theme, colours) in [
        (Theme::Light, [[0x1f, 0x5f, 0xa8], [0xd9, 0x6c, 0x06]]),
        (Theme::Dark, [[0x6c, 0xb0, 0xf5], [0xff, 0x9f, 0x45]]),
    ] {
        let mut test = Test::new(Mode::Edit);
        test.harness.ctx.set_theme(theme);
        test.harness.run();
        let shapes = &test.harness.output().shapes;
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

#[test]
fn the_legend_names_the_schedules() {
    let test = Test::new(Mode::Edit);
    let canvas = test.harness.get_by_role(Role::Canvas).rect();
    for name in ["a", "b"] {
        let entry = test.harness.get_by_label(name).rect();
        assert!(canvas.shrink(10.0).contains_rect(entry), "{entry}");
    }
}
