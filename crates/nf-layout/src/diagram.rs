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

//! Graph as the diagram that the router and the widget read.

use std::collections::{BTreeSet, HashSet};

use egui_flowgraph_geom as geom;
use egui_flowgraph_geom::{
    Anchor, BlockOf, CanConnect, Diagram, Endpoint, PortNames, PortRefOf, Rect, Route, WireOf,
};
use nf_core::catalog::symbol::{self, Symbol};
use nf_core::model::{
    Block, Graph, Inport, Input, Label, Named, Note, Orientation, Outport, Point, Side, Source,
    Tag, WireReference,
};

use crate::body::text_areas;
use crate::caution::Caution;
use crate::figure::{self, Figure, Labels};
use crate::flag::Flag;
use crate::shape::{Interface, Rectangle, Shape};
use crate::shown::{self, Alone, ValueLine, Values};
use crate::text::{FONT, Line};

/// Graph with the descriptions of what its blocks instantiate.
///
/// Inports, outports, labels, tags and notes are blocks of the diagram: an inport and a
/// tag have one output, an outport and a label one input, and a note no port, so that
/// the router leads wires around its text.
#[derive(Debug, Clone)]
pub struct GraphDiagram<'a> {
    graph: &'a Graph,
    /// In drawing order.
    nodes: Vec<Node<'a>>,
    /// Starts of the wires that carry a permit.
    arming: HashSet<Endpoint<NodeId<'a>, PortId<'a>>>,
    pub(crate) header: Header,
}

/// Lines that name a block without a symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Header {
    /// Name of the block, and what it instantiates.
    NameAndKind,
    Name,
}

