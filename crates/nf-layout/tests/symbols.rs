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

//! Blocks of modules with a symbol.

mod common;

use std::fs;
use std::path::Path;

use common::{World, graph};
use egui_flowgraph_geom::{
    Anchor, Diagram as _, Direction, Point, Rect, Side as PortSide, Vec2, svg_port_names,
};
use nf_core::model::{Graph, Side};
use nf_layout::{
    Annotations, Area, Body, Caution, DotPart, Drawn, Figure, GraphDiagram, NodeId, Outline,
    ScheduleMark, ScheduleStyle, Shape, render_svg,
};

/// Font size of block names, for the port names of the export.
const FONT: f32 = 12.0;

const ORIENTATIONS: [&str; 4] = ["right", "left", "down", "up"];

/// Name, module, and the inputs with a source.
const BLOCKS: [(&str, &str, &str); 11] = [
    ("add", "add_f", "a b:bottom"),
    ("sub", "sub_f", "pos neg:bottom"),
    ("mul", "mul_f", "a b:bottom"),
    ("beside", "mul_f", "a b"),
    ("gain", "mul_f", "a b=k"),
    ("long", "mul_f", "a=name_without_room b"),
    ("div", "div_f", "num den"),
    ("neg", "neg_f", "in"),
    ("int", "int_f", "in"),
    ("wrap", "int_wrap_f", "in"),
    ("der", "der_f", "in"),
];

/// Gates, whose outlines can be concave, have a bubble and grow with their inputs.
const GATES: [(&str, &str, &str); 7] = [
    ("and", "and_b", "a b"),
    ("and_more", "and_b", "a b c d e"),
    ("or", "or_b", "a b"),
    ("or_more", "or_b", "a b c d e"),
    ("or_most", "or_b", "a b c d e f g h i j k l m n o"),
    ("not", "not_b", "in"),
    ("open", "or_b", ""),
];

/// Returns the nodes of a block whose inputs are given as `name`, `name:side` or
/// `name=param`. `at` has the arguments and the properties of the node.
fn block(name: &str, module: &str, inputs: &str, at: &str, more: &str) -> String {
    let inputs = inputs.split_whitespace().map(|input| {
        if let Some((input, param)) = input.split_once('=') {
            return format!("input {input} param={param}; ");
        }
        let (input, side) = input.split_once(':').unwrap_or((input, "left"));
        format!("input {input} from=\"x\" side={side}; ")
    });
    let inputs: String = inputs.collect();
    format!("block {name} module={module} {{ at {at}; {more} {inputs}}}\n")
}

const HEAD: &str = "\
schedule s0 priority=1
schedule s1 priority=2
schedule s2 priority=3
schedule s3 priority=4
param k type=float quantity=\"1\" default=1
param name_without_room type=float quantity=\"1\" default=1
inport x { at -200 0; }
";

/// Returns a graph with the blocks in the four directions.
fn all(blocks: &[(&str, &str, &str)], pitch: usize) -> Graph {
    let mut nodes = HEAD.to_owned();
    for (row, orientation) in ORIENTATIONS.iter().enumerate() {
        for (column, (name, module, inputs)) in blocks.iter().enumerate() {
            let name = format!("{name}_{orientation}");
            let at = format!("{} {} orient={orientation}", column * pitch, row * pitch);
            let schedule = format!("arg schedule=s{};", column % 4);
            nodes += &block(&name, module, inputs, &at, &schedule);
        }
    }
    graph(&nodes)
}

fn diagram<'a>(world: &'a World, graph: &'a Graph) -> GraphDiagram<'a> {
    GraphDiagram::new(graph, |block| world.interface(graph, block))
}

/// Returns what is drawn of the block `b` in `nodes`.
fn body<'a>(diagram: &GraphDiagram<'a>) -> Body<'a> {
    let index = diagram
        .blocks()
        .position(|block| block.id == NodeId::Block("b"));
    diagram
        .bodies()
        .swap_remove(index.expect("graph has the block"))
}

fn texts(texts: &[nf_layout::Text]) -> Vec<&str> {
    texts.iter().map(|text| text.text.as_str()).collect()
}

/// The golden files change with the router and the look of the drawings.
#[test]
fn every_symbol_is_drawn_in_four_directions() {
    let world = World::with_symbols();
    for (name, graph) in [("symbols", all(&BLOCKS, 160)), ("gates", all(&GATES, 400))] {
        let svg = render_svg(&diagram(&world, &graph), &Annotations::default());
        let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        let golden = golden.join(format!("{name}.svg"));
        let expected = fs::read_to_string(&golden).expect("golden file is readable");
        assert!(svg == expected, "drawing differs from {}", golden.display());
    }
}

