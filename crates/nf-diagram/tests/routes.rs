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

//! Routes of the wires around the texts beside blocks.

mod support;

use std::sync::Arc;

use egui_flowgraph::egui::{Event, Key, Modifiers, PointerButton, Pos2, Shape, Theme, Vec2, vec2};
use egui_flowgraph::geom::{Diagram, MazeRouter, Path, Rect, Routes, Scene};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use nf_diagram::{Canvas, CanvasEvent, Mode, Picture};
use nf_layout::{Annotations, render_svg};
use support::{Memory, PATH, draw, open_with_symbols};

/// Name that is wider than its symbol, so that a wire can cross it beside the block.
const LONG: &str = "name_that_is_much_wider_than_its_symbol";

/// Returns a graph with a wire whose shortest way passes to the right of the symbol of the
/// block `name`.
fn nodes(name: &str) -> String {
    format!(
        r#"schedule a
param level type=float quantity="1" default=1
block t module=elapsed {{
    at 0 0
    arg s=a
}}
block w module=wait {{
    at 340 240
    arg s=a
    input t from="t.t"
}}
block {name} module=gain {{
    at 110 100
    arg s=a
    input k param=level
}}
"#
    )
}

fn paths<D: Diagram>(diagram: &D) -> Vec<Path> {
    let mut routes = Routes::new();
    routes.update(&Scene::new(diagram), &MazeRouter::default());
    routes.iter().map(|(_, path)| path.clone()).collect()
}

fn areas(picture: &Picture) -> Vec<Rect> {
    let blocks = picture.blocks();
    blocks.flat_map(|block| block.text_areas).collect()
}

fn crosses(path: &Path, area: &Rect) -> bool {
    let mut segments = path.segments();
    segments.any(|(a, b)| Rect::from_corners(a, b).expanded(0.1).overlaps(area))
}

/// Returns the paths of the only wire of a graph in the editor and in the export.
fn both(workspace: &Memory) -> [Path; 2] {
    let project = workspace.snapshot().expect("project loads");
    let diagram = project.diagram(PATH).expect("graph exists");
    [paths(&*draw(workspace)), paths(&diagram)].map(|paths| {
        let [path] = &paths[..] else {
            panic!("graph has one wire: {paths:?}");
        };
        path.clone()
    })
}

#[test]
fn a_wire_goes_around_a_name_in_the_editor_and_in_the_export() {
    let named = open_with_symbols(&nodes(LONG));
    let [area] = areas(&draw(&named))[..] else {
        panic!("one name is beside its block");
    };
    let [without, _] = both(&open_with_symbols(&nodes("amp")));
    assert!(crosses(&without, &area), "{without:?} {area:?}");

    let [shown, exported] = both(&named);
    assert!(!crosses(&shown, &area), "{shown:?} {area:?}");
    assert_eq!(shown, exported);
    let project = named.snapshot().expect("project loads");
    let diagram = project.diagram(PATH).expect("graph exists");
    let svg = render_svg(&diagram, &Annotations::default());
    // The line of the wire ends in its arrowhead, before the last point.
    let points = shown.points().iter().rev().skip(1).rev();
    let points: Vec<String> = points.map(|p| format!("{},{}", p.x, p.y)).collect();
    let line = format!("points=\"{} ", points.join(" "));
    assert!(svg.contains(&line), "{line}\n{svg}");
}

struct Window {
    canvas: Canvas,
    workspace: Memory,
    picture: Arc<Picture>,
}

fn window(workspace: Memory) -> Harness<'static, Window> {
    let window = Window {
        canvas: Canvas::default(),
        picture: draw(&workspace),
        workspace,
    };
    let harness = Harness::builder().with_size(vec2(600.0, 400.0));
    let mut harness = harness.build_ui_state(
        |ui, window: &mut Window| {
            let picture = window.picture.clone();
            for event in window.canvas.show(ui, &picture, Mode::Edit) {
                if let CanvasEvent::Edit { edit, .. } = event {
                    support::apply(&mut window.workspace, &edit).expect("edit applies");
                    window.picture = draw(&window.workspace);
                }
            }
        },
        window,
    );
    harness.run();
    harness
}

fn button(test: &mut Harness<'_, Window>, pos: Pos2, pressed: bool) {
    test.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
    test.step();
}

