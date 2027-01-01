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

//! Stripe that shows the schedules of a block.

use egui_flowgraph_geom::{BlockOf, Point, Rect, Side, Vec2, svg_port_names};
use nf_core::model::{Graph, Named};

use crate::body::Outline;
use crate::diagram::{GraphDiagram, Item, Node};
use crate::figure::Area;
use crate::text::FONT;

/// Size of a stripe across its side.
const THICKNESS: f32 = 3.0;
/// Distance to the corners of the block, which are rounded.
const CORNER: f32 = 4.0;
/// Distance between a stripe and a port name, and between two parts.
const NAME_GAP: f32 = 1.0;
const PART_GAP: f32 = 4.0;
/// Least length of a part. A pattern is not recognizable below it.
const MIN_LENGTH: f32 = 14.0;
/// Limit of the periods of a pattern, for blocks of the largest sizes.
const MAX_PERIODS: f32 = 1000.0;

/// Each two colours stay apart in simulated colour blindness, and the first four
/// more than the others. They differ in brightness, so some are dark or pale.
/// `tests/colours.rs` has the limits. The contrast to white is 3 to 1 or more.
const COLOURS: [[u8; 3]; 8] = [
    [0x2d, 0x5a, 0xd2],
    [0xc3, 0x87, 0x3c],
    [0x2d, 0x3c, 0x00],
    [0x00, 0xa5, 0x96],
    [0x00, 0x69, 0x4b],
    [0xa5, 0x87, 0xd2],
    [0x78, 0x69, 0x00],
    [0x69, 0x1e, 0x4b],
];
/// Colours with the same properties for a dark background. The contrast is to the
/// grey of a block.
const DARK_COLOURS: [[u8; 3]; 8] = [
    [0x78, 0x87, 0xff],
    [0xb4, 0x78, 0x5a],
    [0xb4, 0xd2, 0x1e],
    [0x00, 0xff, 0xe1],
    [0x00, 0x96, 0x87],
    [0xd2, 0xc3, 0xff],
    [0xff, 0xe1, 0xa5],
    [0xff, 0xa5, 0xb4],
];
const PATTERNS: [StripePattern; 4] = [
    StripePattern::Solid,
    StripePattern::Dashed,
    StripePattern::Dotted,
    StripePattern::DashDotted,
];

/// Look of a schedule: a colour, and a pattern that tells schedules apart
/// without colours.
///
/// The schedules of a graph take the looks in the order of the file. Two of
/// eight successive schedules share a pattern, and no two of the first 32
/// share both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScheduleStyle {
    /// Index of the schedule in its graph.
    index: usize,
}

/// Background of a drawing, which decides the set of colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Background {
    Light,
    Dark,
}

/// Division of a stripe along its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StripePattern {
    Solid,
    Dashed,
    Dotted,
    DashDotted,
}

/// Part of the stripe of a block that belongs to one schedule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripePart<'a> {
    pub schedule: &'a str,
    pub style: ScheduleStyle,
    /// Area in the diagram, which [`StripePattern::marks`] divides.
    pub rect: Rect,
}

impl ScheduleStyle {
    /// Returns the look of a schedule; `None` when the graph does not have it.
    pub fn of(graph: &Graph, schedule: &str) -> Option<Self> {
        let mut schedules = graph.schedules.iter();
        let index = schedules.position(|own| own.name() == schedule)?;
        Some(Self { index })
    }

    /// Returns red, green and blue.
    pub fn colour(self, background: Background) -> [u8; 3] {
        let colours = match background {
            Background::Light => COLOURS,
            Background::Dark => DARK_COLOURS,
        };
        colours[self.index % colours.len()]
    }

    pub fn pattern(self) -> StripePattern {
        // Shifts by one per round of the colours.
        PATTERNS[(self.index + self.index / COLOURS.len()) % PATTERNS.len()]
    }
}

