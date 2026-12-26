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
use nf_core::model::{Graph, Point};
use nf_layout::{Port, Shape};

/// Returns the shape of the only block of a graph.
fn shape(world: &World, graph: &Graph) -> Shape {
    let block = &graph.blocks.as_slice()[0];
    Shape::of_block(block, world.interface(block))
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
        ("module=stdout { at 0 0; }", (60, 40)),
        ("module=time_diff_f { at 0 0; }", (60, 40)),
        (
            "module=sin_f { at 0 0; input in from=\"a.out\"; }",
            (60, 40),
        ),
        (
            "module=add_f { at 0 0; input in_1 from=\"a.out\"; input in_2 from=\"a.out\"; }",
            (60, 60),
        ),
        // A param takes no port, and neither does an input without a source.
        (
            "module=add_f { at 0 0; input in_1 from=\"a.out\"; input in_2 param=p; }",
            (60, 40),
        ),
        ("module=motion_mpu6500 { at 0 0; }", (60, 160)),
        ("module=motion_mpu6500 { at 0 0 orient=up; }", (160, 60)),
        ("module=motion_mpu6500 { at 0 0; size 100 90; }", (100, 90)),
        (
            "module=stdout { at 0 0 orient=down; size 10 20; }",
            (10, 20),
        ),
        (
            "graph=\"wave/lowpass1\" { at 0 0; input in from=\"a.out\"; }",
            (60, 40),
        ),
        // The inputs of an unknown module are those of the block.
        (
            "module=none { at 0 0; input a from=\"a.out\"; input b from=\"a.out\"; input c from=\"a.out\"; }",
            (60, 80),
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
            "block b module=sub_f {{ {at}; input in_2 from=\"a.out\"; input in_1 from=\"c.out\"; }}"
        );
        let shape = shape(&world, &graph(&nodes));
        let (inputs, outputs) = (ports(&shape.inputs), ports(&shape.outputs));
        let input = |index: usize| (inputs[index].0.to_owned(), inputs[index].1, inputs[index].2);
        ([input(0), input(1)], (outputs[0].1, outputs[0].2))
    };
    let expected = |a: (i32, i32), b: (i32, i32), out| {
        let inputs = [("in_1".to_owned(), a.0, a.1), ("in_2".to_owned(), b.0, b.1)];
        (inputs, out)
    };
    assert_eq!(
        block("at 100 50"),
        expected((100, 70), (100, 90), (160, 80))
    );
    assert_eq!(
        block("at 100 50 orient=left"),
        expected((160, 70), (160, 90), (100, 80))
    );
    assert_eq!(
        block("at 100 50 orient=up"),
        expected((120, 110), (140, 110), (130, 50))
    );
    assert_eq!(
        block("at 100 50 orient=down"),
        expected((120, 50), (140, 50), (130, 110))
    );
    // Rounded down: a third of 50.
    assert_eq!(
        block("at 100 50; size 70 50"),
        expected((100, 66), (100, 83), (170, 75))
    );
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
                 input in_1 from=\"b.out\"; }";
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
    let world = World::new();
    assert_eq!(world.graphs.len(), 7);
    for (path, graph) in &world.graphs {
        assert_eq!(overlaps(&world.shapes(graph)), [], "{path}");
    }
}

/// The last bend of a wire that the examples route by hand is at the height of
/// the port.
#[test]
fn hand_made_wires_meet_the_ports() {
    let world = World::new();
    let mut count = 0;
    for (path, graph) in &world.graphs {
        for block in &graph.blocks {
            let shape = Shape::of_block(block, world.interface(block));
            for input in &block.inputs {
                let nf_core::model::Source::Wire { via, .. } = &input.source else {
                    continue;
                };
                let port = shape
                    .inputs
                    .iter()
                    .find(|p| p.name == input.name.value.as_str());
                if let (Some(bend), Some(port)) = (via.last(), port) {
                    assert_eq!(bend.y, port.position.y, "{path}: {}", port.name);
                    count += 1;
                }
            }
        }
    }
    assert_eq!(count, 4);
}
