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

//! Placement of graphs.

mod common;

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use common::{World, graph, overlaps};
use nf_core::model::{Block, Graph, Items, Point, Source, WireReference};
use nf_layout::place;

fn placed(world: &World, graph: &Graph) -> Graph {
    let result = place(graph, |block| world.interface(graph, block));
    let shapes = world.shapes(&result);
    assert_eq!(overlaps(&shapes), []);
    for (name, shape) in &shapes {
        let Point { x, y } = shape.rectangle.position;
        assert!(
            x >= 0 && y >= 0 && x % 10 == 0 && y % 10 == 0,
            "{name}: {x} {y}"
        );
    }
    result
}

fn position(graph: &Graph, block: &str) -> (i32, i32) {
    let Point { x, y } = graph.blocks.get(block).expect("block exists").position;
    (x, y)
}

/// Returns the wires between blocks that do not run to the right, as driving
/// and reading block.
fn backward(world: &World, graph: &Graph) -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    let shapes = world.shapes(graph);
    let rectangle = |name: &str| {
        let shape = shapes.iter().find(|(other, _)| other == name);
        shape.map(|(_, shape)| shape.rectangle)
    };
    for block in &graph.blocks {
        for input in &block.inputs {
            let Source::Wire { from, via, .. } = &input.source else {
                continue;
            };
            assert!(via.is_empty());
            let WireReference::Output { block: driver, .. } = &from.value else {
                continue;
            };
            let (from, to) = (rectangle(driver), rectangle(&block.name.value));
            let (from, to) = (from.expect("driver"), to.expect("reader"));
            if from.right() >= to.position.x {
                found.insert((driver.to_string(), block.name.value.to_string()));
            }
        }
    }
    found
}

#[test]
fn bench_has_its_flow_from_left_to_right() {
    let world = World::new();
    let bench = world.graphs.iter();
    let mut bench = bench.filter(|(path, _)| path.ends_with("/bench/system.nfgraph"));
    let (_, bench) = bench.next().expect("example exists");
    let result = placed(&world, bench);
    let feedback = ("lp".to_owned(), "lp_err".to_owned());
    assert_eq!(backward(&world, &result), BTreeSet::from([feedback]));
    // The sources of schedules are in a row of their own at the bottom, each
    // after the one that drives it.
    let (first, second) = (position(&result, "fast_src"), position(&result, "slow_src"));
    assert!(first.0 < second.0 && first.1 == second.1);
    let others = result
        .blocks
        .iter()
        .filter(|b| !b.name.value.ends_with("_src"));
    assert!(others.into_iter().all(|b| b.position.y + 60 < first.1));
    // Wires between single ports are straight.
    let y = |name| position(&result, name).1;
    assert_eq!(y("gen_ph"), y("gen_sin"));
    assert_eq!(y("tf"), y("dt"));
    // What the placement does not decide stays.
    assert_eq!(result.notes, bench.notes);
    assert_eq!(result.params, bench.params);
}

#[test]
fn every_example_has_a_placement() {
    for world in [World::new(), World::with_symbols()] {
        for (path, graph) in &world.graphs {
            let result = placed(&world, graph);
            assert_eq!(placed(&world, &result), result);
            assert_eq!(overlaps(&world.shapes(&result)), [], "{path}");
        }
    }
}

#[test]
fn ports_stored_sizes_and_empty_graphs_are_placed() {
    let world = World::new();
    assert_eq!(placed(&world, &graph("")), graph(""));
    let ports = graph(
        "inport a { at 0 0; }\ninport unused { at 0 0; }\noutport o from=\"b.out\" { at 0 0; }\n\
         block b module=sin_f { at 0 0; size 133 47; input in from=\"a\"; }",
    );
    let result = placed(&world, &ports);
    let x = |point: Point| point.x;
    let (a, o) = (
        &result.inports.as_slice()[0],
        &result.outports.as_slice()[0],
    );
    assert!(x(a.position) < position(&result, "b").0);
    assert!(position(&result, "b").0 + 133 < x(o.position));
}

#[test]
fn blocks_without_a_wire_are_in_rows() {
    let world = World::new();
    let nodes: String = (0..20)
        .map(|i| format!("block b{i} module=stdout {{ at 0 0; }}\n"))
        .collect();
    let result = placed(&world, &graph(&nodes));
    let rows: BTreeSet<i32> = result.blocks.iter().map(|b| b.position.y).collect();
    assert_eq!(rows.len(), 3);
}

/// Xorshift generator, so that every run tests the same graphs.
struct Random(u64);

