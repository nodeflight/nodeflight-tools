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
use nf_core::catalog::symbol::{self, Border, Straight, Symbol};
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
    /// Circle at the border that belongs to the outline, with the same fill and line.
    pub bubble: Option<Bubble>,
    /// Parts in the border, in the order in which they are drawn. They have no fill.
    pub drawing: Vec<Drawn>,
}

/// Circle at the border of a symbol, as at the output of an inverter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bubble {
    pub center: Point,
    pub radius: f32,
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
        let stretch = stretch(symbol, rect, orientation);
        let placed = |p: symbol::Point| center + offset(p.turned(orientation));
        let turned = |p: &symbol::Point| {
            placed(symbol::Point {
                x: p.x,
                y: p.y * stretch,
            })
        };
        let outline = symbol.outline();
        let border = match outline.border() {
            Border::Circle { centre, radius } => Area::Circle {
                center: placed(*centre),
                radius: *radius as f32,
            },
            Border::Straight(Straight::Rectangle { from, to, radius }, _) => Area::Rectangle {
                rect: Rect::from_corners(turned(from), turned(to)),
                radius: *radius as f32,
            },
            Border::Straight(Straight::Polygon(polygon), _) => {
                Area::Polygon(polygon.corners().iter().map(turned).collect())
            }
        };
        let bubble = outline.bubble().map(|bubble| Bubble {
            center: placed(bubble.centre()),
            radius: bubble.radius as f32,
        });
        let origin = turned(&symbol.origin());
        let drawing = symbol.drawing().iter();
        Self {
            border,
            bubble,
            drawing: drawing
                .filter_map(|shape| drawn(shape, origin, orientation))
                .collect(),
        }
    }

    /// Returns whether the schedule has a dot beside the border, which has no straight
    /// side for a stripe.
    pub(crate) fn has_dot(&self) -> bool {
        !matches!(self.border, Area::Rectangle { .. })
    }

    /// Returns the line that continues a wire from a port on the box of the block to
    /// the outline; `None` for a port at the outline. A stretched block can have a port beside
    /// the whole outline, whose wire ends at the box.
    pub fn stub(&self, port: Anchor) -> Option<[Point; 2]> {
        let bubble = self.bubble.map(Bubble::area);
        let areas = std::iter::once(&self.border).chain(&bubble);
        let depth = areas.filter_map(|area| area.depth(port)).reduce(f32::min)?;
        let end = port.position + port.normal() * -depth;
        (depth > LEAST_STUB).then_some([port.position, end])
    }

    /// Returns the point where the outline ends in the direction `to` from `middle`, the one of
    /// the block, and the unit vector that points out of the outline there.
    pub(crate) fn exit(&self, middle: Point, to: Vec2) -> (Point, Vec2) {
        let to = to * (1.0 / to.x.hypot(to.y));
        let exit = self.border.exit(middle, to);
        let Some(bubble) = self.bubble.map(Bubble::area) else {
            return exit.unwrap_or((middle, to));
        };
        let own = bubble.exit(middle, to);
        match (exit, own) {
            // The border ends in the bubble.
            (Some((point, _)), Some(own)) if bubble.has(point) => own,
            (Some(exit), _) => exit,
            (None, own) => own.unwrap_or((middle, to)),
        }
    }
}

impl Bubble {
    pub fn area(self) -> Area {
        Area::Circle {
            center: self.center,
            radius: self.radius,
        }
    }
}

/// Returns the factor of the y of a symbol in the block `rect`.
fn stretch(symbol: &Symbol, rect: Rect, orientation: Orientation) -> f64 {
    let height = match orientation {
        Orientation::Right | Orientation::Left => rect.size().y,
        Orientation::Down | Orientation::Up => rect.size().x,
    };
    symbol.outline().stretch(f64::from(height))
}

fn offset(point: symbol::Point) -> Vec2 {
    Vec2::new(point.x as f32, point.y as f32)
}

