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

//! Lines with the values that a block shows.

mod common;

use common::{World, graph};
use egui_flowgraph_geom::{Diagram as _, Rect, svg_port_names};
use nf_core::catalog::Quantity;
use nf_core::model::{Graph, Param};
use nf_layout::{
    Annotations, Body, GraphDiagram, Ink, NodeId, ParamState, ScheduleMark, Shape, Values,
    render_svg,
};

/// Font size of block names, for the port names of the export.
const FONT: f32 = 12.0;

const HEAD: &str = "schedule s priority=1
param k type=float quantity=\"angle\" default=1.5
param far type=float quantity=\"1\" default=2
param lost type=float quantity=\"1\" default=3
";

/// Values of a project, chosen by the names of the params.
struct Known;

impl Values for Known {
    fn unit(&self, quantity: &Quantity) -> String {
        match quantity.is_dimensionless() {
            true => String::new(),
            false => format!("<{quantity}>"),
        }
    }

    fn param(&self, param: &Param) -> ParamState {
        match param.name.value.as_str() {
            "far" => ParamState::Several,
            "lost" => ParamState::Unknown,
            _ => ParamState::Given(param.kind.default_value()),
        }
    }

    fn inner(&self, _block: &str, param: &Param) -> ParamState {
        ParamState::Default(param.kind.default_value())
    }
}

fn diagram<'a>(world: &'a World, graph: &'a Graph) -> GraphDiagram<'a> {
    GraphDiagram::new(graph, |block| world.interface(graph, block))
}

fn body<'a>(diagram: &GraphDiagram<'a>) -> Body<'a> {
    let is_block = |block: &NodeId<'_>| matches!(block, NodeId::Block("b"));
    let index = diagram.blocks().position(|block| is_block(&block.id));
    diagram
        .bodies()
        .swap_remove(index.expect("graph has the block"))
}

/// Returns the lines below the name of the block `b`, a weak one in parentheses.
fn lines(diagram: &GraphDiagram<'_>) -> Vec<String> {
    let body = body(diagram);
    let texts = body.inside.iter().chain(&body.beside);
    let texts = texts.filter(|text| text.text.contains(" = "));
    let texts = texts.map(|text| match text.ink {
        Ink::Normal => text.text.clone(),
        Ink::Weak => format!("({})", text.text),
    });
    texts.collect()
}

fn block(kind: &str, content: &str) -> Graph {
    graph(&format!(
        "{HEAD}block b {kind} {{ at 0 0; {content}; output out side=right; }}"
    ))
}

#[test]
fn a_module_shows_its_arguments_in_the_order_of_its_description() {
    let world = World::edited(&[(
        "modules/arithmetic.nfmod",
        "arg out_max kind=const type=float quantity=\"y\" {",
        "arg out_max kind=const type=float quantity=\"time\" default=0.5 {",
    )]);
    let given = "arg schedule=s in_min=-1 in_max=20.0; input in param=k";
    for (show, alone, known) in [
        ("", &["in = k"][..], &["in = k"][..]),
        // The default of a param, without a project.
        ("show in", &["in = k = 1.5"], &["in = k = 1.5 <angle>"]),
        (
            "show out_max in_max in_min lost",
            &["in = k", "in_min = -1", "in_max = 20.0", "(out_max = 0.5)"],
            &[
                "in = k",
                "in_min = -1 <x>",
                "in_max = 20.0 <x>",
                "(out_max = 0.5 <time>)",
            ],
        ),
        // The description has no default, and a schedule has another mark.
        (
            "show out_min schedule",
            &["in = k", "(out_min = none)"],
            &["in = k", "(out_min = none)"],
        ),
    ] {
        let graph = block("module=map_f", &format!("{given}; {show}"));
        let diagram = diagram(&world, &graph);
        assert_eq!(lines(&diagram), alone, "{show}");
        assert_eq!(lines(&diagram.with_values(&Known)), known, "{show}");
    }
}