impl StripePattern {
    /// Returns the filled areas of a stripe in the area `rect`, along its longer
    /// side. The pattern stretches so that a mark is at both ends.
    pub fn marks(self, rect: Rect) -> Vec<Rect> {
        /// Distance between marks, and length of a dot.
        const GAP: f32 = 3.0;
        const DOT: f32 = 3.0;
        const DASH: f32 = 9.0;
        let lengths: &[f32] = match self {
            Self::Solid => return vec![rect],
            Self::Dashed => &[DASH],
            Self::Dotted => &[DOT],
            Self::DashDotted => &[DASH, DOT],
        };
        let size = rect.size();
        let is_level = size.x >= size.y;
        let length = if is_level { size.x } else { size.y };
        let period: f32 = lengths.iter().map(|mark| mark + GAP).sum();
        let periods = ((length + GAP) / period).round().clamp(1.0, MAX_PERIODS);
        let scale = length / (periods * period - GAP);
        let mut marks = Vec::new();
        for index in 0..periods as usize {
            let mut start = index as f32 * period;
            for mark in lengths {
                let [from, to] = [start * scale, (start + mark) * scale];
                marks.push(part(rect, is_level, from, to));
                start += mark + GAP;
            }
        }
        marks
    }
}

/// Returns the part of a rectangle between two distances from its left or top
/// edge.
fn part(rect: Rect, is_level: bool, from: f32, to: f32) -> Rect {
    let (min, size) = (rect.min(), rect.size());
    if is_level {
        Rect::from_min_size(min + Vec2::new(from, 0.0), Vec2::new(to - from, size.y))
    } else {
        Rect::from_min_size(min + Vec2::new(0.0, from), Vec2::new(size.x, to - from))
    }
}

impl<'a> GraphDiagram<'a> {
    /// Returns the stripe of a block of the diagram, one part per schedule in
    /// the order of the graph. Empty for inports, outports and notes, for blocks
    /// without a known schedule, for those without room between the names of
    /// their ports, and for symbols without straight sides.
    ///
    /// The stripe is inside the outline, along the first side without ports of
    /// top, bottom, left and right, else in the largest space between port
    /// names. The place follows `block.rect`, which can differ from the one of
    /// the graph while the user moves the block.
    pub fn stripe(&self, block: &BlockOf<'_, Self>) -> Vec<StripePart<'a>> {
        let mut nodes = self.nodes().iter();
        let node = nodes.find(|node| node.id == block.id);
        node.map_or(Vec::new(), |node| stripe(self.graph(), node, block))
    }
}

/// Returns the schedules of a node with their looks, in the order of the graph.
pub(crate) fn styles<'a>(graph: &Graph, node: &Node<'a>) -> Vec<(ScheduleStyle, &'a str)> {
    let Item::Block(block, interface) = node.item else {
        return Vec::new();
    };
    let schedules = interface.schedules_of_outputs(block).into_iter();
    let styles = schedules.filter_map(|name| Some((ScheduleStyle::of(graph, name)?, name)));
    let mut styles: Vec<_> = styles.collect();
    styles.sort_unstable();
    styles
}

/// Returns the stripe of `node`, which `block` shows.
pub(crate) fn stripe<'a>(
    graph: &Graph,
    node: &Node<'a>,
    block: &BlockOf<'_, GraphDiagram<'a>>,
) -> Vec<StripePart<'a>> {
    let Item::Block(_, interface) = node.item else {
        return Vec::new();
    };
    let styles = styles(graph, node);
    if styles.is_empty() {
        return Vec::new();
    }

    let count = styles.len() as f32;
    let least = count * (MIN_LENGTH + PART_GAP) - PART_GAP;
    let figure = node.figure(block);
    let bubble = figure.as_ref().and_then(|figure| figure.bubble);
    let (area, corner) = match figure.map(|figure| figure.border) {
        None => (block.rect, CORNER),
        Some(Area::Rectangle { rect, radius }) => (rect, radius.max(CORNER)),
        Some(Area::Circle { .. } | Area::Polygon(_)) => return Vec::new(),
    };
    let edge = Edge {
        area,
        line: Outline::of(interface).width() / 2.0,
        corner,
    };
    let mut drawn = node.drawn_areas(block);
    drawn.extend(bubble.map(|bubble| bubble.area().bounds()));
    let Some((rect, is_level)) = space(block, edge, &drawn, least) else {
        return Vec::new();
    };
    let length = if is_level {
        rect.size().x
    } else {
        rect.size().y
    };
    let pitch = (length + PART_GAP) / count;
    let parts = styles.into_iter().enumerate();
    let parts = parts.map(|(index, (style, schedule))| {
        let start = index as f32 * pitch;
        StripePart {
            schedule,
            style,
            rect: part(rect, is_level, start, start + pitch - PART_GAP),
        }
    });
    parts.collect()
}

