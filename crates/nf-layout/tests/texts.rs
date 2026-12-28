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

//! Distances of the texts in and at a block.

mod common;

use common::{World, graph};
use egui_flowgraph_geom::{Diagram, Rect, svg_port_names};
use nf_layout::{GraphDiagram, ScheduleMark};

/// Least distance across or down, less the rounding errors.
const ACROSS: f32 = 4.0 - 0.01;
const DOWN: f32 = 3.0 - 0.01;
/// Font size of block names, for the port names of the export.
const FONT: f32 = 12.0;

fn are_apart(a: &Rect, b: &Rect, across: f32, down: f32) -> bool {
    b.min().x - a.max().x >= across
        || a.min().x - b.max().x >= across
        || b.min().y - a.max().y >= down
        || a.min().y - b.max().y >= down
}

/// Checks the only block of a graph and returns how many of its texts are inside
/// and beside it.
fn check(world: &World, nodes: &str) -> (usize, usize) {
    let graph = graph(nodes);
    let diagram = GraphDiagram::new(&graph, |block| world.interface(&graph, block));
    let block = diagram.blocks().next().expect("graph has a block");
    let body = diagram.bodies().remove(0);
    let names = svg_port_names(&block, FONT);
    let names: Vec<Rect> = names.iter().map(|name| name.place.rect()).collect();
    let texts = body.inside.iter().chain(&body.beside);
    let texts: Vec<_> = texts.map(|text| (&text.text, text.rect())).collect();
    for (index, (text, place)) in texts.iter().enumerate() {
        for (other, second) in &texts[index + 1..] {
            assert!(
                are_apart(place, second, ACROSS, DOWN),
                "{text} at {other}: {nodes}"
            );
        }
        for name in &names {
            assert!(
                are_apart(place, name, ACROSS, DOWN),
                "{text} at port {name:?}: {nodes}"
            );
        }
        let marks: Vec<Rect> = match &body.schedules {
            ScheduleMark::Stripe(parts) => parts.iter().map(|part| part.rect).collect(),
            ScheduleMark::Dot(dot) => vec![dot.rect()],
        };
        for mark in &marks {
            assert!(!place.overlaps(mark), "{text} at schedule: {nodes}");
        }
    }
    for text in &body.inside {
        assert!(block.rect.contains_rect(&text.rect()), "{nodes}");
    }
    // The widget places these names, which keep a smaller distance to each other.
    for (index, name) in names.iter().enumerate() {
        let mut others = names[index + 1..].iter();
        assert!(
            others.all(|other| are_apart(name, other, 1.0, 1.0)),
            "{nodes}"
        );
    }
    (body.inside.len(), body.beside.len())
}

#[test]
fn texts_of_blocks_with_the_default_size_have_gaps() {
    const SIDES: [&str; 4] = ["left", "right", "top", "bottom"];
    let world = World::new();
    for orientation in ["right", "left", "up", "down"] {
        for schedule in ["s", "none"] {
            for sides in 0..64 {
                let side = |shift: usize| SIDES[(sides >> shift) % 4];
                let output = format!("output out side={};", side(0));
                let wire = |name: &str, shift| {
                    format!("input {name} from=\"b.out\" side={};", side(shift))
                };
                for (name, kind, inputs) in [
                    ("err", "module=sub_f", wire("pos", 2) + &wire("neg", 4)),
                    (
                        "rate",
                        "module=mul_f",
                        wire("a", 2) + " input b param=gain;",
                    ),
                    (
                        "a_long_name_of_a_block",
                        "module=mul_f",
                        wire("a", 2) + " input b param=gain;",
                    ),
                    (
                        "lp",
                        "graph=\"wave/lowpass1\"",
                        wire("in", 2) + " param gain from=gain;",
                    ),
                ] {
                    let nodes = format!(
                        "schedule s priority=1
param gain type=float quantity=\"1\" default=1
block {name} {kind} {{ at 20 30 orient={orientation}; arg {}={schedule}; {inputs} {output} }}",
                        if name == "lp" { "loop" } else { "schedule" }
                    );
                    check(&world, &nodes.replace("b.out", &format!("{name}.out")));
                }
            }
            let nodes = format!(
                "schedule s priority=1
block imu module=motion_mpu6500 {{ at 0 0 orient={orientation}; arg schedule={schedule}; }}"
            );
            check(&world, &nodes);
        }
    }
}

/// The name of the module is beside the name of the block before it leaves the
/// block.
#[test]
fn texts_of_a_low_block_share_a_row() {
    let world = World::new();
    let nodes = |inputs: &str| {
        format!(
            "schedule s priority=1
param gain type=float quantity=\"1\" default=1
block b module=sub_f {{ at 0 0; arg schedule=s; input pos from=\"b.out\"; {inputs} }}"
        )
    };
    let port = nodes("input neg from=\"b.out\" side=bottom;");
    assert_eq!(check(&world, &port), (2, 0));
    assert_eq!(check(&world, &nodes("input neg param=gain;")), (3, 0));
}

/// A stored size can leave no room, and the texts are then outside.
#[test]
fn texts_leave_a_block_that_is_too_small() {
    let world = World::new();
    let nodes = "block b module=sin_f { at 0 0; size 40 20; }";
    let (inside, beside) = check(&world, nodes);
    assert_eq!((inside, beside), (0, 2));
}
