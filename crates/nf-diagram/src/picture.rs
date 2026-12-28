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

//! Drawing of a graph that owns its content.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use egui_flowgraph::geom::{
    Anchor, BlockOf, Diagram, Endpoint, Orientation, Point, Port, PortNames, PortRefOf, Rect,
    Route, Scene, Vec2, WireOf,
};
use nf_app::{Revisions, Scope, Snapshot};
use nf_core::catalog::LinkType;
use nf_core::catalog::symbol::Symbol;
use nf_core::model::{self, Graph, WireReference};
use nf_layout::{
    Annotations, Body, Connections, DangerSign, Figure, GraphDiagram, LegendEntry, Mark, NodeId,
    Outline, PlacedMark, ScheduleMark, ScheduleStyle, Text, place_marks,
};

use crate::edit::reference;
use crate::quantity::{self, WireQuantity};

/// Item of a graph that has a place.
///
/// The ids are owned, since the widget keeps them between frames while an edit
/// replaces the graph.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ItemId {
    /// Index in the notes of the graph. A [`Canvas`](crate::Canvas) forgets it when
    /// another note takes the place.
    Note(usize),
    Inport(Arc<str>),
    Block(Arc<str>),
    Outport(Arc<str>),
}

/// Port of an item.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PortId {
    Input(Arc<str>),
    Output(Arc<str>),
}

/// A wire is identified by the input that it feeds.
pub type WireId = Endpoint<ItemId, PortId>;

impl ItemId {
    /// Returns the item of a node; `None` for a label or a tag, which a picture leaves
    /// out.
    pub(crate) fn of(id: NodeId<'_>) -> Option<Self> {
        match id {
            NodeId::Note(index) => Some(Self::Note(index)),
            NodeId::Inport(name) => Some(Self::Inport(name.into())),
            NodeId::Label(_) | NodeId::Tag { .. } => None,
            NodeId::Block(name) => Some(Self::Block(name.into())),
            NodeId::Outport(name) => Some(Self::Outport(name.into())),
        }
    }
}

impl From<nf_layout::PortId<'_>> for PortId {
    fn from(id: nf_layout::PortId<'_>) -> Self {
        match id {
            nf_layout::PortId::Input(name) => Self::Input(name.into()),
            nf_layout::PortId::Output(name) => Self::Output(name.into()),
        }
    }
}

/// Smallest width and height that a drag of a corner gives a block.
const MIN_SIZE: Vec2 = Vec2::new(40.0, 20.0);

/// Graph with everything that a frame draws, computed once per change of the
/// graph or of the values of the compiler.
///
/// It keeps the state of the project that it shows. An edit that the user makes in
/// the picture names the revisions of this state, so it fails once the files have
/// others.
#[derive(Debug)]
pub struct Picture {
    project: Snapshot,
    /// Project path of the graph.
    path: String,
    revisions: Revisions,
    /// Check of new wires, computed for the first drag of a wire.
    connections: OnceLock<Option<Connections>>,
    /// In drawing order.
    pub(crate) blocks: Vec<Block>,
    wires: Vec<Wire>,
    legend: Vec<LegendEntry>,
    pub(crate) blocks_by_id: HashMap<ItemId, usize>,
    wires_by_id: HashMap<WireId, usize>,
}

/// Item of a [`Picture`]. The places of its parts belong to `rect`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    pub(crate) id: ItemId,
    /// Name of the item, or the text of a note.
    pub(crate) name: String,
    /// Place in the file.
    pub(crate) position: model::Point,
    pub(crate) rect: Rect,
    orientation: Orientation,
    pub(crate) ports: Vec<Port<'static, PortId, ()>>,
    port_names: PortNames,
    pub(crate) outline: Outline,
    pub(crate) title: String,
    pub(crate) schedules: Schedules,
    pub(crate) inside: Vec<Text>,
    pub(crate) beside: Vec<Text>,
    /// Sign of a dangerous block.
    pub(crate) sign: Option<DangerSign>,
    /// Stage of a block of the top graph; `None` when the project has one stage only.
    pub(crate) stage: Option<String>,
}

/// What shows the schedules of an item.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Schedules {
    /// Empty for an item without a schedule.
    Stripe(Vec<StripePart>),
    /// Dot beside a symbol.
    Dot {
        schedule: String,
        style: ScheduleStyle,
        center: Point,
        area: Rect,
    },
}

/// Part of a stripe that belongs to one schedule.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StripePart {
    pub(crate) schedule: String,
    pub(crate) style: ScheduleStyle,
    pub(crate) rect: Rect,
}

