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

//! SVG drawing of a graph.

use std::borrow::Cow;
use std::collections::BTreeMap;

use egui_flowgraph_geom::{
    self as geom, BlockBody, BlockOf, MazeRouter, Path, Point, Rect, Scene, SvgElements, SvgStyle,
    TextAlign, Vec2, WireOf, escape_xml,
};

use crate::annotations::{Annotations, MarkKind};
use crate::body::{Body, GAP, LegendEntry, Outline, place_marks};
use crate::diagram::{GraphDiagram, Node, NodeId};
use crate::stripe::{Background, ScheduleStyle};
use crate::text::{FONT, Line, SMALL_FONT, Text, number};

/// Blocks.
const NEUTRAL: Colour = Colour::new("#333333", "#ffffff");
/// Inports and outports.
const INTERFACE: Colour = Colour::new("#333333", "#eeeeee");

/// Outline around texts that wires may cross.
const HALO: &str = r##" stroke="#ffffff" stroke-width="3" paint-order="stroke""##;
const NOTE: &str = r##" fill="#555555""##;

/// Width and height of a sample in the legend, and height of its row.
const SAMPLE: Vec2 = Vec2::new(36.0, 12.0);
const STRIPE: Vec2 = Vec2::new(SAMPLE.x, 4.0);
const ROW: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Colour {
    line: &'static str,
    fill: &'static str,
}

impl Colour {
    const fn new(line: &'static str, fill: &'static str) -> Self {
        Self { line, fill }
    }
}

/// Returns an SVG document of a graph. Equal input gives equal output.
///
/// Wires without bends are routed automatically around the blocks. A wire whose
/// source or input has no port is left out. `annotations` adds the marks of the
/// wires and the rates of the schedules.
pub fn render_svg(diagram: &GraphDiagram<'_>, annotations: &Annotations) -> String {
    let nodes = diagram.nodes().iter().map(|node| (node.id, node));
    let style = Style {
        diagram,
        annotations,
        nodes: nodes.collect(),
    };
    let scene = Scene::new(diagram);
    geom::render_svg(&scene, &MazeRouter::default(), &style)
}

/// Appearance of a graph in the export of the widget.
struct Style<'d, 'a> {
    diagram: &'d GraphDiagram<'a>,
    annotations: &'d Annotations,
    nodes: BTreeMap<NodeId<'a>, &'d Node<'a>>,
}

impl<'a> SvgStyle<GraphDiagram<'a>> for Style<'_, 'a> {
    fn block(&self, block: &BlockOf<'_, GraphDiagram<'a>>) -> BlockBody {
        let Some(node) = self.nodes.get(&block.id) else {
            return BlockBody::Rectangle;
        };
        let body = self.diagram.body(node, block);
        let mut elements = outline(block.rect, &body);
        elements.extend(body.stripe.iter().map(|part| {
            let title = format!("schedule {}", part.schedule);
            stripe_element(part.style, part.rect, &title)
        }));
        let attributes = match body.outline {
            Outline::Note => NOTE,
            _ => "",
        };
        elements.extend(body.inside.iter().map(|text| text.element(attributes)));
        BlockBody::Custom(elements.join("\n"))
    }

    fn font_size(&self) -> f32 {
        FONT
    }

    fn decorate_wire(
        &self,
        wire: &WireOf<'_, GraphDiagram<'a>>,
        path: &Path,
    ) -> Option<SvgElements> {
        let mut drawing = Drawing::default();
        for mark in place_marks(path.target(), self.annotations.marks_of(&wire.id)) {
            drawing.symbol(mark.kind, mark.center, &mark.text);
        }
        drawing.finish()
    }

    fn overlay(&self, scene: &Scene<'_, GraphDiagram<'a>>, content: Rect) -> Option<SvgElements> {
        let mut drawing = Drawing::default();
        for (block, node) in scene.blocks().iter().zip(self.diagram.nodes()) {
            for text in self.diagram.body(node, block).beside {
                drawing.text(&text, HALO);
            }
        }
        let bounds = drawing
            .bounds
            .map_or(content, |bounds| bounds.union(&content));
        let start = Point::new(bounds.min().x, bounds.max().y + ROW);
        drawing.legend(&self.diagram.legend_of(scene, self.annotations), start);
        drawing.finish()
    }

    fn background(&self) -> Option<Cow<'static, str>> {
        Some("#ffffff".into())
    }
}