/// Texts, ports, marks and outlines of a symbol do not cover each other.
#[test]
fn the_parts_of_a_symbol_are_apart() {
    let world = World::with_symbols();
    let dots = |graph: &Graph| parts_apart(&world, graph);
    assert_eq!(dots(&all(&BLOCKS, 160)), 4 * 7);
    assert_eq!(dots(&all(&GATES, 400)), 4 * 7);
}

/// Checks each block with a symbol. Returns the number of dots.
fn parts_apart(world: &World, graph: &Graph) -> usize {
    let diagram = diagram(world, graph);
    let mut dots = 0;
    for (block, body) in diagram.blocks().zip(diagram.bodies()) {
        let NodeId::Block(name) = block.id else {
            continue;
        };
        assert!(matches!(body.outline, Outline::Symbol(_)), "{name}");
        let signs = svg_port_names(&block, FONT);
        let signs = signs.iter().map(|sign| sign.place.rect());
        let inside: Vec<Rect> = body.inside.iter().map(|text| text.rect()).collect();
        for text in &inside {
            assert!(block.rect.contains_rect(text), "{name}: {text:?}");
        }
        let mut areas: Vec<Rect> = signs.chain(inside).collect();
        for text in &body.beside {
            assert!(!text.rect().overlaps(&block.rect), "{name}: {}", text.text);
            areas.push(text.rect());
        }
        match &body.schedules {
            ScheduleMark::Stripe(parts) => {
                assert_eq!(parts.len(), 1, "{name}");
                assert!(block.rect.contains_rect(&parts[0].rect), "{name}");
                areas.push(parts[0].rect);
            }
            ScheduleMark::Dot(dot) => {
                dots += 1;
                areas.push(dot.rect());
            }
        }
        // The line of a wire in front of its port.
        areas.extend(block.ports.iter().map(|port| {
            let anchor = block.anchor(port);
            let end = anchor.position + anchor.normal() * 10.0;
            Rect::from_corners(anchor.position, end).expanded(0.5)
        }));
        for (index, area) in areas.iter().enumerate() {
            let mut others = areas[index + 1..].iter();
            let other = others.find(|other| other.overlaps(area));
            assert_eq!(other, None, "{name}: {area:?}");
        }
    }
    dots
}

/// A wire between the name and the line below it would strike both.
#[test]
fn the_texts_beside_a_block_are_one_area() {
    let world = World::with_symbols();
    let nodes = HEAD.to_owned() + &block("b", "mul_f", "a=name_without_room b", "0 0", "");
    let graph = graph(&nodes);
    let diagram = diagram(&world, &graph);
    let beside = body(&diagram).beside;
    assert_eq!(texts(&beside), ["b", "a = name_without_room"]);
    let mut blocks = diagram.blocks();
    let own = blocks.find(|block| block.id == NodeId::Block("b"));
    let [area] = own.expect("graph has the block").text_areas[..] else {
        panic!("block has one area");
    };
    assert!(beside.iter().all(|text| area.contains_rect(&text.rect())));
    // The baseline is 0.35 of the height below the middle, and a `p` reaches further.
    let below = |text: &nf_layout::Text| text.position.y + text.size * (0.35 + 0.2);
    assert!(beside.iter().all(|text| area.max().y > below(text)));
}

#[test]
fn a_block_has_the_size_of_its_symbol() {
    let world = World::with_symbols();
    for (orientation, expected) in [("right", [80, 40]), ("down", [40, 80])] {
        for size in ["", "size 160 100;"] {
            let at = format!("20 40 orient={orientation}");
            let nodes = block("b", "mul_f", "a b=k", &at, size);
            let graph = graph(&(HEAD.to_owned() + &nodes));
            let own = &graph.blocks.as_slice()[0];
            let shape = Shape::of_block(own, world.interface(&graph, own)).rectangle;
            let place = [shape.position.x, shape.position.y];
            let size = [shape.size.width(), shape.size.height()];
            assert_eq!((place, size), ([20, 40], expected), "{nodes}");
        }
    }
}

/// A module without a symbol keeps its rectangle, name and stored size.
#[test]
fn a_block_without_a_symbol_does_not_change() {
    let (with, without) = (World::with_symbols(), World::new());
    let draw = |world: &World, module: &str| {
        let nodes = HEAD.to_owned() + &block("b", module, "", "0 0", "size 120 80;");
        render_svg(&diagram(world, &graph(&nodes)), &Annotations::default())
    };
    for module in ["map_f", "gpio_in", "undefined"] {
        assert_eq!(draw(&with, module), draw(&without, module));
    }
    assert_ne!(draw(&with, "sub_f"), draw(&without, "sub_f"));
}