/// Wire of a [`Picture`].
#[derive(Debug, Clone, PartialEq)]
struct Wire {
    id: WireId,
    source: Endpoint<ItemId, PortId>,
    /// Corner points of the file; empty for an automatic route.
    bends: Vec<Point>,
    marks: Vec<Mark>,
    /// Symbols at the input, while its block is in its place.
    placed: Vec<PlacedMark>,
    quantity: WireQuantity,
    /// The wire carries a permit.
    is_arming: bool,
}

impl From<ScheduleMark<'_>> for Schedules {
    fn from(mark: ScheduleMark<'_>) -> Self {
        match mark {
            ScheduleMark::Stripe(parts) => {
                let parts = parts.into_iter().map(|part| StripePart {
                    schedule: part.schedule.to_owned(),
                    style: part.style,
                    rect: part.rect,
                });
                Self::Stripe(parts.collect())
            }
            ScheduleMark::Dot(dot) => Self::Dot {
                schedule: dot.schedule.to_owned(),
                style: dot.style,
                center: dot.center,
                area: dot.rect(),
            },
        }
    }
}

impl Schedules {
    /// Returns the schedule whose mark is at `point`.
    pub(crate) fn at(&self, point: Point) -> Option<&str> {
        // The marks are too thin or too small to hit without a margin.
        let is_at = |area: &Rect| area.expanded(2.0).contains(point);
        match self {
            Self::Stripe(parts) => {
                let mut parts = parts.iter();
                let part = parts.find(|part| is_at(&part.rect));
                part.map(|part| part.schedule.as_str())
            }
            Self::Dot { schedule, area, .. } => is_at(area).then_some(schedule),
        }
    }
}

impl Block {
    /// Takes an item of a diagram, without a stage; `None` for a label or a tag.
    pub(crate) fn new(
        block: BlockOf<'_, GraphDiagram<'_>>,
        body: Body<'_>,
        position: model::Point,
    ) -> Option<Self> {
        Some(Self {
            id: ItemId::of(block.id)?,
            name: block.name.into_owned(),
            position,
            rect: block.rect,
            orientation: block.orientation,
            ports: block.ports.into_iter().map(owned_port).collect(),
            port_names: block.port_names,
            outline: body.outline,
            title: body.title,
            schedules: body.schedules.into(),
            inside: body.inside,
            beside: body.beside,
            sign: body.sign,
            stage: None,
        })
    }

    /// Returns the item as the widget reads it.
    pub(crate) fn drawn(&self) -> egui_flowgraph::geom::Block<'_, ItemId, PortId, ()> {
        let ports = self.ports.iter().map(|port| Port {
            id: port.id.clone(),
            name: port.name.as_ref().into(),
            text: port.text.as_deref().map(Into::into),
            ..*port
        });
        let (id, name) = (self.id.clone(), self.name.as_str());
        egui_flowgraph::geom::Block::new(id, name, self.rect, self.orientation, ports)
            .with_port_names(self.port_names)
    }

    /// Returns the shape of the symbol; `None` for an item without one.
    pub(crate) fn figure(&self) -> Option<&Figure> {
        match &self.outline {
            Outline::Symbol(figure) => Some(figure),
            Outline::Note
            | Outline::Interface
            | Outline::Module
            | Outline::Graph
            | Outline::Unknown
            | Outline::Flag(_) => None,
        }
    }

    /// Returns the line that continues a wire from the port `port` to the outline of
    /// the symbol. `at` is the place of the port, which moves with a dragged block.
    pub(crate) fn stub(&self, port: &PortId, at: Anchor) -> Option<[Point; 2]> {
        let figure = self.figure()?;
        let port = self.ports.iter().find(|own| own.id == *port)?;
        let own = Anchor {
            position: self.rect.point_on_side(at.side, port.offset),
            side: at.side,
        };
        let moved = at.position - own.position;
        Some(figure.stub(own)?.map(|point| point + moved))
    }

    /// Returns the name of a port that shows a sign or nothing in its place.
    pub(crate) fn hidden_name(&self, port: &PortId) -> Option<&str> {
        let port = self.ports.iter().find(|own| own.id == *port)?;
        port.text.is_some().then_some(&port.name)
    }
}

impl Picture {
    /// Draws the graph at a project path; `None` when the project has none there.
    pub fn new(project: &Snapshot, path: &str, annotations: &Annotations) -> Option<Self> {
        let scope = Scope {
            root: path,
            instance: "",
        };
        Self::in_scope(project, path, scope, annotations)
    }

