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
    self as geom, Anchor, BlockBody, BlockOf, MazeRouter, Path, Point, PortRefOf, Rect, Scene,
    SvgElements, SvgStyle, TextAlign, Vec2, WireOf, WireStyle, escape_xml,
};

use crate::annotations::{Annotations, MarkKind};
use crate::body::{Body, GAP, LegendEntry, Outline, ScheduleMark, place_marks};
use crate::caution::{ArmingWire, DANGER, DANGER_INK, DangerSign};
use crate::diagram::{GraphDiagram, Node, NodeId};
use crate::dot::DotPart;
use crate::figure::{Area, Drawn, Figure};
use crate::flag::Flag;
use crate::stripe::{Background, ScheduleStyle};
use crate::text::{FONT, Line, SMALL_FONT, Text, number};

/// Blocks.
const NEUTRAL: Colour = Colour::new("#333333", "#ffffff");
/// Inports, outports, labels and tags.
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
        let mut elements = outline(block, &body);
        match &body.schedules {
            ScheduleMark::Stripe(parts) => elements.extend(parts.iter().map(|part| {
                let title = format!("schedule {}", part.schedule);
                stripe_element(part.style, part.rect, &title)
            })),
            ScheduleMark::Dot(dot) => {
                let title = format!("schedule {}", dot.schedule);
                elements.push(dot_element(dot.style, dot.center, &title));
            }
        }
        let attributes = match body.outline {
            Outline::Note => NOTE,
            _ => "",
        };
        elements.extend(body.inside.iter().map(|text| text.element(attributes)));
        BlockBody::Custom(elements.join("\n"))
    }

    fn occupied(&self, block: &BlockOf<'_, GraphDiagram<'a>>) -> Vec<Rect> {
        block.text_areas.clone()
    }

    fn wire(&self, wire: &WireOf<'_, GraphDiagram<'a>>) -> WireStyle {
        if self.diagram.is_arming(wire) {
            arming()
        } else {
            WireStyle::default()
        }
    }

    fn marks_open_port(&self, port: &PortRefOf<'_, GraphDiagram<'a>>) -> bool {
        let node = self.nodes.get(&port.block.id);
        !node.is_some_and(|node| node.is_spare_input(port.port.id))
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
        if self.diagram.is_arming(wire) {
            for (node, port) in [
                (wire.source.block, path.source()),
                (wire.target.block, path.target()),
            ] {
                drawing.stub(self.stub(&node, port));
            }
        }
        for mark in place_marks(path.target(), self.annotations.marks_of(&wire.id)) {
            drawing.symbol(mark.kind, mark.center, &mark.text);
        }
        drawing.finish()
    }

    fn overlay(&self, scene: &Scene<'_, GraphDiagram<'a>>, content: Rect) -> Option<SvgElements> {
        let mut drawing = Drawing::default();
        for (block, node) in scene.blocks().iter().zip(self.diagram.nodes()) {
            let body = self.diagram.body(node, block);
            for text in body.beside {
                drawing.text(&text, HALO);
            }
            if let Some(sign) = body.sign {
                drawing.sign(sign, &body.title);
            }
        }
        let bounds = drawing
            .bounds
            .map_or(content, |bounds| bounds.union(&content));
        let start = Point::new(bounds.min().x, bounds.max().y + ROW);
        drawing.legend(&self.diagram.legend(scene, self.annotations), start);
        drawing.finish()
    }

    fn background(&self) -> Option<Cow<'static, str>> {
        Some("#ffffff".into())
    }
}

impl<'a> Style<'_, 'a> {
    /// Returns the line that continues a wire from a port to the outline of its symbol.
    fn stub(&self, node: &NodeId<'a>, port: Anchor) -> Option<[Point; 2]> {
        let node = self.nodes.get(node)?;
        node.stub(port)
    }
}

fn arming() -> WireStyle {
    WireStyle {
        color: hex(ArmingWire::colour(Background::Light)).into(),
        width: ArmingWire::WIDTH,
        dash: ArmingWire::DASH.to_vec(),
    }
}