#[test]
fn the_symbol_follows_from_the_inputs_that_read_a_param() {
    let world = World::with_symbols();
    let border = |inputs: &str| {
        let graph = graph(&(HEAD.to_owned() + &block("b", "mul_f", inputs, "0 0", "")));
        match body(&diagram(&world, &graph)).outline {
            Outline::Symbol(figure) => figure.border,
            other => panic!("{other:?}"),
        }
    };
    assert!(matches!(border("a b"), Area::Circle { .. }));
    assert!(matches!(border(""), Area::Circle { .. }));
    assert!(matches!(border("a b=k"), Area::Polygon(_)));
    assert!(matches!(border("b=k"), Area::Polygon(_)));
    assert!(matches!(border("a=k b=k"), Area::Circle { .. }));
}

/// A port has the sign of its symbol in place of the name, or nothing.
#[test]
fn a_sign_belongs_to_its_port() {
    let world = World::with_symbols();
    for (inputs, side) in [
        ("pos neg:bottom", Side::Bottom),
        ("pos neg:right", Side::Right),
        ("pos neg:top", Side::Top),
    ] {
        let graph = graph(&(HEAD.to_owned() + &block("b", "sub_f", inputs, "0 0", "")));
        let diagram = diagram(&world, &graph);
        let mut blocks = diagram.blocks();
        let block = blocks.find(|block| block.id == NodeId::Block("b"));
        let block = block.expect("graph has the block");
        let ports = block.ports.iter();
        let shown: Vec<_> = ports.map(|port| (&*port.name, port.drawn_text())).collect();
        assert_eq!(shown, [("pos", "+"), ("neg", "\u{2212}"), ("out", "")]);
        let side_of_sign = format!("{:?}", block.anchor(&block.ports[1]).side);
        assert_eq!(side_of_sign, format!("{side:?}"));
    }
    let graph = graph(&(HEAD.to_owned() + &block("b", "sin_f", "in", "0 0", "")));
    let diagram = diagram(&world, &graph);
    assert!(
        diagram
            .blocks()
            .flat_map(|block| block.ports)
            .all(|port| port.text.is_none())
    );
}

/// Only an input without a wire has the side of the symbol. It turns with the block as
/// the sides of a file do, which keeps the bottom at the bottom for a flipped block.
#[test]
fn an_open_input_is_on_the_side_of_the_symbol() {
    let world = World::with_symbols();
    let sides = |inputs: &str, orientation: &str| {
        let nodes = block(
            "b",
            "sub_f",
            inputs,
            &format!("0 0 orient={orientation}"),
            "",
        );
        let graph = graph(&(HEAD.to_owned() + &nodes));
        let own = &graph.blocks.as_slice()[0];
        let shape = Shape::of_block(own, world.interface(&graph, own));
        let sides: Vec<Side> = shape.inputs.iter().map(|port| port.side).collect();
        sides
    };
    assert_eq!(sides("", "right"), [Side::Left, Side::Bottom]);
    assert_eq!(sides("", "left"), [Side::Right, Side::Bottom]);
    assert_eq!(sides("", "down"), [Side::Top, Side::Right]);
    assert_eq!(sides("", "up"), [Side::Bottom, Side::Right]);
    assert_eq!(sides("pos neg", "right"), [Side::Left, Side::Left]);
}

#[test]
fn texts_are_beside_the_symbol() {
    let world = World::with_symbols();
    let shown = |module: &str, inputs: &str| {
        let graph = graph(&(HEAD.to_owned() + &block("b", module, inputs, "0 0", "")));
        let body = body(&diagram(&world, &graph));
        let beside: Vec<String> = texts(&body.beside)
            .iter()
            .map(|t| (*t).to_owned())
            .collect();
        let inside: Vec<String> = texts(&body.inside)
            .iter()
            .map(|t| (*t).to_owned())
            .collect();
        let place = body.beside[0].rect();
        (inside.join("|"), beside.join("|"), place)
    };
    let (inside, beside, name) = shown("sub_f", "pos neg");
    assert_eq!((inside.as_str(), beside.as_str()), ("", "b"));
    assert_eq!(name.center().x, 20.0);
    assert!(name.min().y >= 40.0, "{name:?}");

    // To the right of the wire at the bottom.
    let (_, beside, name) = shown("sub_f", "pos neg:bottom");
    assert_eq!(beside, "b");
    assert!(name.min().x > 20.0, "{name:?}");

    let (inside, beside, _) = shown("mul_f", "a b=k");
    assert_eq!((inside.as_str(), beside.as_str()), ("k", "b"));
    let (inside, beside, _) = shown("mul_f", "a=name_without_room b");
    assert_eq!(
        (inside.as_str(), beside.as_str()),
        ("", "b|a = name_without_room")
    );
    // The symbol has no place for a param.
    let (inside, beside, _) = shown("sub_f", "pos neg=k");
    assert_eq!((inside.as_str(), beside.as_str()), ("", "b|neg = k"));
}

