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

//! SVG drawings of graphs.

mod common;

use std::collections::BTreeMap;

use common::{World, graph};
use nf_core::catalog::Quantity;
use nf_core::compile::{Computed, Instance, Span, Transfer};
use nf_core::model::{Graph, HierarchicalName, Name};
use nf_layout::{Annotations, GraphDiagram, NodeId, PortId, WireId, render_svg};

fn draw(world: &World, graph: &Graph) -> String {
    let diagram = GraphDiagram::new(graph, |block| world.interface(graph, block));
    let svg = render_svg(&diagram, &Annotations::default());
    assert_well_formed(&svg);
    svg
}

/// Checks that the elements of a document are nested, and that its texts and
/// attributes have no character with a meaning in XML.
fn assert_well_formed(svg: &str) {
    let mut open = Vec::new();
    let mut rest = svg;
    while let Some((text, after)) = rest.split_once('<') {
        assert_text(text);
        let (tag, after) = after.split_once('>').expect("tag has an end");
        rest = after;
        if let Some(name) = tag.strip_prefix('/') {
            assert_eq!(open.pop(), Some(name), "{svg}");
            continue;
        }
        let name = tag.split([' ', '/']).next().expect("tag has a name");
        // Every second part is the value of an attribute.
        let parts: Vec<&str> = tag.split('"').collect();
        assert_eq!(parts.len() % 2, 1, "{tag}");
        parts.iter().for_each(|part| assert_text(part));
        if !tag.ends_with('/') {
            open.push(name);
        }
    }
    assert_eq!((rest, open.len()), ("\n", 0), "{svg}");
}

fn assert_text(text: &str) {
    let control = |c: char| c < ' ' && !matches!(c, '\n' | '\t');
    assert!(
        !text.contains(['>', '\'', '\u{fffe}', '\u{ffff}']) && !text.contains(control),
        "{text:?}"
    );
    for (_, after) in text.match_indices('&').map(|(at, _)| text.split_at(at + 1)) {
        let entities = ["amp;", "lt;", "gt;", "quot;", "#39;"];
        assert!(
            entities.iter().any(|entity| after.starts_with(entity)),
            "{text:?}"
        );
    }
}

/// Returns the texts of a document that a reader sees.
fn texts(svg: &str) -> Vec<&str> {
    let lines = svg.lines().filter(|line| line.starts_with("<text"));
    let texts = lines.map(|line| {
        let (_, text) = line.split_once('>').expect("tag has an end");
        text.strip_suffix("</text>").expect("element has an end")
    });
    texts.collect()
}

