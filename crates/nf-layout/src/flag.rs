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

//! Flag that shows a label or a tag.
//!
//! The place follows from the name, the position and the orientation of the item, so
//! that every drawing has the same ends of the wires.

use egui_flowgraph_geom::{self as geom, Rect, TextAlign, TextDirection, Vec2};
use nf_core::model::{Label, Named, Orientation, Point, Size, Tag};

use crate::caution::ArmingWire;
use crate::shape::Rectangle;
use crate::text::{Line, SMALL_FONT, Text};

/// Size across the signal. Less than the 13 units between the closest ports of a block
/// with a symbol, so that the flags at two of them only touch with their lines.
const HEIGHT: i32 = 12;
/// Length of the point.
const POINT: i32 = 6;
/// Twice the length per character of the name, which is 0.72 of the height of the text.
/// Names have ASCII characters only. Common sans-serif fonts take 0.50 to 0.57 on
/// average, and up to 0.75 for capitals, which the rounding covers.
const CHARACTER_2: i32 = 13;
/// Length of the point, and one unit for the line at the tail.
const ENDS: i32 = POINT + 1;
/// The length is a multiple of it, as the default sizes of the other items are.
const GRID: i32 = 10;

/// Shape of a flag: a rectangle with a point at one end, in the direction of the signal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flag {
    rect: Rect,
    /// Side of the point.
    orientation: Orientation,
    is_arming: bool,
}

/// End of a flag at which its wires are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Tail,
    Point,
}

/// Returns the length of the flag of a name.
fn length(name: &str) -> i32 {
    let count = i32::try_from(name.chars().count()).unwrap_or(i32::MAX);
    let double = count.saturating_mul(CHARACTER_2).saturating_add(2 * ENDS);
    let steps = double / (2 * GRID) + i32::from(double % (2 * GRID) != 0);
    steps * GRID
}

/// Returns the area of the flag of a label, whose wire ends at the tail.
pub(crate) fn of_label(label: &Label) -> Rectangle {
    area(label.name(), label.position, label.orientation, End::Tail)
}

/// Returns the area of the flag of a tag, whose wires start at the point.
pub(crate) fn of_tag(label: &Label, tag: &Tag) -> Rectangle {
    area(label.name(), tag.position, tag.orientation, End::Point)
}

/// Returns the area of a flag with the end `end` at `at`.
fn area(name: &str, at: Point, orientation: Orientation, end: End) -> Rectangle {
    let length = length(name);
    let (width, height) = match orientation {
        Orientation::Right | Orientation::Left => (length, HEIGHT),
        Orientation::Up | Orientation::Down => (HEIGHT, length),
    };
    // Whether the flag extends from `at` to higher coordinates.
    let is_after = match orientation {
        Orientation::Right | Orientation::Down => end == End::Tail,
        Orientation::Left | Orientation::Up => end == End::Point,
    };
    let along = if is_after { 0 } else { length };
    let (left, up) = match orientation {
        Orientation::Right | Orientation::Left => (along, HEIGHT / 2),
        Orientation::Up | Orientation::Down => (HEIGHT / 2, along),
    };
    Rectangle {
        position: Point {
            x: at.x.saturating_sub(left),
            y: at.y.saturating_sub(up),
        },
        size: Size::new(width, height).expect("a flag has a positive size"),
    }
}

impl Flag {
    pub(crate) fn new(rect: Rect, orientation: Orientation, is_arming: bool) -> Self {
        Self {
            rect,
            orientation,
            is_arming,
        }
    }

    /// Returns whether the wires of the label carry a permit. The line of the flag has
    /// the colour and the width of an [`ArmingWire`] then, and the parts of
    /// [`dashes`](Self::dashes).
    pub fn is_arming(&self) -> bool {
        self.is_arming
    }

    /// Returns the width of the line, the one of the wires.
    pub(crate) fn width(&self) -> f32 {
        if self.is_arming {
            ArmingWire::WIDTH
        } else {
            1.5
        }
    }

    /// Returns the corners of the outline, which is convex. The third one is the tip.
    pub fn corners(&self) -> [geom::Point; 5] {
        let (min, max, center) = (self.rect.min(), self.rect.max(), self.rect.center());
        let point = POINT as f32;
        let corners = match self.orientation {
            Orientation::Right => [
                (min.x, min.y),
                (max.x - point, min.y),
                (max.x, center.y),
                (max.x - point, max.y),
                (min.x, max.y),
            ],
            Orientation::Left => [
                (max.x, max.y),
                (min.x + point, max.y),
                (min.x, center.y),
                (min.x + point, min.y),
                (max.x, min.y),
            ],
            Orientation::Up => [
                (min.x, max.y),
                (min.x, min.y + point),
                (center.x, min.y),
                (max.x, min.y + point),
                (max.x, max.y),
            ],
            Orientation::Down => [
                (max.x, min.y),
                (max.x, max.y - point),
                (center.x, max.y),
                (min.x, max.y - point),
                (min.x, min.y),
            ],
        };
        corners.map(|(x, y)| geom::Point::new(x, y))
    }

