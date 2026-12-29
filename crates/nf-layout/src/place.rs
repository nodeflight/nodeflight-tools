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

//! Placement of a graph.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::catalog::Direction;
use nf_core::model::{
    Block, Graph, Inport, Items, Named, Outport, Point, Size, Source, WireReference,
};

use crate::layers::{self, Edge};
use crate::shape::{Interface, Rectangle, Shape};

/// Positions are multiples of it.
const GRID: i32 = 10;
/// Place of the first node, on both axes.
const MARGIN: i32 = 40;
/// Least distance of two nodes, on both axes.
const GAP: i32 = 40;
/// Nodes without a wire in one row.
const ROW_LENGTH: usize = 8;

/// Returns the graph with new positions of its blocks, inports and outports.
/// `interface` returns the description of what a block instantiates.
///
/// Wires run from left to right, except those that close a loop. Parts of the
/// graph without a wire between them are below each other, then the nodes
/// without any wire in rows, then the sources of schedules without a wire,
/// each to the left of those that its schedule runs. The result does not
/// depend on the order of the blocks. No two nodes overlap, and every position
/// is a multiple of 10.
///
/// Sizes, orientations and notes stay, and so do the places of labels, whose wires
/// count as direct ones. No node overlaps the flag of a label or a tag. The bends of wires, which belong to the former positions, are
/// removed.
pub fn place<'a>(graph: &'a Graph, interface: impl Fn(&'a Block) -> Interface<'a>) -> Graph {
    let nodes = nodes(graph, interface);
    let wires = wires(&nodes);
    let schedules = schedule_edges(&nodes, &wires);
    let flags = flags(graph);
    let mut positions = vec![Point { x: 0, y: 0 }; nodes.len()];

    let mut wired = Vec::new();
    let mut single = Vec::new();
    let mut chains = Vec::new();
    for part in parts(nodes.len(), wires.iter().chain(&schedules)) {
        match part[..] {
            [node] if nodes[node].drives.is_empty() => single.push(node),
            [node, ..] if is_wired(&wires, node) => wired.push(part),
            _ => chains.push(part),
        }
    }
    let mut top = MARGIN;
    for part in &wired {
        top = place_part(&nodes, part, &wires, &flags, top, &mut positions);
    }
    for row in single.chunks(ROW_LENGTH) {
        top = place_row(&nodes, row, &flags, top, &mut positions);
    }
    for part in &chains {
        top = place_part(&nodes, part, &schedules, &flags, top, &mut positions);
    }
    with_positions(graph, &nodes, &positions)
}

/// Returns the areas of the labels and the tags.
fn flags(graph: &Graph) -> Vec<Rectangle> {
    let flags = graph.labels.iter().flat_map(|label| {
        let tags = label.tags.iter().map(|tag| Shape::of_tag(label, tag));
        std::iter::once(Shape::of_label(label)).chain(tags)
    });
    flags.map(|shape| shape.rectangle).collect()
}

/// Returns the first place from `position` on where a node of the size `size` has the
/// gap to every flag. `advance` puts the node behind a flag that is in the way.
fn beside_flags(
    flags: &[Rectangle],
    mut position: Point,
    size: Size,
    advance: impl Fn(Point, &Rectangle) -> Point,
) -> Point {
    let is_near = |position: Point, flag: &&Rectangle| {
        let wide = |length: i32| length.saturating_add(2 * GAP);
        let area = Size::new(wide(size.width()), wide(size.height()));
        area.is_some_and(|size| {
            let position = Point {
                x: position.x.saturating_sub(GAP),
                y: position.y.saturating_sub(GAP),
            };
            Rectangle { position, size }.overlaps(flag)
        })
    };
    while let Some(flag) = flags.iter().find(|flag| is_near(position, flag)) {
        let next = advance(position, flag);
        if next == position {
            // At the limit of the coordinates.
            break;
        }
        position = next;
    }
    position
}

/// Block, inport or outport of a graph.
struct Node<'a> {
    id: Id<'a>,
    /// At the origin, whatever position the graph has.
    shape: Shape,
    /// Source and own input of each wire that the node reads.
    reads: Vec<(&'a WireReference, &'a str)>,
    /// Schedules that the node is the source of.
    drives: Vec<&'a str>,
    /// Schedules that run the node.
    run_by: Vec<&'a str>,
}