#[test]
fn blocks_list_name_kind_ports_and_params() {
    let world = World::new();
    let nodes = "schedule s priority=1
schedule unused priority=2
param gain type=float quantity=\"1\" default=1
block b module=mul_f { at 0 0; arg schedule=s; input a from=\"b.out\"; input b param=gain; }
block i graph=\"wave/lowpass1\" { at 0 100; arg loop=s; param gain from=gain; input in from=\"b.out\"; }
block u module=none { at 0 200; input a from=\"b.out\"; input b from=\"u.x\"; }";
    let svg = draw(&world, &graph(nodes));
    let mut texts = texts(&svg);
    texts.sort_unstable();
    let mut expected = [
        "b",
        "mul_f",
        "b = gain",
        "a",
        "out", // Block of a module.
        "i",
        "wave/lowpass1",
        "gain = gain",
        "in",
        "out", // Instance.
        "u",
        "none",
        "a",
        "b",
        "x", // Unknown module.
        "s", // Legend, without the schedule of no block.
    ];
    expected.sort_unstable();
    assert_eq!(texts, expected);
    for title in [
        "b: module mul_f, schedule s",
        "i: graph wave/lowpass1, schedule s",
        "u: unknown module none",
    ] {
        assert!(
            svg.contains(&format!("<title>{title}</title>")),
            "{title}\n{svg}"
        );
    }
    assert_eq!(svg.matches("stroke-dasharray").count(), 1);
    assert_eq!(svg.matches("<polyline").count(), 4);
    // The two blocks and the legend have the stripe of the schedule.
    assert_eq!(svg.matches("fill=\"#2d5ad2\"").count(), 3);
    assert_eq!(svg.matches("<title>schedule s</title>").count(), 2);
}

#[test]
fn an_instance_and_the_legend_show_every_schedule() {
    let world = World::new();
    let two = graph("schedule x\nschedule y\n");
    let holder = graph(
        "schedule b priority=1\nschedule a priority=2\nblock i graph=two { at 0 0; arg x=a y=b; }",
    );
    let diagram = GraphDiagram::new(&holder, |_| nf_layout::Interface::Graph(&two));
    let svg = render_svg(&diagram, &Annotations::default());
    assert_well_formed(&svg);
    assert!(svg.contains("<title>i: graph two, schedules a b</title>"));
    let order = ["schedule b</title>", "schedule a</title>"].map(|title| svg.find(title));
    assert!(order[0].is_some() && order[0] < order[1], "{svg}");
    assert_eq!(texts(&svg), ["i", "two", "b", "a"]);
    let missing = graph("block b module=time_diff_f { at 0 0; arg schedule=none; }");
    assert!(!draw(&world, &missing).contains("<title>schedule"));
}

#[test]
fn a_spare_input_of_a_list_has_no_mark() {
    let world = World::new();
    let marks = |module: &str, inputs: &str| {
        let graph = graph(&format!("block b module={module} {{ at 0 0; {inputs} }}"));
        let svg = draw(&world, &graph);
        let marks = svg.lines().filter(|line| {
            line.starts_with("<path") && line.contains(r#"fill="none" stroke="black""#)
        });
        marks.count()
    };
    // The output only.
    assert_eq!(marks("add_f", "input a param=p;"), 1);
    assert_eq!(marks("add_f", ""), 1);
    // The output, and the input that the module needs.
    assert_eq!(marks("int_f", ""), 2);
}

#[test]
fn text_of_files_is_escaped() {
    let world = World::new();
    let nodes =
        "note \"<script>&amp; \\\"a\\\" 'b'\\n</svg>\\n]]>\" { at 0 0; }\nnote \"\" { at 0 90; }";
    let svg = draw(&world, &graph(nodes));
    assert_eq!(
        texts(&svg),
        [
            "&lt;script&gt;&amp;amp; &quot;a&quot; &#39;b&#39;",
            "&lt;/svg&gt;",
            "]]&gt;"
        ]
    );
    assert!(!svg.contains("<script"));
}

/// Returns the numbers of the view: left, top, right and bottom.
fn view(svg: &str) -> [f32; 4] {
    let (_, view) = svg.split_once("viewBox=\"").expect("document has a view");
    let (view, _) = view.split_once('"').expect("attribute has an end");
    let numbers: Vec<f32> = view
        .split(' ')
        .map(|n| n.parse().expect("number"))
        .collect();
    [
        numbers[0],
        numbers[1],
        numbers[0] + numbers[2],
        numbers[1] + numbers[3],
    ]
}

#[test]
fn the_view_contains_texts_beside_the_nodes() {
    let world = World::new();
    let name = "a_name_that_is_longer_than_its_node";
    let nodes =
        format!("inport {name} {{ at 0 0; }}\noutport {name} from=\"{name}\" {{ at 200 0; }}\n");
    let [left, _, right, _] = view(&draw(&world, &graph(&nodes)));
    let width = name.len() as f32 * 9.0 * 0.5;
    assert!(left < -width && right > 230.0 + width, "{left} {right}");
    let nodes = format!("block {name} module=stdout {{ at 0 0; size 10 10; }}");
    let [left, _, right, bottom] = view(&draw(&world, &graph(&nodes)));
    assert!(left < -width / 2.0 && right > width / 2.0 && bottom > 40.0);
}

#[test]
fn crowded_port_names_are_upright() {
    let world = World::new();
    let block = |at: &str| {
        draw(
            &world,
            &graph(&format!("block b module=motion_mpu6500 {{ at 0 0 {at}; }}")),
        )
    };
    assert_eq!(block("orient=up").matches("rotate(-90").count(), 7);
    assert_eq!(block("orient=right").matches("rotate(-90").count(), 0);
    // Each name is drawn once.
    for at in ["orient=up", "orient=right"] {
        let svg = block(at);
        let mut texts = texts(&svg);
        texts.sort_unstable();
        texts.dedup();
        assert_eq!(texts.len(), 9, "{at}");
    }
}

/// The texts of the block fit between the smaller names, and not between names
/// of full size.
#[test]
fn texts_keep_clear_of_port_names_that_shrink() {
    let world = World::new();
    let names = |side: &str| -> String {
        let input = |i| format!("input a_long_name_{i}_{side} from=\"b.x\" side={side}; ");
        (0..4).map(input).collect()
    };
    let (top, bottom) = (names("top"), names("bottom"));
    let nodes = format!("block b module=gain5 {{ at 0 0; size 200 90; {top}{bottom}}}");
    let svg = draw(&world, &graph(&nodes));
    let shrunken = svg.lines().filter(|line| line.contains("rotate(-90"));
    let shrunken = shrunken.filter(|line| !line.contains("font-size=\"9\""));
    assert_eq!(shrunken.count(), 8, "{svg}");
    // Texts beside a block have an outline.
    assert!(!svg.contains("paint-order"), "{svg}");
}

#[test]
fn an_empty_graph_has_a_drawing() {
    let world = World::new();
    let svg = draw(&world, &graph(""));
    assert!(texts(&svg).is_empty());
    let [left, top, right, bottom] = view(&svg);
    assert!(right > left && bottom > top);
}

/// The top graph and an instance have a block of the same name.
#[test]
fn marks_belong_to_the_graph_of_the_wire() {
    let world = World::new();
    let name = |text: &str| Name::new(text).expect("name is valid");
    let block = |text: &str| HierarchicalName::new(text).expect("name is valid");
    let rate = Transfer::Rate {
        producer: name("slow"),
        consumer: name("fast"),
    };
    let input = "pos".to_owned();
    let instance = Instance {
        name: block("x"),
        schedules: BTreeMap::new(),
        params: BTreeMap::new(),
    };
    let computed = Computed {
        rates: BTreeMap::from([(name("fast"), "50".to_owned())]),
        transfers: BTreeMap::from([
            ((block("b"), input.clone()), Transfer::Delay),
            ((block("x/b"), input.clone()), rate),
            ((block("y/b"), input), Transfer::Delay),
        ]),
        instances: BTreeMap::from([("a.nfgraph".to_owned(), vec![instance])]),
        ..Computed::default()
    };
    let graph = graph("block b module=sub_f { at 0 0; input pos from=\"b.out\"; }");
    let titles = |annotations: &Annotations| {
        let diagram = GraphDiagram::new(&graph, |block| world.interface(&graph, block));
        let svg = render_svg(&diagram, annotations);
        assert_well_formed(&svg);
        let titles = svg.split("<g><title>").skip(1);
        let titles = titles.filter_map(|rest| Some(rest.split_once('<')?.0.to_owned()));
        titles.collect::<Vec<_>>()
    };
    let top = titles(&Annotations::of_top(&computed));
    assert_eq!(top, ["value of the previous run"]);
    let below = titles(&Annotations::of_instances(&computed, "a.nfgraph"));
    assert_eq!(below, ["x: from slow at unknown rate to fast at 50 Hz"]);
    assert!(titles(&Annotations::of_instances(&computed, "b.nfgraph")).is_empty());
}

/// The mark of an instance names what its input leads to, in the top graph and in
/// a graph that has instances itself.
#[test]
fn an_input_of_an_instance_has_one_mark_for_its_readers() {
    let world = World::new();
    let name = |text: &str| Name::new(text).expect("name is valid");
    let block = |text: &str| HierarchicalName::new(text).expect("name is valid");
    let input = |text: &str| {
        let (name, input) = text.split_once('.').expect("input has a block");
        (block(name), input.to_owned())
    };
    let transfer = |text| {
        let rate = Transfer::Rate {
            producer: name("fast"),
            consumer: name("slow"),
        };
        (input(text), rate)
    };
    let instance = Instance {
        name: block("x"),
        schedules: BTreeMap::new(),
        params: BTreeMap::new(),
    };
    let readers = |texts: &[&str]| texts.iter().map(|text| input(text)).collect();
    let computed = Computed {
        rates: BTreeMap::from([
            (name("fast"), "1000".to_owned()),
            (name("slow"), "100".to_owned()),
        ]),
        transfers: ["i/a.p", "i/b.p", "i/b.q", "x/i/a.p", "x/i/b.p"]
            .map(transfer)
            .into(),
        lowered: BTreeMap::from([
            (input("i.in"), readers(&["i/b.q", "i/b.p", "i/a.p"])),
            (input("x/i.in"), readers(&["x/i/a.p", "x/i/b.p"])),
        ]),
        instances: BTreeMap::from([("a.nfgraph".to_owned(), vec![instance])]),
        ..Computed::default()
    };
    let nodes = "block i graph=\"wave/lowpass1\" { at 0 0; input in from=\"i.out\"; }";
    let graph = graph(nodes);
    let marks = |annotations: &Annotations| {
        let diagram = GraphDiagram::new(&graph, |block| world.interface(&graph, block));
        let svg = render_svg(&diagram, annotations);
        assert_well_formed(&svg);
        assert_eq!(texts(&svg).last(), Some(&"rate transition"));
        // The second diamond is the one of the legend.
        assert_eq!(
            svg.matches("fill=\"#333333\" stroke=\"#ffffff\"").count(),
            2
        );
        let marks = annotations.marks("i", "in");
        marks.map(|mark| mark.text.clone()).collect::<Vec<_>>()
    };
    assert_eq!(
        marks(&Annotations::of_top(&computed)),
        ["i/a.p: from fast at 1000 Hz to slow at 100 Hz, and 2 more inputs"]
    );
    assert_eq!(
        marks(&Annotations::of_instances(&computed, "a.nfgraph")),
        ["x/i/a.p: from fast at 1000 Hz to slow at 100 Hz, and 1 more input"]
    );
}

/// Instances can give the same wire different quantities.
#[test]
fn a_wire_has_the_quantities_of_all_instances() {
    let block = |text: &str| HierarchicalName::new(text).expect("name is valid");
    let quantity = |text: &str| Quantity::parse(text).expect("expression is valid");
    let of =
        |name: &str, input: &str, text: &str| ((block(name), input.to_owned()), quantity(text));
    let instance = |name: &str| Instance {
        name: block(name),
        schedules: BTreeMap::new(),
        params: BTreeMap::new(),
    };
    let computed = Computed {
        quantities: BTreeMap::from([
            of("b", "p", "length"),
            of("x/b", "p", "length/time"),
            of("y/b", "p", "length/time"),
            of("x/b", "q", "length"),
            of("y/b", "q", "time"),
            of("other/b", "p", "1"),
        ]),
        instances: BTreeMap::from([("a.nfgraph".to_owned(), vec![instance("x"), instance("y")])]),
        ..Computed::default()
    };
    let top = Annotations::of_top(&computed);
    let below = Annotations::of_instances(&computed, "a.nfgraph");
    let wire = |port| WireId::new(NodeId::Block("b"), PortId::Input(port));
    let texts = |annotations: &Annotations, port| -> Vec<String> {
        let quantities = annotations.quantities_of(&wire(port));
        quantities.into_iter().flatten().cloned().collect()
    };
    assert_eq!(texts(&top, "p"), ["length"]);
    assert_eq!(texts(&top, "q"), [""; 0]);
    assert_eq!(texts(&below, "p"), ["length/time"]);
    assert_eq!(texts(&below, "q"), ["length", "time"]);
}

#[test]
fn a_schedule_port_has_the_rates_of_all_instances() {
    let name = |text: &str| Name::new(text).expect("name is valid");
    let text_of = |rates: &[&str]| {
        let schedule = |index: usize| name(&format!("s{index}"));
        let instances = (0..rates.len()).map(|index| Instance {
            name: HierarchicalName::new(&format!("i{index}")).expect("name is valid"),
            schedules: BTreeMap::from([(name("loop"), schedule(index))]),
            params: BTreeMap::new(),
        });
        let known = rates.iter().enumerate().filter(|(_, rate)| **rate != "-");
        let computed = Computed {
            rates: known
                .map(|(index, rate)| (schedule(index), (*rate).to_owned()))
                .collect(),
            instances: BTreeMap::from([("a.nfgraph".to_owned(), instances.collect())]),
            ..Computed::default()
        };
        let annotations = Annotations::of_instances(&computed, "a.nfgraph");
        annotations.rate("loop").map(str::to_owned)
    };
    for (rates, expected) in [
        (&["111.1", "111.1"][..], Some("111.1 Hz")),
        (&["8000", "500", "1000"], Some("500 Hz, 1000 Hz, 8000 Hz")),
        (
            &["8000", "500", "1000", "50"],
            Some("50 Hz, 500 Hz, 1000 Hz, …"),
        ),
        (&["-", "1000"], Some("1000 Hz, unknown rate")),
        (&["-", "-"], None),
        (&[], None),
    ] {
        assert_eq!(text_of(rates).as_deref(), expected, "{rates:?}");
    }
}

/// The range of a wire covers the values of all instances, and is not known when one of them
/// has none.
#[test]
fn a_wire_has_the_range_over_all_instances() {
    let name = |text: &str| HierarchicalName::new(text).expect("name is valid");
    let of = |block: &str, port: &str, min: f64, max: f64| {
        let range = Span::new(Some(min), Some(max));
        ((name(block), port.to_owned()), range)
    };
    let instance = |text: &str| Instance {
        name: name(text),
        schedules: BTreeMap::new(),
        params: BTreeMap::new(),
    };
    let computed = Computed {
        ranges: BTreeMap::from([
            of("b", "p", 5.0, 6.0),
            of("x/b", "p", -1.0, 1.0),
            of("y/b", "p", 0.0, 2.0),
            of("x/b", "q", 0.0, 1.0),
            of("other/b", "q", 0.0, 1.0),
        ]),
        outport_ranges: BTreeMap::from([of("x", "out", 0.0, 1.0), of("y", "out", 3.0, 4.0)]),
        instances: BTreeMap::from([("a.nfgraph".to_owned(), vec![instance("x"), instance("y")])]),
        ..Computed::default()
    };
    let top = Annotations::of_top(&computed);
    let below = Annotations::of_instances(&computed, "a.nfgraph");
    let text = |annotations: &Annotations, node, port| {
        let range = annotations.range_of(&WireId::new(node, PortId::Input(port)));
        range.map(|range| range.to_string())
    };
    let block = NodeId::Block("b");
    assert_eq!(text(&top, block, "p").as_deref(), Some("5 to 6"));
    assert_eq!(text(&top, block, "q"), None);
    assert_eq!(text(&below, block, "p").as_deref(), Some("-1 to 2"));
    assert_eq!(text(&below, block, "q"), None);
    let outport = NodeId::Outport("out");
    assert_eq!(text(&below, outport, "out").as_deref(), Some("0 to 4"));
}

/// Xorshift generator, so that every run draws the same graphs.
struct Random(u64);

impl Random {
    fn next(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit as u64).expect("remainder is below a usize")
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.next(items.len())]
    }
}

#[test]
fn random_graphs_are_drawn_the_same_each_time() {
    const SIDES: [&str; 4] = ["left", "right", "top", "bottom"];
    let world = World::new();
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for round in 0..600 {
        // Every fourth graph has places at the limits of the format.
        let first = if round % 4 == 0 { 0 } else { 3 };
        let number = |random: &mut Random| match first + random.next(40) {
            0 => i32::MAX - 1,
            1 => -i32::MAX,
            2 => 16_777_217,
            n => i32::try_from(n).expect("small number") * 17 - 200,
        };
        let mut nodes =
            String::from("schedule s priority=1\nparam p type=float quantity=\"1\" default=1\n");
        let count = 1 + random.next(8);
        for port in ["i0", "i1"] {
            nodes += &format!(
                "inport {port} {{ at {} {}; }}\n",
                number(&mut random),
                number(&mut random)
            );
        }
        for block in 0..count {
            let kind = random.pick(&[
                "module=sub_f",
                "module=motion_mpu6500",
                "module=none",
                "graph=\"wave/lowpass1\"",
                "graph=none",
            ]);
            let orientation = random.pick(&["right", "left", "up", "down"]);
            nodes += &format!(
                "block b{block} {kind} {{ at {} {} orient={orientation}; ",
                number(&mut random),
                number(&mut random)
            );
            if random.next(3) == 0 {
                let (width, height) = (number(&mut random).max(1), number(&mut random).max(1));
                nodes += &format!("size {width} {height}; ");
            }
            nodes += &format!("arg schedule={}; ", random.pick(&["s", "none"]));
            for input in ["a", "b", "in", "x"] {
                if random.next(3) == 0 {
                    nodes += &format!("input {input} param=p; ");
                } else if random.next(4) > 0 {
                    let source = match random.next(6) {
                        0 => "i0".to_owned(),
                        1 => "missing.out".to_owned(),
                        _ => format!(
                            "b{}.{}",
                            random.next(count),
                            random.pick(&["out", "gyro_x", "y"])
                        ),
                    };
                    nodes += &format!(
                        "input {input} from=\"{source}\" side={} {{ ",
                        random.pick(&SIDES)
                    );
                    for _ in 0..random.next(4).saturating_sub(1) {
                        nodes += &format!("via {} {}; ", number(&mut random), number(&mut random));
                    }
                    nodes += "}; ";
                }
            }
            nodes += &format!(
                "output out side={}; }}\n",
                random.pick(&["left", "top", "bottom"])
            );
        }
        nodes += &format!(
            "outport o from=\"b0.out\" {{ at {} {}; }}\nnote \"<&{round}\" {{ at {} {}; }}\n",
            number(&mut random),
            number(&mut random),
            number(&mut random),
            number(&mut random)
        );
        let graph = graph(&nodes);
        assert_eq!(
            draw(&world, &graph),
            draw(&world, &graph.clone()),
            "{nodes}"
        );
    }
}

/// Returns the points of the wire to an input, by the point of its arrowhead.
fn wire_to<'a>(svg: &'a str, input: &str) -> &'a str {
    let ends = |line: &&str| {
        let (_, last) = line.rsplit_once(' ').expect("wire has two points");
        last == input
    };
    let mut wires = svg.lines().filter_map(|line| {
        let (points, _) = line.strip_prefix("<polyline points=\"")?.split_once('"')?;
        Some(points)
    });
    wires.find(ends).expect("wire is drawn")
}

