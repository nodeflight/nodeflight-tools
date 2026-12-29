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
use egui_flowgraph_geom::{Diagram as _, Direction, Rect, svg_port_names};
use nf_core::model::{Graph, Side};
use nf_layout::{
    Annotations, Area, Body, Caution, DotPart, GraphDiagram, NodeId, Outline, ScheduleMark,
    ScheduleStyle, Shape, render_svg,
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

/// Returns a graph with every symbol in the four directions.
fn all() -> Graph {
    let mut nodes = HEAD.to_owned();
    for (row, orientation) in ORIENTATIONS.iter().enumerate() {
        for (column, (name, module, inputs)) in BLOCKS.iter().enumerate() {
            let name = format!("{name}_{orientation}");
            let at = format!("{} {} orient={orientation}", column * 160, row * 160);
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

/// The golden file changes with the router and the look of the drawings.
#[test]
fn every_symbol_is_drawn_in_four_directions() {
    let world = World::with_symbols();
    let graph = all();
    let svg = render_svg(&diagram(&world, &graph), &Annotations::default());
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/symbols.svg");
    let expected = fs::read_to_string(&golden).expect("golden file is readable");
    assert!(svg == expected, "drawing differs from {}", golden.display());
}

/// Texts, ports, marks and outlines of a symbol do not cover each other.
#[test]
fn the_parts_of_a_symbol_are_apart() {
    let world = World::with_symbols();
    let graph = all();
    let diagram = diagram(&world, &graph);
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
    assert_eq!(dots, 4 * 7);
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
