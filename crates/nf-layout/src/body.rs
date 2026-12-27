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

//! What a drawing shows of a node beside its ports, for every kind of drawing.

use std::collections::BTreeSet;

use egui_flowgraph_geom::{
    Anchor, BlockOf, Diagram as _, Point, Rect, Scene, Side, TextAlign, Vec2, svg_port_names,
};
use nf_core::model::{Block, BlockKind, Named, Source};

use crate::annotations::{Annotations, Mark, MarkKind};
use crate::diagram::{GraphDiagram, Item, Node, note_lines};
use crate::shape::Interface;
use crate::stripe::{ScheduleStyle, StripePart, stripe};
use crate::text::{FONT, Line, SMALL_FONT, Text};

/// Distance between a block and the texts beside it.
pub(crate) const GAP: f32 = 4.0;
/// Length of the arrowhead at an input, with a gap to what follows it.
const ARROW: f32 = 10.0;
/// Distance between two marks of a wire.
const MARK_GAP: f32 = 2.0;

/// Parts of a node in a drawing, apart from its ports and their names.
#[derive(Debug, Clone, PartialEq)]
pub struct Body<'a> {
    pub outline: Outline,
    /// Description of a block: what it instantiates, and its schedules. Empty
    /// for the other nodes.
    pub title: String,
    /// Empty for a node without a schedule, as [`GraphDiagram::stripe`] returns
    /// it.
    pub stripe: Vec<StripePart<'a>>,
    /// Texts inside the rectangle of the node.
    pub inside: Vec<Text>,
    /// Texts that have no room inside. Wires can cross them.
    pub beside: Vec<Text>,
}

/// Kind of the outline of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Outline {
    /// Text without outline.
    Note,
    /// Inport or outport: rounded ends.
    Interface,
    Module,
    /// Instance of a graph: a thicker line.
    Graph,
    /// Neither the catalog nor the project has it: a dashed line.
    Unknown,
}

impl Outline {
    pub(crate) fn of(interface: Interface<'_>) -> Self {
        match interface {
            Interface::Module(_) => Self::Module,
            Interface::Graph(_) => Self::Graph,
            Interface::Unknown(_) => Self::Unknown,
        }
    }

    /// Returns the width of the line, which is centred on the edges of the
    /// rectangle; `0.0` for a note.
    pub fn width(self) -> f32 {
        match self {
            Self::Note => 0.0,
            Self::Interface | Self::Module | Self::Unknown => 1.5,
            Self::Graph => 3.0,
        }
    }

    /// Returns the radius of the corners.
    pub fn radius(self) -> f32 {
        match self {
            Self::Note => 0.0,
            Self::Interface => 10.0,
            Self::Module | Self::Graph | Self::Unknown => 4.0,
        }
    }
}

/// Entry of the legend of a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegendEntry {
    /// Schedule with its name, and its rate when it is known.
    Schedule(ScheduleStyle, String),
    Mark(MarkKind),
}

impl LegendEntry {
    /// Returns the text beside the sample.
    pub fn text(&self) -> &str {
        match self {
            Self::Schedule(_, text) => text,
            Self::Mark(MarkKind::Delay) => "value of the previous run",
            Self::Mark(MarkKind::Rate) => "rate transition",
        }
    }
}

/// Symbol on a wire.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedMark {
    pub kind: MarkKind,
    pub center: Point,
    /// Descriptions of the transfers that the symbol stands for.
    pub text: String,
}

impl PlacedMark {
    /// Returns the area of the symbol.
    pub fn rect(&self) -> Rect {
        self.kind.rect(self.center)
    }
}

impl MarkKind {
    /// Returns the area of the symbol around `center`.
    pub fn rect(self, center: Point) -> Rect {
        let half = self.half();
        Rect::from_corners(center + half * -1.0, center + half)
    }

    /// Returns half the size of the symbol, across and down.
    fn half(self) -> Vec2 {
        match self {
            Self::Delay => Vec2::new(9.0, 6.5),
            Self::Rate => Vec2::new(5.0, 5.0),
        }
    }
}

/// Places one symbol per kind on a wire, outwards from the arrowhead at `input`.
/// `marks` are sorted by kind.
pub fn place_marks<'m>(
    input: Anchor,
    marks: impl IntoIterator<Item = &'m Mark>,
) -> Vec<PlacedMark> {
    let marks: Vec<&Mark> = marks.into_iter().collect();
    let mut distance = ARROW;
    let groups = marks.chunk_by(|a, b| a.kind == b.kind).map(|group| {
        let kind = group[0].kind;
        let length = match input.side {
            Side::Left | Side::Right => kind.half().x,
            Side::Top | Side::Bottom => kind.half().y,
        };
        let center = input.position + input.normal() * (distance + length);
        distance += 2.0 * length + MARK_GAP;
        let texts: Vec<&str> = group.iter().map(|mark| mark.text.as_str()).collect();
        PlacedMark {
            kind,
            center,
            text: texts.join("; "),
        }
    });
    groups.collect()
}