    /// Draws the graph with the values that params have in some of its instances, while
    /// [`new`](Self::new) stands for all.
    pub fn in_scope(
        project: &Snapshot,
        path: &str,
        scope: Scope<'_>,
        annotations: &Annotations,
    ) -> Option<Self> {
        let diagram = project.diagram_in(path, scope)?;
        Some(Self::of(&diagram, project, path, annotations))
    }

    fn of(
        diagram: &GraphDiagram<'_>,
        project: &Snapshot,
        path: &str,
        annotations: &Annotations,
    ) -> Self {
        let positions = positions(diagram.graph());
        let stages = stages(project, path);
        let items = diagram.blocks().zip(diagram.bodies());
        // The places are those of the shown items.
        let items = items.filter(|(block, _)| ItemId::of(block.id).is_some());
        let blocks = items
            .zip(positions)
            .filter_map(|((block, body), position)| {
                let stage = match block.id {
                    NodeId::Block(name) => stages.get(name).map(|stage| (*stage).to_owned()),
                    _ => None,
                };
                Some(Block {
                    stage,
                    ..Block::new(block, body, position)?
                })
            });
        let blocks: Vec<Block> = blocks.collect();
        let scene = Scene::new(diagram);
        // An output has one quantity, also at an outport, which has no input.
        let mut of_sources: HashMap<WireId, BTreeSet<String>> = HashMap::new();
        for wire in diagram.wires() {
            let start = start(diagram.graph(), wire.source);
            if let Some((texts, start)) = annotations.quantities_of(&wire.id).zip(start) {
                let found = of_sources.entry(start).or_default();
                found.extend(texts.iter().cloned());
            }
        }
        let wires = diagram.wires().filter_map(|wire| {
            let id = owned_end(wire.id)?;
            let source = start(diagram.graph(), wire.source)?;
            let is_arming = diagram.is_arming(&wire);
            let marks: Vec<Mark> = annotations.marks_of(&wire.id).cloned().collect();
            let placed = match scene.anchor(&wire.target) {
                Ok(anchor) => place_marks(anchor, &marks),
                Err(_) => Vec::new(),
            };
            let quantities = annotations.quantities_of(&wire.id);
            let quantities = quantities.or_else(|| of_sources.get(&source));
            let quantities = quantities.unwrap_or(const { &BTreeSet::new() });
            let link_type = || quantity::type_of(project, path, &source, &id);
            let quantity = WireQuantity::new(quantities, link_type);
            Some(Wire {
                id,
                source,
                bends: match (&wire.route, wire.source.block) {
                    // The bends lead from the tag, not from the source of the label.
                    (Route::Automatic, _) | (_, NodeId::Tag { .. }) => Vec::new(),
                    (Route::Manual(bends), _) => bends.points().to_vec(),
                },
                marks,
                placed,
                quantity,
                is_arming,
            })
        });
        let wires: Vec<Wire> = wires.collect();
        let blocks_by_id = blocks.iter().enumerate();
        let wires_by_id = wires.iter().enumerate();
        Self {
            project: project.clone(),
            path: path.to_owned(),
            revisions: project.revisions(path),
            connections: OnceLock::new(),
            blocks_by_id: blocks_by_id.map(|(i, b)| (b.id.clone(), i)).collect(),
            wires_by_id: wires_by_id.map(|(i, w)| (w.id.clone(), i)).collect(),
            blocks,
            wires,
            legend: diagram.legend(annotations),
        }
    }

    /// Returns the state of the project that the picture shows.
    pub fn project(&self) -> &Snapshot {
        &self.project
    }

    /// Returns the project path of the graph.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns the files that an edit in the picture depends on.
    pub fn revisions(&self) -> &Revisions {
        &self.revisions
    }

    /// Returns the content of the graph.
    pub fn graph(&self) -> Option<&Graph> {
        self.project.graph(&self.path).map(|(_, graph)| graph)
    }

    /// Returns the symbol of a block; `None` for a rectangle.
    pub(crate) fn symbol(&self, block: &str) -> Option<&Symbol> {
        let block = self.graph()?.blocks.get(block)?;
        self.project().project().catalog().symbol_of(block)
    }

    /// Returns the start and the bends of a wire.
    pub(crate) fn wire(&self, id: &WireId) -> Option<(&WireId, &[Point])> {
        let wire = &self.wires[*self.wires_by_id.get(id)?];
        Some((&wire.source, &wire.bends))
    }