/// Two ports on one side of a circle are away from it.
#[test]
fn a_line_leads_from_a_port_to_the_outline() {
    let world = World::with_symbols();
    for (module, inputs, expected) in [
        ("sub_f", "pos neg:bottom", vec![None, None, None]),
        ("sub_f", "pos neg", vec![Some(1.26), Some(0.92), None]),
        ("sub_f", "pos:top neg:bottom", vec![None, None, None]),
        ("div_f", "num den", vec![None, None, None]),
        ("mul_f", "a:bottom b=k", vec![Some(10.0), None]),
    ] {
        let graph = graph(&(HEAD.to_owned() + &block("b", module, inputs, "0 0", "")));
        let diagram = diagram(&world, &graph);
        let Outline::Symbol(figure) = body(&diagram).outline else {
            panic!("{module} has no symbol");
        };
        let mut blocks = diagram.blocks();
        let block = blocks.find(|block| block.id == NodeId::Block("b"));
        let block = block.expect("graph has the block");
        let ports = block.ports.iter();
        let stubs: Vec<_> = ports.map(|port| figure.stub(block.anchor(port))).collect();
        assert_eq!(stubs.len(), expected.len());
        for ((stub, expected), port) in stubs.iter().zip(&expected).zip(&block.ports) {
            let case = format!("{module} {inputs}: {}", port.name);
            assert_eq!(stub.is_some(), expected.is_some(), "{case}: {stub:?}");
            if let Some(([start, end], expected)) = stub.zip(*expected) {
                assert_eq!(start, block.anchor(port).position, "{case}");
                let length = (end - start).x.hypot((end - start).y);
                assert!((length - expected).abs() < 0.1, "{case}: {length}");
                assert_eq!(port.direction, Direction::Input, "{case}");
            }
        }
    }
}

/// A polygon can fill its box, so that the sign is where the dot would be.
#[test]
fn a_dot_covers_no_sign() {
    let mut worlds = Vec::new();
    for outline in [
        "    circle 0 0 radius=20\n",
        "    polygon -20 -20 20 -20 20 20 -20 20\n",
        "    polygon 0 -20 20 0 0 20 -20 0\n",
    ] {
        worlds.push(World::edited(&[(
            "modules/arithmetic.nfsym",
            "    circle 0 0 radius=20\n    port pos",
            &format!("{outline}    port pos"),
        )]));
    }
    for world in &worlds {
        for orientation in ORIENTATIONS {
            for sides in [
                "pos neg",
                "pos neg:top",
                "pos:right neg:top",
                "pos:bottom neg:right",
            ] {
                let at = format!("0 0 orient={orientation}");
                let nodes = block("b", "sub_f", sides, &at, "arg schedule=s0;");
                let graph = graph(&(HEAD.to_owned() + &nodes));
                let diagram = diagram(world, &graph).marked(
                    |_| {
                        Some(Caution {
                            is_dangerous: true,
                            text: String::new(),
                        })
                    },
                    |_| false,
                );
                let body = body(&diagram);
                let ScheduleMark::Dot(dot) = &body.schedules else {
                    panic!("{nodes}");
                };
                let sign = body.sign.expect("module is dangerous");
                assert!(!sign.rect().overlaps(&dot.rect()), "{nodes}");
            }
        }
    }
}

/// The line within the box counts too: a wire at the top of a triangle ends below it.
#[test]
fn a_dot_covers_no_wire() {
    let world = World::with_symbols();
    let mut moved = 0;
    for (module, inputs) in [
        ("mul_f", "a b=k"),
        ("mul_f", "a:top b=k"),
        ("mul_f", "a:right b=k"),
        ("mul_f", "a:top b:top"),
        ("sub_f", "pos:right neg:right"),
        ("neg_f", "in:top"),
    ] {
        for (orientation, output) in ORIENTATIONS
            .into_iter()
            .flat_map(|orientation| ["right", "top"].map(|side| (orientation, side)))
        {
            let at = format!("0 0 orient={orientation}");
            let more = format!("arg schedule=s0; output out side={output};");
            let nodes = block("b", module, inputs, &at, &more);
            let graph = graph(&(HEAD.to_owned() + &nodes));
            let diagram = diagram(&world, &graph);
            let body = body(&diagram);
            let (ScheduleMark::Dot(dot), Outline::Symbol(figure)) =
                (&body.schedules, &body.outline)
            else {
                panic!("{nodes}");
            };
            let shown = diagram
                .blocks()
                .find(|block| block.id == NodeId::Block("b"));
            let shown = shown.expect("graph has the block");
            for port in &shown.ports {
                let port = shown.anchor(port);
                let inner = figure.stub(port).map_or(port.position, |[_, end]| end);
                let line = Rect::from_corners(inner, port.position + port.normal() * 10.0);
                assert!(!line.expanded(0.5).overlaps(&dot.rect()), "{nodes}");
            }
            let middle = shown.rect.center();
            moved += usize::from(dot.center.x < middle.x || dot.center.y > middle.y);
        }
    }
    assert!(moved > 0);
}