/// Item of a graph that has a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NodeId<'a> {
    /// Index in the notes of the graph.
    Note(usize),
    Inport(&'a str),
    Label(&'a str),
    Tag {
        label: &'a str,
        tag: &'a str,
    },
    Block(&'a str),
    Outport(&'a str),
}

/// Port of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PortId<'a> {
    Input(&'a str),
    Output(&'a str),
}

impl<'a> PortId<'a> {
    /// Returns the name of the input or the output.
    pub fn name(self) -> &'a str {
        let (Self::Input(name) | Self::Output(name)) = self;
        name
    }
}

/// A wire is identified by the input that it feeds, which stores it.
pub type WireId<'a> = Endpoint<NodeId<'a>, PortId<'a>>;

#[derive(Debug, Clone)]
pub(crate) struct Node<'a> {
    pub(crate) id: NodeId<'a>,
    pub(crate) item: Item<'a>,
    rect: Rect,
    pub(crate) orientation: Orientation,
    ports: Vec<Port<'a>>,
    pub(crate) caution: Option<Caution>,
    /// Lines below the name of a block.
    pub(crate) lines: Vec<ValueLine<'a>>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Item<'a> {
    Note(&'a Note),
    Inport,
    Label(&'a Label),
    /// Tag with its label.
    Tag(&'a Label),
    Block(&'a Block, Interface<'a>),
    Outport,
}

#[derive(Debug, Clone)]
struct Port<'a> {
    id: PortId<'a>,
    /// Side while the node faces right.
    side: Side,
    /// Place along the side in the diagram, as a fraction of its length.
    offset: f32,
}

impl<'a> GraphDiagram<'a> {
    /// Lists the nodes of `graph`. `interface` returns the description of what
    /// a block instantiates.
    pub fn new(graph: &'a Graph, interface: impl Fn(&'a Block) -> Interface<'a>) -> Self {
        let notes = graph.notes.iter().enumerate();
        let notes = notes.map(|(index, note)| Node::of_note(index, note));
        let inports = graph.inports.iter().map(Node::of_inport);
        let labels = graph.labels.iter().flat_map(|label| {
            let tags = label.tags.iter().map(move |tag| Node::of_tag(label, tag));
            std::iter::once(Node::of_label(label)).chain(tags)
        });
        let blocks = graph.blocks.iter();
        let blocks = blocks.map(|block| Node::of_block(graph, block, interface(block)));
        let outports = graph.outports.iter().map(Node::of_outport);
        Self {
            graph,
            nodes: notes
                .chain(inports)
                .chain(labels)
                .chain(blocks)
                .chain(outports)
                .collect(),
            arming: HashSet::new(),
            header: Header::NameAndKind,
        }
    }

    /// Leaves out what the blocks instantiate, for a list in which each block has the
    /// name of its module or graph.
    pub fn with_names_only(mut self) -> Self {
        self.header = Header::Name;
        self
    }

    /// Adds what a graph does not have by itself: `caution` returns what the user has to
    /// know about a block, and `is_arming` whether a source gives a permit.
    pub fn marked(
        mut self,
        caution: impl Fn(&'a Block) -> Option<Caution>,
        is_arming: impl Fn(&'a WireReference) -> bool,
    ) -> Self {
        for node in &mut self.nodes {
            if let Item::Block(block, _) = node.item {
                node.caution = caution(block);
            }
        }
        let graph = self.graph;
        let read = graph.read_references().chain(graph.label_references());
        // A wire from a tag carries what the source of the label gives.
        let read: BTreeSet<_> = read.map(|from| &from.value).collect();
        let read = read.into_iter();
        let starts = read.filter(|from| is_arming(graph.direct(from)));
        self.arming = starts.map(|from| start(graph, from)).collect();
        self
    }

    /// Adds what the shown values need of the project of the graph.
    pub fn with_values(mut self, values: &dyn Values) -> Self {
        for node in &mut self.nodes {
            // The values take a search in the project.
            if let Item::Block(block, interface) = node.item
                && !block.shown.is_empty()
            {
                node.lines = shown::lines(self.graph, block, interface, values);
            }
        }
        self
    }

    /// Returns whether a wire carries a permit.
    pub fn is_arming(&self, wire: &WireOf<'_, Self>) -> bool {
        self.arming.contains(&wire.source)
    }

    /// Returns the flag of a label or of one of its tags, at a place.
    pub(crate) fn flag(&self, node: &Node<'a>, label: &'a Label, rect: Rect) -> Flag {
        let source = label.source.as_ref();
        let start = source.map(|source| start(self.graph, &source.from.value));
        let is_arming = start.is_some_and(|start| self.arming.contains(&start));
        Flag::new(rect, node.orientation, is_arming)
    }

    pub fn graph(&self) -> &'a Graph {
        self.graph
    }

    /// Returns the nodes in the order of [`Diagram::blocks`].
    pub(crate) fn nodes(&self) -> &[Node<'a>] {
        &self.nodes
    }
}

impl<'a> Node<'a> {
    fn of_note(index: usize, note: &'a Note) -> Self {
        let lines = note_lines(note);
        let width = lines.iter().map(Line::width).fold(1.0, f32::max);
        let height = lines.iter().map(Line::height).sum();
        Self {
            id: NodeId::Note(index),
            item: Item::Note(note),
            rect: Rect::from_min_size(point(note.position), geom::Vec2::new(width, height)),
            orientation: Orientation::Right,
            ports: Vec::new(),
            caution: None,
            lines: Vec::new(),
        }
    }

    fn of_inport(port: &'a Inport) -> Self {
        let id = NodeId::Inport(port.name());
        let ports = [(PortId::Output(port.name()), Side::OUTPUT)];
        let shape = Shape::of_inport(port);
        Self::new(id, Item::Inport, &shape, Orientation::Right, ports)
    }

    fn of_outport(port: &'a Outport) -> Self {
        let id = NodeId::Outport(port.name());
        let ports = [(PortId::Input(port.name()), Side::INPUT)];
        let shape = Shape::of_outport(port);
        Self::new(id, Item::Outport, &shape, Orientation::Right, ports)
    }

    fn of_label(label: &'a Label) -> Self {
        let name = label.name();
        let ports = [(PortId::Input(name), Side::INPUT)];
        let shape = Shape::of_label(label);
        let (id, item) = (NodeId::Label(name), Item::Label(label));
        Self::new(id, item, &shape, label.orientation, ports)
    }

    fn of_tag(label: &'a Label, tag: &'a Tag) -> Self {
        let id = NodeId::Tag {
            label: label.name(),
            tag: tag.name(),
        };
        let ports = [(PortId::Output(tag.name()), Side::OUTPUT)];
        let shape = Shape::of_tag(label, tag);
        Self::new(id, Item::Tag(label), &shape, tag.orientation, ports)
    }

    fn of_block(graph: &'a Graph, block: &'a Block, interface: Interface<'a>) -> Self {
        let inputs = interface.inputs(block).into_iter();
        let inputs = inputs.map(|(name, side)| (PortId::Input(name), side));
        let outputs = interface.outputs(block).into_iter();
        let outputs = outputs.map(|(name, side)| (PortId::Output(name), side));
        let node = Self::new(
            NodeId::Block(block.name()),
            Item::Block(block, interface),
            &Shape::of_block(block, interface),
            block.orientation,
            inputs.chain(outputs),
        );
        Self {
            lines: shown::lines(graph, block, interface, &Alone),
            ..node
        }
    }

    /// Builds a node of a shape. `ports` are those of the shape in its order,
    /// with their sides while the node faces right.
    fn new(
        id: NodeId<'a>,
        item: Item<'a>,
        shape: &Shape,
        orientation: Orientation,
        ports: impl IntoIterator<Item = (PortId<'a>, Side)>,
    ) -> Self {
        let placed = shape.inputs.iter().chain(&shape.outputs);
        let ports = ports.into_iter().zip(placed);
        let ports = ports.map(|((id, side), placed)| Port {
            id,
            side,
            offset: offset(&shape.rectangle, placed),
        });
        let Rectangle { position, .. } = shape.rectangle;
        let end = Point {
            x: shape.rectangle.right(),
            y: shape.rectangle.bottom(),
        };
        Self {
            id,
            item,
            rect: Rect::from_corners(point(position), point(end)),
            orientation,
            ports: ports.collect(),
            caution: None,
            lines: Vec::new(),
        }
    }

    /// Returns the block of the diagram without the areas of its texts, which its body
    /// decides on.
    pub(crate) fn outlined(&self) -> BlockOf<'_, GraphDiagram<'a>> {
        let ports = self.ports.iter().map(|port| {
            let offset = port.offset;
            let port_of = match port.id {
                PortId::Input(name) => geom::Port::input(port.id, name, offset, ()),
                PortId::Output(name) => geom::Port::output(port.id, name, offset, ()),
            };
            let port_of = port_of.on_side(side(port.side));
            // The sign is the only text of a port at a symbol.
            match self.sign(port.id) {
                Some(sign) => port_of.with_text(sign),
                None => port_of,
            }
        });
        let orientation = orientation(self.orientation);
        let block = geom::Block::new(self.id, self.name(), self.rect, orientation, ports);
        // The only port of the other nodes needs no name beside the one of the node.
        block.with_port_names(match self.item {
            Item::Block(..) => PortNames::All,
            Item::Note(_) | Item::Inport | Item::Label(_) | Item::Tag(_) | Item::Outport => {
                PortNames::Several
            }
        })
    }

    /// Returns the shape of the symbol at the place of `block`, which shows the node.
    pub(crate) fn figure(&self, block: &BlockOf<'_, GraphDiagram<'_>>) -> Option<Figure> {
        self.figure_in(block.rect)
    }

    fn figure_in(&self, rect: Rect) -> Option<Figure> {
        let symbol = self.symbol()?;
        Some(Figure::new(symbol, rect, self.orientation))
    }

    /// Returns the line that continues a wire from a port of the node, at its place in
    /// the graph, to the outline of the symbol.
    pub(crate) fn stub(&self, port: Anchor) -> Option<[geom::Point; 2]> {
        self.figure_in(self.rect)?.stub(port)
    }

    /// Returns the texts of the symbol, with the name `param` that the block reads
    /// where it has room beside `taken`.
    pub(crate) fn labels(
        &self,
        block: &BlockOf<'_, GraphDiagram<'_>>,
        param: Option<&str>,
        taken: &[Rect],
    ) -> Option<Labels> {
        let (symbol, figure) = (self.symbol()?, self.figure(block)?);
        let (rect, orientation) = (block.rect, self.orientation);
        Some(figure::labels(
            symbol,
            &figure,
            rect,
            orientation,
            param,
            taken,
        ))
    }

    /// Returns the areas of the drawing of the symbol, without the name of a param.
    pub(crate) fn drawn_areas(&self, block: &BlockOf<'_, GraphDiagram<'_>>) -> Vec<Rect> {
        let figure = self.figure(block).into_iter();
        let shapes = figure.flat_map(|figure| figure.drawing);
        let labels = self.labels(block, None, &[]).into_iter();
        let texts = labels.flat_map(|labels| labels.texts);
        let shapes = shapes.map(|shape| shape.bounds());
        shapes.chain(texts.map(|text| text.rect())).collect()
    }

    /// Returns the symbol of a block that has one.
    pub(crate) fn symbol(&self) -> Option<&'a Symbol> {
        match self.item {
            Item::Block(_, interface) => interface.symbol(),
            Item::Note(_) | Item::Inport | Item::Label(_) | Item::Tag(_) | Item::Outport => None,
        }
    }

    /// Returns whether a port is the free input of a list that needs no further input.
    pub(crate) fn is_spare_input(&self, port: PortId<'_>) -> bool {
        match (self.item, port) {
            (Item::Block(block, interface), PortId::Input(input)) => {
                interface.is_spare_input(block, input)
            }
            _ => false,
        }
    }

    /// Returns the sign of a port, empty for one without; `None` for a node without a
    /// symbol.
    fn sign(&self, port: PortId<'_>) -> Option<&'a str> {
        let Item::Block(_, interface) = self.item else {
            return None;
        };
        interface.symbol()?;
        let port = match port {
            PortId::Input(name) => interface.symbol_port(name),
            PortId::Output(_) => None,
        };
        Some(port.and_then(symbol::Port::sign).unwrap_or_default())
    }

    fn name(&self) -> &'a str {
        match (self.id, self.item) {
            (_, Item::Note(note)) => &note.text,
            // A tag shows the name of its label.
            (_, Item::Label(label) | Item::Tag(label)) => label.name(),
            (NodeId::Inport(name) | NodeId::Block(name) | NodeId::Outport(name), _) => name,
            (NodeId::Note(_) | NodeId::Label(_) | NodeId::Tag { .. }, _) => "",
        }
    }
}

impl<'a> Diagram for GraphDiagram<'a> {
    type BlockId = NodeId<'a>;
    type PortId = PortId<'a>;
    type WireId = WireId<'a>;
    type PortType = ();

    fn blocks(&self) -> impl Iterator<Item = BlockOf<'_, Self>> {
        self.nodes.iter().map(|node| {
            let block = node.outlined();
            let body = self.body(node, &block);
            block.with_text_areas(text_areas(&body.beside, body.sign.as_ref()))
        })
    }

    fn wires(&self) -> impl Iterator<Item = WireOf<'_, Self>> {
        let blocks = self.graph.blocks.iter();
        let inputs = blocks.flat_map(|block| block.inputs.iter().map(move |input| (block, input)));
        let inputs = inputs.filter_map(|(block, input)| wire_of_input(self.graph, block, input));
        let outports = self.graph.outports.iter().filter_map(|port| {
            let target = Endpoint::new(NodeId::Outport(port.name()), PortId::Input(port.name()));
            let source = start(self.graph, &port.from.as_ref()?.value);
            Some(geom::Wire::new(target, source, target, Route::Automatic))
        });
        let labels = self.graph.labels.iter().filter_map(|label| {
            let name = label.name();
            let target = Endpoint::new(NodeId::Label(name), PortId::Input(name));
            let wire = label.source.as_ref()?;
            let source = start(self.graph, &wire.from.value);
            Some(geom::Wire::new(target, source, target, route(&wire.via)))
        });
        inputs.chain(outports).chain(labels)
    }

    /// Allows nothing: a drawing takes no new wires.
    fn can_connect(
        &self,
        _source: PortRefOf<'_, Self>,
        _target: PortRefOf<'_, Self>,
        _replaced: Option<&Self::WireId>,
    ) -> CanConnect {
        CanConnect::No
    }
}

/// Returns the wire to an input.
fn wire_of_input<'a>(
    graph: &'a Graph,
    block: &'a Block,
    input: &'a Input,
) -> Option<geom::Wire<'a, WireId<'a>, NodeId<'a>, PortId<'a>>> {
    let Source::Wire { from, via, .. } = &input.source else {
        return None;
    };
    let target = Endpoint::new(NodeId::Block(block.name()), PortId::Input(input.name()));
    let source = start(graph, &from.value);
    Some(geom::Wire::new(target, source, target, route(via)))
}

fn route(via: &[Point]) -> Route<'static> {
    Route::from_bends(via.iter().copied().map(point).collect::<Vec<_>>())
}

/// Returns the port at which a wire starts: the one of the tag, or of the output, that
/// it names.
fn start<'a>(graph: &'a Graph, from: &'a WireReference) -> Endpoint<NodeId<'a>, PortId<'a>> {
    match from {
        WireReference::Output { block, output } if graph.label_of(from).is_some() => {
            let (label, tag) = (block.as_str(), output.as_str());
            Endpoint::new(NodeId::Tag { label, tag }, PortId::Output(tag))
        }
        WireReference::Inport(name) => Endpoint::new(NodeId::Inport(name), PortId::Output(name)),
        WireReference::Output { block, output } => {
            Endpoint::new(NodeId::Block(block), PortId::Output(output))
        }
    }
}