    /// Returns the wires, each with its start.
    pub(crate) fn wires(&self) -> impl Iterator<Item = (&WireId, &WireId)> {
        self.wires.iter().map(|wire| (&wire.id, &wire.source))
    }

    /// Returns the start of the wire that feeds a port.
    pub fn source(&self, target: &WireId) -> Option<&WireId> {
        self.wire(target).map(|(source, _)| source)
    }

    /// Returns what the compiler has found about the quantity of a wire.
    pub fn quantity(&self, wire: &WireId) -> Option<&WireQuantity> {
        Some(&self.wires[*self.wires_by_id.get(wire)?].quantity)
    }

    /// Returns the type of a wire that carries a vector; `None` for another wire.
    pub fn vector(&self, wire: &WireId) -> Option<LinkType> {
        let source = self.source(wire)?;
        let link_type = quantity::type_of(&self.project, &self.path, source, wire);
        link_type.filter(|link_type| link_type.size().is_some())
    }

    /// Returns whether a wire carries a permit.
    pub fn is_arming(&self, wire: &WireId) -> bool {
        let index = self.wires_by_id.get(wire);
        index.is_some_and(|index| self.wires[*index].is_arming)
    }

    /// Returns what a wire of the graph can start at, in the order of the items.
    pub fn starts(&self) -> impl Iterator<Item = WireReference> {
        self.blocks.iter().flat_map(|block| {
            let ports = block.ports.iter();
            ports.filter_map(|port| reference(&Endpoint::new(block.id.clone(), port.id.clone())))
        })
    }

    /// Returns whether the graph has an item.
    pub fn has(&self, id: &ItemId) -> bool {
        self.blocks_by_id.contains_key(id)
    }

    pub(crate) fn rects(&self) -> impl Iterator<Item = Rect> {
        self.blocks.iter().map(|block| block.rect)
    }

    pub(crate) fn block(&self, id: &ItemId) -> Option<&Block> {
        self.blocks.get(*self.blocks_by_id.get(id)?)
    }

    pub(crate) fn legend(&self) -> &[LegendEntry] {
        &self.legend
    }

    /// Returns the marks of a wire, sorted by kind.
    pub fn marks(&self, wire: &WireId) -> &[Mark] {
        let wire = self.wires_by_id.get(wire).map(|index| &self.wires[*index]);
        wire.map_or(&[], |wire| &wire.marks)
    }

    /// Returns the symbols on the wires at their places in the file.
    pub(crate) fn placed_marks(&self) -> impl Iterator<Item = &PlacedMark> {
        self.wires.iter().flat_map(|wire| &wire.placed)
    }

    /// Returns whether both pictures show the same files with the same items at the
    /// same places. The values of the compiler can differ.
    pub(crate) fn has_same_items(&self, other: &Self) -> bool {
        self.revisions == other.revisions && self.has_same_drawing(other)
    }

    /// Returns whether both pictures have the same items at the same places. The
    /// files can differ in what the drawing does not show.
    pub(crate) fn has_same_drawing(&self, other: &Self) -> bool {
        if self.path != other.path {
            return false;
        }
        // A catalog has no revision here, and gives the ports of the modules.
        let block = |block: &Block| {
            let ports = block.ports.iter();
            let ports = ports.map(|p| (p.id.clone(), p.side, p.offset));
            let ports: Vec<_> = ports.collect();
            (block.rect, block.orientation, block.position, ports)
        };
        let blocks = self.blocks.iter().zip(&other.blocks);
        let wires = self.wires.iter().zip(&other.wires);
        self.blocks.len() == other.blocks.len()
            && self.wires.len() == other.wires.len()
            && blocks
                .into_iter()
                .all(|(a, b)| a.id == b.id && a.name == b.name && block(a) == block(b))
            && wires
                .into_iter()
                .all(|(a, b)| a.id == b.id && a.source == b.source && a.bends == b.bends)
    }
}

/// Returns the stages of the blocks of the graph at `path`, if it is the top graph and
/// there is more than one stage.
fn stages<'a>(project: &'a Snapshot, path: &str) -> HashMap<&'a str, &'a str> {
    let stages = project.stages();
    if path != project.project().top().path() || stages.len() == 1 {
        return HashMap::new();
    }
    // The first of two stages that name a block has it, as in the compiler.
    let blocks = stages.iter().rev().flat_map(|stage| {
        let blocks = stage.blocks.iter();
        blocks.map(|block| (block.as_str(), stage.name.as_str()))
    });
    blocks.collect()
}