/// The dot is told apart without colours, as the stripe is.
#[test]
fn dots_have_different_forms() {
    let graph = graph(HEAD);
    let forms = ["s0", "s1", "s2", "s3"].map(|schedule| {
        let style = ScheduleStyle::of(&graph, schedule).expect("graph has the schedule");
        let parts = style.dot(egui_flowgraph_geom::Point::new(0.0, 0.0));
        let part = |part: &DotPart| match part {
            DotPart::Disc { .. } => 'd',
            DotPart::Ring { .. } => 'r',
            DotPart::Half(_) => 'h',
        };
        parts.iter().map(part).collect::<String>()
    });
    assert_eq!(forms, ["d", "r", "rd", "rh"]);
}

#[test]
fn every_input_of_a_list_has_the_side_of_its_port() {
    let world = World::new();
    let ports = |inputs: &str| {
        let graph = graph(&format!(
            "{HEAD}{}",
            block("add", "add_f", inputs, "0 0", "")
        ));
        let block = &graph.blocks.as_slice()[0];
        let shape = Shape::of_block(block, world.interface(&graph, block));
        let ports = shape.inputs.into_iter();
        ports.map(|port| port.name).collect::<Vec<_>>()
    };
    assert_eq!(ports(""), ["a"]);
    assert_eq!(ports("a b"), ["a", "b", "c"]);
    assert_eq!(ports("b gyro"), ["b", "gyro", "a"]);
    // An input with a param has no port, and its name is not free.
    assert_eq!(ports("a=k"), ["b"]);
}

/// Letters for the inputs of a list.
fn letters(count: usize) -> String {
    let letters = ('a'..='z').take(count).map(|letter| format!("{letter} "));
    letters.collect()
}

/// Returns the figure of the block `b`, its ports with their sides on the drawing, and its
/// area.
fn figure(world: &World, nodes: &str) -> (Figure, Vec<(String, Anchor)>, Rect) {
    let graph = graph(&(HEAD.to_owned() + nodes));
    let diagram = diagram(world, &graph);
    let Outline::Symbol(figure) = body(&diagram).outline else {
        panic!("{nodes} has no symbol");
    };
    let mut blocks = diagram.blocks();
    let block = blocks.find(|block| block.id == NodeId::Block("b"));
    let block = block.expect("graph has the block");
    let ports = block.ports.iter();
    let ports = ports.map(|port| (port.name.to_string(), block.anchor(port)));
    (figure, ports.collect(), block.rect)
}

/// Returns the distance of the back of `or_b` from the box at a part of its height, from the
/// curve of the symbol file.
fn back(part: f32) -> f32 {
    let at = |step: usize| {
        let t = step as f32 / 10_000.0;
        let u = 1.0 - t;
        let y = 20.0 * u * u * u + 21.0 * u * u * t - 21.0 * u * t * t - 20.0 * t * t * t;
        (30.0 * u * t, y / 40.0 + 0.5)
    };
    let away = |own: &(f32, f32)| (own.1 - part).abs();
    let points = (0..=10_000).map(at);
    let nearest = points.min_by(|a, b| away(a).total_cmp(&away(b)));
    nearest.expect("curve has points").0
}