/// Name of a node. The order is the one in which nodes are placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Id<'a> {
    Inport(&'a str),
    Block(&'a str),
    Outport(&'a str),
}

/// Returns the nodes, sorted.
fn nodes<'a>(graph: &'a Graph, interface: impl Fn(&'a Block) -> Interface<'a>) -> Vec<Node<'a>> {
    let inports = graph.inports.iter().map(|port| Node {
        id: Id::Inport(port.name()),
        shape: Shape::of_inport(port).at_origin(),
        reads: Vec::new(),
        drives: Vec::new(),
        run_by: Vec::new(),
    });
    let blocks = graph.blocks.iter().map(|block| {
        let interface = interface(block);
        let inputs = block.inputs.iter();
        let reads = inputs.filter_map(|input| {
            let from = input.source.wire()?;
            Some((graph.direct(&from.value), input.name()))
        });
        Node {
            id: Id::Block(block.name()),
            shape: Shape::of_block(block, interface).at_origin(),
            reads: reads.collect(),
            drives: interface.schedules(block, Direction::Out),
            run_by: interface.schedules(block, Direction::In),
        }
    });
    let outports = graph.outports.iter().map(|port| Node {
        id: Id::Outport(port.name()),
        shape: Shape::of_outport(port).at_origin(),
        reads: port
            .from
            .iter()
            .map(|from| (graph.direct(&from.value), port.name()))
            .collect(),
        drives: Vec::new(),
        run_by: Vec::new(),
    });
    let mut nodes: Vec<_> = inports.chain(blocks).chain(outports).collect();
    for node in &mut nodes {
        node.reads.sort_unstable_by_key(|(_, input)| *input);
    }
    nodes.sort_unstable_by_key(|node| node.id);
    nodes
}

/// Wire of the diagram with the heights of its ends in their nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wire {
    edge: Edge,
    from_height: i32,
    to_height: i32,
}