/// Returns the places of the items in the order of the diagram.
fn positions(graph: &Graph) -> impl Iterator<Item = model::Point> {
    let notes = graph.notes.iter().map(|note| note.position);
    let inports = graph.inports.iter().map(|port| port.position);
    let blocks = graph.blocks.iter().map(|block| block.position);
    let outports = graph.outports.iter().map(|port| port.position);
    notes.chain(inports).chain(blocks).chain(outports)
}

fn owned_port(port: Port<'_, nf_layout::PortId<'_>, ()>) -> Port<'static, PortId, ()> {
    Port {
        id: port.id.into(),
        name: port.name.into_owned().into(),
        text: port.text.map(|text| text.into_owned().into()),
        direction: port.direction,
        side: port.side,
        offset: port.offset,
        port_type: (),
    }
}

/// Returns an end with the names of the picture, for `nf-layout`.
fn borrowed_end(end: &WireId) -> nf_layout::WireId<'_> {
    let block = match &end.block {
        ItemId::Note(index) => NodeId::Note(*index),
        ItemId::Inport(name) => NodeId::Inport(name),
        ItemId::Block(name) => NodeId::Block(name),
        ItemId::Outport(name) => NodeId::Outport(name),
    };
    let port = match &end.port {
        PortId::Input(name) => nf_layout::PortId::Input(name),
        PortId::Output(name) => nf_layout::PortId::Output(name),
    };
    Endpoint::new(block, port)
}

/// Returns an end with owned names; `None` for one at a label or a tag.
fn owned_end(end: nf_layout::WireId<'_>) -> Option<WireId> {
    Some(Endpoint::new(ItemId::of(end.block)?, end.port.into()))
}

/// Returns the start of a direct wire, which is the source of the label for one from a
/// tag. The tag of a label without a source stands for an unknown output.
fn start(graph: &Graph, source: nf_layout::WireId<'_>) -> Option<WireId> {
    let NodeId::Tag { label, tag } = source.block else {
        return owned_end(source);
    };
    let output = |block: &str, output: &str| {
        Endpoint::new(ItemId::Block(block.into()), PortId::Output(output.into()))
    };
    let from = graph.labels.get(label)?.source.as_ref();
    Some(match from.map(|source| &source.from.value) {
        Some(WireReference::Inport(name)) => {
            let name: Arc<str> = name.as_str().into();
            Endpoint::new(ItemId::Inport(name.clone()), PortId::Output(name))
        }
        Some(WireReference::Output {
            block,
            output: port,
        }) => output(block, port),
        None => output(label, tag),
    })
}

impl Diagram for Picture {
    type BlockId = ItemId;
    type PortId = PortId;
    type WireId = WireId;
    type PortType = ();

    fn blocks(&self) -> impl Iterator<Item = BlockOf<'_, Self>> {
        self.blocks.iter().map(Block::drawn)
    }

    fn wires(&self) -> impl Iterator<Item = WireOf<'_, Self>> {
        self.wires.iter().map(|wire| {
            let route = Route::from_bends(&wire.bends[..]);
            let (id, source) = (wire.id.clone(), wire.source.clone());
            let drawn = egui_flowgraph::geom::Wire::new(id.clone(), source, id, route);
            match (&wire.id.block, wire.quantity.label()) {
                (ItemId::Block(_), Some(quantity)) => drawn.with_label(quantity),
                // The label of a wire to an outport stands at the other wires of its source.
                _ => drawn,
            }
        })
    }

    /// Follows the compiler: a wire that would add an error is not allowed.
    fn can_connect(
        &self,
        source: PortRefOf<'_, Self>,
        target: PortRefOf<'_, Self>,
        replaced: Option<&Self::WireId>,
    ) -> bool {
        let compute = || self.project.connections(&self.path);
        let connections = self.connections.get_or_init(compute).as_ref();
        connections.is_some_and(|connections| {
            connections.can_connect(
                borrowed_end(&source.endpoint()),
                borrowed_end(&target.endpoint()),
                replaced.map(borrowed_end),
            )
        })
    }

    /// Allows another size for blocks without a symbol, which has its own. The other
    /// items have none in the file.
    fn min_size(&self, block: &BlockOf<'_, Self>) -> Option<Vec2> {
        let own = self.block(&block.id)?;
        let is_free = matches!(own.id, ItemId::Block(_)) && own.figure().is_none();
        is_free.then_some(MIN_SIZE)
    }
}
