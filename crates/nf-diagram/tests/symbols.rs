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

//! Symbols of the gates in a window without a display.

mod support;

use std::sync::Arc;

use egui_flowgraph::egui::epaint::ColorMode;
use egui_flowgraph::egui::{Color32, Event, Mesh, Pos2, Shape, Theme, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use nf_diagram::{Canvas, Mode, Picture};
use nf_layout::Annotations;
use support::{Memory, open_with_gates};

const HEAD: &str = "schedule a\ninport u { at -200 0; }\n";

const DIRECTIONS: [&str; 4] = ["right", "left", "down", "up"];

struct Test(Harness<'static, (Canvas, Arc<Picture>)>);

impl Test {
    fn new(nodes: &str, theme: Theme) -> Self {
        let workspace: Memory = open_with_gates(&format!("{HEAD}{nodes}"));
        let project = workspace.snapshot().expect("project loads");
        let faults = project.analyse().faults;
        let picture = Picture::new(&project, support::PATH, &Annotations::default());
        let picture = picture.expect("graph exists").with_faults(&faults);
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 400.0))
            .build_ui_state(
                |ui, (canvas, picture): &mut (Canvas, Arc<Picture>)| {
                    canvas.show(ui, picture, Mode::Edit);
                },
                (Canvas::default(), Arc::new(picture)),
            );
        harness.ctx.set_theme(theme);
        harness.run();
        Self(harness)
    }

    fn shapes(&self) -> Vec<Shape> {
        let mut shapes = Vec::new();
        for shape in &self.0.output().shapes {
            flatten(&shape.shape, &mut shapes);
        }
        shapes
    }
}

fn flatten(shape: &Shape, into: &mut Vec<Shape>) {
    match shape {
        Shape::Vec(parts) => parts.iter().for_each(|part| flatten(part, into)),
        shape => into.push(shape.clone()),
    }
}

fn block(module: &str, orientation: &str, inputs: &str) -> String {
    format!("block b module={module} {{ at 0 0 orient={orientation}; arg schedule=a; {inputs} }}\n")
}

/// Returns the meshes in the block. The grid is another one.
fn meshes(test: &Test) -> Vec<Mesh> {
    let rect = test.0.get_by_label("b").rect().expand(1.0);
    let shapes = test.shapes().into_iter();
    let meshes = shapes.filter_map(|shape| match shape {
        Shape::Mesh(mesh) => Some(Arc::unwrap_or_clone(mesh)),
        _ => None,
    });
    meshes
        .filter(|mesh| rect.contains_rect(mesh.calc_bounds()))
        .collect()
}

/// The input of a list that needs one has a red arrow and a red dotted line outside the block,
/// and the block has the disc of an error. The line of the outline continues the arrow to the
/// concave back.
#[test]
fn a_missing_input_of_a_gate_is_marked() {
    for theme in [Theme::Light, Theme::Dark] {
        for module in ["and_b", "or_b"] {
            for orientation in DIRECTIONS {
                for inputs in ["", "input a from=\"u\"; input b;"] {
                    let test = Test::new(&block(module, orientation, inputs), theme);
                    let case = format!("{module} {orientation} {inputs} {theme:?}");
                    let red = test.0.ctx.global_style().visuals.error_fg_color;
                    let shapes = test.shapes();
                    let lines: Vec<Vec<Pos2>> = shapes
                        .iter()
                        .filter_map(|shape| match shape {
                            Shape::Path(path) if path.stroke.color == ColorMode::Solid(red) => {
                                Some(path.points.clone())
                            }
                            Shape::LineSegment { points, stroke } if stroke.color == red => {
                                Some(points.to_vec())
                            }
                            _ => None,
                        })
                        .collect();
                    let rect = test.0.get_by_label("b").rect().expand(0.5);
                    let (arrows, dots): (Vec<_>, Vec<_>) =
                        lines.iter().partition(|points| points.len() == 3);
                    assert_eq!(arrows.len(), 1, "{case}");
                    assert!(dots.len() >= 3, "{case}");
                    let outside =
                        |points: &Vec<Pos2>| points.iter().all(|p| !rect.shrink(1.0).contains(*p));
                    assert!(dots.iter().all(|dot| outside(dot)), "{case}");

                    // The tip of the arrow is at the box.
                    let on_box = |p: &&Pos2| rect.contains(**p);
                    let tip = arrows[0]
                        .iter()
                        .find(on_box)
                        .expect("arrow meets the block");
                    let continued = shapes.iter().any(|shape| {
                        matches!(shape, Shape::LineSegment { points, stroke }
                            if stroke.color != red && points[0].distance(*tip) < 1.5)
                    });
                    assert_eq!(continued, module == "or_b", "{case}");
                    let disc = Color32::from_rgb(0xd3, 0x2f, 0x2f);
                    let discs = shapes
                        .iter()
                        .filter(|shape| matches!(shape, Shape::Circle(c) if c.fill == disc));
                    assert_eq!(discs.count(), 1, "{case}");
                }
            }
        }
    }
}

/// The fill of the concave outline is a mesh within its line; the other gates have none.
#[test]
fn a_concave_gate_is_filled_within_its_line() {
    for orientation in DIRECTIONS {
        let test = Test::new(
            &block("or_b", orientation, "input a from=\"u\";"),
            Theme::Light,
        );
        let shapes = test.shapes();
        let meshes = meshes(&test);
        assert_eq!(meshes.len(), 1, "{orientation}");
        let line = shapes.iter().find_map(|shape| match shape {
            Shape::Path(path) if path.closed && path.points.len() > 40 => Some(&path.points),
            _ => None,
        });
        let line = line.expect("outline has a line");
        let mesh = meshes[0].calc_bounds();
        let around = egui_flowgraph::egui::Rect::from_points(line);
        assert!((mesh.min - around.min).length() < 0.01, "{orientation}");
        assert!((mesh.max - around.max).length() < 0.01, "{orientation}");
        for module in ["and_b", "not_b"] {
            let test = Test::new(&block(module, orientation, ""), Theme::Light);
            assert_eq!(self::meshes(&test).len(), 0, "{module}");
        }
    }
}

/// The bubble has the fill and the line of the border, at rest and under the pointer.
#[test]
fn a_bubble_looks_like_its_border() {
    for orientation in DIRECTIONS {
        let mut test = Test::new(
            &block("not_b", orientation, "input in from=\"u\";"),
            Theme::Light,
        );
        let mut look = |is_hovered: bool| {
            if is_hovered {
                let center = test.0.get_by_label("b").rect().center();
                test.0.event(Event::PointerMoved(center));
                test.0.run_steps(3);
            }
            let shapes = test.shapes();
            let border = shapes.iter().find_map(|shape| match shape {
                Shape::Path(path)
                    if path.closed
                        && path.points.len() == 3
                        && path.fill != Color32::TRANSPARENT =>
                {
                    Some((path.fill, path.stroke.color.clone(), path.stroke.width))
                }
                _ => None,
            });
            let border = border.expect("border is a triangle");
            let bubbles = shapes.iter().filter(|shape| {
                matches!(shape, Shape::Circle(c)
                    if (c.fill, ColorMode::Solid(c.stroke.color), c.stroke.width) == border)
            });
            assert_eq!(bubbles.count(), 1, "{orientation} {is_hovered}");
            border
        };
        assert_ne!(look(false), look(true), "{orientation}");
    }
}
