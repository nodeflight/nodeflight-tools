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

use egui_flowgraph_geom::{Point, Rect, TextAlign, TextDirection, TextPlace, Vec2, escape_xml};

use crate::stripe::Background;

/// Height of block names, the default of the SVG export of the widget.
pub(crate) const FONT: f32 = 12.0;
/// Height of port names and of the other texts in and at a block.
pub(crate) const SMALL_FONT: f32 = FONT * 0.75;
/// Height of port names in the widget, which has the factor in no public item.
pub(crate) const WIDGET_PORT_FONT: f32 = FONT * 0.85;
/// Distance of the baseline from half the height, relative to the height.
pub(crate) const BASELINE: f32 = 0.35;
/// Depth of a descender, as of a `p`, below the baseline, relative to the height. Common
/// sans-serif fonts have less.
const DESCENT: f32 = 0.24;
/// Distance of two lines, relative to the height of the text.
const LINE: f32 = 1.2;

/// Colour of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ink {
    /// The one of the outlines and names of the drawing.
    Normal,
    /// For a value that the file leaves to its default.
    Weak,
}

impl Ink {
    /// Returns red, green and blue on a background; `None` for the colour of the drawing.
    ///
    /// The weak colours are greys, since the others tell schedules apart.
    pub fn colour(self, background: Background) -> Option<[u8; 3]> {
        match (self, background) {
            (Self::Normal, _) => None,
            (Self::Weak, Background::Light) => Some([0x6b; 3]),
            (Self::Weak, Background::Dark) => Some([0xa6; 3]),
        }
    }
}

/// One line of text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    pub(crate) text: String,
    pub(crate) size: f32,
    pub(crate) ink: Ink,
}

impl Line {
    pub(crate) fn new(text: impl Into<String>, size: f32) -> Self {
        let text = text.into();
        Self {
            text,
            size,
            ink: Ink::Normal,
        }
    }

    pub(crate) fn width(&self) -> f32 {
        width(&self.text, self.size)
    }

    pub(crate) fn height(&self) -> f32 {
        self.size * LINE
    }

    /// Returns the line with its place. `position` is at half the height.
    pub(crate) fn at(self, position: Point, align: TextAlign) -> Text {
        let Self { text, size, ink } = self;
        Text {
            text,
            size,
            ink,
            position,
            align,
            direction: TextDirection::Level,
        }
    }
}

/// Line of text with its place.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub text: String,
    /// Height of the font.
    pub size: f32,
    pub ink: Ink,
    /// Point of the text that `align` names, at half the height.
    pub position: Point,
    pub align: TextAlign,
    /// An upright text turns about `position`.
    pub direction: TextDirection,
}

impl Text {
    /// Returns the area of the text, by an estimate of its width.
    pub fn rect(&self) -> Rect {
        let place = TextPlace {
            position: self.position,
            align: self.align,
            direction: self.direction,
            size: self.size,
            width: width(&self.text, self.size),
        };
        place.rect()
    }

    /// Returns the area with the descenders, which reach below [`rect`](Self::rect).
    pub(crate) fn inked(&self) -> Rect {
        let rect = self.rect();
        let below = self.size * (BASELINE + DESCENT - 0.5);
        let offset = match self.direction {
            TextDirection::Level => Vec2::new(0.0, below),
            TextDirection::Upright => Vec2::new(below, 0.0),
        };
        rect.union(&rect.translated(offset))
    }

    /// Returns the SVG element that draws the text.
    pub(crate) fn element(&self, attributes: &str) -> String {
        let anchor = match self.align {
            TextAlign::Start => "start",
            TextAlign::Middle => "middle",
            TextAlign::End => "end",
        };
        let colour = self.ink.colour(Background::Light);
        let fill = colour.map_or_else(String::new, |[red, green, blue]| {
            format!(r##" fill="#{red:02x}{green:02x}{blue:02x}""##)
        });
        let x = number(self.position.x);
        let transform = match self.direction {
            TextDirection::Level => String::new(),
            TextDirection::Upright => {
                format!(
                    r#" transform="rotate(-90 {x} {})""#,
                    number(self.position.y)
                )
            }
        };
        format!(
            r#"<text x="{x}" y="{}" font-size="{}" text-anchor="{anchor}"{transform}{fill}{attributes}>{}</text>"#,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the luminance of WCAG 2.
    fn luminance(colour: [u8; 3]) -> f32 {
        let [red, green, blue] = colour.map(|part| {
            let part = f32::from(part) / 255.0;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    /// The fills are those of blocks, of the SVG export and of the canvas of egui.
    #[test]
    fn a_weak_text_is_readable_on_every_fill() {
        for (background, fills) in [
            (Background::Light, [255, 248]),
            (Background::Dark, [60, 27]),
        ] {
            let colour = Ink::Weak.colour(background).expect("ink has a colour");
            for fill in fills {
                let (a, b) = (luminance(colour), luminance([fill; 3]));
                let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(contrast >= 4.5, "{background:?} {fill}: {contrast}");
            }
        }
    }
}