#[test]
fn wires_end_at_the_outline_of_a_gate() {
    let world = World::with_symbols();
    for count in [1, 2, 5, 15] {
        for orientation in ORIENTATIONS {
            for module in ["and_b", "or_b"] {
                let at = format!("0 0 orient={orientation}");
                let nodes = block("b", module, &letters(count), &at, "");
                let (figure, ports, rect) = figure(&world, &nodes);
                assert!(ports.len() > count, "{nodes}");
                for (name, port) in ports {
                    let stub = figure.stub(port);
                    if name == "out" || module == "and_b" {
                        assert_eq!(stub, None, "{nodes}: {name}");
                        continue;
                    }
                    let [start, end] = stub.expect("back is concave");
                    assert_eq!(start, port.position, "{nodes}");
                    let into = end - start;
                    let normal = port.normal();
                    let depth = -(into.x * normal.x + into.y * normal.y);
                    let place = start - rect.min();
                    let part = match port.side {
                        PortSide::Left | PortSide::Right => place.y / rect.size().y,
                        PortSide::Top | PortSide::Bottom => place.x / rect.size().x,
                    };
                    let expected = back(part);
                    // The outline has 16 straight parts.
                    assert!(
                        (depth - expected).abs() < 0.1,
                        "{nodes}: {depth} {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_wire_ends_at_the_bubble() {
    let world = World::with_symbols();
    for orientation in ORIENTATIONS {
        let at = format!("0 0 orient={orientation}");
        let (own, ports, rect) = figure(&world, &block("b", "not_b", "in", &at, ""));
        let bubble = own.bubble.expect("symbol has a bubble");
        assert_eq!(bubble.radius, 5.0);
        for (name, port) in ports {
            assert_eq!(own.stub(port), None, "{orientation} {name}");
            if name == "out" {
                let center = port.position + port.normal() * -5.0;
                assert_eq!(bubble.center, center, "{orientation}");
            }
        }
        // Border and bubble fill the box.
        let around = own.border.bounds().union(&bubble.area().bounds());
        assert_eq!(around, rect, "{orientation}");
        // At the side of the triangle, a third of its length before the tip.
        let output = block("b", "not_b", "in", &at, "output out side=top;");
        let (own, ports, _) = figure(&world, &output);
        let (_, port) = &ports[1];
        let [start, end] = own.stub(*port).expect("side is slanted");
        let depth = (end - start).x.hypot((end - start).y);
        assert!((depth - 12.0).abs() < 0.01, "{orientation}: {depth}");
    }
}

/// Without a symbol, a block is wider, and the places along its sides are the same.
#[test]
fn ports_of_a_gate_are_on_the_grid() {
    let (with, without) = (World::with_symbols(), World::new());
    for count in 0..=15 {
        for orientation in ORIENTATIONS {
            for module in ["and_b", "or_b", "not_b"] {
                let inputs = match module {
                    "not_b" => ["", "in"][count % 2].to_owned(),
                    _ => letters(count),
                };
                let at = format!("40 60 orient={orientation}");
                let nodes = block("b", module, &inputs, &at, "");
                let graph = graph(&(HEAD.to_owned() + &nodes));
                let own = &graph.blocks.as_slice()[0];
                let shape = |world: &World| Shape::of_block(own, world.interface(&graph, own));
                let (gate, plain) = (shape(&with), shape(&without));
                let ports = |shape: &Shape| -> Vec<_> {
                    let ports = shape.inputs.iter().chain(&shape.outputs);
                    let ports = ports.map(|port| {
                        let along = match port.side {
                            Side::Left | Side::Right => port.position.y,
                            Side::Top | Side::Bottom => port.position.x,
                        };
                        (port.name.clone(), port.side, along)
                    });
                    ports.collect()
                };
                assert_eq!(ports(&gate), ports(&plain), "{nodes}");
                let mut places = gate.inputs.iter().chain(&gate.outputs);
                let is_on_grid =
                    |port: &nf_layout::Port| port.position.x % 10 == 0 && port.position.y % 10 == 0;
                assert!(places.all(is_on_grid), "{nodes}: {gate:?}");
            }
        }
    }
}

/// A new block has the size that it has once it is in the graph.
#[test]
fn a_new_gate_has_the_size_of_its_ports() {
    let world = World::edited(&[
        (
            "modules/logic.nfsym",
            "symbol not_gate width=60 height=40 {",
            "symbol not_gate width=60 height=60 stretch=#true {",
        ),
        (
            "modules/logic.nfsym",
            "polygon -30 -20 20 0 -30 20",
            "polygon -30 -30 20 0 -30 30",
        ),
    ]);
    for (module, expected) in [
        ("and_b", [60, 40]),
        ("not_b", [60, 60]),
        ("select_f", [80, 60]),
    ] {
        let graph = graph(&(HEAD.to_owned() + &block("b", module, "", "0 0", "")));
        let own = &graph.blocks.as_slice()[0];
        let interface = world.interface(&graph, own);
        let new = interface.default_size();
        assert_eq!([new.width(), new.height()], expected, "{module}");
        assert_eq!(
            new,
            Shape::of_block(own, interface).rectangle.size,
            "{module}"
        );
    }
}

/// The dot is beside the outline, at the upper right of the block or, where a wire or the
/// bubble is, at another corner.
#[test]
fn a_dot_is_beside_a_concave_outline() {
    let world = World::with_symbols();
    for (module, inputs) in [("or_b", "a b"), ("or_b", "a b c d e"), ("not_b", "in")] {
        for orientation in ORIENTATIONS {
            let at = format!("0 0 orient={orientation}");
            let nodes = block("b", module, inputs, &at, "arg schedule=s0;");
            let (figure, ..) = figure(&world, &nodes);
            let graph = graph(&(HEAD.to_owned() + &nodes));
            let ScheduleMark::Dot(dot) = body(&diagram(&world, &graph)).schedules else {
                panic!("{nodes}");
            };
            let Area::Polygon(corners) = &figure.border else {
                panic!("{nodes}");
            };
            // 5.5 from the line where the dot belongs to, and nowhere closer than its radius.
            let nearest = distance(corners, dot.center);
            assert!((3.5..=5.51).contains(&nearest), "{nodes}: {nearest}");
            assert!(!is_inside(corners, dot.center), "{nodes}");
            let bubble = figure.bubble.map(|bubble| bubble.area().bounds());
            assert!(
                bubble.is_none_or(|own| !own.overlaps(&dot.rect())),
                "{nodes}"
            );
        }
    }
}

/// Returns the distance of a point from the line of a polygon.
fn distance(corners: &[Point], point: Point) -> f32 {
    let next = corners.iter().cycle().skip(1);
    let distances = corners.iter().zip(next).map(|(a, b)| {
        let (along, to) = (*b - *a, point - *a);
        let part = (to.x * along.x + to.y * along.y) / (along.x * along.x + along.y * along.y);
        let off = point - (*a + along * part.clamp(0.0, 1.0));
        off.x.hypot(off.y)
    });
    distances.fold(f32::INFINITY, f32::min)
}

fn is_inside(corners: &[Point], point: Point) -> bool {
    let next = corners.iter().cycle().skip(1);
    let crossed = corners.iter().zip(next).filter(|(a, b)| {
        (a.y > point.y) != (b.y > point.y)
            && point.x < a.x + (b.x - a.x) * (point.y - a.y) / (b.y - a.y)
    });
    crossed.count() % 2 == 1
}

/// The tip of a notch is between the corners of the name, which are all inside.
#[test]
fn a_name_keeps_clear_of_a_concave_outline() {
    let triangle = "polygon -40 -20 -40 20 40 0";
    let notched = |notch: &str| {
        World::edited(&[(
            "modules/arithmetic.nfsym",
            triangle,
            &format!("polygon -40 -20 {notch} -40 20 40 0"),
        )])
    };
    for orientation in ["right", "left"] {
        let shown = |world: &World| {
            let at = format!("0 0 orient={orientation}");
            let nodes = HEAD.to_owned() + &block("b", "mul_f", "a b=gain", &at, "");
            let nodes = nodes.replace("param k ", "param gain ");
            let graph = graph(&nodes);
            texts(&body(&diagram(world, &graph)).inside).join("")
        };
        assert_eq!(shown(&World::with_symbols()), "gain");
        assert_eq!(shown(&notched("-38 0")), "gain", "{orientation}");
        assert_eq!(shown(&notched("-15 0")), "", "{orientation}");
        // A bubble in the outline can be at the place of the name.
        let bubble = World::edited(&[(
            "modules/arithmetic.nfsym",
            triangle,
            &format!("{triangle}\n    bubble -12 radius=3"),
        )]);
        assert_eq!(shown(&bubble), "", "{orientation}");
    }
}

/// Rectangle that grows, with a bubble at its output.
fn boxed(outline: &str) -> World {
    World::edited(&[
        (
            "modules/logic.nfsym",
            "symbol not_gate width=60 height=40 {\n    polygon -30 -20 20 0 -30 20\n    bubble 25 radius=5",
            &format!("symbol not_gate width=60 height=40 stretch=#true {{\n    {outline}"),
        ),
        (
            "modules/logic.nfmod",
            "    doc \"Combines one or more bool links with a logical and on each run of a schedule.\"\n    symbol and_gate",
            "    doc \"And.\"\n    symbol not_gate",
        ),
    ])
}

/// Only the y of the border grows. The stripe is in the rectangle, clear of the bubble.
#[test]
fn a_stretched_rectangle_keeps_its_radii() {
    let world = boxed("rectangle -30 -20 20 20 radius=4\n    bubble 25 radius=5\n    origin 0 -10");
    for orientation in ORIENTATIONS {
        for output in ["right", "top"] {
            let at = format!("0 0 orient={orientation}");
            let more = format!("arg schedule=s0; output out side={output};");
            let nodes = block("b", "and_b", "a b c", &at, &more);
            let (figure, _, rect) = figure(&world, &nodes);
            let Area::Rectangle { rect: own, radius } = figure.border else {
                panic!("{nodes}");
            };
            let bubble = figure.bubble.expect("symbol has a bubble");
            assert_eq!((radius, bubble.radius), (4.0, 5.0));
            let [short, long] = [
                own.size().x.min(own.size().y),
                own.size().x.max(own.size().y),
            ];
            assert_eq!([short, long], [50.0, 100.0], "{nodes}");
            assert_eq!(own.union(&bubble.area().bounds()), rect, "{nodes}");
            let graph = graph(&(HEAD.to_owned() + &nodes));
            let ScheduleMark::Stripe(parts) = body(&diagram(&world, &graph)).schedules else {
                panic!("{nodes}");
            };
            assert_eq!(parts.len(), 1, "{nodes}");
            assert!(own.contains_rect(&parts[0].rect), "{nodes}");
        }
    }
}

/// The contacts of a switch stay beside the inputs, and the sign beside them stays upright.
#[test]
fn a_shape_with_turn_turns_around_the_origin() {
    let world = boxed(
        "rectangle -30 -20 30 20\n    origin 6 0\n    circle -10 -8 radius=2 turn=#true\n    circle -10 -8 radius=2\n    line 0 0 4 2 turn=#true",
    );
    let expected = [
        ("right", (-4.0, -8.0), (-4.0, -8.0), (10.0, 2.0)),
        ("left", (4.0, -8.0), (-16.0, -8.0), (-10.0, 2.0)),
        ("down", (-8.0, -4.0), (-10.0, -2.0), (2.0, 10.0)),
        ("up", (-8.0, 4.0), (-10.0, -14.0), (2.0, -10.0)),
    ];
    for (orientation, turned, upright, end) in expected {
        let at = format!("0 0 orient={orientation}");
        let (figure, _, rect) = figure(&world, &block("b", "and_b", "a", &at, ""));
        let place = |(x, y): (f32, f32)| rect.center() + Vec2::new(x, y);
        let circle = |center: (f32, f32)| {
            Drawn::Area(Area::Circle {
                center: place(center),
                radius: 2.0,
            })
        };
        let line = Drawn::Line(vec![place(origin_facing(orientation)), place(end)]);
        assert_eq!(
            figure.drawing,
            [circle(turned), circle(upright), line],
            "{orientation}"
        );
    }
}

/// Returns the place of the origin `6 0` relative to the centre of the block.
fn origin_facing(orientation: &str) -> (f32, f32) {
    match orientation {
        "right" => (6.0, 0.0),
        "left" => (-6.0, 0.0),
        "down" => (0.0, 6.0),
        _ => (0.0, -6.0),
    }
}

/// The bubble does not grow, so the ports at the ends of the side are beside the outline.
#[test]
fn a_wire_beside_the_outline_ends_at_the_box() {
    let world = boxed("rectangle 0 -5 30 5\n    bubble -10 radius=20");
    for orientation in ORIENTATIONS {
        let at = format!("0 0 orient={orientation}");
        let nodes = block("b", "and_b", "a b c", &at, "");
        let (figure, ports, _) = figure(&world, &nodes);
        let ends: Vec<bool> = ports
            .iter()
            .map(|(_, port)| figure.stub(*port).is_some())
            .collect();
        // At -30, -10, 10 and 30 from the middle, and the output.
        assert_eq!(ends, [false, true, true, false, false], "{nodes}");
    }
}

/// At the upper right, the outline is so close to the bubble that the dot would cover it.
#[test]
fn a_dot_covers_no_bubble() {
    let world = World::edited(&[(
        "modules/logic.nfsym",
        "bubble 25 radius=5",
        "bubble 18 radius=12",
    )]);
    for orientation in ORIENTATIONS {
        let at = format!("0 0 orient={orientation}");
        let nodes = block("b", "not_b", "in", &at, "arg schedule=s0;");
        let bubble = figure(&world, &nodes)
            .0
            .bubble
            .expect("symbol has a bubble");
        let graph = graph(&(HEAD.to_owned() + &nodes));
        let ScheduleMark::Dot(dot) = body(&diagram(&world, &graph)).schedules else {
            panic!("{nodes}");
        };
        let away = dot.center - bubble.center;
        assert!(away.x.hypot(away.y) >= 12.0 + 3.5, "{nodes}");
    }
}

/// The outline ends where the bubble does when the border is in it.
#[test]
fn a_dot_is_beside_a_bubble_around_the_tip() {
    let world = World::edited(&[(
        "modules/logic.nfsym",
        "polygon -30 -20 20 0 -30 20\n    bubble 25 radius=5",
        "polygon -30 -20 10 0 -30 20\n    bubble 10 radius=20",
    )]);
    let nodes = block("b", "not_b", "in", "0 0", "arg schedule=s0;");
    let bubble = figure(&world, &nodes)
        .0
        .bubble
        .expect("symbol has a bubble");
    let graph = graph(&(HEAD.to_owned() + &nodes));
    let ScheduleMark::Dot(dot) = body(&diagram(&world, &graph)).schedules else {
        panic!("{nodes}");
    };
    let away = dot.center - bubble.center;
    assert!((away.x.hypot(away.y) - 25.5).abs() < 0.01, "{dot:?}");
    assert!(away.x > 0.0 && away.y < 0.0, "{dot:?}");
}

/// The bubble is painted over the rectangle and reaches its upper and its lower side.
#[test]
fn a_stripe_covers_no_bubble() {
    let world = boxed("rectangle -30 -20 30 20\n    bubble 0 radius=20");
    let nodes = block("b", "and_b", "", "0 0", "arg schedule=s0;");
    let bubble = figure(&world, &nodes)
        .0
        .bubble
        .expect("symbol has a bubble");
    let graph = graph(&(HEAD.to_owned() + &nodes));
    if let ScheduleMark::Stripe(parts) = body(&diagram(&world, &graph)).schedules {
        let area = bubble.area().bounds();
        assert!(
            parts.iter().all(|part| !part.rect.overlaps(&area)),
            "{parts:?}"
        );
    }
}
