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

use egui_flowgraph_geom::{Point, Rect, TextAlign, TextDirection, TextPlace, escape_xml};

/// Height of block names, the default of the SVG export of the widget.
pub(crate) const FONT: f32 = 12.0;
/// Height of port names and of the other texts in and at a block.
pub(crate) const SMALL_FONT: f32 = FONT * 0.75;
/// Height of port names in the widget, which has the factor in no public item.
pub(crate) const WIDGET_PORT_FONT: f32 = FONT * 0.85;
/// Distance of the baseline from half the height, relative to the height.
pub(crate) const BASELINE: f32 = 0.35;
/// Distance of two lines, relative to the height of the text.
const LINE: f32 = 1.2;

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

    /// Returns the line with its place. `position` is at half the height.
    pub(crate) fn at(self, position: Point, align: TextAlign) -> Text {
        let Self { text, size } = self;
        Text {
            text,
            size,
            position,
            align,
        }
    }
}

/// Line of text with its place.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub text: String,
    /// Height of the font.
    pub size: f32,
    /// Point of the text that `align` names, at half the height.
    pub position: Point,
    pub align: TextAlign,
}

impl Text {
    /// Returns the area of the text, by an estimate of its width.
    pub fn rect(&self) -> Rect {
        let place = TextPlace {
            position: self.position,
            align: self.align,
            direction: TextDirection::Level,
            size: self.size,
            width: width(&self.text, self.size),
        };
        place.rect()
    }

    /// Returns the SVG element that draws the text.
    pub(crate) fn element(&self, attributes: &str) -> String {
        let anchor = match self.align {
            TextAlign::Start => "start",
            TextAlign::Middle => "middle",
            TextAlign::End => "end",
        };
        format!(
            r#"<text x="{}" y="{}" font-size="{}" text-anchor="{anchor}"{attributes}>{}</text>"#,
            number(self.position.x),
            // Renderers differ in their support of `dominant-baseline`.
            number(self.position.y + self.size * BASELINE),
            number(self.size),
            escape_xml(&self.text),
        )
    }
}

/// Returns the width of a text, an estimate for a common sans-serif font. The one
/// of the widget is the same for port names, and too small for notes and other
/// texts with East Asian characters.
fn width(text: &str, size: f32) -> f32 {
    // East Asian characters are as wide as high.
    let widths = text
        .chars()
        .map(|c| if c < '\u{1100}' { 0.58 } else { 1.0 });
    widths.sum::<f32>() * size
}

/// Formats a coordinate with up to two decimals.
pub(crate) fn number(value: f32) -> String {
    let text = format!("{value:.2}");
    match text.trim_end_matches('0').trim_end_matches('.') {
        "-0" => "0".to_owned(),
        text => text.to_owned(),
    }
}
