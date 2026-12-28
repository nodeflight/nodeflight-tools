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

//! Shapes of blocks whose module has a symbol, at their places in the diagram.

use egui_flowgraph_geom::{Anchor, Point, Rect, TextAlign, Vec2};
use nf_core::catalog::symbol::{self, Symbol};
use nf_core::model::Orientation;

use crate::text::{FONT, Line, SMALL_FONT, Text};

/// Distance between the name of a param and the outline.
const MARGIN: f32 = 1.5;
/// Least distance between a port and the outline that needs a line, below half its
/// width.
const LEAST_STUB: f32 = 0.05;

/// Drawing of a symbol, turned with its block. The texts are in [`Body`](crate::Body).
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    pub border: Area,
    /// Parts in the border, in the order in which they are drawn. They have no fill.
    pub drawing: Vec<Drawn>,
}

/// Closed shape.
#[derive(Debug, Clone, PartialEq)]
pub enum Area {
    Circle {
        center: Point,
        radius: f32,
    },
    Rectangle {
        rect: Rect,
        /// Radius of the corners, `0.0` for sharp ones.
        radius: f32,
    },
    Polygon(Vec<Point>),
}

/// Part of a [`Figure`].
#[derive(Debug, Clone, PartialEq)]
pub enum Drawn {
    Area(Area),
    /// Open line.
    Line(Vec<Point>),
    /// Cubic Bézier curve: start, two control points, end.
    Curve([Point; 4]),
}

impl Figure {
    pub(crate) fn new(symbol: &Symbol, rect: Rect, orientation: Orientation) -> Self {
        let center = rect.center();
        let turned = |p: &symbol::Point| center + offset(p.turned(orientation));
        let border = match symbol.outline() {
            symbol::Outline::Circle { radius } => Area::Circle {
                center,
                radius: *radius as f32,
            },
            symbol::Outline::Rectangle { radius, .. } => Area::Rectangle {
                rect,
                radius: *radius as f32,
            },
            symbol::Outline::Polygon(polygon) => {
                Area::Polygon(polygon.corners().iter().map(turned).collect())
            }
        };
        let origin = turned(&symbol.origin());
        let drawing = symbol.drawing().iter();
        Self {
            border,
            drawing: drawing.filter_map(|shape| drawn(shape, origin)).collect(),
        }
    }

    /// Returns whether the schedule has a dot beside the border, which has no straight
    /// side for a stripe.
    pub(crate) fn has_dot(&self) -> bool {
        !matches!(self.border, Area::Rectangle { .. })
    }

    /// Returns the line that continues a wire from a port on the box of the block to
    /// the border; `None` for a port at the border.
    pub fn stub(&self, port: Anchor) -> Option<[Point; 2]> {
        let depth = self.border.depth(port);
        let end = port.position + port.normal() * -depth;
        (depth > LEAST_STUB).then_some([port.position, end])
    }
}

fn offset(point: symbol::Point) -> Vec2 {
    Vec2::new(point.x as f32, point.y as f32)
}

/// Returns a shape of the drawing; `None` for a text.
fn drawn(shape: &symbol::Shape, origin: Point) -> Option<Drawn> {
    use symbol::Shape;
    let place = |point: &symbol::Point| origin + offset(*point);
    let places = |points: &[symbol::Point]| points.iter().map(place).collect();
    Some(match shape {
        Shape::Circle { centre, radius } => Drawn::Area(Area::Circle {
            center: place(centre),
            radius: *radius as f32,
        }),
        Shape::Rectangle { from, to, radius } => Drawn::Area(Area::Rectangle {
            rect: Rect::from_corners(place(from), place(to)),
            radius: *radius as f32,
        }),
        Shape::Polygon(corners) => Drawn::Area(Area::Polygon(places(corners.as_slice()))),
        Shape::Line(points) => Drawn::Line(places(points.as_slice())),
        Shape::Curve(points) => Drawn::Curve(points.each_ref().map(place)),
        Shape::Text { .. } | Shape::ParamName { .. } => return None,
    })
}

/// Texts of a symbol.
pub(crate) struct Labels {
    pub(crate) texts: Vec<Text>,
    /// The symbol shows the name of the param.
    pub(crate) has_param: bool,
}

/// Places the texts of a symbol, and the name `param` that the block reads. The name
/// is smaller when it has no room at the full size, and missing when it has none at
/// all: it stays within the border and clear of the areas `taken`.
pub(crate) fn labels(
    symbol: &Symbol,
    figure: &Figure,
    rect: Rect,
    orientation: Orientation,
    param: Option<&str>,
    taken: &[Rect],
) -> Labels {
    let origin = rect.center() + offset(symbol.origin().turned(orientation));
    let mut labels = Labels {
        texts: Vec::new(),
        has_param: false,
    };
    for shape in symbol.drawing() {
        match shape {
            symbol::Shape::Text { centre, text } => {
                let line = Line::new(text.as_str(), FONT);
                let place = origin + offset(*centre);
                labels.texts.push(line.at(place, TextAlign::Middle));
            }
            symbol::Shape::ParamName { centre } => {
                let place = origin + offset(*centre);
                let sizes = [FONT, SMALL_FONT];
                let texts = param.into_iter().flat_map(|param| {
                    sizes.map(|size| Line::new(param, size).at(place, TextAlign::Middle))
                });
                let is_free = |text: &Text| {
                    let area = text.rect();
                    figure.border.contains(area.expanded(MARGIN))
                        && !taken.iter().any(|other| other.overlaps(&area))
                };
                let text = texts.into_iter().find(is_free);
                labels.has_param = text.is_some();
                labels.texts.extend(text);
            }
            _ => {}
        }
    }
    labels
}