    /// Returns the open lines that make up the dashed outline. The gaps are in the long
    /// edges only, since one at a corner or at the tip hides the shape.
    pub fn dashes(&self) -> Vec<Vec<geom::Point>> {
        let [tail, base, tip, other_base, other_tail] = self.corners();
        let edges = [(tail, base), (other_tail, other_base)];
        let edge = base - tail;
        let length = edge.x.abs().max(edge.y.abs());
        let [dash, gap] = ArmingWire::DASH;
        let count = (length / (dash + gap)).round().max(1.0);
        // Ends of each gap as fractions of an edge.
        let half = gap / length / 2.0;
        let gaps = (0..count as usize).map(|index| {
            let center = (index as f32 + 0.5) / count;
            (center - half, center + half)
        });
        let gaps: Vec<(f32, f32)> = gaps.collect();
        let at = |(start, end): (geom::Point, geom::Point), part: f32| start + (end - start) * part;
        let (first, last) = (gaps[0].0, gaps[gaps.len() - 1].1);
        let mut lines = vec![
            vec![at(edges[0], first), tail, other_tail, at(edges[1], first)],
            vec![
                at(edges[0], last),
                base,
                tip,
                other_base,
                at(edges[1], last),
            ],
        ];
        for pair in gaps.windows(2) {
            let (start, end) = (pair[0].1, pair[1].0);
            lines.extend(edges.map(|edge| vec![at(edge, start), at(edge, end)]));
        }
        lines
    }
}

/// Places the name of a label in the flag at `rect`, in the middle between the tail and
/// the point. It reads from left to right, and from bottom to top in a flag that faces
/// up or down.
pub(crate) fn name(name: &str, rect: Rect, orientation: Orientation) -> Text {
    let half = POINT as f32 / 2.0;
    let (offset, direction) = match orientation {
        Orientation::Right => (Vec2::new(-half, 0.0), TextDirection::Level),
        Orientation::Left => (Vec2::new(half, 0.0), TextDirection::Level),
        Orientation::Up => (Vec2::new(0.0, half), TextDirection::Upright),
        Orientation::Down => (Vec2::new(0.0, -half), TextDirection::Upright),
    };
    let line = Line::new(name, SMALL_FONT);
    Text {
        direction,
        ..line.at(rect.center() + offset, TextAlign::Middle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Orientation; 4] = [
        Orientation::Right,
        Orientation::Left,
        Orientation::Up,
        Orientation::Down,
    ];

    #[test]
    fn the_length_follows_the_number_of_characters() {
        let lengths = [1, 5, 12, 30, 64].map(|count| length(&"a".repeat(count)));
        assert_eq!(lengths, [20, 40, 90, 210, 430]);
    }

    #[test]
    fn a_flag_has_its_end_at_the_position() {
        let at = Point { x: 100, y: 50 };
        for orientation in ALL {
            for end in [End::Tail, End::Point] {
                let area = area("armed", at, orientation, end);
                let Point { x, y } = area.position;
                let (right, bottom) = (area.right(), area.bottom());
                let rect = Rect::from_corners(
                    geom::Point::new(x as f32, y as f32),
                    geom::Point::new(right as f32, bottom as f32),
                );
                let corners = Flag::new(rect, orientation, false).corners();
                let place = match end {
                    End::Tail => corners[0] + (corners[4] - corners[0]) * 0.5,
                    End::Point => corners[2],
                };
                assert_eq!(
                    place,
                    geom::Point::new(100.0, 50.0),
                    "{orientation:?} {end:?}"
                );
            }
        }
    }

    #[test]
    fn the_gaps_of_a_dashed_line_are_in_the_long_edges() {
        for (width, gaps) in [(20.0, 1), (40.0, 2), (90.0, 6)] {
            let rect = Rect::from_min_size(geom::Point::default(), Vec2::new(width, 12.0));
            let flag = Flag::new(rect, Orientation::Right, true);
            let lines = flag.dashes();
            assert_eq!(lines.len(), 2 * gaps, "{width}");
            let points: Vec<_> = lines.iter().flatten().collect();
            for corner in flag.corners() {
                assert!(points.contains(&&corner), "{width}: {corner:?}");
            }
            let level = lines.iter().flat_map(|line| line.windows(2));
            let level = level.filter(|pair| pair[0].y == pair[1].y);
            let drawn: f32 = level.map(|pair| (pair[1].x - pair[0].x).abs()).sum();
            let expected = 2.0 * (width - 6.0 - 3.0 * gaps as f32);
            assert!((drawn - expected).abs() < 0.01, "{width}: {drawn}");
        }
    }

    #[test]
    fn the_name_is_between_the_tail_and_the_point() {
        for orientation in ALL {
            for name in ["a", "armed", "a_name_with_many_characters_in"] {
                let area = area(name, Point { x: 0, y: 0 }, orientation, End::Tail);
                let min = geom::Point::new(area.position.x as f32, area.position.y as f32);
                let size = Vec2::new(area.size.width() as f32, area.size.height() as f32);
                let rect = Rect::from_min_size(min, size);
                let [a, b, _, _, c] = Flag::new(rect, orientation, false).corners();
                let body = Rect::from_corners(a, b).union(&Rect::from_corners(a, c));
                let text = super::name(name, rect, orientation).rect();
                assert!(body.contains_rect(&text), "{orientation:?} {name}");
            }
        }
    }
}
