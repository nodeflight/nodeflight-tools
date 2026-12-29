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

use std::collections::{BTreeMap, BTreeSet};

use egui_flowgraph_geom::{
    Anchor, BlockOf, Point, Rect, Scene, Side, TextAlign, Vec2, svg_port_names,
};
use nf_core::catalog::Module;
use nf_core::model::{Block, BlockKind, Label, Named};

use crate::annotations::{Annotations, Mark, MarkKind};
use crate::caution::DangerSign;
use crate::diagram::{GraphDiagram, Header, Item, Node, note_lines};
use crate::dot::{self, ScheduleDot};
use crate::figure::Figure;
use crate::flag::{self, Flag};
use crate::shape::Interface;
use crate::shown::ValueLine;
use crate::stripe::{ScheduleStyle, StripePart, largest_gap, stripe, styles};
use crate::text::{BASELINE, FONT, Line, SMALL_FONT, Text, WIDGET_PORT_FONT};

/// Distance between a block and the texts beside it.
pub(crate) const GAP: f32 = 4.0;
/// Distance between a symbol and its name below it. The name ends above a wire that
/// runs around the block at the distance of the router, `DEFAULT_STUB`.
const NAME_GAP: f32 = 2.0;
/// Length of the arrowhead at an input, with a gap to what follows it.
pub(crate) const ARROW: f32 = 10.0;
/// Least distance across and down between a text in a block and another one. Texts of
/// the same size read as one when they are as close as two words or two lines.
const CLEARANCE: Vec2 = Vec2::new(4.0, 3.0);
/// Least distance across and down between a text in a block and the edges. Less
/// across, where blocks that face up or down have little space.
const INSET: Vec2 = Vec2::new(1.0, 2.5);
/// Distance between the name of a block and what it instantiates in one row.
const ROW_GAP: f32 = 6.0;
/// Distance between two marks of a wire.
const MARK_GAP: f32 = 2.0;

/// Parts of a node in a drawing, apart from its ports and their names.
#[derive(Debug, Clone, PartialEq)]
pub struct Body<'a> {
    pub outline: Outline,
    /// Description of a block: what the user has to know before using it, what it
    /// instantiates, and its schedules. Of a label or a tag: the name with the source.
    /// Empty for the other nodes.
    pub title: String,
    pub schedules: ScheduleMark<'a>,
    /// Texts inside the rectangle of the node.
    pub inside: Vec<Text>,
    /// Texts that have no room inside.
    pub beside: Vec<Text>,
    /// Sign of a dangerous block.
    pub sign: Option<DangerSign>,
}

/// What shows the schedules of a node.
#[derive(Debug, Clone, PartialEq)]
pub enum ScheduleMark<'a> {
    /// Stripe inside the outline, as [`GraphDiagram::stripe`] returns it: empty for a
    /// node without a schedule.
    Stripe(Vec<StripePart<'a>>),
    /// Dot beside a symbol without straight sides.
    Dot(ScheduleDot<'a>),
}

/// Outline of a node.
#[derive(Debug, Clone, PartialEq)]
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
    /// Module with a symbol.
    Symbol(Figure),
    /// Label or tag.
    Flag(Flag),
}

impl Outline {
    /// Returns the outline of a block without a symbol.
    pub(crate) fn of(interface: Interface<'_>) -> Self {
        match interface {
            Interface::Module(..) => Self::Module,
            Interface::Graph(_) => Self::Graph,
            Interface::Unknown(_) => Self::Unknown,
        }
    }

    /// Returns the width of the line, which is centred on the edges of the
    /// shape; `0.0` for a note.
    pub fn width(&self) -> f32 {
        match self {
            Self::Note => 0.0,
            Self::Interface | Self::Module | Self::Unknown | Self::Symbol(_) => 1.5,
            Self::Graph => 3.0,
            Self::Flag(flag) => flag.width(),
        }
    }

    /// Returns the radius of the corners of a rectangle. A symbol has its own, and a
    /// flag has none.
    pub fn radius(&self) -> f32 {
        match self {
            Self::Note | Self::Symbol(_) | Self::Flag(_) => 0.0,
            Self::Interface => 10.0,
            Self::Module | Self::Graph | Self::Unknown => 4.0,
        }
    }
}

