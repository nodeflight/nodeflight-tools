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

//! Places and SVG elements of texts.

use egui_flowgraph_geom::{Anchor, Block, Point, Rect, Side, Vec2, escape_xml};

use crate::diagram::{NodeId, PortId};

/// Height of block names, the default of the SVG export of the widget.
pub(crate) const FONT: f32 = 12.0;
/// Height of port names and of the other texts in and at a block.
pub(crate) const SMALL_FONT: f32 = FONT * 0.75;
/// Distance of two lines, relative to the height of the text.
const LINE: f32 = 1.2;

/// Horizontal alignment of a text at its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    Start,
    Middle,
    End,
}

/// One line of text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub(crate) text: String,
    pub(crate) size: f32,
}

impl Line {
    pub(crate) fn new(text: impl Into<String>, size: f32) -> Self {
        let text = text.into();
        Self { text, size }
    }

    pub(crate) fn width(&self) -> f32 {
        width(&self.text, self.size)
    }

    pub(crate) fn height(&self) -> f32 {
        self.size * LINE
    }

    /// Returns the rectangle of the line that is vertically centred on
    /// `position`.
    pub(crate) fn place(&self, position: Point, align: Align) -> Rect {
        let width = self.width();
        let left = match align {
            Align::Start => 0.0,
            Align::Middle => width / 2.0,
            Align::End => width,
        };
        let min = Point::new(position.x - left, position.y - self.size / 2.0);
        Rect::from_min_size(min, Vec2::new(width, self.size))
    }

    /// Returns the element that draws the line at the same place.
    pub(crate) fn element(&self, position: Point, align: Align, attributes: &str) -> String {
        let anchor = match align {
            Align::Start => "start",
            Align::Middle => "middle",
            Align::End => "end",
        };
        format!(
            r#"<text x="{}" y="{}" font-size="{}" text-anchor="{anchor}"{attributes}>{}</text>"#,
            number(position.x),
            // Renderers differ in their support of `dominant-baseline`.
            number(position.y + self.size * 0.35),
            number(self.size),
            escape_xml(&self.text),
        )
    }
}

/// Returns the width of a text, an estimate for a common sans-serif font.
pub(crate) fn width(text: &str, size: f32) -> f32 {
    // East Asian characters are as wide as high.
    let widths = text
        .chars()
        .map(|c| if c < '\u{1100}' { 0.58 } else { 1.0 });
    widths.sum::<f32>() * size
}

/// Name of a port in its block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PortName {
    /// The SVG export of the widget writes it, in this rectangle.
    Level(Rect),
    /// The drawing writes it from bottom to top, in this rectangle.
    Upright(Rect),
}

impl PortName {
    pub(crate) fn place(self) -> Rect {
        let (Self::Level(place) | Self::Upright(place)) = self;
        place
    }
}

/// Returns the names of the ports of a block, in the order of the ports. The
/// names of the top or the bottom are upright when they would overlap.
pub(crate) fn port_names(block: &Block<'_, NodeId<'_>, PortId<'_>, ()>) -> Vec<PortName> {
    let anchors: Vec<Anchor> = block.ports.iter().map(|port| block.anchor(port)).collect();
    let names = block.ports.iter().zip(&anchors);
    let level = names.map(|(port, anchor)| level_name(*anchor, port.id.name()));
    let level: Vec<Rect> = level.collect();
    let is_crowded = |side: Side| {
        let places = level.iter().zip(&anchors);
        let places = places.filter(|(_, anchor)| anchor.side == side);
        // The ports of a side are in their order, at equal distances. The
        // estimate of the width is on the high side for most names.
        let places: Vec<(f32, f32)> = places
            .map(|(place, _)| (place.center().x, place.size().x * 0.9))
            .collect();
        let mut pairs = places.windows(2);
        pairs.any(|pair| pair[1].0 - pair[0].0 < (pair[0].1 + pair[1].1) / 2.0)
    };
    let crowded = [Side::Top, Side::Bottom].map(|side| (side, is_crowded(side)));
    let names = level.iter().zip(&anchors);
    let names = names.map(|(place, anchor)| {
        if !crowded.contains(&(anchor.side, true)) {
            return PortName::Level(*place);
        }
        let (along, inward) = (place.size().x, anchor.normal() * -1.0);
        let near = anchor.position + inward * (SMALL_FONT * 0.4);
        let half = Vec2::new(SMALL_FONT / 2.0, 0.0);
        PortName::Upright(Rect::from_corners(
            near + half * -1.0,
            near + half + inward * along,
        ))
    });
    names.collect()
}

/// Returns the rectangle where the SVG export of the widget writes a port
/// name.
fn level_name(anchor: Anchor, name: &str) -> Rect {
    let (align, inset) = match anchor.side {
        Side::Left => (Align::Start, 0.4),
        Side::Right => (Align::End, 0.4),
        Side::Top | Side::Bottom => (Align::Middle, 0.7),
    };
    let position = anchor.position + anchor.normal() * (-inset * SMALL_FONT);
    Line::new(name, SMALL_FONT).place(position, align)
}

/// Returns the element that writes a port name from bottom to top.
pub(crate) fn upright(place: Rect, name: &str) -> String {
    let center = place.center();
    let (x, y) = (number(center.x), number(center.y));
    let turn = format!(r#" transform="rotate(-90 {x} {y})""#);
    Line::new(name, SMALL_FONT).element(center, Align::Middle, &turn)
}

/// Formats a coordinate with up to two decimals.
pub(crate) fn number(value: f32) -> String {
    let text = format!("{value:.2}");
    match text.trim_end_matches('0').trim_end_matches('.') {
        "-0" => "0".to_owned(),
        text => text.to_owned(),
    }
}
