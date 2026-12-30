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

//! Dot that shows the schedule of a block without straight sides.

use egui_flowgraph_geom::{Anchor, BlockOf, Point, Rect, Side, Vec2};

use crate::body::ARROW;
use crate::diagram::GraphDiagram;
use crate::figure::Figure;
use crate::stripe::{ScheduleStyle, StripePattern};

const RADIUS: f32 = 3.5;
/// Distance of the centre from the outline of the block.
const DISTANCE: f32 = 5.5;
/// Width of the line of a ring.
const RING: f32 = 1.2;
/// Radius of the point in a ring.
const POINT: f32 = 1.4;
/// Half the width of an arrowhead.
const ARROW_HALF: f32 = 3.6;
/// Edges of a half disc.
const STEPS: usize = 8;

/// Mark of the schedule beside a block with a round or slanted outline, which has no
/// side for a stripe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScheduleDot<'a> {
    pub schedule: &'a str,
    pub style: ScheduleStyle,
    pub center: Point,
}

/// Part of a dot, in the colour of the schedule.
#[derive(Debug, Clone, PartialEq)]
pub enum DotPart {
    Disc {
        center: Point,
        radius: f32,
    },
    /// Circle with a line of the width `width` around `radius`.
    Ring {
        center: Point,
        radius: f32,
        width: f32,
    },
    /// Convex area.
    Half(Vec<Point>),
}

impl ScheduleStyle {
    /// Returns the parts of a dot around `center`. The pattern of the stripe has a form
    /// of its own: a disc for a solid one, a ring for a dashed one, a ring with a point
    /// for a dotted one, and a ring with a filled half for dashes and dots.
    pub fn dot(self, center: Point) -> Vec<DotPart> {
        let ring = DotPart::Ring {
            center,
            radius: RADIUS - RING / 2.0,
            width: RING,
        };
        match self.pattern() {
            StripePattern::Solid => vec![DotPart::Disc {
                center,
                radius: RADIUS,
            }],
            StripePattern::Dashed => vec![ring],
            StripePattern::Dotted => {
                let radius = POINT;
                vec![ring, DotPart::Disc { center, radius }]
            }
            StripePattern::DashDotted => {
                let radius = RADIUS - RING / 2.0;
                let corner = |step: usize| {
                    let angle = std::f32::consts::PI * step as f32 / STEPS as f32;
                    center + Vec2::new(-angle.sin(), angle.cos()) * radius
                };
                vec![ring, DotPart::Half((0..=STEPS).map(corner).collect())]
            }
        }
    }
}

impl ScheduleDot<'_> {
    /// Returns the area of the dot.
    pub fn rect(&self) -> Rect {
        area(self.center)
    }
}

/// Returns the area of a dot around `center`.
pub(crate) fn area(center: Point) -> Rect {
    Rect::from_corners(center, center).expanded(RADIUS)
}

/// Returns the centre of the dot at `figure`, the shape of `block`: at the upper right,
/// else at the first of upper left, lower right and lower left where it covers neither
/// a wire, nor the bubble, nor one of the areas `beside` the block, its texts and its sign
/// of danger.
pub(crate) fn place(
    figure: &Figure,
    block: &BlockOf<'_, GraphDiagram<'_>>,
    beside: impl Iterator<Item = Rect>,
) -> Point {
    let wires = block
        .ports
        .iter()
        .map(|port| wire(figure, block.anchor(port)));
    let taken: Vec<Rect> = wires.chain(beside).collect();
    let middle = block.rect.center();
    let places = [(1.0, -1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
        let (point, normal) = figure.exit(middle, Vec2::new(x, y));
        point + normal * DISTANCE
    });
    let meets_bubble = |center: Point| {
        figure.bubble.is_some_and(|bubble| {
            let distance = center - bubble.center;
            distance.x.hypot(distance.y) < bubble.radius + RADIUS
        })
    };
    let is_free = |center: &&Point| {
        !meets_bubble(**center) && !taken.iter().any(|other| other.overlaps(&area(**center)))
    };
    *places.iter().find(is_free).unwrap_or(&places[0])
}

/// Returns the area of the end of a wire at a port, from its arrowhead to the outline.
fn wire(figure: &Figure, port: Anchor) -> Rect {
    let start = figure.stub(port).map_or(port.position, |[_, end]| end);
    let end = port.position + port.normal() * ARROW;
    let half = match port.side {
        Side::Left | Side::Right => Vec2::new(0.0, ARROW_HALF),
        Side::Top | Side::Bottom => Vec2::new(ARROW_HALF, 0.0),
    };
    let line = Rect::from_corners(start, end);
    Rect::from_corners(line.min() + half * -1.0, line.max() + half)
}
