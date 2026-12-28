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

//! Graphs as diagrams of the widget.

mod common;

use common::{World, graph};
use egui_flowgraph_geom::{Diagram, Direction, Endpoint, PortNames, Route, Scene};
use nf_core::model::{Graph, Side, Size};
use nf_layout::{GraphDiagram, NodeId, Outline, Port, PortId, Shape};

fn diagram<'a>(world: &'a World, graph: &'a Graph) -> GraphDiagram<'a> {
    GraphDiagram::new(graph, |block| world.interface(graph, block))
}

/// Checks that the widget has the ports of `shape` at their places, in their
/// order. Returns the number of ports.
fn assert_same_ports(
    diagram: &GraphDiagram<'_>,
    id: NodeId<'_>,
    shape: &Shape,
    case: &str,
) -> usize {
    let blocks: Vec<_> = diagram.blocks().collect();
    let block = blocks
        .iter()
        .find(|block| format!("{:?}", block.id) == format!("{id:?}"));
    let block = block.expect("node has a block");
    let rectangle = &shape.rectangle;
    let corners = [
        rectangle.position.x,
        rectangle.position.y,
        rectangle.right(),
        rectangle.bottom(),
    ];
    let (min, max) = (block.rect.min(), block.rect.max());
    assert_eq!(
        [min.x, min.y, max.x, max.y],
        corners.map(|c| c as f32),
        "{case}"
    );

    let inputs = shape.inputs.iter().map(|port| (Direction::Input, port));
    let expected: Vec<(Direction, &Port)> = inputs
        .chain(shape.outputs.iter().map(|port| (Direction::Output, port)))
        .collect();
    assert_eq!(block.ports.len(), expected.len(), "{case}");
    for (port, (direction, expected)) in block.ports.iter().zip(&expected) {
        let anchor = block.anchor(port);
        let case = format!("{case}, {}", expected.name);
        assert_eq!(
            (&*port.name, port.direction),
            (expected.name.as_str(), *direction),
            "{case}"
        );
        assert_eq!(
            format!("{:?}", anchor.side),
            format!("{:?}", expected.side),
            "{case}"
        );
        let (x, y) = (expected.position.x as f32, expected.position.y as f32);
        let distance = (anchor.position.x - x)
            .abs()
            .max((anchor.position.y - y).abs());
        // The widget takes places as fractions of the side, in `f32`.
        assert!(
            distance < 0.001,
            "{case}: {:?}, expected {x} {y}",
            anchor.position
        );
    }
    // From the top or left, first the inputs, then the outputs.
    for side in Side::ALL {
        let ports = expected.iter().zip(&block.ports);
        let ports = ports.filter(|((_, expected), _)| expected.side == side);
        let places = ports.map(|(_, port)| {
            let position = block.anchor(port).position;
            if matches!(side, Side::Left | Side::Right) {
                position.y
            } else {
                position.x
            }
        });
        let places: Vec<f32> = places.collect();
        assert!(
            places.windows(2).all(|pair| pair[0] < pair[1]),
            "{case}: {places:?}"
        );
    }
    expected.len()
}

/// Every orientation with five ports on one side, for each side, and with the
/// ports of both directions spread over all sides.
#[test]
fn ports_are_at_the_anchors_of_the_widget() {
    let world = World::new();
    let sides = ["left", "right", "top", "bottom"];
    let mut count = 0;
    for orientation in ["right", "left", "up", "down"] {
        for size in ["", "size 70 50;", "size 133 47;", "size 49 211;"] {
            for first in 0..sides.len() {
                for step in [0, 1] {
                    let side = |port: usize| sides[(first + step * port) % sides.len()];
                    let inputs = ["c", "a", "b"].into_iter().enumerate();
                    let inputs = inputs.map(|(port, name)| {
                        format!("input {name} from=\"m.out\" side={}; ", side(port))
                    });
                    let outputs = ["y", "x", "z"].into_iter().enumerate();
                    let outputs = outputs
                        .map(|(port, name)| format!("output {name} side={}; ", side(port + 1)));
                    let nodes = format!(
                        "block m module=none {{ at -130 70 orient={orientation}; {size} {}{} }}",
                        outputs
                            .collect::<String>()
                            .replace("side=right", "side=top"),
                        inputs.collect::<String>()
                    );
                    let graph = graph(&nodes);
                    let block = &graph.blocks.as_slice()[0];
                    let shape = Shape::of_block(block, world.interface(&graph, block));
                    count += assert_same_ports(
                        &diagram(&world, &graph),
                        NodeId::Block("m"),
                        &shape,
                        &nodes,
                    );
                }
            }
        }
    }
    // The wires show the output `out` as well.
    assert_eq!(count, 4 * 4 * 4 * 2 * 7);
}

#[test]
fn the_ports_of_the_examples_are_at_the_anchors_of_the_widget() {
    let world = World::with_symbols();
    for (path, graph) in &world.graphs {
        let diagram = diagram(&world, graph);
        let mut count = graph.notes.len();
        for block in &graph.blocks {
            let shape = Shape::of_block(block, world.interface(graph, block));
            assert_same_ports(&diagram, NodeId::Block(&block.name.value), &shape, path);
            count += 1;
        }
        for port in &graph.inports {
            let shape = Shape::of_inport(port);
            assert_same_ports(&diagram, NodeId::Inport(&port.name.value), &shape, path);
            count += 1;
        }
        for port in &graph.outports {
            let shape = Shape::of_outport(port);
            assert_same_ports(&diagram, NodeId::Outport(&port.name.value), &shape, path);
            count += 1;
        }
        assert_eq!(diagram.blocks().count(), count, "{path}");
    }
}