/// Returns the wires whose source exists.
fn wires(nodes: &[Node<'_>]) -> Vec<Wire> {
    let ids: BTreeMap<_, _> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let mut wires = Vec::new();
    for (to, node) in nodes.iter().enumerate() {
        for (reference, input) in &node.reads {
            let (id, output) = match reference {
                WireReference::Inport(name) => (Id::Inport(name), name),
                WireReference::Output { block, output } => (Id::Block(block), output),
            };
            if let Some(from) = ids.get(&id) {
                let height = |ports: &[crate::Port], name: &str| {
                    let port = ports.iter().find(|port| port.name == name);
                    port.map_or(0, |port| port.position.y)
                };
                wires.push(Wire {
                    edge: Edge { from: *from, to },
                    from_height: height(&nodes[*from].shape.outputs, output),
                    to_height: height(&node.shape.inputs, input),
                });
            }
        }
    }
    wires
}

fn is_wired(wires: &[Wire], node: usize) -> bool {
    let mut wires = wires.iter();
    wires.any(|wire| wire.edge.from == node || wire.edge.to == node)
}

/// Returns an edge from each source of a schedule to each source that the
/// schedule runs, of the nodes without a wire.
fn schedule_edges(nodes: &[Node<'_>], wires: &[Wire]) -> Vec<Wire> {
    let sources = nodes.iter().enumerate();
    let sources =
        sources.filter(|(index, node)| !node.drives.is_empty() && !is_wired(wires, *index));
    let sources: Vec<_> = sources.collect();
    let mut edges = Vec::new();
    for (from, source) in &sources {
        for (to, node) in &sources {
            if node.run_by.iter().any(|name| source.drives.contains(name)) {
                edges.push(Wire {
                    edge: Edge {
                        from: *from,
                        to: *to,
                    },
                    from_height: 0,
                    to_height: 0,
                });
            }
        }
    }
    edges
}

/// Returns the sets of nodes that edges connect, each sorted, in the order of
/// their first nodes.
fn parts<'w>(count: usize, wires: impl Iterator<Item = &'w Wire>) -> Vec<Vec<usize>> {
    let mut neighbours = vec![Vec::new(); count];
    for Wire { edge, .. } in wires {
        neighbours[edge.from].push(edge.to);
        neighbours[edge.to].push(edge.from);
    }
    let mut is_seen = vec![false; count];
    let mut parts = Vec::new();
    for first in 0..count {
        let mut part = Vec::new();
        let mut stack = vec![first];
        while let Some(node) = stack.pop() {
            if !std::mem::replace(&mut is_seen[node], true) {
                part.push(node);
                stack.extend(&neighbours[node]);
            }
        }
        if !part.is_empty() {
            part.sort_unstable();
            parts.push(part);
        }
    }
    parts
}

/// Places connected nodes in columns, one per layer, below `top`. Returns the
/// top of what comes below them.
///
/// A node is at the height where the ends of its wires from the left are level,
/// on average, or below the node above it in the column.
fn place_part(
    nodes: &[Node<'_>],
    part: &[usize],
    wires: &[Wire],
    flags: &[Rectangle],
    top: i32,
    positions: &mut [Point],
) -> i32 {
    let index = |node: usize| part.binary_search(&node).ok();
    let mut edges = Vec::new();
    // Per node of the part the wires that it reads.
    let mut inputs = vec![Vec::new(); part.len()];
    for wire in wires {
        if let (Some(from), Some(to)) = (index(wire.edge.from), index(wire.edge.to)) {
            edges.push(Edge { from, to });
            inputs[to].push((from, wire));
        }
    }
    let layers = layers::assign(part.len(), &edges);
    let forward: BTreeSet<Edge> = layers.forward.into_iter().collect();

    let mut columns: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (node, layer) in layers.of.iter().enumerate() {
        columns.entry(*layer).or_default().push(node);
    }
    let mut left = MARGIN;
    let mut end = top;
    for column in columns.into_values() {
        let wanted = |to: usize| {
            let straight = inputs[to].iter().filter_map(|(from, wire)| {
                let is_forward = forward.contains(&Edge { from: *from, to });
                let source = i64::from(positions[part[*from]].y);
                let height = i64::from(wire.from_height) - i64::from(wire.to_height);
                is_forward.then_some(source + height)
            });
            let heights: Vec<i64> = straight.collect();
            let count = heights.len() as i64;
            let average = heights.iter().sum::<i64>().checked_div(count);
            average.map_or(top, |y| i32::try_from(y).unwrap_or(top).max(top))
        };
        let mut column: Vec<_> = column
            .into_iter()
            .map(|node| (wanted(node), node))
            .collect();
        // The nodes are in the order of their names.
        column.sort_unstable();
        let mut free = top;
        let mut width = 0;
        for (wanted, node) in column {
            let size = nodes[part[node]].shape.rectangle.size;
            let y = on_grid(wanted).max(free);
            let place = beside_flags(flags, Point { x: left, y }, size, |place, flag| Point {
                y: below(flag.position.y, flag.size.height()),
                ..place
            });
            positions[part[node]] = place;
            free = below(place.y, size.height());
            width = width.max(size.width());
        }
        end = end.max(free);
        left = below(left, width);
    }
    end
}

/// Places nodes from left to right. Returns the top of what comes below them.
fn place_row(
    nodes: &[Node<'_>],
    row: &[usize],
    flags: &[Rectangle],
    top: i32,
    positions: &mut [Point],
) -> i32 {
    let mut left = MARGIN;
    let mut end = top;
    for node in row {
        let size = nodes[*node].shape.rectangle.size;
        let place = Point { x: left, y: top };
        let place = beside_flags(flags, place, size, |place, flag| Point {
            x: below(flag.position.x, flag.size.width()),
            ..place
        });
        positions[*node] = place;
        left = below(place.x, size.width());
        end = end.max(below(top, size.height()));
    }
    end
}

/// Returns the largest place on the grid that is not beyond `place`.
fn on_grid(place: i32) -> i32 {
    place - place.rem_euclid(GRID)
}

/// Returns the first place on the grid that has the gap to an item of the
/// length `length` at `start`.
fn below(start: i32, length: i32) -> i32 {
    // Stored sizes need not be on the grid.
    on_grid(start.saturating_add(length).saturating_add(GAP + GRID - 1))
}

fn with_positions(graph: &Graph, nodes: &[Node<'_>], positions: &[Point]) -> Graph {
    let position = |id: Id<'_>| {
        let index = nodes.binary_search_by_key(&id, |node| node.id);
        positions[index.expect("every item of the graph has a node")]
    };
    let inports = graph.inports.iter().map(|port| Inport {
        position: position(Id::Inport(port.name())),
        ..port.clone()
    });
    let outports = graph.outports.iter().map(|port| Outport {
        position: position(Id::Outport(port.name())),
        ..port.clone()
    });
    let blocks = graph.blocks.iter().map(|block| {
        let mut inputs = block.inputs.as_slice().to_vec();
        for input in &mut inputs {
            if let Source::Wire { via, .. } = &mut input.source {
                via.clear();
            }
        }
        Block {
            position: position(Id::Block(block.name())),
            inputs: same_names(inputs),
            ..block.clone()
        }
    });
    let labels = graph.labels.iter().map(|label| {
        let mut label = label.clone();
        if let Some(source) = &mut label.source {
            source.via.clear();
        }
        label
    });
    Graph {
        inports: same_names(inports.collect()),
        outports: same_names(outports.collect()),
        labels: same_names(labels.collect()),
        blocks: same_names(blocks.collect()),
        ..graph.clone()
    }
}

/// Collects items that have the names of other [`Items`].
fn same_names<T: Named>(items: Vec<T>) -> Items<T> {
    Items::new(items).expect("the names were unique before")
}