/// Presses the button at a place, moves the pointer in steps and returns its new place.
fn drag(test: &mut Harness<'_, Window>, start: Pos2, offset: Vec2) -> Pos2 {
    test.event(Event::PointerMoved(start));
    test.step();
    button(test, start, true);
    for part in [0.5, 1.0] {
        test.event(Event::PointerMoved(start + offset * part));
        test.step();
    }
    start + offset
}

/// The mark of a fault, which comes with the result of the compiler, changes no area.
#[test]
fn areas_depend_on_the_graph_only() {
    let mut test = window(open_with_symbols(&nodes(LONG)));
    let before = areas(&test.state().picture);
    assert_eq!(before.len(), 1);
    let same = |test: &Harness<'_, Window>| {
        let picture = &test.state().picture;
        assert_eq!(areas(picture), before);
        assert_eq!(areas(&draw(&test.state().workspace)), before);
    };
    for theme in [Theme::Light, Theme::Dark] {
        test.ctx.set_theme(theme);
        test.run();
        same(&test);
    }
    let picture = test.state().picture.clone();
    test.state_mut().canvas.select_all(&picture);
    test.run();
    same(&test);
    test.ctx.set_pixels_per_point(2.0);
    test.key_press_modifiers(Modifiers::COMMAND, Key::Plus);
    test.run();
    same(&test);

    let faulty = nodes(LONG).replace("arg s=a\n    input t", "arg s=a zz=1\n    input t");
    let workspace = open_with_symbols(&faulty);
    let project = workspace.snapshot().expect("project loads");
    let faults = project.analyse().faults;
    assert!(faults.of(PATH, "w").is_some());
    let picture = Picture::new(&project, PATH, &Annotations::default());
    let picture = picture.expect("graph exists");
    assert_eq!(areas(&picture.with_faults(&faults)), before);
}

/// The areas that the widget moves along are those of the picture after the drag, so no
/// wire changes its route once more.
#[test]
fn a_drag_takes_the_areas_along() {
    let mut test = window(open_with_symbols(&nodes(LONG)));
    let before = test.state().picture.clone();
    let start = test.get_by_label(LONG).rect().center();
    let end = drag(&mut test, start, vec2(40.0, 30.0));
    button(&mut test, end, false);
    test.run();
    let after = test.state().picture.clone();

    let place = |picture: &Picture| {
        let mut blocks = picture.blocks();
        let block = blocks.find(|block| block.name == LONG);
        let block = block.expect("block exists");
        (block.id.clone(), block.rect)
    };
    let (id, rect) = place(&after);
    let offset = rect.min() - place(&before).1.min();
    assert!(offset.x > 0.0 && offset.y > 0.0, "{offset:?}");
    let moved: Vec<Rect> = areas(&before)
        .into_iter()
        .map(|area| area.translated(offset))
        .collect();
    assert_eq!(areas(&after), moved);
    let mut preview = Scene::new(&*before);
    assert!(preview.set_rect(&id, rect));
    let preview = preview.blocks().iter();
    let preview: Vec<Rect> = preview.flat_map(|b| b.text_areas.clone()).collect();
    assert_eq!(preview, moved);
}

/// Wires go around the area that the widget moves along.
#[test]
fn a_name_stays_at_its_edge_during_a_resize() {
    let nodes = format!(
        "schedule a\nblock {LONG} module=wait {{\n    at 0 0\n    size 60 40\n    arg s=a\n}}\n"
    );
    let mut test = window(open_with_symbols(&nodes));
    let place = |test: &Harness<'_, Window>| {
        let shapes = test.output().shapes.iter();
        let mut names = shapes.filter_map(|shape| match &shape.shape {
            Shape::Text(text) if text.galley.text() == LONG => Some(text.visual_bounding_rect()),
            _ => None,
        });
        let name = names.next().expect("name is painted").center();
        let block = test.get_by_label(LONG).rect();
        (block, name - block.center_bottom())
    };
    let (before, distance) = place(&test);
    assert!(distance.y > 0.0, "{distance}");
    let center = before.center();
    drag(&mut test, center, Vec2::ZERO);
    button(&mut test, center, false);
    test.run();
    drag(&mut test, before.max, vec2(60.0, 50.0));
    let (after, moved) = place(&test);
    assert!(after.width() > before.width() + 30.0 && after.height() > before.height() + 30.0);
    assert!((moved - distance).length() < 1.0, "{moved} {distance}");
}