impl Area {
    /// Returns the smallest rectangle around the shape.
    pub fn bounds(&self) -> Rect {
        match self {
            Self::Circle { center, radius } => {
                let half = Vec2::new(*radius, *radius);
                Rect::from_corners(*center + half * -1.0, *center + half)
            }
            Self::Rectangle { rect, .. } => *rect,
            Self::Polygon(corners) => around(corners),
        }
    }

    /// Returns whether the shape has a whole rectangle. The corners of a rectangle
    /// count as sharp.
    fn contains(&self, rect: Rect) -> bool {
        let (min, max) = (rect.min(), rect.max());
        let mut corners =
            [min, Point::new(max.x, min.y), max, Point::new(min.x, max.y)].into_iter();
        match self {
            Self::Circle { center, radius } => corners.all(|corner| {
                let distance = corner - *center;
                distance.x.hypot(distance.y) <= *radius
            }),
            Self::Rectangle { rect: own, .. } => own.contains_rect(&rect),
            Self::Polygon(own) => corners.all(|corner| {
                let mut edges = edges(own);
                edges.all(|edge| dot(corner - edge.start, edge.normal) <= 0.0)
            }),
        }
    }

    /// Returns the distance of a port on the box from the shape, straight into the
    /// block.
    fn depth(&self, port: Anchor) -> f32 {
        let normal = port.normal();
        // Along the side, and into the block.
        let along = Vec2::new(normal.y.abs(), normal.x.abs());
        match self {
            Self::Circle { center, radius } => {
                let aside = dot(port.position - *center, along);
                radius - (radius * radius - aside * aside).max(0.0).sqrt()
            }
            Self::Rectangle { rect, radius } => {
                let half = dot(rect.size() * 0.5, along);
                let aside = dot(port.position - rect.center(), along).abs();
                let beyond = (aside - (half - radius)).clamp(0.0, *radius);
                radius - (radius * radius - beyond * beyond).max(0.0).sqrt()
            }
            Self::Polygon(corners) => {
                let place = |corner: Point| {
                    let offset = corner - port.position;
                    (dot(offset, along), -dot(offset, normal))
                };
                let depths = edges(corners).filter_map(|edge| {
                    let ((a, from), (b, to)) = (place(edge.start), place(edge.end));
                    if a.min(b) > 0.0 || a.max(b) < 0.0 {
                        return None;
                    }
                    Some(if a == b {
                        from.min(to)
                    } else {
                        from + (to - from) * (a / (a - b))
                    })
                });
                let depth = depths.fold(f32::INFINITY, f32::min);
                // The box touches the shape, so only rounding leaves a port without
                // an edge.
                if depth.is_finite() {
                    depth.max(0.0)
                } else {
                    0.0
                }
            }
        }
    }

    /// Returns the point of the shape in the direction `to` from the middle, and the
    /// unit vector that points out of the shape there. A convex shape that touches the
    /// four sides of its box has the middle of the box.
    pub(crate) fn exit(&self, to: Vec2) -> (Point, Vec2) {
        let center = self.bounds().center();
        let to = to * (1.0 / to.x.hypot(to.y));
        match self {
            Self::Circle { radius, .. } => (center + to * *radius, to),
            Self::Rectangle { rect, .. } => {
                let (min, max) = (rect.min(), rect.max());
                let corners = [min, Point::new(max.x, min.y), max, Point::new(min.x, max.y)];
                exit(&corners, center, to)
            }
            Self::Polygon(corners) => exit(corners, center, to),
        }
    }
}

fn exit(corners: &[Point], center: Point, to: Vec2) -> (Point, Vec2) {
    let exits = edges(corners).filter_map(|edge| {
        let speed = dot(to, edge.normal);
        let distance = dot(edge.start - center, edge.normal).max(0.0);
        (speed > 0.0).then_some((distance / speed, edge.normal))
    });
    let nearest = exits.min_by(|a, b| a.0.total_cmp(&b.0));
    nearest.map_or((center, to), |(distance, normal)| {
        (center + to * distance, normal)
    })
}

/// Edge of a convex polygon.
struct Edge {
    start: Point,
    end: Point,
    /// Unit vector out of the polygon.
    normal: Vec2,
}

fn edges(corners: &[Point]) -> impl Iterator<Item = Edge> {
    let next = |index: usize| corners[(index + 1) % corners.len()];
    let doubled = |index: usize| {
        let (a, b) = (corners[index], next(index));
        a.x * b.y - b.x * a.y
    };
    // Above 0 when the corners go around clockwise, with `y` down.
    let area: f32 = (0..corners.len()).map(doubled).sum();
    (0..corners.len()).map(move |index| {
        let (start, end) = (corners[index], next(index));
        let along = end - start;
        let scale = area.signum() / along.x.hypot(along.y);
        Edge {
            start,
            end,
            normal: Vec2::new(along.y, -along.x) * scale,
        }
    })
}

fn dot(a: Vec2, b: Vec2) -> f32 {
    a.x * b.x + a.y * b.y
}

/// Returns the smallest rectangle with all points.
fn around(points: &[Point]) -> Rect {
    let rects = points
        .iter()
        .map(|point| Rect::from_corners(*point, *point));
    rects
        .reduce(|all, rect| all.union(&rect))
        .unwrap_or_default()
}

impl Drawn {
    /// Returns a rectangle around the shape, of a curve the one of its control points.
    pub(crate) fn bounds(&self) -> Rect {
        match self {
            Self::Area(area) => area.bounds(),
            Self::Line(points) => around(points),
            Self::Curve(points) => around(points),
        }
    }
}