impl<'a> GraphDiagram<'a> {
    /// Returns the bodies of the nodes, in the order of the blocks of the
    /// diagram.
    pub fn bodies(&self) -> Vec<Body<'a>> {
        let blocks = self.blocks().zip(self.nodes());
        blocks
            .map(|(block, node)| self.body(node, &block))
            .collect()
    }

    pub(crate) fn body(&self, node: &Node<'a>, block: &BlockOf<'_, Self>) -> Body<'a> {
        let stripe = stripe(self.graph(), node, block);
        let (outline, title) = match node.item {
            Item::Note(_) => (Outline::Note, String::new()),
            Item::Inport | Item::Outport => (Outline::Interface, String::new()),
            Item::Block(item, interface) => (Outline::of(interface), title(item, interface)),
        };
        let (inside, beside) = texts(block, node, &stripe);
        Body {
            outline,
            title,
            stripe,
            inside,
            beside,
        }
    }

    /// Lists the schedules of the blocks, then the kinds of marks on the wires.
    pub fn legend(&self, annotations: &Annotations) -> Vec<LegendEntry> {
        self.legend_of(&Scene::new(self), annotations)
    }

    pub(crate) fn legend_of(
        &self,
        scene: &Scene<'_, Self>,
        annotations: &Annotations,
    ) -> Vec<LegendEntry> {
        let used = self.nodes().iter().flat_map(|node| match node.item {
            Item::Block(block, interface) => interface.schedules_of_outputs(block),
            Item::Note(_) | Item::Inport | Item::Outport => BTreeSet::new(),
        });
        let used: BTreeSet<&str> = used.collect();
        let schedules = self.graph().schedules.iter().map(Named::name);
        let schedules = schedules.filter(|name| used.contains(name));
        let schedules = schedules.filter_map(|name| {
            let text = match annotations.rate(name) {
                Some(rate) => format!("{name}, {rate} Hz"),
                None => name.to_owned(),
            };
            let style = ScheduleStyle::of(self.graph(), name)?;
            Some(LegendEntry::Schedule(style, text))
        });
        // A wire without a port at an end is not drawn.
        let wires = scene.wires().iter().filter(|wire| {
            let mut ends = [&wire.source, &wire.target].into_iter();
            ends.all(|end| scene.anchor(end).is_ok())
        });
        let marks = wires.flat_map(|wire| annotations.marks_of(&wire.id));
        let kinds: BTreeSet<MarkKind> = marks.map(|mark| mark.kind).collect();
        let marks = kinds.into_iter().map(LegendEntry::Mark);
        schedules.chain(marks).collect()
    }
}

/// Returns the name of what a block instantiates.
fn kind(block: &Block) -> String {
    match &block.kind {
        BlockKind::Module(module) => module.value.to_string(),
        BlockKind::Graph { reference, .. } => reference.value.to_string(),
    }
}

fn title(block: &Block, interface: Interface<'_>) -> String {
    let prefix = match (interface, &block.kind) {
        (Interface::Unknown(_), BlockKind::Module(_)) => "unknown module ",
        (Interface::Unknown(_), BlockKind::Graph { .. }) => "unknown graph ",
        (Interface::Module(_), _) => "module ",
        (Interface::Graph(_), _) => "graph ",
    };
    let schedules: Vec<&str> = interface.schedules_of_outputs(block).into_iter().collect();
    let schedules = match &schedules[..] {
        [] => String::new(),
        [name] => format!(", schedule {name}"),
        names => format!(", schedules {}", names.join(" ")),
    };
    let (name, kind) = (block.name(), kind(block));
    format!("{name}: {prefix}{kind}{schedules}")
}

/// Places the texts of a node: those inside its rectangle, and those beside it.
fn texts<'a>(
    block: &BlockOf<'_, GraphDiagram<'a>>,
    node: &Node<'a>,
    stripe: &[StripePart<'_>],
) -> (Vec<Text>, Vec<Text>) {
    let rect = block.rect;
    match node.item {
        Item::Note(note) => {
            let lines = stack(note_lines(note), rect.min(), TextAlign::Start);
            (lines, Vec::new())
        }
        Item::Inport => port_texts(rect, &block.name, Side::Left),
        Item::Outport => port_texts(rect, &block.name, Side::Right),
        Item::Block(item, _) => {
            let lines = lines(item);
            // As many lines as possible in the block, the first ones first.
            let mut counts = (0..=lines.len()).rev();
            let inside = counts.find_map(|count| stack_inside(block, stripe, &lines[..count]));
            let inside = inside.unwrap_or_default();
            let beside = stack_beside(block, lines[inside.len()..].to_vec());
            (inside, beside)
        }
    }
}