impl Random {
    fn next(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

/// Builds a graph of `count` blocks. Without `has_loops`, a block reads blocks
/// with a lower number only.
fn random_graph(random: &mut Random, count: usize, has_loops: bool) -> Graph {
    let mut nodes = String::from("schedule s0 priority=1\nschedule s1 priority=2\n");
    for block in 0..count {
        let limit = if has_loops { count } else { block };
        const SIDES: [&str; 4] = ["left", "right", "top", "bottom"];
        let side = SIDES[random.next(4)];
        let at = format!(
            "at 0 0 orient={}",
            ["right", "left", "up", "down"][random.next(4)]
        );
        let mut source = |input: &str| {
            if limit == 0 || random.next(4) == 0 {
                return format!("input {input} param=p;");
            }
            let from = random.next(limit);
            format!(
                "input {input} from=\"b{from}.out\" side={};",
                SIDES[random.next(4)]
            )
        };
        let inputs = format!("{} {} output out side={side};", source("a"), source("b"));
        nodes += &match random.next(12) {
            0 => format!("block b{block} module=time_diff_f {{ at 0 0; }}\n"),
            1 => format!("block b{block} module=add_f {{ {at}; size 75 35; {inputs} }}\n"),
            2 => format!(
                "block b{block} module=sch_decim {{ at 0 0; arg schedule_in=s{} schedule_out=s{}; }}\n",
                random.next(2),
                random.next(2)
            ),
            _ => format!("block b{block} module=add_f {{ {at}; {inputs} }}\n"),
        };
    }
    graph(&nodes)
}

#[test]
fn random_graphs_have_a_placement_without_overlaps() {
    let world = World::new();
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    for round in 0..150 {
        let has_loops = round % 2 == 0;
        let count = 1 + random.next(40);
        let graph = random_graph(&mut random, count, has_loops);
        let result = placed(&world, &graph);
        if !has_loops {
            assert_eq!(backward(&world, &result), BTreeSet::new());
        }
        assert_eq!(
            place(&graph, |block| world.interface(&graph, block)),
            result
        );
        // Only the positions change.
        for (old, new) in graph.blocks.iter().zip(&result.blocks) {
            let position = old.position;
            assert_eq!(
                &Block {
                    position,
                    ..new.clone()
                },
                old
            );
        }

        // The order of the blocks does not matter.
        let mut blocks = graph.blocks.as_slice().to_vec();
        for index in (1..blocks.len()).rev() {
            blocks.swap(index, random.next(index + 1));
        }
        let shuffled = Graph {
            blocks: Items::new(blocks).expect("names are unique"),
            ..graph
        };
        let shuffled = place(&shuffled, |block| world.interface(&shuffled, block));
        for block in &result.blocks {
            assert_eq!(shuffled.blocks.get(&block.name.value), Some(block));
        }
    }
}

#[test]
fn hundreds_of_blocks_take_little_time() {
    let world = World::new();
    let mut random = Random(7);
    let graph = random_graph(&mut random, 800, true);
    let start = Instant::now();
    let result = place(&graph, |block| world.interface(&graph, block));
    let time = start.elapsed();
    assert!(time < Duration::from_secs(1), "{time:?}");
    assert_eq!(overlaps(&world.shapes(&result)), []);
}

#[test]
fn wires_through_labels_place_a_graph_like_direct_ones() {
    let world = World::new();
    let nodes = |label: &str, from: &str| {
        graph(&format!(
            "inport a {{ at 0 0; }}\n{label}block b module=sin_f {{ at 0 0; input in from=\"{from}\"; }}"
        ))
    };
    let label = "label l from=\"a\" { at 700 30; via 60 10; tag t { at 900 30; }; }\n";
    let labelled = placed(&world, &nodes(label, "l.t"));
    let direct = placed(&world, &nodes("", "a"));
    assert_eq!(position(&labelled, "b"), position(&direct, "b"));
    assert_eq!(labelled.inports, direct.inports);
    let label = labelled.labels.get("l").expect("label exists");
    assert_eq!(label.position, Point { x: 700, y: 30 });
    assert!(
        label
            .source
            .as_ref()
            .expect("label has a source")
            .via
            .is_empty()
    );
}

#[test]
fn nodes_keep_clear_of_labels_and_tags() {
    let world = World::new();
    let nodes = |label: &str| {
        graph(&format!(
            "inport a {{ at 0 0; }}\n{label}block b module=sin_f {{ at 0 0; input in from=\"a\"; }}\n\
             block single module=stdout {{ at 0 0; }}"
        ))
    };
    let direct = placed(&world, &nodes(""));
    let (b, single) = (position(&direct, "b"), position(&direct, "single"));
    let label = format!(
        "label l from=\"a\" {{ at {} {}; tag t {{ at {} {}; }}; }}\n",
        b.0,
        b.1 + 10,
        single.0 + 30,
        single.1 + 60
    );
    let labelled = placed(&world, &nodes(&label));
    assert_eq!(position(&labelled, "b").0, b.0);
    assert!(position(&labelled, "b").1 > b.1);
    assert_ne!(position(&labelled, "single"), single);
}
