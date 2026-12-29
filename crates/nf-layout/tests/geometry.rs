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

//! Default geometry of blocks and ports.

mod common;

use common::{World, graph, overlaps};
use nf_core::model::{Graph, Point, Side};
use nf_layout::{Port, Shape};

/// Returns the shape of the only block of a graph.
fn shape(world: &World, graph: &Graph) -> Shape {
    let block = &graph.blocks.as_slice()[0];
    Shape::of_block(block, world.interface(graph, block))
}

fn size(shape: &Shape) -> (i32, i32) {
    let size = shape.rectangle.size;
    (size.width(), size.height())
}

fn ports(ports: &[Port]) -> Vec<(&str, i32, i32)> {
    let ports = ports.iter();
    ports
        .map(|p| (p.name.as_str(), p.position.x, p.position.y))
        .collect()
}

#[test]
fn size_follows_the_number_of_ports() {
    let world = World::new();
    for (block, expected) in [
        // No port, one output, one input and one output.
        ("module=stdout { at 0 0; }", (120, 40)),
        ("module=time_diff_f { at 0 0; }", (120, 40)),
        (
            "module=sin_f { at 0 0; input in from=\"a.out\"; }",
            (120, 40),
        ),
        // An input has a port without a wire as well, but not with a param.
        ("module=mul_f { at 0 0; }", (120, 60)),
        // A list has one input without a source after the present ones.
        ("module=add_f { at 0 0; }", (120, 40)),
        (
            "module=add_f { at 0 0; input a from=\"a.out\"; }",
            (120, 60),
        ),
        ("module=add_f { at 0 0; input a param=p; }", (120, 40)),
        // Each direction has the larger number of ports of two sides.
        (
            "module=add_f { at 0 0; input a from=\"a.out\" side=top; }",
            (120, 40),
        ),
        (
            "module=add_f { at 0 0; input a from=\"a.out\" side=right; }",
            (120, 60),
        ),
        ("module=motion_mpu6500 { at 0 0; }", (120, 160)),
        ("module=motion_mpu6500 { at 0 0 orient=left; }", (120, 160)),
        ("module=motion_mpu6500 { at 0 0 orient=up; }", (160, 120)),
        ("module=stdout { at 0 0 orient=down; }", (40, 120)),
        (
            "module=motion_mpu6500 { at 0 0; output gyro_x side=top; output gyro_y side=top; output gyro_z side=top; \
             output accel_x side=top; output accel_y side=top; output accel_z side=top; output temperature side=top; }",
            (160, 40),
        ),
        ("module=motion_mpu6500 { at 0 0; size 100 90; }", (100, 90)),
        (
            "module=stdout { at 0 0 orient=down; size 10 20; }",
            (10, 20),
        ),
        ("graph=\"wave/lowpass1\" { at 0 0; }", (120, 40)),
        // The ports of an unknown module are those that the block names.
        (
            "module=none { at 0 0; input a from=\"a.out\"; input b from=\"a.out\"; input c from=\"a.out\"; }",
            (120, 80),
        ),
        (
            "module=none { at 0 0; output a side=left; output b side=left; input c param=p; }",
            (120, 60),
        ),
        // It also has the outputs that a wire of the graph reads.
        (
            "module=none { at 0 0; output a side=left; input x from=\"b.a\"; input y from=\"b.c\"; input z from=\"b.d\"; }",
            (120, 100),
        ),
    ] {
        let graph = graph(&format!("block b {block}"));
        assert_eq!(size(&shape(&world, &graph)), expected, "{block}");
    }
}

#[test]
fn ports_are_spaced_evenly_in_the_order_of_the_description() {
    let world = World::new();
    let block = |at: &str| {
        let nodes = format!(
            "block b module=sub_f {{ {at}; input neg from=\"a.out\"; input pos from=\"c.out\"; }}"
        );
        let shape = shape(&world, &graph(&nodes));
        let (inputs, outputs) = (ports(&shape.inputs), ports(&shape.outputs));
        let input = |index: usize| (inputs[index].0.to_owned(), inputs[index].1, inputs[index].2);
        ([input(0), input(1)], (outputs[0].1, outputs[0].2))
    };
    let expected = |a: (i32, i32), b: (i32, i32), out| {
        let inputs = [("pos".to_owned(), a.0, a.1), ("neg".to_owned(), b.0, b.1)];
        (inputs, out)
    };
    assert_eq!(
        block("at 100 50"),
        expected((100, 70), (100, 90), (220, 80))
    );
    assert_eq!(
        block("at 100 50 orient=left"),
        expected((220, 70), (220, 90), (100, 80))
    );
    assert_eq!(
        block("at 100 50 orient=up"),
        expected((120, 170), (140, 170), (130, 50))
    );
    assert_eq!(
        block("at 100 50 orient=down"),
        expected((120, 50), (140, 50), (130, 170))
    );
    // Rounded down: a third of 50.
    assert_eq!(
        block("at 100 50; size 70 50"),
        expected((100, 66), (100, 83), (170, 75))
    );
}