fn hex([red, green, blue]: [u8; 3]) -> String {
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// Returns the elements of the outline of a node, none for a note, and of a symbol
/// also those of its drawing.
fn outline(block: &BlockOf<'_, GraphDiagram<'_>>, body: &Body<'_>) -> Vec<String> {
    let colour = match &body.outline {
        Outline::Note => return Vec::new(),
        Outline::Interface => INTERFACE,
        Outline::Module | Outline::Graph | Outline::Unknown => NEUTRAL,
        Outline::Symbol(figure) => return figure_elements(figure, block, &body.title),
        Outline::Flag(flag) => return flag_elements(flag, body),
    };
    let dash = match body.outline {
        Outline::Unknown => r#" stroke-dasharray="4 3""#,
        _ => "",
    };
    let [radius, width] = [body.outline.radius(), body.outline.width()].map(number);
    let attributes = format!(r#" rx="{radius}" stroke-width="{width}"{dash}"#);
    vec![rectangle(block.rect, colour, &attributes, &body.title)]
}

/// Returns the elements of a flag, with the line of the wires of the label.
fn flag_elements(flag: &Flag, body: &Body<'_>) -> Vec<String> {
    let area = Area::Polygon(flag.corners().to_vec());
    let (fill, width) = (INTERFACE.fill, number(body.outline.width()));
    if !flag.is_arming() {
        let line = INTERFACE.line;
        let look = format!(r#" fill="{fill}" stroke="{line}" stroke-width="{width}""#);
        return vec![area_element(&area, &look, &body.title)];
    }
    let filled = area_element(&area, &format!(r#" fill="{fill}""#), &body.title);
    let line = arming().color;
    let look = format!(r#" fill="none" stroke="{line}" stroke-width="{width}""#);
    let dashes = flag.dashes().into_iter();
    let dashes = dashes.map(|dash| shape_element("path", &path_data(&dash), &look, ""));
    std::iter::once(filled).chain(dashes).collect()
}

/// Returns the elements of a symbol: the lines from the ports to its outline, the
/// border, the bubble, and the drawing.
fn figure_elements(
    figure: &Figure,
    block: &BlockOf<'_, GraphDiagram<'_>>,
    title: &str,
) -> Vec<String> {
    let ports = block.ports.iter().map(|port| block.anchor(port));
    let stubs = ports.filter_map(|port| figure.stub(port));
    let width = number(Outline::Module.width());
    let line = format!(r#" stroke="{}" stroke-width="{width}""#, NEUTRAL.line);
    let mut elements: Vec<String> = stubs
        .map(|stub| shape_element("path", &path_data(&stub), &line, ""))
        .collect();
    let filled = format!(r#" fill="{}"{line}"#, NEUTRAL.fill);
    elements.push(area_element(&figure.border, &filled, title));
    let bubble = figure.bubble.map(|bubble| bubble.area());
    elements.extend(bubble.map(|area| area_element(&area, &filled, title)));
    let open = format!(r#" fill="none"{line}"#);
    elements.extend(figure.drawing.iter().map(|shape| match shape {
        Drawn::Area(area) => area_element(area, &open, ""),
        Drawn::Line(points) => shape_element("path", &path_data(points), &open, ""),
        Drawn::Curve([start, a, b, end]) => {
            let [start, a, b, end] = [start, a, b, end].map(place);
            shape_element("path", &format!(r#"d="M{start}C{a} {b} {end}""#), &open, "")
        }
    }));
    elements
}

fn area_element(area: &Area, attributes: &str, title: &str) -> String {
    match area {
        Area::Circle { center, radius } => {
            let [x, y, radius] = [center.x, center.y, *radius].map(number);
            let shape = format!(r#"cx="{x}" cy="{y}" r="{radius}""#);
            shape_element("circle", &shape, attributes, title)
        }
        Area::Rectangle { rect, radius } => {
            let (min, size) = (rect.min(), rect.size());
            let [x, y, width, height, radius] = [min.x, min.y, size.x, size.y, *radius].map(number);
            let shape =
                format!(r#"x="{x}" y="{y}" width="{width}" height="{height}" rx="{radius}""#);
            shape_element("rect", &shape, attributes, title)
        }
        Area::Polygon(corners) => {
            let corners: Vec<String> = corners.iter().map(place).collect();
            let shape = format!(r#"d="M{}Z""#, corners.join("L"));
            shape_element("path", &shape, attributes, title)
        }
    }
}

/// Returns the attribute of an open line.
fn path_data(points: &[Point]) -> String {
    let points: Vec<String> = points.iter().map(place).collect();
    format!(r#"d="M{}""#, points.join("L"))
}

fn place(point: &Point) -> String {
    format!("{} {}", number(point.x), number(point.y))
}

fn shape_element(name: &str, shape: &str, attributes: &str, title: &str) -> String {
    if title.is_empty() {
        format!("<{name} {shape}{attributes}/>")
    } else {
        let title = escape_xml(title);
        format!("<{name} {shape}{attributes}><title>{title}</title></{name}>")
    }
}

/// Returns the group of a dot of a schedule.
fn dot_element(style: ScheduleStyle, center: Point, title: &str) -> String {
    let colour = hex(style.colour(Background::Light));
    let parts = style.dot(center).into_iter().map(|part| match part {
        DotPart::Disc { center, radius } => {
            let area = Area::Circle { center, radius };
            area_element(&area, &format!(r#" fill="{colour}""#), "")
        }
        DotPart::Ring {
            center,
            radius,
            width,
        } => {
            let width = number(width);
            let line = format!(r#" fill="none" stroke="{colour}" stroke-width="{width}""#);
            area_element(&Area::Circle { center, radius }, &line, "")
        }
        DotPart::Half(corners) => {
            area_element(&Area::Polygon(corners), &format!(r#" fill="{colour}""#), "")
        }
    });
    let parts: String = parts.collect();
    let title = match title {
        "" => String::new(),
        title => format!("<title>{}</title>", escape_xml(title)),
    };
    format!("<g>{title}{parts}</g>")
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
    let colour = hex(style.colour(Background::Light));
    let start = format!(r#"<path d="{marks}" fill="{colour}""#);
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

    /// Draws the end of a wire that carries a permit.
    fn stub(&mut self, stub: Option<[Point; 2]>) {
        let Some(line) = stub else {
            return;
        };
        self.include(Rect::from_corners(line[0], line[1]));
        let WireStyle { color, width, .. } = arming();
        let line_style = format!(r#" stroke="{color}" stroke-width="{}""#, number(width));
        let line = shape_element("path", &path_data(&line), &line_style, "");
        self.elements.push(line);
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

    fn sign(&mut self, sign: DangerSign, title: &str) {
        self.include(sign.rect());
        let corners = sign.triangle();
        let corners = corners.map(|p| format!("{} {}", number(p.x), number(p.y)));
        let marks = sign.exclamation().map(|part| {
            let (min, size) = (part.min(), part.size());
            let [x, y, width, height] = [min.x, min.y, size.x, size.y].map(number);
            format!("M{x} {y}h{width}v{height}h-{width}z")
        });
        let title = match title {
            "" => String::new(),
            title => format!("<title>{}</title>", escape_xml(title)),
        };
        let (fill, ink) = (hex(DANGER), hex(DANGER_INK));
        self.elements.push(format!(
            r#"<g>{title}<path d="M{}Z" fill="{fill}" stroke="{ink}" stroke-linejoin="round"/><path d="{}" fill="{ink}"/></g>"#,
            corners.join("L"),
            marks.concat(),
        ));
    }

    /// Draws the entries below each other, from `start` down.
    fn legend(&mut self, entries: &[LegendEntry], start: Point) {
        for (index, entry) in entries.iter().enumerate() {
            let min = start + Vec2::new(0.0, ROW * index as f32);
            let rect = Rect::from_min_size(min, SAMPLE);
            match entry {
                LegendEntry::Schedule { style, look, .. } => {
                    let (stripe, dot) = look.sample(rect.center(), STRIPE);
                    let stripe = stripe.map(|stripe| stripe_element(*style, stripe, ""));
                    self.elements.extend(stripe);
                    let dot = dot.map(|center| dot_element(*style, center, ""));
                    self.elements.extend(dot);
                    self.include(rect);
                }
                LegendEntry::Mark(kind) => self.symbol(*kind, rect.center(), ""),
                LegendEntry::Arming => {
                    let style = arming();
                    let (start, dash) = (rect.min(), style.dash.iter().copied().map(number));
                    self.elements.push(format!(
                        r#"<path d="M{} {}h{}" stroke="{}" stroke-width="{}" stroke-dasharray="{}"/>"#,
                        number(start.x),
                        number(rect.center().y),
                        number(rect.size().x),
                        style.color,
                        number(style.width),
                        dash.collect::<Vec<_>>().join(" "),
                    ));
                    self.include(rect);
                }
                LegendEntry::Danger => self.sign(DangerSign::at(rect.center()), ""),
            }
            let position = Point::new(rect.max().x + GAP, rect.center().y);
            let text = Line::new(entry.text(), SMALL_FONT).at(position, TextAlign::Start);
            self.text(&text, "");
        }
    }
}