/// The unit is a choice of the description or of the param, so it needs no project.
#[test]
fn a_value_has_the_unit_that_its_item_chooses() {
    let edit = |name, unit| {
        let old = format!("arg {name} kind=const type=float quantity=\"x\"");
        let default = " default=10";
        let new =
            format!("arg {name} kind=const type=float quantity=\"angle/time\"{unit}{default}");
        (old, new)
    };
    let path = "modules/arithmetic.nfmod";
    let source = ["in_min", "in_max"].map(|name| edit(name, " unit=\"Hz\""));
    let edits = source.each_ref();
    let edits = edits.map(|(from, to)| (path, from.as_str(), to.as_str()));
    let world = World::edited(&edits);
    let text = |arguments: &str, params: &str| {
        graph(&format!(
            "schedule s priority=1
{params}
block b module=map_f {{ at 0 0; arg schedule=s {arguments}; input in param=w; show in in_min in_max; output out side=right; }}"
        ))
    };
    for (arguments, unit, expected) in [
        (
            "in_min=628.31854",
            " unit=rpm",
            [
                "in = w = 6000 rpm",
                "in_min = 100 Hz",
                "(in_max = 1.5915494 Hz)",
            ],
        ),
        (
            "in_min=0 in_max=-6.2831855",
            " unit=\"Hz\"",
            ["in = w = 100 Hz", "in_min = 0 Hz", "in_max = -1 Hz"],
        ),
        // A value of the wrong type is an error of the file and has no number.
        (
            "in_min=#true in_max=word",
            " unit=rpm",
            ["in = w = 6000 rpm", "in_min = true", "in_max = word"],
        ),
    ] {
        let param = format!("param w type=float quantity=\"angle/time\"{unit} default=628.31854");
        let graph = text(arguments, &param);
        let diagram = diagram(&world, &graph);
        assert_eq!(lines(&diagram), expected, "{arguments}");
        // The unit of the catalog is not used.
        assert_eq!(lines(&diagram.with_values(&Known)), expected, "{arguments}");
    }
    // A param without a unit keeps the one of the catalog, whatever its reader has.
    let graph = text(
        "",
        "param w type=float quantity=\"angle/time\" default=628.3185",
    );
    let diagram = diagram(&world, &graph).with_values(&Known);
    assert_eq!(lines(&diagram)[0], "in = w = 628.3185 <angle/time>");
}

#[test]
fn an_input_shows_the_value_of_its_param_only() {
    let world = World::new();
    for (input, expected) in [
        ("input in param=far", &["in = far = several values"][..]),
        ("input in param=lost", &["in = lost = unknown"]),
        ("input in param=missing", &["in = missing = unknown"]),
        ("input in from=\"b.out\"", &[]),
        ("", &[]),
    ] {
        let graph = block("module=map_f", &format!("arg schedule=s; {input}; show in"));
        let diagram = diagram(&world, &graph).with_values(&Known);
        assert_eq!(lines(&diagram), expected, "{input}");
    }
}

#[test]
fn other_kinds_of_arguments_have_no_unit() {
    let world = World::new();
    let shown = "show pull active_low pin";
    for (arguments, expected) in [
        (
            "arg pin=button pull=up active_low=#true",
            ["pin = button", "pull = up", "active_low = true"],
        ),
        (
            "arg",
            ["(pin = none)", "(pull = none)", "(active_low = none)"],
        ),
    ] {
        let graph = block("module=gpio_in", &format!("{arguments}; {shown}"));
        let diagram = diagram(&world, &graph).with_values(&Known);
        assert_eq!(lines(&diagram), expected);
    }
}

/// Without a description, the names of `show` have the values that the file gives.
#[test]
fn an_unknown_block_shows_what_the_file_has() {
    let world = World::new();
    let content = "arg a=1 b=2; show c b in; input in param=k; input other param=far";
    let expected = ["in = k = 1.5 <angle>", "other = far", "b = 2"];
    let graph = block("module=missing", content);
    let found = lines(&diagram(&world, &graph).with_values(&Known));
    assert_eq!(found.len(), expected.len(), "{found:?}");
    for line in expected {
        assert!(found.iter().any(|own| own == line), "{line}: {found:?}");
    }
}

/// Values stand in the order of the interface among the lines of an older drawing, which
/// keep theirs, and change neither the size nor the ports of a block.
#[test]
fn values_do_not_change_the_other_parts() {
    let world = World::new();
    let shape = |graph: &Graph| {
        let block = &graph.blocks.as_slice()[0];
        Shape::of_block(block, world.interface(graph, block))
    };
    for size in ["", "size 60 40;"] {
        let content = format!("{size} arg schedule=s in_min=1");
        let plain = block("module=map_f", &content);
        let shown = block(
            "module=map_f",
            &format!("{content}; show in_min in_max out_min out_max"),
        );
        assert_eq!(shape(&plain), shape(&shown));
        let (plain, shown) = (diagram(&world, &plain), diagram(&world, &shown));
        assert_eq!(body(&plain).outline, body(&shown).outline);
        assert_eq!(body(&plain).schedules, body(&shown).schedules);
        assert_eq!(lines(&shown).len(), 4);
    }
}