/// Returns the lines of a note.
pub(crate) fn note_lines(note: &Note) -> Vec<Line> {
    let lines = note.text.lines();
    lines.map(|line| Line::new(line, FONT)).collect()
}

/// Returns the place of a port along its side as a fraction of the length. The
/// port that the widget computes from it is within the precision of `f32` at
/// the same place.
fn offset(rectangle: &Rectangle, port: &crate::Port) -> f32 {
    let Point { x, y } = rectangle.position;
    let (place, start, length) = match port.side {
        Side::Left | Side::Right => (port.position.y, y, rectangle.size.height()),
        Side::Top | Side::Bottom => (port.position.x, x, rectangle.size.width()),
    };
    ((f64::from(place) - f64::from(start)) / f64::from(length)) as f32
}

fn point(point: Point) -> geom::Point {
    geom::Point::new(point.x as f32, point.y as f32)
}

fn side(side: Side) -> geom::Side {
    match side {
        Side::Left => geom::Side::Left,
        Side::Right => geom::Side::Right,
        Side::Top => geom::Side::Top,
        Side::Bottom => geom::Side::Bottom,
    }
}

fn orientation(orientation: Orientation) -> geom::Orientation {
    match orientation {
        Orientation::Right => geom::Orientation::Right,
        Orientation::Left => geom::Orientation::Left,
        Orientation::Up => geom::Orientation::Up,
        Orientation::Down => geom::Orientation::Down,
    }
}
