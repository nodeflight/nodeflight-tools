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

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use egui_flowgraph::geom::{
    Anchor, BlockOf, CanConnect, Diagram, Endpoint, Orientation, Point, Port, PortNames, PortRefOf,
    Rect, Route, Scene, Vec2, WireOf,
};
use nf_app::{Faults, GraphItem, Revisions, Scope, Snapshot};
use nf_core::catalog::LinkType;
use nf_core::catalog::symbol::Symbol;
use nf_core::compile::{Span, WireTarget};
use nf_core::model::{self, Graph, WireReference};
use nf_layout::{
    Annotations, Body, Connections, DangerSign, Figure, GraphDiagram, LegendEntry, Mark, NodeId,
    Outline, PlacedMark, ScheduleMark, ScheduleStyle, Text, place_marks, text_areas,
};

use crate::edit::reference;
use crate::fault::FaultMark;
use crate::paint;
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
    Label(Arc<str>),
    /// Tag of a label. Its drawing shows the name of the label.
    Tag {
        label: Arc<str>,
        tag: Arc<str>,
    },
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

impl From<NodeId<'_>> for ItemId {
    fn from(id: NodeId<'_>) -> Self {
        match id {
            NodeId::Note(index) => Self::Note(index),
            NodeId::Inport(name) => Self::Inport(name.into()),
            NodeId::Label(name) => Self::Label(name.into()),
            NodeId::Tag { label, tag } => Self::Tag {
                label: label.into(),
                tag: tag.into(),
            },
            NodeId::Block(name) => Self::Block(name.into()),
            NodeId::Outport(name) => Self::Outport(name.into()),
        }
    }
}

