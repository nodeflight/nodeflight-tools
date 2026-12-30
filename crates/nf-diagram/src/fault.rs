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

//! Mark of a block with an error, a warning or a note.

use egui_flowgraph::Transform;
use egui_flowgraph::egui::{Color32, Painter, Shape, Stroke, Visuals, vec2};
use egui_flowgraph::geom::{Point, Rect, Vec2};
use nf_core::diagnostic::Severity;

/// Diameter of the mark, and its least one on the screen, in points.
const SIZE: f32 = 14.0;
const MIN_SIZE: f32 = 11.0;
/// Distances between the block and the mark. The one across leaves room for the handle at
/// the corner of a selected block, as the sign of a dangerous block does.
const DISTANCE: Vec2 = Vec2::new(5.0, -2.0);

/// Colours of the disc and of the drawing in it, for every theme. The yellow of a dangerous
/// block is another one.
const ERROR: Color32 = Color32::from_rgb(0xd3, 0x2f, 0x2f);
const WARNING: Color32 = Color32::from_rgb(0xe6, 0x5c, 0x00);
const NOTE: Color32 = Color32::from_rgb(0x1f, 0x6f, 0xc4);
const INK: Color32 = Color32::WHITE;

/// Disc at a corner of a block: with a cross for an error, with an exclamation mark for a
/// warning, with the sign for unequal values for a note.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FaultMark {
    severity: Severity,
    /// A line per finding.
    pub(crate) text: String,
    corner: Corner,
}

/// Corner of the mark that is next to the block, and the directions away from the block.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Corner {
    anchor: Point,
    away: Vec2,
}

impl Corner {
    fn rect(self, size: f32) -> Rect {
        Rect::from_corners(self.anchor, self.anchor + self.away * size)
    }
}

impl FaultMark {
    /// Places the mark at the first corner of `block` where it covers nothing of `others`.
    /// The order starts at the top right, away from the name of a stage.
    pub(crate) fn place(severity: Severity, text: String, block: Rect, others: &[Rect]) -> Self {
        let (min, max) = (block.min(), block.max());
        let corners = [
            (max.x, min.y, 1.0, -1.0),
            (max.x, max.y, 1.0, 1.0),
            (min.x, max.y, -1.0, 1.0),
            (min.x, min.y, -1.0, -1.0),
        ];
        let corners = corners.map(|(x, y, right, down)| Corner {
            anchor: Point::new(x + right * DISTANCE.x, y + down * DISTANCE.y),
            away: Vec2::new(right, down),
        });
        let is_free = |corner: &&Corner| {
            !others
                .iter()
                .any(|other| other.overlaps(&corner.rect(SIZE)))
        };
        Self {
            severity,
            text,
            corner: *corners.iter().find(is_free).unwrap_or(&corners[0]),
        }
    }

    /// Returns the area of the mark at a scale: at a small zoom it is larger than in the
    /// drawing. `moved` is the distance of a dragged block from its place.
    pub(crate) fn rect(&self, scale: f32, moved: Vec2) -> Rect {
        let size = SIZE.max(MIN_SIZE / scale);
        self.corner.rect(size).translated(moved)
    }

    pub(crate) fn paint(
        &self,
        painter: &Painter,
        transform: &Transform,
        moved: Vec2,
        visuals: &Visuals,
    ) {
        let rect = transform.rect_to_screen(self.rect(transform.scale(), moved));
        let (center, radius) = (rect.center(), rect.width() / 2.0);
        let fill = match self.severity {
            Severity::Error => ERROR,
            Severity::Warning => WARNING,
            Severity::Info => NOTE,
        };
        let edge = Stroke::new(radius * 0.15, visuals.panel_fill);
        painter.circle(center, radius, fill, edge);
        let at = |x: f32, y: f32| center + radius * vec2(x, y);
        let ink = Stroke::new(radius * 0.28, INK);
        match self.severity {
            Severity::Error => {
                painter.line_segment([at(-0.36, -0.36), at(0.36, 0.36)], ink);
                painter.line_segment([at(-0.36, 0.36), at(0.36, -0.36)], ink);
            }
            Severity::Info => {
                let ink = Stroke::new(radius * 0.2, INK);
                for y in [-0.2, 0.2] {
                    painter.line_segment([at(-0.48, y), at(0.48, y)], ink);
                }
                painter.line_segment([at(-0.26, 0.56), at(0.26, -0.56)], ink);
            }
            Severity::Warning => {
                painter.line_segment([at(0.0, -0.56), at(0.0, 0.12)], ink);
                painter.add(Shape::circle_filled(at(0.0, 0.47), radius * 0.17, INK));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(others: &[Rect]) -> FaultMark {
        let block = Rect::from_corners(Point::new(0.0, 0.0), Point::new(60.0, 40.0));
        FaultMark::place(Severity::Error, String::new(), block, others)
    }

    #[test]
    fn a_mark_keeps_clear_of_what_is_beside_its_block() {
        let first = place(&[]).rect(1.0, Vec2::default());
        assert!(first.center().x > 60.0 && first.center().y < 0.0);
        let second = place(&[first]).rect(1.0, Vec2::default());
        assert!(second.center().x > 60.0 && second.center().y > 40.0);
        let third = place(&[first, second]).rect(1.0, Vec2::default());
        assert!(third.center().x < 0.0 && third.center().y > 40.0);
    }

    #[test]
    fn a_mark_has_a_least_size_on_the_screen() {
        let mark = place(&[]);
        for (scale, size) in [(0.25, 11.0), (0.5, 11.0), (1.0, 14.0), (2.0, 28.0)] {
            let rect = mark.rect(scale, Vec2::default());
            assert!((rect.size().x * scale - size).abs() < 0.01, "{scale}");
            assert_eq!(rect.min().x, 65.0);
        }
    }
}