/// Returns a shape of the drawing; `None` for a text.
fn drawn(shape: &symbol::Shape, origin: Point, orientation: Orientation) -> Option<Drawn> {
    use symbol::{Figure, Shape};
    let (figure, stance) = match shape {
        Shape::Figure(figure, stance) => (figure, *stance),
        Shape::Text { .. } | Shape::ParamName { .. } => return None,
    };
    let place = |point: &symbol::Point| origin + offset(stance.place(*point, orientation));
    let places = |points: &[symbol::Point]| points.iter().map(place).collect();
    Some(match figure {
        Figure::Circle { centre, radius } => Drawn::Area(Area::Circle {
            center: place(centre),
            radius: *radius as f32,
        }),
        Figure::Rectangle { from, to, radius } => Drawn::Area(Area::Rectangle {
            rect: Rect::from_corners(place(from), place(to)),
            radius: *radius as f32,
        }),
        Figure::Polygon(corners) => Drawn::Area(Area::Polygon(places(corners.as_slice()))),
        Figure::Line(points) => Drawn::Line(places(points.as_slice())),
        Figure::Curve(points) => Drawn::Curve(points.each_ref().map(place)),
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
/// all: it stays within the border and clear of the bubble and of the areas `taken`.
pub(crate) fn labels(
    symbol: &Symbol,
    figure: &Figure,
    rect: Rect,
    orientation: Orientation,
    param: Option<&str>,
    taken: &[Rect],
) -> Labels {
    let symbol::Point { x, y } = symbol.origin();
    let y = y * stretch(symbol, rect, orientation);
    let origin = rect.center() + offset(symbol::Point { x, y }.turned(orientation));
    let bubble = figure.bubble.map(|bubble| bubble.area().bounds());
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
                        && !taken
                            .iter()
                            .chain(&bubble)
                            .any(|other| other.overlaps(&area))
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
        match self {
            Self::Circle { center, radius } => {
                let mut corners = corners(rect).into_iter();
                corners.all(|corner| length(corner - *center) <= *radius)
            }
            Self::Rectangle { rect: own, .. } => own.contains_rect(&rect),
            // The corners of the rectangle can be inside while a concave outline crosses it.
            Self::Polygon(own) => {
                self.has(rect.center()) && !edges(own).any(|edge| edge.crosses(rect))
            }
        }
    }

    /// Returns whether a point is in the shape.
    fn has(&self, point: Point) -> bool {
        match self {
            Self::Circle { center, radius } => length(point - *center) <= *radius,
            Self::Rectangle { rect, .. } => rect.contains(point),
            Self::Polygon(corners) => {
                let right = edges(corners).filter(|Edge { start, end, .. }| {
                    let is_across = (start.y > point.y) != (end.y > point.y);
                    let part = (point.y - start.y) / (end.y - start.y);
                    is_across && point.x < start.x + (end.x - start.x) * part
                });
                right.count() % 2 == 1
            }
        }
    }

    /// Returns the distance of a port on the box from the shape, straight into the
    /// block; `None` for a port that has no part of the shape in front of it.
    fn depth(&self, port: Anchor) -> Option<f32> {
        let normal = port.normal();
        // Along the side, and into the block.
        let along = Vec2::new(normal.y.abs(), normal.x.abs());
        let place = |point: Point| {
            let offset = point - port.position;
            (dot(offset, along), -dot(offset, normal))
        };
        let depth = match self {
            Self::Circle { center, radius } => {
                let (aside, middle) = place(*center);
                let half = radius * radius - aside * aside;
                (half >= 0.0).then(|| middle - half.sqrt())
            }
            Self::Rectangle { rect, radius } => {
                let half = dot(rect.size() * 0.5, along);
                let (aside, middle) = place(rect.center());
                let edge = middle - dot(rect.size() * 0.5, Vec2::new(along.y, along.x));
                let beyond = (aside.abs() - (half - radius)).max(0.0);
                let is_beside = aside.abs() > half;
                (!is_beside)
                    .then(|| edge + radius - (radius * radius - beyond * beyond).max(0.0).sqrt())
            }
            Self::Polygon(corners) => {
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
                depths.reduce(f32::min)
            }
        };
        // Rounding can place the shape before the port.
        depth.map(|depth| depth.max(0.0))
    }

    /// Returns the first point of the shape in the direction of the unit vector `to` from
    /// `middle` where the shape ends, and the unit vector that points out of it there; `None`
    /// when there is none.
    fn exit(&self, middle: Point, to: Vec2) -> Option<(Point, Vec2)> {
        match self {
            Self::Circle { center, radius } => {
                let offset = *center - middle;
                let (ahead, aside) = (dot(offset, to), cross(offset, to));
                let half = radius * radius - aside * aside;
                let distance = ahead + half.max(0.0).sqrt();
                if half < 0.0 || distance < 0.0 {
                    return None;
                }
                let point = middle + to * distance;
                Some((point, (point - *center) * (1.0 / radius)))
            }
            Self::Rectangle { rect, .. } => exit(&corners(*rect), middle, to),
            Self::Polygon(corners) => exit(corners, middle, to),
        }
    }
}

fn corners(rect: Rect) -> [Point; 4] {
    let (min, max) = (rect.min(), rect.max());
    [min, Point::new(max.x, min.y), max, Point::new(min.x, max.y)]
}

fn exit(corners: &[Point], middle: Point, to: Vec2) -> Option<(Point, Vec2)> {
    let exits = edges(corners).filter_map(|edge| {
        let speed = dot(to, edge.normal);
        // On different sides of the ray, or on it.
        let sides = [edge.start, edge.end].map(|end| cross(end - middle, to));
        let distance = dot(edge.start - middle, edge.normal) / speed;
        let is_met = speed > 0.0 && sides[0] * sides[1] <= 0.0 && distance >= 0.0;
        is_met.then_some((distance, edge.normal))
    });
    let (distance, normal) = exits.min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some((middle + to * distance, normal))
}

/// Edge of a polygon.
struct Edge {
    start: Point,
    end: Point,
    /// Unit vector out of the polygon.
    normal: Vec2,
}

impl Edge {
    /// Returns whether a part of the edge is inside a rectangle, not only on its sides.
    fn crosses(&self, rect: Rect) -> bool {
        let (min, max, along) = (rect.min(), rect.max(), self.end - self.start);
        let (mut from, mut to) = (0.0_f32, 1.0_f32);
        for (start, along, min, max) in [
            (self.start.x, along.x, min.x, max.x),
            (self.start.y, along.y, min.y, max.y),
        ] {
            if along == 0.0 {
                if start <= min || start >= max {
                    return false;
                }
            } else {
                let (a, b) = ((min - start) / along, (max - start) / along);
                from = from.max(a.min(b));
                to = to.min(a.max(b));
            }
        }
        from < to
    }
}

/// Returns the edges of a polygon. Rounding can make two corners equal, which have no edge
/// between them.
fn edges(corners: &[Point]) -> impl Iterator<Item = Edge> {
    let next = |index: usize| corners[(index + 1) % corners.len()];
    let doubled = |index: usize| {
        // From the first corner, since the products of large coordinates are not exact.
        cross(corners[index] - corners[0], next(index) - corners[0])
    };
    // Above 0 when the corners go around clockwise, with `y` down.
    let area: f32 = (0..corners.len()).map(doubled).sum();
    (0..corners.len()).filter_map(move |index| {
        let (start, end) = (corners[index], next(index));
        let along = end - start;
        let scale = area.signum() / length(along);
        (start != end).then_some(Edge {
            start,
            end,
            normal: Vec2::new(along.y, -along.x) * scale,
        })
    })
}

fn dot(a: Vec2, b: Vec2) -> f32 {
    a.x * b.x + a.y * b.y
}

/// Returns the area between two vectors, above 0 when `b` is clockwise from `a`.
fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

fn length(vector: Vec2) -> f32 {
    vector.x.hypot(vector.y)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn polygon(corners: &[(f32, f32)]) -> Area {
        Area::Polygon(corners.iter().map(|&(x, y)| Point::new(x, y)).collect())
    }

    #[test]
    fn a_notch_between_the_corners_of_a_rectangle_is_not_in_it() {
        let notched = |tip: f32| {
            polygon(&[
                (-40.0, -20.0),
                (-40.0, -2.0),
                (tip, 0.0),
                (-40.0, 2.0),
                (-40.0, 20.0),
                (40.0, 20.0),
                (40.0, -20.0),
            ])
        };
        let around = |x: f32, half: f32| {
            Rect::from_corners(Point::new(x - half, -half), Point::new(x + half, half))
        };
        assert!(notched(-12.0).contains(around(0.0, 10.0)));
        // A side of the rectangle can touch the outline.
        assert!(notched(-10.0).contains(around(0.0, 10.0)));
        for tip in [-8.0, -2.0, 5.0, 20.0] {
            assert!(!notched(tip).contains(around(0.0, 10.0)), "{tip}");
        }
        // No edge crosses a rectangle in the notch, or around the outline.
        assert!(!notched(30.0).contains(around(-35.0, 0.5)));
        assert!(!notched(-10.0).contains(around(0.0, 50.0)));
    }

    /// The ray leaves the outline, and crosses the arm above it later.
    #[test]
    fn the_first_edge_is_the_exit() {
        let outline = polygon(&[
            (-30.0, -20.0),
            (30.0, -20.0),
            (30.0, -12.0),
            (6.0, -10.0),
            (5.0, 0.0),
            (6.0, 20.0),
            (-30.0, 20.0),
        ]);
        let side = std::f32::consts::FRAC_1_SQRT_2;
        let exit = outline.exit(Point::new(0.0, 0.0), Vec2::new(side, -side));
        let (point, normal) = exit.expect("ray meets the outline");
        let expected = 50.0 / 9.0;
        assert!((point.x - expected).abs() < 1e-4 && (point.y + expected).abs() < 1e-4);
        assert!(normal.x > 0.9 && normal.y > 0.0, "{normal:?}");
    }
}