/// Entry of the legend of a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegendEntry {
    /// Schedule with its name, and its rate when it is known.
    Schedule {
        style: ScheduleStyle,
        look: ScheduleLook,
        text: String,
    },
    Mark(MarkKind),
    /// Wire that carries a permit.
    Arming,
    /// Sign of a dangerous block.
    Danger,
}

/// Marks of a schedule that a graph has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScheduleLook {
    Stripe,
    Dot,
    Both,
}

impl ScheduleLook {
    /// Returns the area of a stripe and the centre of a dot for a sample around
    /// `center`, which has the size `size` when there is no dot.
    pub fn sample(self, center: Point, size: Vec2) -> (Option<Rect>, Option<Point>) {
        /// Part of the width for the dot and the space before it.
        const DOT: f32 = 12.0;
        let min = center + size * -0.5;
        match self {
            Self::Stripe => (Some(Rect::from_min_size(min, size)), None),
            Self::Dot => (None, Some(center)),
            Self::Both => {
                let stripe = Rect::from_min_size(min, Vec2::new(size.x - DOT, size.y));
                let dot = Point::new(min.x + size.x - DOT / 2.0 + 1.0, center.y);
                (Some(stripe), Some(dot))
            }
        }
    }
}

impl LegendEntry {
    /// Returns the text beside the sample.
    pub fn text(&self) -> &str {
        match self {
            Self::Schedule { text, .. } => text,
            Self::Mark(MarkKind::Delay) => "value of the previous run",
            Self::Mark(MarkKind::Rate) => "rate transition",
            Self::Arming => "permit to arm",
            Self::Danger => "dangerous block",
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

/// Returns the areas of what a drawing has outside a node: one for all texts `beside` it,
/// if it has any, and then the one of its sign. Wires keep clear of them where a way of
/// similar cost exists, and do not pass between two lines.
///
/// The areas have the size of the export at every zoom and with every font, so that the
/// routes depend on the graph only.
pub fn text_areas(beside: &[Text], sign: Option<&DangerSign>) -> Vec<Rect> {
    let texts = beside.iter().map(Text::inked);
    let texts = texts.reduce(|all, text| all.union(&text));
    texts
        .into_iter()
        .chain(sign.map(DangerSign::rect))
        .collect()
}

impl<'a> GraphDiagram<'a> {
    /// Returns the bodies of the nodes, in the order of the blocks of the
    /// diagram.
    pub fn bodies(&self) -> Vec<Body<'a>> {
        let nodes = self.nodes().iter();
        nodes
            .map(|node| self.body(node, &node.outlined()))
            .collect()
    }

    pub(crate) fn body(&self, node: &Node<'a>, block: &BlockOf<'_, Self>) -> Body<'a> {
        let stripe = stripe(self.graph(), node, block);
        let (outline, title) = match node.item {
            Item::Note(_) => (Outline::Note, String::new()),
            Item::Inport | Item::Outport => (Outline::Interface, String::new()),
            Item::Label(label) | Item::Tag(label) => {
                let flag = self.flag(node, label, block.rect);
                (Outline::Flag(flag), label_title(label))
            }
            Item::Block(item, interface) => {
                let symbol = node.figure(block).map(Outline::Symbol);
                let outline = symbol.unwrap_or_else(|| Outline::of(interface));
                (outline, title(item, interface))
            }
        };
        let title = match &node.caution {
            Some(caution) => format!("{}\n{title}", caution.text),
            None => title,
        };
        let (inside, beside) = texts(block, node, &stripe, self.header);
        let is_dangerous = node.caution.as_ref().is_some_and(|own| own.is_dangerous);
        let sign = is_dangerous.then(|| DangerSign::place(block.rect, &beside));
        let schedules = match (&outline, styles(self.graph(), node).first()) {
            (Outline::Symbol(figure), Some((style, schedule))) if figure.has_dot() => {
                let others = text_areas(&beside, sign.as_ref());
                ScheduleMark::Dot(ScheduleDot {
                    schedule,
                    style: *style,
                    center: dot::place(figure, block, others.into_iter()),
                })
            }
            _ => ScheduleMark::Stripe(stripe),
        };
        Body {
            outline,
            title,
            schedules,
            inside,
            beside,
            sign,
        }
    }

    /// Lists the schedules of the blocks, then the marks of the wires and the blocks.
    /// `scene` is one of the diagram.
    pub fn legend(&self, scene: &Scene<'_, Self>, annotations: &Annotations) -> Vec<LegendEntry> {
        // Whether the blocks of a schedule have a stripe, and whether they have a dot.
        let mut used: BTreeMap<&str, (bool, bool)> = BTreeMap::new();
        for (node, block) in self.nodes().iter().zip(scene.blocks()) {
            let has_dot = node.figure(block).is_some_and(|figure| figure.has_dot());
            for (_, name) in styles(self.graph(), node) {
                let (stripe, dot) = used.entry(name).or_default();
                *stripe |= !has_dot;
                *dot |= has_dot;
            }
        }
        let schedules = self.graph().schedules.iter().map(Named::name);
        let schedules = schedules.filter_map(|name| {
            let look = match used.get(name)? {
                (true, true) => ScheduleLook::Both,
                (false, true) => ScheduleLook::Dot,
                _ => ScheduleLook::Stripe,
            };
            let text = match annotations.rate(name) {
                Some(rate) => format!("{name}, {rate} Hz"),
                None => name.to_owned(),
            };
            let style = ScheduleStyle::of(self.graph(), name)?;
            Some(LegendEntry::Schedule { style, look, text })
        });
        // A wire without a port at an end is not drawn.
        let wires = scene.wires().iter().filter(|wire| {
            let mut ends = [&wire.source, &wire.target].into_iter();
            ends.all(|end| scene.anchor(end).is_ok())
        });
        let wires: Vec<_> = wires.collect();
        let marks = wires.iter();
        let marks = marks.flat_map(|wire| annotations.marks_of(&wire.id));
        let kinds: BTreeSet<MarkKind> = marks.map(|mark| mark.kind).collect();
        let marks = kinds.into_iter().map(LegendEntry::Mark);
        let has_permit = wires.iter().any(|wire| self.is_arming(wire));
        let cautions = self.nodes().iter().filter_map(|node| node.caution.as_ref());
        let has_danger = cautions.into_iter().any(|own| own.is_dangerous);
        let arming = has_permit.then_some(LegendEntry::Arming);
        let danger = has_danger.then_some(LegendEntry::Danger);
        schedules.chain(marks).chain(arming).chain(danger).collect()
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
        (Interface::Module(..), _) => "module ",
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

/// Describes a label for the flags of the label and of its tags.
fn label_title(label: &Label) -> String {
    let name = label.name();
    match &label.source {
        Some(source) => format!("{name}: label of {}", source.from.value),
        None => format!("{name}: label without source"),
    }
}

/// Places the texts of a node: those inside its rectangle, and those beside it.
fn texts<'a>(
    block: &BlockOf<'_, GraphDiagram<'a>>,
    node: &Node<'a>,
    stripe: &[StripePart<'_>],
    names: Header,
) -> (Vec<Text>, Vec<Text>) {
    let rect = block.rect;
    match node.item {
        Item::Note(note) => {
            let mut top = rect.min().y;
            let lines = note_lines(note).into_iter().map(|line| {
                let height = line.height();
                let position = Point::new(rect.min().x, top + height / 2.0);
                top += height;
                line.at(position, TextAlign::Start)
            });
            (lines.collect(), Vec::new())
        }
        Item::Inport => port_texts(rect, &block.name, Side::Left),
        Item::Label(label) | Item::Tag(label) => {
            let name = flag::name(label.name(), rect, node.orientation);
            (vec![name], Vec::new())
        }
        Item::Outport => port_texts(rect, &block.name, Side::Right),
        Item::Block(item, Interface::Module(module, Some(_))) => {
            symbol_texts(block, node, item, module, stripe)
        }
        Item::Block(item, _) => {
            let lines = [
                match names {
                    Header::NameAndKind => header(item).to_vec(),
                    Header::Name => vec![name_line(item)],
                },
                node.lines.iter().map(ValueLine::line).collect(),
            ];
            let lines = lines.concat();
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

/// Returns the name of a block and what it instantiates.
fn header(block: &Block) -> [Line; 2] {
    [name_line(block), Line::new(kind(block), SMALL_FONT)]
}

fn name_line(block: &Block) -> Line {
    Line::new(block.name(), FONT)
}

/// Places the texts of a block with a symbol: those of the drawing inside, and below
/// the block its name and the inputs whose param the drawing does not show.
fn symbol_texts(
    block: &BlockOf<'_, GraphDiagram<'_>>,
    node: &Node<'_>,
    item: &Block,
    module: &Module,
    stripe: &[StripePart<'_>],
) -> (Vec<Text>, Vec<Text>) {
    let stripe = stripe.iter().map(|part| part.rect);
    let names = port_name_areas(block).into_iter().map(|(_, area)| area);
    let taken: Vec<Rect> = stripe.chain(names).collect();
    // Only a symbol for one input with a param has a place for the name.
    let lines = node.lines.iter().enumerate();
    let mut follows = lines.filter_map(|(index, line)| match line {
        ValueLine::Follows { name, param, value } => Some((index, *name, *param, value)),
        ValueLine::Own { .. } => None,
    });
    let shown = follows.find(|(_, input, ..)| module.input(input).is_some());
    let labels = node.labels(block, shown.map(|(_, _, param, _)| param), &taken);
    let (inside, has_param) = labels.map_or((Vec::new(), false), |l| (l.texts, l.has_param));

    let name = name_line(item);
    // The value of the param has its line whether the symbol has the name or not.
    let drawn = shown.filter(|(.., value)| has_param && value.is_none());
    let drawn = drawn.map(|(index, ..)| index);
    let others = node.lines.iter().enumerate();
    let others = others.filter(|(index, _)| Some(*index) != drawn);
    let lines = std::iter::once(name).chain(others.map(|(_, line)| line.line()));
    let ports = block.ports.iter().map(|port| block.anchor(port));
    let wires = ports.filter(|port| port.side == Side::Bottom);
    let (x, align) = match wires.map(|port| port.position.x).reduce(f32::max) {
        // Beside the widest mark that the wire can have.
        Some(wire) => (wire + MarkKind::Delay.half().x + MARK_GAP, TextAlign::Start),
        None => (block.rect.center().x, TextAlign::Middle),
    };
    let start = Point::new(x, block.rect.max().y + NAME_GAP);
    (inside, stack(lines.collect(), start, align))
}

/// Places lines in a block: below each other, else with the first two in one row.
/// They are around the middle of the block, else around the middle of the space
/// that the stripe, or the stripe and the port names, leave across. `None` when
/// every way meets an edge, a port name or the stripe.
fn stack_inside(
    block: &BlockOf<'_, GraphDiagram<'_>>,
    stripe: &[StripePart<'_>],
    lines: &[Line],
) -> Option<Vec<Text>> {
    let inner = Rect::from_corners(block.rect.min() + INSET, block.rect.max() + INSET * -1.0);
    let names = port_name_areas(block);
    let stripe: Vec<(Side, Rect)> = stripe
        .iter()
        .map(|part| (nearest_side(inner, part.rect), part.rect))
        .collect();
    let taken: Vec<(Side, Rect)> = stripe.iter().chain(&names).copied().collect();
    let centers = [&[][..], &stripe, &taken].map(|areas| {
        let start = areas.iter().filter(|(side, _)| *side == Side::Left);
        let start = start.map(|(_, area)| area.max().x);
        let end = areas.iter().filter(|(side, _)| *side == Side::Right);
        let end = end.map(|(_, area)| area.min().x);
        let (min, max) = (inner.min().x, inner.max().x);
        Point::new(
            (start.fold(min, f32::max) + end.fold(max, f32::min)) / 2.0,
            inner.min().y,
        )
    });
    let taken: Vec<Rect> = taken.into_iter().map(|(_, area)| area).collect();
    let stacked = centers.map(|start| stack(lines.to_vec(), start, TextAlign::Middle));
    let with_header = centers.into_iter();
    let with_header = with_header.filter_map(|start| stack_with_header(lines, start));
    stacked
        .into_iter()
        .chain(with_header)
        .find_map(|mut texts| {
            let distance = free_distance(&texts, inner, &taken)?;
            for text in &mut texts {
                text.position.y += distance;
            }
            Some(texts)
        })
}

/// Returns the side of `rect` that the longer side of a stripe is along.
fn nearest_side(rect: Rect, stripe: Rect) -> Side {
    let (size, offset) = (stripe.size(), stripe.center() - rect.center());
    match size.x > size.y {
        true if offset.y < 0.0 => Side::Top,
        true => Side::Bottom,
        false if offset.x < 0.0 => Side::Left,
        false => Side::Right,
    }
}

/// Returns the areas that other texts keep clear of the port names of a block, with
/// the sides of the ports, in the export and in the widget, which draws the names
/// higher.
fn port_name_areas(block: &BlockOf<'_, GraphDiagram<'_>>) -> Vec<(Side, Rect)> {
    // The font of the widget is narrower than the estimate, so that its names are
    // about as wide as those of the export.
    let width = |text: &str| Line::new(text, SMALL_FONT).width() / WIDGET_PORT_FONT;
    let export = svg_port_names(block, FONT);
    let widget = block.place_port_names(WIDGET_PORT_FONT, width);
    let names = export.iter().chain(&widget).map(|name| {
        let area = name.place.rect();
        let area = Rect::from_corners(area.min() + CLEARANCE * -1.0, area.max() + CLEARANCE);
        (block.orientation.canvas_side(name.port.side), area)
    });
    names.collect()
}

/// Returns how far down texts at the top of `inner` move to be clear of the areas
/// `taken`: to the middle of `inner`, else to the middle of the largest free range.
/// `None` when they have no place.
fn free_distance(texts: &[Text], inner: Rect, taken: &[Rect]) -> Option<f32> {
    let texts: Vec<Rect> = texts.iter().map(Text::rect).collect();
    let (left, right) = (inner.min().x, inner.max().x);
    if texts.iter().any(|t| t.min().x < left || t.max().x > right) {
        return None;
    }
    let bottom = texts.iter().map(|text| text.max().y);
    let room = inner.max().y - bottom.fold(inner.min().y, f32::max);
    if room < 0.0 {
        return None;
    }
    // Every pair of a text and an area side by side excludes a range of distances.
    let excluded = texts.iter().flat_map(|text| {
        let areas = taken.iter();
        let areas = areas.filter(|a| a.min().x < text.max().x && text.min().x < a.max().x);
        areas.map(|a| (a.min().y - text.max().y, a.max().y - text.min().y))
    });
    let excluded: Vec<(f32, f32)> = excluded.collect();
    let middle = room / 2.0;
    if !excluded.iter().any(|(a, b)| *a < middle && middle < *b) {
        return Some(middle);
    }
    let (from, to) = largest_gap(room, excluded)?;
    Some((from + to) / 2.0)
}

/// Places lines below each other, from `start` down.
fn stack(lines: Vec<Line>, start: Point, align: TextAlign) -> Vec<Text> {
    let mut top = start.y;
    let texts = lines.into_iter().map(|line| {
        let position = Point::new(start.x, top + line.size / 2.0);
        top += line.size + CLEARANCE.y;
        line.at(position, align)
    });
    texts.collect()
}

/// Places the first two lines in one row and the others below it, all around the
/// middle `start.x`. `None` for less than two lines.
fn stack_with_header(lines: &[Line], start: Point) -> Option<Vec<Text>> {
    let [name, kind, others @ ..] = lines else {
        return None;
    };
    // The texts face each other at the gap, so it is the same for every font.
    let end = start.x + (name.width() - ROW_GAP - kind.width()) / 2.0;
    let center = start.y + name.size / 2.0;
    let base = center + (name.size - kind.size) * BASELINE;
    let mut texts = vec![
        name.clone().at(Point::new(end, center), TextAlign::End),
        kind.clone()
            .at(Point::new(end + ROW_GAP, base), TextAlign::Start),
    ];
    let below = Point::new(start.x, start.y + name.size + CLEARANCE.y);
    texts.extend(stack(others.to_vec(), below, TextAlign::Middle));
    Some(texts)
}

/// Places lines at the first side of a block without ports, in the order
/// bottom, top, right, left. With ports on every side, they are below the block.
fn stack_beside(block: &BlockOf<'_, GraphDiagram<'_>>, lines: Vec<Line>) -> Vec<Text> {
    let (min, max, center) = (block.rect.min(), block.rect.max(), block.rect.center());
    let pitches = lines.iter().map(|line| line.size + CLEARANCE.y);
    let height = pitches.sum::<f32>() - CLEARANCE.y;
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
