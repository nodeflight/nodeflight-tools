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

use egui_flowgraph::View;
use egui_flowgraph::egui::accesskit::Role;
use egui_flowgraph::egui::{Color32, Rect, Shape, pos2, vec2};
use egui_flowgraph::geom::{Diagram, Point};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use nf_core::model::{Graph, SourceFile};
use nf_diagram::{Canvas, paint_stripe};
use nf_layout::{GraphDiagram, Interface};

#[test]
fn an_empty_canvas_fills_its_space() {
    let mut harness = Harness::builder()
        .with_size(vec2(400.0, 300.0))
        .build_ui_state(|ui, canvas: &mut Canvas| canvas.show(ui), Canvas::default());
    harness.run();
    let size = harness.get_by_role(Role::Canvas).rect().size();
    assert!(size.x > 350.0 && size.y > 250.0, "{size}");
}

fn graph(nodes: &str) -> Graph {
    let file = SourceFile {
        name: "a.nfgraph".to_owned(),
        bytes: format!("nodeflight-graph version=1\n{nodes}").into_bytes(),
    };
    Graph::parse(&file).expect("graph is valid")
}

/// The marks on the screen have the colour and the places of `nf-layout`.
#[test]
fn a_stripe_has_the_marks_of_the_layout() {
    let mut harness = Harness::builder()
        .with_size(vec2(400.0, 300.0))
        .build_ui(|ui| {
            let target = graph("schedule x\nschedule y\n");
            let holder = graph(
                "schedule a priority=1\nschedule b priority=2
block i graph=two { at 0 0; arg x=a y=b; }",
            );
            let diagram = GraphDiagram::new(&holder, |_| Interface::Graph(&target));
            let block = diagram.blocks().next().expect("graph has a block");
            let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
            let transform = View::new(Point::new(0.0, 0.0), 2.0).transform(window);
            paint_stripe(ui.painter(), &transform, &diagram.stripe(&block));
        });
    harness.run();
    let shapes = harness.output().shapes.iter();
    let marks = shapes.filter_map(|shape| match &shape.shape {
        Shape::Rect(rect) => Some((rect.fill, rect.rect)),
        _ => None,
    });
    let marks: Vec<(Color32, Rect)> = marks.collect();
    let of = |[red, green, blue]: [u8; 3]| {
        let colour = Color32::from_rgb(red, green, blue);
        let marks = marks.iter().filter(move |(fill, _)| *fill == colour);
        marks.map(|(_, rect)| *rect).collect::<Vec<_>>()
    };
    let (solid, dashed) = (of([0x1f, 0x5f, 0xa8]), of([0xd9, 0x6c, 0x06]));
    assert_eq!(solid.len(), 1);
    assert!(dashed.len() > 2);
    // The outline of an instance ends 1.5 units inside the block, at zoom 2.
    assert_eq!(solid[0].min, pos2(208.0, 153.0));
    assert!(dashed.iter().all(|mark| mark.min.x > solid[0].max.x));
}