/// Texts are apart from each other, from the port names, the schedule and the sign, for
/// blocks with and without a symbol in every direction.
#[test]
fn values_are_apart_from_everything_else() {
    let (plain, symbols) = (World::new(), World::with_symbols());
    let instance = "arg loop=s; param gain from=k; input in from=\"b.out\"";
    let map = "arg schedule=s in_min=1; input in param=k";
    let gain = "arg schedule=s; input a from=\"b.out\"; input b param=k";
    let mut below = 0;
    for (world, kind, content, show) in [
        (
            &plain,
            "module=map_f",
            map,
            "in in_min in_max out_min out_max",
        ),
        (&plain, "graph=\"wave/lowpass1\"", instance, "gain in"),
        (&plain, "module=mul_f", gain, "a b"),
        (&symbols, "module=mul_f", gain, "a b"),
        (
            &symbols,
            "module=map_f",
            map,
            "in in_min in_max out_min out_max",
        ),
    ] {
        for orientation in ["right", "left", "up", "down"] {
            for size in ["", "size 60 40;", "size 200 160;"] {
                let nodes = format!(
                    "{HEAD}block b {kind} {{ at 0 0 orient={orientation}; {size} {content}; show {show}; }}"
                );
                let graph = graph(&nodes);
                let diagram = diagram(world, &graph).with_values(&Known).marked(
                    |_| {
                        Some(nf_layout::Caution {
                            is_dangerous: true,
                            text: "Test".to_owned(),
                        })
                    },
                    |_| false,
                );
                let block = diagram.blocks().next().expect("graph has a block");
                let body = body(&diagram);
                below += body.beside.len();
                assert!(!lines(&diagram).is_empty(), "{nodes}");
                let texts = body.inside.iter().chain(&body.beside);
                let mut areas: Vec<Rect> = texts.map(|text| text.rect()).collect();
                let names = svg_port_names(&block, FONT);
                areas.extend(names.iter().map(|name| name.place.rect()));
                areas.push(body.sign.expect("block has the sign").rect());
                match &body.schedules {
                    ScheduleMark::Stripe(parts) => {
                        areas.extend(parts.iter().map(|part| part.rect));
                    }
                    ScheduleMark::Dot(dot) => areas.push(dot.rect()),
                }
                for (index, area) in areas.iter().enumerate() {
                    let mut others = areas[index + 1..].iter();
                    assert_eq!(others.find(|own| own.overlaps(area)), None, "{nodes}");
                }
                for text in &body.inside {
                    assert!(block.rect.contains_rect(&text.rect()), "{nodes}");
                }
            }
        }
    }
    assert!(below > 0);
}

/// The value has a line even when the symbol has the name of the param.
#[test]
fn a_symbol_has_the_values_below_its_name() {
    let world = World::with_symbols();
    let gain = |show: &str| {
        let content = format!("arg schedule=s; input a from=\"b.out\"; input b param=k; {show}");
        let graph = block("module=mul_f", &content);
        let body = body(&diagram(&world, &graph).with_values(&Known));
        let texts = |texts: &[nf_layout::Text]| -> Vec<String> {
            texts.iter().map(|text| text.text.clone()).collect()
        };
        (texts(&body.inside), texts(&body.beside))
    };
    let (inside, beside) = gain("");
    assert!(inside.contains(&"k".to_owned()), "{inside:?}");
    assert_eq!(beside, ["b"]);
    let (shown, beside) = gain("show b");
    assert_eq!(shown, inside);
    assert_eq!(beside, ["b", "b = k = 1.5 <angle>"]);
}

#[test]
fn the_export_has_the_values_with_their_colours() {
    let world = World::new();
    let draw = |show: &str| {
        let graph = block("module=map_f", &format!("arg schedule=s in_min=1; {show}"));
        let diagram = diagram(&world, &graph).with_values(&Known);
        render_svg(&diagram, &Annotations::default())
    };
    let svg = draw("show in_min in_max");
    let line = |text: &str| {
        let mut lines = svg.lines().filter(|line| line.contains(text));
        lines.next().unwrap_or_else(|| panic!("{text}: {svg}"))
    };
    assert!(line("in_min = 1 &lt;x&gt;").starts_with("<text"));
    assert!(!line("in_min = 1").contains(" fill="));
    assert!(line("in_max = none").contains(" fill=\"#6b6b6b\""));
    assert!(!draw("").contains(" = "));
    assert!(!draw("show unknown").contains(" = "));
}

/// The names in an instance follow the graph: inports, then params.
#[test]
fn an_instance_shows_its_params() {
    let world = World::new();
    let content = |show: &str| format!("arg loop=s; input in param=k; {show}");
    for (show, expected) in [
        ("", &["in = k"][..]),
        (
            "show gain in",
            &["in = k = 1.5 <angle>", "(gain = 10.0 <1/time>)"],
        ),
        (
            "param gain from=far; show gain",
            &["in = k", "gain = far = several values"],
        ),
    ] {
        let graph = block("graph=\"wave/lowpass1\"", &content(show));
        let found = lines(&diagram(&world, &graph).with_values(&Known));
        assert_eq!(found, expected, "{show}");
    }
}