impl ItemId {
    /// Returns the name of the label that the item belongs to; `None` for another item
    /// than a label or a tag.
    pub fn label(&self) -> Option<&Arc<str>> {
        match self {
            Self::Label(label) | Self::Tag { label, .. } => Some(label),
            Self::Note(_) | Self::Inport(_) | Self::Block(_) | Self::Outport(_) => None,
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
    /// Name of the item, or the text of a note. A tag has the name of its label.
    pub(crate) name: String,
    /// Place in the file.
    pub(crate) position: model::Point,
    pub(crate) rect: Rect,
    pub(crate) orientation: Orientation,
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
    /// Mark of a block with errors or warnings, or of an outport with errors.
    pub(crate) fault: Option<FaultMark>,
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
    /// Range of the values in all instances, where it is known.
    range: Option<Span>,
    /// The wire carries a permit.
    is_arming: bool,
    /// Errors of the input, the outport or the label that the wire feeds.
    fault: Option<String>,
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
    /// Takes an item of a diagram, without a stage.
    pub(crate) fn new(
        block: BlockOf<'_, GraphDiagram<'_>>,
        body: Body<'_>,
        position: model::Point,
    ) -> Self {
        Self {
            id: block.id.into(),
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
            fault: None,
        }
    }

    /// Returns the areas outside the item that wires keep clear of. The name of the stage
    /// and the mark of a fault are not among them: the export has neither, and its wires
    /// take the same routes.
    fn text_areas(&self) -> Vec<Rect> {
        text_areas(&self.beside, self.sign.as_ref())
    }

    /// Returns how far the widget has moved the texts beside the item, if it has any, and
    /// then its sign. `areas` are those of the item as the widget shows it.
    pub(crate) fn offsets_beside(&self, areas: &[Rect]) -> impl Iterator<Item = Vec2> {
        let own = self.text_areas().into_iter().zip(areas);
        own.map(|(own, area)| area.min() - own.min())
    }

    /// Returns the areas of the texts and signs beside the item.
    fn surroundings(&self) -> Vec<Rect> {
        let mut areas = self.text_areas();
        areas.extend(
            self.stage
                .as_deref()
                .map(|name| paint::stage_area(name, self.rect)),
        );
        if let Schedules::Dot { area, .. } = &self.schedules {
            areas.push(*area);
        }
        areas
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
        let block = egui_flowgraph::geom::Block::new(id, name, self.rect, self.orientation, ports)
            .with_port_names(self.port_names)
            .with_text_areas(self.text_areas());
        // The only port of a flag is in the middle of its side, beside the grid when the
        // corner is on it.
        match (&self.id, self.ports.first()) {
            (ItemId::Label(_) | ItemId::Tag { .. }, Some(port)) => {
                block.with_snap_port(port.id.clone())
            }
            // The size follows the text and is no multiple of the grid.
            (ItemId::Note(_), _) => block.with_corner_on_grid(),
            _ => block,
        }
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

    /// Returns the name of a port that shows a sign or nothing in its place, or a part of
    /// the name if `is_shortened`.
    pub(crate) fn hidden_name(&self, port: &PortId, is_shortened: bool) -> Option<&str> {
        let port = self.ports.iter().find(|own| own.id == *port)?;
        (is_shortened || port.text.is_some()).then_some(&port.name)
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
        // A scene computes the areas of the texts, so all parts share one.
        let scene = Scene::new(diagram);
        let items = scene.blocks().iter().zip(diagram.bodies()).zip(positions);
        let blocks = items.map(|((block, body), position)| {
            let stage = match block.id {
                NodeId::Block(name) => stages.get(name).map(|stage| (*stage).to_owned()),
                _ => None,
            };
            Block {
                stage,
                ..Block::new(block.clone(), body, position)
            }
        });
        let blocks: Vec<Block> = blocks.collect();
        // An output has one quantity and one range, also at a label, which the compiler does
        // not know.
        let mut of_sources: HashMap<WireId, BTreeSet<String>> = HashMap::new();
        let mut ranges: HashMap<WireId, Span> = HashMap::new();
        for wire in diagram.wires() {
            if let Some(range) = annotations.range_of(&wire.id) {
                ranges.insert(direct(diagram.graph(), wire.source), range);
            }
            if let Some(texts) = annotations.quantities_of(&wire.id) {
                let start = direct(diagram.graph(), wire.source);
                let found = of_sources.entry(start).or_default();
                found.extend(texts.iter().cloned());
            }
        }
        let wires = diagram.wires().map(|wire| {
            let id = owned_end(wire.id);
            let start = direct(diagram.graph(), wire.source);
            let is_arming = diagram.is_arming(&wire);
            let marks: Vec<Mark> = annotations.marks_of(&wire.id).cloned().collect();
            let placed = match scene.anchor(&wire.target) {
                Ok(anchor) => place_marks(anchor, &marks),
                Err(_) => Vec::new(),
            };
            let quantities = annotations.quantities_of(&wire.id);
            let quantities = quantities.or_else(|| of_sources.get(&start));
            let quantities = quantities.unwrap_or(const { &BTreeSet::new() });
            let link_type = || quantity::type_of(project, path, &start, &id);
            let quantity = WireQuantity::new(quantities, link_type);
            let range = annotations.range_of(&wire.id);
            let range = range.or_else(|| ranges.get(&start).copied());
            Wire {
                id,
                source: owned_end(wire.source),
                bends: match &wire.route {
                    Route::Automatic => Vec::new(),
                    Route::Manual(bends) => bends.points().to_vec(),
                },
                marks,
                placed,
                quantity,
                range,
                is_arming,
                fault: None,
            }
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
            legend: diagram.legend(&scene, annotations),
        }
    }

    /// Marks the blocks that have errors, warnings or notes, and the outports and the wires
    /// that have errors.
    #[must_use]
    pub fn with_faults(mut self, faults: &Faults) -> Self {
        let of_outport = |name: &str| {
            let mut ends = faults.ends(&self.path).iter();
            let is_own =
                |item: &GraphItem| matches!(item, GraphItem::Outport(own) if own.as_str() == name);
            ends.find(|(item, _)| is_own(item)).map(|(_, fault)| fault)
        };
        for block in &mut self.blocks {
            let fault = match &block.id {
                ItemId::Block(name) => faults.of(&self.path, name),
                ItemId::Outport(name) => of_outport(name),
                ItemId::Note(_) | ItemId::Inport(_) | ItemId::Label(_) | ItemId::Tag { .. } => None,
            };
            block.fault = fault.map(|fault| {
                let others = block.surroundings();
                FaultMark::place(fault.severity(), fault.text(), block.rect, &others)
            });
        }
        for (item, fault) in faults.ends(&self.path) {
            let index = wire_end(item).and_then(|end| self.wires_by_id.get(&end));
            if let Some(index) = index {
                self.wires[*index].fault = Some(fault.text());
            }
        }
        self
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

    /// Returns the wires, each with its start and with the name of this in the file.
    pub fn wire_starts(&self) -> impl Iterator<Item = (&WireId, &WireId, WireReference)> {
        let wires = self.wires();
        wires.filter_map(|(wire, start)| Some((wire, start, reference(start)?)))
    }

    /// Returns the start of the wire that feeds a port.
    pub fn source(&self, target: &WireId) -> Option<&WireId> {
        self.wire(target).map(|(source, _)| source)
    }

    /// Returns whether the graph shows a wire: both of its ends exist.
    pub fn is_drawn(&self, wire: &WireId) -> bool {
        let has_end = |end: &WireId| {
            let block = self.block(&end.block);
            block.is_some_and(|block| block.ports.iter().any(|port| port.id == end.port))
        };
        self.source(wire).is_some_and(has_end) && has_end(wire)
    }

    /// Returns what the compiler has found about the quantity of a wire.
    pub fn quantity(&self, wire: &WireId) -> Option<&WireQuantity> {
        Some(&self.wires[*self.wires_by_id.get(wire)?].quantity)
    }

    /// Returns the range of the values of a wire over all instances of the graph, where the
    /// compiler knows it.
    pub fn range(&self, wire: &WireId) -> Option<Span> {
        self.wires[*self.wires_by_id.get(wire)?].range
    }

    /// Returns the type of a wire; `None` when no known module gives it.
    pub fn link_type(&self, wire: &WireId) -> Option<LinkType> {
        let source = direct(self.graph()?, borrowed_end(self.source(wire)?));
        quantity::type_of(&self.project, &self.path, &source, wire)
    }

    /// Returns the type of the wires that start at an output or an inport; `None` when no known
    /// module gives it.
    pub(crate) fn start_type(&self, start: &WireId) -> Option<LinkType> {
        quantity::type_of_start(&self.project, &self.path, start)
    }

    /// Returns the type of a wire that carries a vector; `None` for another wire.
    pub fn vector(&self, wire: &WireId) -> Option<LinkType> {
        let link_type = self.link_type(wire);
        link_type.filter(|link_type| link_type.size().is_some())
    }

    /// Returns the errors of a wire, a line for each; `None` for a wire without one.
    pub fn wire_fault(&self, wire: &WireId) -> Option<&str> {
        self.wires[*self.wires_by_id.get(wire)?].fault.as_deref()
    }

    /// Returns whether a wire carries a permit.
    pub fn is_arming(&self, wire: &WireId) -> bool {
        let index = self.wires_by_id.get(wire);
        index.is_some_and(|index| self.wires[*index].is_arming)
    }

    /// Returns what a wire of the graph can start at, in the order of the items. A tag
    /// is left out, which stands for the source of its label.
    pub fn starts(&self) -> impl Iterator<Item = WireReference> {
        let blocks = self.blocks.iter();
        let blocks = blocks.filter(|block| !matches!(block.id, ItemId::Tag { .. }));
        blocks.flat_map(|block| {
            let ports = block.ports.iter();
            ports.filter_map(|port| reference(&Endpoint::new(block.id.clone(), port.id.clone())))
        })
    }

    /// Returns whether a wire from a port to another one adds no error. It replaces the
    /// present wire of the target.
    pub(crate) fn can_wire(&self, source: &WireId, target: &WireId) -> bool {
        self.connections().is_some_and(|connections| {
            let answer = connections.can_connect(borrowed_end(source), borrowed_end(target), None);
            answer == CanConnect::Yes
        })
    }

    fn connections(&self) -> Option<&Connections> {
        let compute = || self.project.connections(&self.path);
        self.connections.get_or_init(compute).as_ref()
    }

    /// Returns the label that names the signal of an output or an inport.
    pub(crate) fn label_of(&self, source: &WireId) -> Option<&str> {
        let label = self.graph()?.label_from(&reference(source)?);
        label.map(model::Named::name)
    }

    /// Returns the label that names the signal of a wire, whether the wire starts at one of
    /// its tags or not.
    pub fn wire_label(&self, wire: &WireId) -> Option<&str> {
        let source = self.source(wire)?;
        let label = source.block.label().map(|label| &**label);
        label.or_else(|| self.label_of(source))
    }

    /// Returns the tags of a label that inputs or outports read, each with these.
    pub fn readers(&self, label: &str) -> Vec<(ItemId, Vec<WireTarget>)> {
        let readers = self.project.label_readers(&self.path, label).into_iter();
        let item = |tag: &str| ItemId::Tag {
            label: label.into(),
            tag: tag.into(),
        };
        readers.map(|(tag, readers)| (item(tag), readers)).collect()
    }

    /// Returns whether a port is an input that the file has without a source.
    pub(crate) fn is_open_input(&self, end: &WireId) -> bool {
        let (ItemId::Block(block), PortId::Input(input)) = (&end.block, &end.port) else {
            return false;
        };
        let block = self.graph().and_then(|graph| graph.blocks.get(block));
        let input = block.and_then(|block| block.inputs.get(input));
        input.is_some_and(|input| input.source == model::Source::Open)
    }

    /// Returns whether it is an error that an end has no wire. It follows from the files of
    /// the picture, so it is known before the next check. A label without a reader needs no
    /// source.
    pub(crate) fn lacks_source(&self, end: &WireId) -> bool {
        match (&end.block, &end.port) {
            (ItemId::Block(block), PortId::Input(input)) => {
                self.project.lacks_source(&self.path, block, input)
            }
            (ItemId::Outport(name), PortId::Input(_)) => {
                let port = self.graph().and_then(|graph| graph.outports.get(name));
                port.is_some_and(|port| port.from.is_none())
            }
            (ItemId::Label(name), PortId::Input(_)) => {
                let label = self.graph().and_then(|graph| graph.labels.get(name));
                label.is_some_and(|label| label.source.is_none()) && !self.readers(name).is_empty()
            }
            (
                ItemId::Note(_) | ItemId::Inport(_) | ItemId::Tag { .. },
                PortId::Input(_) | PortId::Output(_),
            )
            | (_, PortId::Output(_)) => false,
        }
    }

    /// Returns whether an end is the free input of a list that needs no further input.
    pub(crate) fn is_spare_input(&self, end: &WireId) -> bool {
        match (&end.block, &end.port) {
            (ItemId::Block(block), PortId::Input(input)) => {
                self.project.is_spare_input(&self.path, block, input)
            }
            _ => false,
        }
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

    /// Returns a line per peripheral that a block names, such as `pwm_out: pwm1, pin_a05`.
    /// The pins have the names of their slots when there are several.
    pub(crate) fn peripherals(&self, id: &ItemId) -> Vec<String> {
        let ItemId::Block(name) = id else {
            return Vec::new();
        };
        // Only the blocks of the top graph can have one.
        if self.path != self.project.project().top().path() {
            return Vec::new();
        }
        let named = self.project.named_peripherals(name).into_iter();
        let lines = named.filter_map(|(argument, named)| {
            let slots = named.slots().into_iter();
            let is_pin = |pin: &str| pin.starts_with("pin_") && pin != "pin_none";
            let pins: Vec<_> = slots.filter(|(_, pin)| is_pin(pin)).collect();
            let mut line = format!("{argument}: {}", named.tag()?);
            for (slot, pin) in &pins {
                line += ", ";
                if pins.len() > 1 {
                    line += slot.strip_prefix("pin_").unwrap_or(slot);
                    line += " ";
                }
                line += pin;
            }
            Some(line)
        });
        lines.collect()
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

/// Returns the places of the items in the order of the diagram. The place of a label or a
/// tag is the end of its wires.
pub(crate) fn positions(graph: &Graph) -> impl Iterator<Item = model::Point> {
    let notes = graph.notes.iter().map(|note| note.position);
    let inports = graph.inports.iter().map(|port| port.position);
    let labels = graph.labels.iter().flat_map(|label| {
        let tags = label.tags.iter().map(|tag| tag.position);
        std::iter::once(label.position).chain(tags)
    });
    let blocks = graph.blocks.iter().map(|block| block.position);
    let outports = graph.outports.iter().map(|port| port.position);
    let ports = inports.chain(labels).chain(blocks).chain(outports);
    notes.chain(ports)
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
        ItemId::Label(name) => NodeId::Label(name),
        ItemId::Tag { label, tag } => NodeId::Tag { label, tag },
        ItemId::Block(name) => NodeId::Block(name),
        ItemId::Outport(name) => NodeId::Outport(name),
    };
    let port = match &end.port {
        PortId::Input(name) => nf_layout::PortId::Input(name),
        PortId::Output(name) => nf_layout::PortId::Output(name),
    };
    Endpoint::new(block, port)
}

fn owned_end(end: nf_layout::WireId<'_>) -> WireId {
    Endpoint::new(end.block.into(), end.port.into())
}

/// Returns the start of a direct wire, which is the source of the label for one from a
/// tag. The tag of a label without a source stands for itself.
fn direct(graph: &Graph, source: nf_layout::WireId<'_>) -> WireId {
    let label = match source.block {
        NodeId::Tag { label, .. } => graph.labels.get(label),
        _ => None,
    };
    match label.and_then(|label| label.source.as_ref()) {
        Some(from) => start(&from.from.value),
        None => owned_end(source),
    }
}

/// Returns the port that a reference to an inport or to the output of a block names.
pub(crate) fn start(from: &WireReference) -> WireId {
    match from {
        WireReference::Inport(name) => {
            let name: Arc<str> = name.as_str().into();
            Endpoint::new(ItemId::Inport(name.clone()), PortId::Output(name))
        }
        WireReference::Output { block, output } => Endpoint::new(
            ItemId::Block(block.as_str().into()),
            PortId::Output(output.as_str().into()),
        ),
    }
}

/// Returns the end that a wire to an item of a graph has; `None` for an item that takes no
/// wire.
fn wire_end(item: &GraphItem) -> Option<WireId> {
    match item {
        GraphItem::Input { block, input } => {
            let (block, input) = (block.as_str().into(), input.as_str().into());
            Some(Endpoint::new(ItemId::Block(block), PortId::Input(input)))
        }
        GraphItem::Outport(name) => Some(outport_end(name)),
        GraphItem::Label(name) => Some(label_end(name)),
        GraphItem::Graph
        | GraphItem::Schedule(_)
        | GraphItem::Param(_)
        | GraphItem::Inport(_)
        | GraphItem::Tag { .. }
        | GraphItem::Block(_)
        | GraphItem::Note { .. } => None,
    }
}

/// Returns the end of the wire to an outport.
pub(crate) fn outport_end(name: &str) -> WireId {
    let name: Arc<str> = name.into();
    Endpoint::new(ItemId::Outport(name.clone()), PortId::Input(name))
}

/// Returns the end of the wires to a label.
pub(crate) fn label_end(label: &str) -> WireId {
    let name: Arc<str> = label.into();
    Endpoint::new(ItemId::Label(name.clone()), PortId::Input(name))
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
                // The quantity of a wire to an outport or a label stands at the other wires
                // of its source.
                _ => drawn,
            }
        })
    }

    /// Follows the file format: a wire that would add an error is a mismatch.
    fn can_connect(
        &self,
        source: PortRefOf<'_, Self>,
        target: PortRefOf<'_, Self>,
        replaced: Option<&Self::WireId>,
    ) -> CanConnect {
        let (source, target) = (source.endpoint(), target.endpoint());
        let replaced = replaced.map(borrowed_end);
        self.connections().map_or(CanConnect::No, |connections| {
            connections.can_connect(borrowed_end(&source), borrowed_end(&target), replaced)
        })
    }

    /// Returns what the compiler will report about the wire.
    fn mismatch_reason(
        &self,
        source: PortRefOf<'_, Self>,
        target: PortRefOf<'_, Self>,
        replaced: Option<&Self::WireId>,
    ) -> Option<Cow<'_, str>> {
        let (source, target) = (source.endpoint(), target.endpoint());
        let replaced = replaced.map(borrowed_end);
        let mismatch =
            self.connections()?
                .mismatch(borrowed_end(&source), borrowed_end(&target), replaced)?;
        Some(mismatch.to_string().into())
    }

    /// Allows another size for blocks without a symbol, which has its own. The other
    /// items have none in the file.
    fn min_size(&self, block: &BlockOf<'_, Self>) -> Option<Vec2> {
        let own = self.block(&block.id)?;
        let is_free = matches!(own.id, ItemId::Block(_)) && own.figure().is_none();
        is_free.then_some(MIN_SIZE)
    }
}