/// Returns the elements of the outline of a node, none for a note.
fn outline(rect: Rect, body: &Body<'_>) -> Vec<String> {
    let colour = match body.outline {
        Outline::Note => return Vec::new(),
        Outline::Interface => INTERFACE,
        Outline::Module | Outline::Graph | Outline::Unknown => NEUTRAL,
    };
    let dash = match body.outline {
        Outline::Unknown => r#" stroke-dasharray="4 3""#,
        _ => "",
    };
    let [radius, width] = [body.outline.radius(), body.outline.width()].map(number);
    let attributes = format!(r#" rx="{radius}" stroke-width="{width}"{dash}"#);
    vec![rectangle(rect, colour, &attributes, &body.title)]
}

fn rectangle(rect: Rect, colour: Colour, attributes: &str, title: &str) -> String {
    let (min, size) = (rect.min(), rect.size());
    let start = format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{}" stroke="{}"{attributes}"#,
        number(min.x),
        number(min.y),
        number(size.x),
        number(size.y),
        colour.fill,
        colour.line,
    );
    if title.is_empty() {
        format!("{start}/>")
    } else {
        format!("{start}><title>{}</title></rect>", escape_xml(title))
    }
}

/// Returns the element of a stripe, a path with one rectangle per mark.
fn stripe_element(style: ScheduleStyle, rect: Rect, title: &str) -> String {
    let marks = style.pattern().marks(rect).into_iter().map(|mark| {
        let (min, size) = (mark.min(), mark.size());
        let [x, y, width, height] = [min.x, min.y, size.x, size.y].map(number);
        format!("M{x} {y}h{width}v{height}h-{width}z")
    });
    let marks: String = marks.collect();
    let [red, green, blue] = style.colour(Background::Light);
    let start = format!(r##"<path d="{marks}" fill="#{red:02x}{green:02x}{blue:02x}""##);
    if title.is_empty() {
        format!("{start}/>")
    } else {
        format!("{start}><title>{}</title></path>", escape_xml(title))
    }
}

/// Elements with the area that they cover.
#[derive(Default)]
struct Drawing {
    elements: Vec<String>,
    bounds: Option<Rect>,
}

impl Drawing {
    fn finish(self) -> Option<SvgElements> {
        let elements = self.elements.join("\n");
        self.bounds.map(|bounds| SvgElements { elements, bounds })
    }

    fn include(&mut self, rect: Rect) {
        self.bounds = Some(self.bounds.map_or(rect, |bounds| bounds.union(&rect)));
    }

    fn text(&mut self, text: &Text, attributes: &str) {
        self.include(text.rect());
        self.elements.push(text.element(attributes));
    }

    fn symbol(&mut self, kind: MarkKind, center: Point, title: &str) {
        let rect = kind.rect(center);
        self.include(rect);
        let shape = match kind {
            MarkKind::Delay => {
                let frame = rectangle(rect, NEUTRAL, r#" rx="2""#, "");
                // Not every font has the superscript characters.
                format!(
                    r#"{frame}<text x="{}" y="{}" font-size="10" text-anchor="middle">z<tspan dy="-3" font-size="7">-1</tspan></text>"#,
                    number(center.x),
                    number(center.y + 4.0),
                )
            }
            MarkKind::Rate => format!(
                r##"<path d="M{} {}L{} {}L{} {}L{} {}Z" fill="#333333" stroke="#ffffff"/>"##,
                number(rect.min().x),
                number(center.y),
                number(center.x),
                number(rect.min().y),
                number(rect.max().x),
                number(center.y),
                number(center.x),
                number(rect.max().y),
            ),
        };
        let title = match title {
            "" => String::new(),
            title => format!("<title>{}</title>", escape_xml(title)),
        };
        self.elements.push(format!("<g>{title}{shape}</g>"));
    }

    /// Draws the entries below each other, from `start` down.
    fn legend(&mut self, entries: &[LegendEntry], start: Point) {
        for (index, entry) in entries.iter().enumerate() {
            let min = start + Vec2::new(0.0, ROW * index as f32);
            let rect = Rect::from_min_size(min, SAMPLE);
            match entry {
                LegendEntry::Schedule(style, _) => {
                    let start = Point::new(rect.min().x, rect.center().y - STRIPE.y / 2.0);
                    let stripe = Rect::from_min_size(start, STRIPE);
                    self.elements.push(stripe_element(*style, stripe, ""));
                    self.include(rect);
                }
                LegendEntry::Mark(kind) => self.symbol(*kind, rect.center(), ""),
            }
            let position = Point::new(rect.max().x + GAP, rect.center().y);
            let text = Line::new(entry.text(), SMALL_FONT).at(position, TextAlign::Start);
            self.text(&text, "");
        }
    }
}