/// Places the name of an inport or outport in its node, or on `side` of it.
fn port_texts(rect: Rect, name: &str, side: Side) -> (Vec<Text>, Vec<Text>) {
    let line = Line::new(name, SMALL_FONT);
    let center = rect.center();
    let is_inside = line.width() + 2.0 * GAP <= rect.size().x;
    let (x, align) = match side {
        _ if is_inside => (center.x, TextAlign::Middle),
        Side::Left => (rect.min().x - GAP, TextAlign::End),
        _ => (rect.max().x + GAP, TextAlign::Start),
    };
    let texts = vec![line.at(Point::new(x, center.y), align)];
    if is_inside {
        (texts, Vec::new())
    } else {
        (Vec::new(), texts)
    }
}

/// Returns the texts of a block: its name, what it instantiates, and the inputs
/// and params that follow a param of the graph.
fn lines(block: &Block) -> Vec<Line> {
    let mut lines = vec![
        Line::new(block.name(), FONT),
        Line::new(kind(block), SMALL_FONT),
    ];
    let inputs = block.inputs.iter().filter_map(|input| match &input.source {
        Source::Param(param) => Some((input.name(), param)),
        Source::Wire { .. } => None,
    });
    let bindings = match &block.kind {
        BlockKind::Module(_) => None,
        BlockKind::Graph { bindings, .. } => Some(bindings),
    };
    let bindings = bindings.into_iter().flatten();
    let bindings = bindings.map(|binding| (binding.name(), &binding.from));
    let texts = inputs.chain(bindings);
    let texts = texts.map(|(name, param)| format!("{name} = {}", param.value));
    lines.extend(texts.map(|text| Line::new(text, SMALL_FONT)));
    lines
}

/// Places lines in a block: in the middle of the block, else in the middle, at
/// the top or at the bottom of the space that the stripe leaves. `None` when
/// each place meets an edge, a port name or the stripe.
fn stack_inside(
    block: &BlockOf<'_, GraphDiagram<'_>>,
    stripe: &[StripePart<'_>],
    lines: &[Line],
) -> Option<Vec<Text>> {
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return Some(Vec::new());
    };
    let height: f32 = lines.iter().map(Line::height).sum();
    let (inner, center) = (block.rect.expanded(-1.0), block.rect.center());
    // The export draws the port names at these places.
    let names = svg_port_names(block, FONT);
    let names = names.iter().map(|name| name.place.rect());
    let taken: Vec<Rect> = names.chain(stripe.iter().map(|part| part.rect)).collect();
    let is_free = |text: &Text| {
        let place = text.rect();
        // Places that touch are free, whatever their coordinates round to.
        let place = place.expanded(-0.01);
        inner.contains_rect(&place) && !taken.iter().any(|taken| taken.overlaps(&place))
    };
    let (mut start, mut end) = (inner.min().y, inner.max().y);
    if let Some(part) = stripe.first() {
        let (min, max) = (part.rect.min(), part.rect.max());
        // A stripe at the left or right leaves the whole height.
        if max.x - min.x > max.y - min.y {
            if max.y < center.y {
                start = max.y;
            } else {
                end = min.y;
            }
        }
    }
    // The space of the first line above and of the last line below its text.
    let above = (first.height() - first.size) / 2.0;
    let below = (last.height() - last.size) / 2.0;
    let (start, end) = (start - above, end + below);
    let tops = [
        center.y - height / 2.0,
        (start + end - height) / 2.0,
        start,
        end - height,
    ];
    let mut stacks = tops
        .into_iter()
        .map(|top| stack(lines.to_vec(), Point::new(center.x, top), TextAlign::Middle));
    stacks.find(|texts| texts.iter().all(is_free))
}

/// Places lines below each other, from `start` down.
fn stack(lines: Vec<Line>, start: Point, align: TextAlign) -> Vec<Text> {
    let mut top = start.y;
    let texts = lines.into_iter().map(|line| {
        let height = line.height();
        let position = Point::new(start.x, top + height / 2.0);
        top += height;
        line.at(position, align)
    });
    texts.collect()
}

/// Places lines at the first side of a block without ports, in the order
/// bottom, top, right, left. With ports on every side, they are below the block.
fn stack_beside(block: &BlockOf<'_, GraphDiagram<'_>>, lines: Vec<Line>) -> Vec<Text> {
    let (min, max, center) = (block.rect.min(), block.rect.max(), block.rect.center());
    let height: f32 = lines.iter().map(Line::height).sum();
    let mut sides = [Side::Bottom, Side::Top, Side::Right, Side::Left].into_iter();
    let (start, align) = match sides.find(|side| !block.has_port_on(*side)) {
        Some(Side::Bottom) => (Point::new(center.x, max.y + GAP), TextAlign::Middle),
        Some(Side::Top) => (
            Point::new(center.x, min.y - GAP - height),
            TextAlign::Middle,
        ),
        Some(Side::Right) => (
            Point::new(max.x + GAP, center.y - height / 2.0),
            TextAlign::Start,
        ),
        Some(Side::Left) => (
            Point::new(min.x - GAP, center.y - height / 2.0),
            TextAlign::End,
        ),
        None => (Point::new(center.x, max.y + ARROW), TextAlign::Middle),
    };
    stack(lines, start, align)
}