/// A block stands between the ends of the wire from `a` to `c`.
const BLOCKED: &str = "block a module=time_diff_f { at 0 0; }
block wall module=time_diff_f { at 200 -100; size 100 300; }
block c module=sin_f { at 400 0; input in from=\"a.out\"; }
";

/// Returns whether a wire has no part in the block `wall`.
fn is_around_the_wall(wire: &str) -> bool {
    let points: Vec<[f32; 2]> = wire
        .split(' ')
        .map(|point| {
            let (x, y) = point.split_once(',').expect("point has two numbers");
            [x, y].map(|n| n.parse().expect("number"))
        })
        .collect();
    points.windows(2).all(|ends| {
        let is_beside = |axis: usize, min: f32, max: f32| {
            let [a, b] = [ends[0][axis], ends[1][axis]];
            a.max(b) <= min || a.min(b) >= max
        };
        is_beside(0, 200.0, 300.0) || is_beside(1, -100.0, 200.0)
    })
}

#[test]
fn wires_avoid_blocks_beside_distant_nodes() {
    let world = World::new();
    for place in ["2147483000 -2147483000", "-2147483000 0", "100000000 5"] {
        let far = format!("{BLOCKED}block far module=sin_f {{ at {place}; }}");
        let svg = draw(&world, &graph(&far));
        assert!(is_around_the_wall(wire_to(&svg, "396.1,20")), "{svg}");
    }
}

#[test]
fn wires_avoid_blocks_beside_wires_with_many_bends() {
    let world = World::new();
    let way = |bends: usize| {
        let via: String = (0..bends)
            .map(|i| format!("via {} {}; ", 500 + i.div_ceil(2) * 20, 400 + i / 2 * 20))
            .collect();
        let nodes = format!(
            "{BLOCKED}block d module=time_diff_f {{ at 0 300; }}
block e module=sin_f {{ at 2000 1600; input in from=\"d.out\" {{ {via} }}; }}"
        );
        let svg = draw(&world, &graph(&nodes));
        assert_eq!(svg.matches("<polygon").count(), 2, "{svg}");
        wire_to(&svg, "396.1,20").to_owned()
    };
    // The distance to the wall depends on the number of bends.
    for bends in [2, 100, 101, 5000] {
        let route = way(bends);
        assert!(is_around_the_wall(&route), "{bends} bends: {route}");
    }
}

#[test]
fn flags_have_the_name_of_the_label_in_the_look_of_its_wires() {
    let world = World::new();
    let nodes = "block a module=and_b { at 0 0; }
label up from=\"a.out\" { at 200 20 orient=up; tag t { at 300 20; }; }
label open { at 200 120 orient=left; }";
    let graph = graph(nodes);
    let plain = draw(&world, &graph);
    let count = |svg: &str, name: &str| texts(svg).iter().filter(|text| **text == name).count();
    assert_eq!((count(&plain, "up"), count(&plain, "open")), (2, 1));
    // Only the name in the flag that faces up is upright.
    assert_eq!(plain.matches("rotate(-90").count(), 1);
    let titles = ["up: label of a.out", "open: label without source"];
    for (title, expected) in titles.into_iter().zip([2, 1]) {
        let title = format!("<title>{title}</title>");
        assert_eq!(plain.matches(&title).count(), expected, "{plain}");
    }
    assert!(
        plain.contains(r#"d="M280 14L294 14L300 20L294 26L280 26Z""#),
        "{plain}"
    );
    let magenta = r##"stroke="#c80a9a" stroke-width="2.5""##;
    assert!(!plain.contains(magenta));

    let diagram = GraphDiagram::new(&graph, |block| world.interface(&graph, block));
    let diagram = diagram.marked(|_| None, |from| from.to_string() == "a.out");
    let svg = render_svg(&diagram, &Annotations::default());
    assert_well_formed(&svg);
    // Two lines per flag, the wire to the label, and the entry of the legend.
    assert_eq!(svg.matches(magenta).count(), 6, "{svg}");
}