/// Edge of a block, for a stripe along its inside.
#[derive(Clone, Copy)]
struct Edge {
    /// Area in the outline. A bubble is beside it.
    area: Rect,
    /// Part of the outline inside the block.
    line: f32,
    /// Distance of a stripe to the corners.
    corner: f32,
}

/// Returns the area of a stripe with the length `least` or more, and whether it
/// is level. It keeps clear of the port names and of the areas `drawn`.
fn space(
    block: &BlockOf<'_, GraphDiagram<'_>>,
    Edge { area, line, corner }: Edge,
    drawn: &[Rect],
    least: f32,
) -> Option<(Rect, bool)> {
    let names = svg_port_names(block, FONT);
    let names = names.iter().map(|name| name.place.rect());
    let names = names.chain(drawn.iter().copied());
    let names: Vec<Rect> = names.map(|rect| rect.expanded(NAME_GAP)).collect();
    let inner = area.expanded(-line);
    let (min, max) = (area.min(), area.max());
    let mut best: Option<(Rect, bool, f32)> = None;
    for side in [Side::Top, Side::Bottom, Side::Left, Side::Right] {
        let is_level = matches!(side, Side::Top | Side::Bottom);
        let [a, b] = match side {
            Side::Top => [
                Point::new(min.x + corner, inner.min().y),
                Point::new(max.x - corner, inner.min().y + THICKNESS),
            ],
            Side::Bottom => [
                Point::new(min.x + corner, inner.max().y - THICKNESS),
                Point::new(max.x - corner, inner.max().y),
            ],
            Side::Left => [
                Point::new(inner.min().x, min.y + corner),
                Point::new(inner.min().x + THICKNESS, max.y - corner),
            ],
            Side::Right => [
                Point::new(inner.max().x - THICKNESS, min.y + corner),
                Point::new(inner.max().x, max.y - corner),
            ],
        };
        // A block that is smaller than its corners.
        if a.x >= b.x || a.y >= b.y {
            continue;
        }
        let band = Rect::from_corners(a, b);
        // Distance from the left or top edge.
        let along = |point: Point| {
            if is_level {
                point.x - a.x
            } else {
                point.y - a.y
            }
        };
        let taken = names.iter().filter(|name| name.overlaps(&band));
        let taken = taken.map(|name| (along(name.min()), along(name.max())));
        let Some((from, to)) = largest_gap(along(b), taken.collect()) else {
            continue;
        };
        let rect = part(band, is_level, from, to);
        let meets_name = names.iter().any(|name| name.overlaps(&band));
        let is_whole = !block.has_port_on(side) && !meets_name;
        // A whole side comes before any space between names.
        let rank = if is_whole { f32::INFINITY } else { to - from };
        if to - from >= least && best.is_none_or(|(_, _, other)| rank > other) {
            best = Some((rect, is_level, rank));
        }
    }
    best.map(|(rect, is_level, _)| (rect, is_level))
}

/// Returns the largest part of the range from 0 to `end` that is in none of the
/// ranges `taken`, the first one of equal parts.
pub(crate) fn largest_gap(end: f32, mut taken: Vec<(f32, f32)>) -> Option<(f32, f32)> {
    taken.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut start = 0.0;
    let mut gaps = Vec::new();
    for (from, to) in taken.into_iter().chain([(end, end)]) {
        gaps.push((start, from.min(end)));
        start = to.max(start);
    }
    let gaps = gaps.into_iter().filter(|(from, to)| from < to);
    gaps.reduce(|a, b| if b.1 - b.0 > a.1 - a.0 { b } else { a })
}