/// One input and one output on the same side, for each side in the file and
/// each orientation: the side in the diagram, and both ports, the input first.
#[test]
fn an_orientation_turns_every_side() {
    use Side::{Bottom, Left, Right, Top};
    let world = World::new();
    let cases = [
        ("right", "left", Left, [(100, 70), (100, 90)]),
        ("right", "right", Right, [(220, 70), (220, 90)]),
        ("right", "top", Top, [(140, 50), (180, 50)]),
        ("right", "bottom", Bottom, [(140, 90), (180, 90)]),
        ("left", "left", Right, [(220, 70), (220, 90)]),
        ("left", "right", Left, [(100, 70), (100, 90)]),
        ("left", "top", Top, [(140, 50), (180, 50)]),
        ("left", "bottom", Bottom, [(140, 90), (180, 90)]),
        ("down", "left", Top, [(120, 50), (140, 50)]),
        ("down", "right", Bottom, [(120, 170), (140, 170)]),
        ("down", "top", Left, [(100, 90), (100, 130)]),
        ("down", "bottom", Right, [(140, 90), (140, 130)]),
        ("up", "left", Bottom, [(120, 170), (140, 170)]),
        ("up", "right", Top, [(120, 50), (140, 50)]),
        ("up", "top", Left, [(100, 90), (100, 130)]),
        ("up", "bottom", Right, [(140, 90), (140, 130)]),
    ];
    for (orientation, side, drawn, [input, output]) in cases {
        let nodes = format!(
            "block b module=sub_f {{ at 100 50 orient={orientation}; output out side={side}; \
             input neg param=p; input pos from=\"a.out\" side={side}; }}"
        );
        let shape = shape(&world, &graph(&nodes));
        let case = format!("{side} of {orientation}");
        assert_eq!(ports(&shape.inputs), [("pos", input.0, input.1)], "{case}");
        assert_eq!(
            ports(&shape.outputs),
            [("out", output.0, output.1)],
            "{case}"
        );
        assert_eq!(
            [shape.inputs[0].side, shape.outputs[0].side],
            [drawn; 2],
            "{case}"
        );
    }
}

#[test]
fn ports_of_one_side_are_in_the_order_of_the_description() {
    let world = World::new();
    // The node of an output that the module lacks has no port.
    let nodes = "block b module=motion_mpu6500 { at 0 0; output gyro_z side=bottom; output none side=bottom; \
                 output gyro_x side=bottom; output accel_x side=left; }";
    let shape = shape(&world, &graph(nodes));
    assert_eq!(size(&shape), (120, 100));
    let on = |side| {
        let ports = shape.outputs.iter().filter(move |port| port.side == side);
        ports
            .map(|p| (p.name.as_str(), p.position.x, p.position.y))
            .collect::<Vec<_>>()
    };
    assert_eq!(on(Side::Bottom), [("gyro_x", 40, 100), ("gyro_z", 80, 100)]);
    assert_eq!(on(Side::Left), [("accel_x", 0, 50)]);
    let right = [
        ("gyro_y", 120, 20),
        ("accel_y", 120, 40),
        ("accel_z", 120, 60),
        ("temperature", 120, 80),
    ];
    assert_eq!(on(Side::Right), right);
    assert_eq!(shape.outputs.len(), 7);
}

#[test]
fn inports_and_outports_have_a_fixed_size() {
    let graph = graph("inport a { at 10 20; }\noutport b from=\"c.out\" { at 40 60; }\n");
    let inport = Shape::of_inport(&graph.inports.as_slice()[0]);
    assert_eq!(size(&inport), (30, 20));
    assert_eq!(ports(&inport.outputs), [("a", 40, 30)]);
    assert!(inport.inputs.is_empty());
    let outport = Shape::of_outport(&graph.outports.as_slice()[0]);
    assert_eq!(size(&outport), (30, 20));
    assert_eq!(ports(&outport.inputs), [("b", 40, 70)]);
    assert!(outport.outputs.is_empty());
}

#[test]
fn extreme_positions_and_sizes_have_a_shape() {
    let world = World::new();
    let nodes = "block b module=sub_f { at 2147483647 -2147483647; size 2147483647 2147483647; \
                 input pos from=\"b.out\"; }";
    let shape = shape(&world, &graph(nodes));
    assert_eq!(shape.rectangle.right(), i32::MAX);
    assert_eq!(
        shape.outputs[0].position,
        Point {
            x: i32::MAX,
            y: -1_073_741_824
        }
    );
}

#[test]
fn the_examples_do_not_overlap() {
    for world in [World::new(), World::with_symbols()] {
        assert_eq!(world.graphs.len(), 8);
        for (path, graph) in &world.graphs {
            assert_eq!(overlaps(&world.shapes(graph)), [], "{path}");
        }
    }
}

/// Wires that the examples route by hand run horizontally and vertically from
/// port to port, leave the ports outwards, and cross no node.
#[test]
fn hand_made_wires_meet_the_ports_and_avoid_the_blocks() {
    let world = World::with_symbols();
    let mut names = Vec::new();
    for (path, graph) in &world.graphs {
        let shapes = world.shapes(graph);
        for route in world.routes(graph) {
            for pair in route.points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                assert!((a.x == b.x) != (a.y == b.y), "{path}: {}", route.name);
                let (left, right) = (a.x.min(b.x), a.x.max(b.x));
                let (top, bottom) = (a.y.min(b.y), a.y.max(b.y));
                for (name, shape) in &shapes {
                    let node = &shape.rectangle;
                    let is_apart = right <= node.position.x
                        || node.right() <= left
                        || bottom <= node.position.y
                        || node.bottom() <= top;
                    assert!(is_apart, "{path}: {} crosses {name}", route.name);
                }
            }
            names.push(route.name);
        }
    }
    names.sort();
    assert_eq!(names, ["err.neg", "err.neg", "lp_err.neg", "sensor.in"]);
}