#[test]
fn wires_have_the_bends_of_the_file() {
    let world = World::new();
    let nodes = "inport a { at 0 0; }
outport o from=\"b.out\" { at 400 0; }
param p type=float quantity=\"1\" default=1
block b module=sub_f { at 100 0; input pos from=\"a\" { via 60 10; via 60 20; }; input neg param=p; }
block c module=sub_f { at 100 100; input pos from=\"b.none\"; input none from=\"a\"; }
note \"text\" { at 0 200; }";
    let graph = graph(nodes);
    let diagram = diagram(&world, &graph);
    let scene = Scene::new(&diagram);
    let wires = scene.wires();
    assert_eq!(wires.len(), 4);
    let input = |block, name| Endpoint::new(NodeId::Block(block), PortId::Input(name));
    let wire = |id| scene.wire(&id).expect("wire is listed");
    let bent = wire(input("b", "pos"));
    assert_eq!(
        bent.source,
        Endpoint::new(NodeId::Inport("a"), PortId::Output("a"))
    );
    let Route::Manual(bends) = &bent.route else {
        panic!("wire has bends");
    };
    let bends: Vec<_> = bends.points().iter().map(|p| (p.x, p.y)).collect();
    assert_eq!(bends, [(60.0, 10.0), (60.0, 20.0)]);
    let outport = Endpoint::new(NodeId::Outport("o"), PortId::Input("o"));
    assert_eq!(wire(outport).route, Route::Automatic);
    // Ports that the module lacks do not exist.
    assert!(scene.anchor(&wire(input("c", "pos")).source).is_err());
    assert!(scene.anchor(&input("c", "none")).is_err());
    // An input that reads a param has no port.
    assert!(scene.anchor(&input("b", "neg")).is_err());
    assert_eq!(
        scene.block(&NodeId::Block("b")).map(|b| b.port_names),
        Some(PortNames::All)
    );
    assert_eq!(
        scene.block(&NodeId::Note(0)).map(|b| b.ports.len()),
        Some(0)
    );
}

#[test]
fn labels_and_tags_have_a_port_at_their_position() {
    let world = World::new();
    for orientation in ["right", "left", "up", "down"] {
        let nodes = format!(
            "label armed {{ at 90 40 orient={orientation}; tag t {{ at 300 -7 orient={orientation}; }}; }}"
        );
        let graph = graph(&nodes);
        let label = &graph.labels.as_slice()[0];
        let tag = &label.tags.as_slice()[0];
        let (at_label, at_tag) = (Shape::of_label(label), Shape::of_tag(label, tag));
        assert_eq!(at_label.inputs[0].position, label.position, "{nodes}");
        assert_eq!(at_tag.outputs[0].position, tag.position, "{nodes}");
        let expected = match orientation {
            "right" | "left" => Size::new(40, 12),
            _ => Size::new(12, 40),
        };
        assert_eq!(Some(at_label.rectangle.size), expected);
        assert_eq!(Some(at_tag.rectangle.size), expected);
        let tag = NodeId::Tag {
            label: "armed",
            tag: "t",
        };
        let diagram = diagram(&world, &graph);
        for (id, shape) in [(NodeId::Label("armed"), &at_label), (tag, &at_tag)] {
            assert_eq!(assert_same_ports(&diagram, id, shape, &nodes), 1);
        }
    }
}

#[test]
fn wires_lead_to_a_label_and_from_its_tags() {
    let world = World::new();
    let nodes = |label: &str| {
        graph(&format!(
            "outport o from=\"l.t\" {{ at 400 0; }}
{label}block a module=u_mystery {{ at 0 0; }}
block b module=sub_f {{ at 200 0; input pos from=\"l.t\" {{ via 170 5; }}; }}
"
        ))
    };
    let labelled = nodes(
        "label l from=\"a.out\" { at 90 0; via 80 5; tag t { at 150 0; }; tag u { at 150 90; }; }\n",
    );
    let diagram = diagram(&world, &labelled);
    let tag = NodeId::Tag {
        label: "l",
        tag: "t",
    };
    let wires = diagram.wires().map(|wire| {
        let bends = match wire.route {
            Route::Automatic => 0,
            Route::Manual(bends) => bends.points().len(),
        };
        (wire.source.block, wire.target.block, bends)
    });
    let wires: Vec<_> = wires.collect();
    // The unknown module has the output that the label names.
    let expected = [
        (tag, NodeId::Block("b"), 1),
        (tag, NodeId::Outport("o"), 0),
        (NodeId::Block("a"), NodeId::Label("l"), 1),
    ];
    assert_eq!(wires, expected);
    let scene = Scene::new(&diagram);
    for wire in diagram.wires() {
        let ends = [scene.anchor(&wire.source), scene.anchor(&wire.target)];
        assert!(ends.iter().all(Result::is_ok), "{wire:?}");
    }
    let marked = diagram.marked(|_| None, |from| from.to_string() == "a.out");
    assert!(marked.wires().all(|wire| marked.is_arming(&wire)));
    let flags = marked
        .bodies()
        .into_iter()
        .filter_map(|body| match body.outline {
            Outline::Flag(flag) => Some(flag.is_arming()),
            _ => None,
        });
    assert_eq!(flags.collect::<Vec<_>>(), [true; 3]);

    let open = nodes("label l { at 90 0; tag t { at 150 0; }; }\n");
    let diagram = GraphDiagram::new(&open, |block| world.interface(&open, block));
    assert_eq!(diagram.wires().count(), 2);
}
