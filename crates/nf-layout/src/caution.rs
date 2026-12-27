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

//! Marks for what a user has to know before using a block.

use egui_flowgraph_geom::{Point, Rect, Vec2};
use nf_core::catalog::{Class, Module};

use crate::stripe::Background;
use crate::text::Text;

/// What a user has to know about a module, or about the blocks in a graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caution {
    /// The module, or one in the graph, has the class `dangerous`. Drawings have a sign
    /// then.
    pub is_dangerous: bool,
    /// One line for a module, and one per block for a graph.
    pub text: String,
}

impl Caution {
    /// Returns the caution of a module with a class or a warning.
    pub fn of_module(module: &Module) -> Option<Self> {
        let is_dangerous = module.class == Some(Class::Dangerous);
        let text = match &module.warning {
            Some(warning) => warning.clone(),
            None if is_dangerous => "Dangerous module".to_owned(),
            None => return None,
        };
        Some(Self { is_dangerous, text })
    }
}

/// Width and height of the sign of a dangerous block.
const SIZE: Vec2 = Vec2::new(16.0, 14.0);
/// Distance across between the block and the sign, which leaves room for the handle that
/// an editor has at the corner of a selected block.
const DISTANCE: f32 = 5.0;
/// Part of the height of the sign that is beside the block.
const BESIDE: f32 = 2.0;

/// Sign at a corner of a dangerous block: a triangle with an exclamation mark.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DangerSign {
    rect: Rect,
    /// Corner of `rect` that is next to the block.
    anchor: Point,
}

impl DangerSign {
    /// Places the sign at the first corner of `block` where it covers none of the texts
    /// beside the block. The order starts at the top right, away from the name of a
    /// stage.
    pub(crate) fn place(block: Rect, beside: &[Text]) -> Self {
        let (min, max) = (block.min(), block.max());
        let corners = [
            (max.x, min.y, 1.0, -1.0),
            (max.x, max.y, 1.0, 1.0),
            (min.x, max.y, -1.0, 1.0),
            (min.x, min.y, -1.0, -1.0),
        ];
        let places = corners.map(|(x, y, right, down)| {
            let anchor = Point::new(x + right * DISTANCE, y - down * BESIDE);
            let end = Point::new(anchor.x + right * SIZE.x, anchor.y + down * SIZE.y);
            let rect = Rect::from_corners(
                Point::new(anchor.x.min(end.x), anchor.y.min(end.y)),
                Point::new(anchor.x.max(end.x), anchor.y.max(end.y)),
            );
            Self { rect, anchor }
        });
        let is_free = |sign: &&Self| !beside.iter().any(|text| text.rect().overlaps(&sign.rect));
        *places.iter().find(is_free).unwrap_or(&places[0])
    }

    /// Returns the sign for a legend, with its centre at `center`.
    pub fn at(center: Point) -> Self {
        let rect = Rect::from_min_size(center + SIZE * -0.5, SIZE);
        Self {
            rect,
            anchor: center,
        }
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// Returns the sign `factor` times as large, with the corner next to the block at the
    /// same place, moved by `distance`.
    pub fn scaled(&self, factor: f32, distance: Vec2) -> Self {
        let place = |point: Point| self.anchor + (point - self.anchor) * factor + distance;
        Self {
            rect: Rect::from_corners(place(self.rect.min()), place(self.rect.max())),
            anchor: self.anchor + distance,
        }
    }

    /// Returns the corners of the triangle.
    pub fn triangle(&self) -> [Point; 3] {
        let (min, max) = (self.rect.min(), self.rect.max());
        [
            Point::new(self.rect.center().x, min.y),
            max,
            Point::new(min.x, max.y),
        ]
    }

    /// Returns the bar and the dot of the exclamation mark.
    pub fn exclamation(&self) -> [Rect; 2] {
        // Fractions of the height, and of it for the width as well.
        let part = |top: f32, bottom: f32| {
            let (center, height) = (self.rect.center().x, self.rect.size().y);
            let half = height * 0.07;
            let y = |fraction: f32| self.rect.min().y + height * fraction;
            Rect::from_corners(
                Point::new(center - half, y(top)),
                Point::new(center + half, y(bottom)),
            )
        };
        [part(0.36, 0.68), part(0.77, 0.90)]
    }
}

/// Red, green and blue of the area of a [`DangerSign`], for every background.
pub const DANGER: [u8; 3] = [0xff, 0xc1, 0x07];
/// Red, green and blue of its line and its exclamation mark.
pub const DANGER_INK: [u8; 3] = [0x26, 0x20, 0x00];

/// Look of a wire that carries a permit. The width and the dashes tell it from the
/// others without colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArmingWire;

impl ArmingWire {
    pub const WIDTH: f32 = 2.5;
    /// Lengths of the dashes and the gaps.
    pub const DASH: [f32; 2] = [12.0, 3.0];

    /// Returns red, green and blue: a magenta that no schedule has.
    pub fn colour(background: Background) -> [u8; 3] {
        match background {
            Background::Light => [0xc8, 0x0a, 0x9a],
            Background::Dark => [0xff, 0x6a, 0xd5],
        }
    }
}

#[cfg(test)]
mod tests {
    use egui_flowgraph_geom::TextAlign;

    use super::*;
    use crate::text::{FONT, Line};

    #[test]
    fn a_sign_keeps_clear_of_the_texts_beside_its_block() {
        let block = Rect::from_corners(Point::new(0.0, 0.0), Point::new(60.0, 40.0));
        let sign = DangerSign::place(block, &[]);
        assert!(sign.rect().center().x > 60.0 && sign.rect().center().y < 0.0);
        let text = Line::new("long name of a block", FONT);
        let above = text.at(Point::new(30.0, -10.0), TextAlign::Middle);
        let sign = DangerSign::place(block, std::slice::from_ref(&above));
        assert!(sign.rect().center().x > 60.0 && sign.rect().center().y > 40.0);
        assert!(!sign.rect().overlaps(&above.rect()));
    }

    #[test]
    fn a_larger_sign_stays_at_its_corner() {
        let block = Rect::from_corners(Point::new(0.0, 0.0), Point::new(60.0, 40.0));
        let sign = DangerSign::place(block, &[]);
        let large = sign.scaled(3.0, Vec2::new(5.0, 0.0));
        assert_eq!(large.rect().min().x, sign.rect().min().x + 5.0);
        assert_eq!(large.rect().max().y, sign.rect().max().y);
        assert_eq!(large.rect().size(), sign.rect().size() * 3.0);
        for part in large.exclamation() {
            assert!(large.rect().contains_rect(&part));
        }
    }
}
