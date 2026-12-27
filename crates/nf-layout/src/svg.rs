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
use std::collections::{BTreeMap, BTreeSet};

use egui_flowgraph_geom::{
    self as geom, Anchor, BlockBody, BlockOf, MazeRouter, Path, Point, Rect, Scene, Side,
    SvgElements, SvgStyle, TextAlign, Vec2, WireOf, escape_xml, svg_port_names,
};
use nf_core::model::{Block, BlockKind, Named, Source};

use crate::annotations::{Annotations, Mark, MarkKind};
use crate::diagram::{GraphDiagram, Item, Node, NodeId, note_lines};
use crate::shape::Interface;
use crate::stripe::{ScheduleStyle, StripePart, stripe};
use crate::text::{FONT, Line, SMALL_FONT, number};

/// Blocks.
const NEUTRAL: Colour = Colour::new("#333333", "#ffffff");
/// Inports and outports.
const INTERFACE: Colour = Colour::new("#333333", "#eeeeee");

/// Outline around texts that wires may cross.
const HALO: &str = r##" stroke="#ffffff" stroke-width="3" paint-order="stroke""##;
const NOTE: &str = r##" fill="#555555""##;

/// Distance between a block and the texts beside it.
const GAP: f32 = 4.0;
/// Length of the arrowhead at an input, with a gap to what follows it.
const ARROW: f32 = 10.0;
/// Half the size of a mark, across and down.
const DELAY: Vec2 = Vec2::new(9.0, 6.5);
const RATE: Vec2 = Vec2::new(5.0, 5.0);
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

/// Entry of the legend.
enum Sample {
    Schedule(ScheduleStyle, String),
    Mark(MarkKind),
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
        let stripe = stripe(self.diagram.graph(), node, block);
        let mut elements = match node.item {
            Item::Note(_) => Vec::new(),
            Item::Inport | Item::Outport => {
                vec![rectangle(
                    block.rect,
                    INTERFACE,
                    r#" rx="10" stroke-width="1.5""#,
                    "",
                )]
            }
            Item::Block(item, interface) => {
                let dash = match interface {
                    Interface::Module(_) | Interface::Graph(_) => "",
                    Interface::Unknown(_) => r#" stroke-dasharray="4 3""#,
                };
                let width = number(interface.outline_width());
                let attributes = format!(r#" rx="4" stroke-width="{width}"{dash}"#);
                let title = title(item, interface);
                let outline = rectangle(block.rect, NEUTRAL, &attributes, &title);
                let stripe = stripe.iter().map(|part| {
                    let title = format!("schedule {}", part.schedule);
                    stripe_element(part.style, part.rect, &title)
                });
                [outline].into_iter().chain(stripe).collect()
            }
        };
        let attributes = match node.item {
            Item::Note(_) => NOTE,
            _ => "",
        };
        let texts = Texts::new(block, node, &stripe).inside.into_iter();
        elements.extend(texts.map(|text| text.line.element(text.position, text.align, attributes)));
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
        drawing.marks(path.target(), &self.marks(wire));
        drawing.finish()
    }

    fn overlay(&self, scene: &Scene<'_, GraphDiagram<'a>>, content: Rect) -> Option<SvgElements> {
        let mut drawing = Drawing::default();
        for (block, node) in scene.blocks().iter().zip(self.diagram.nodes()) {
            let stripe = stripe(self.diagram.graph(), node, block);
            for text in Texts::new(block, node, &stripe).beside {
                drawing.text(&text, HALO);
            }
        }
        let bounds = drawing
            .bounds
            .map_or(content, |bounds| bounds.union(&content));
        let start = Point::new(bounds.min().x, bounds.max().y + ROW);
        drawing.legend(&self.legend(scene), start);
        drawing.finish()
    }

    fn background(&self) -> Option<Cow<'static, str>> {
        Some("#ffffff".into())
    }
}

impl<'a> Style<'_, 'a> {
    /// Returns the marks of a wire, sorted by kind.
    fn marks(&self, wire: &WireOf<'_, GraphDiagram<'a>>) -> Vec<&Mark> {
        match wire.target.block {
            NodeId::Block(block) => {
                let marks = self.annotations.marks(block, wire.target.port.name());
                marks.collect()
            }
            NodeId::Note(_) | NodeId::Inport(_) | NodeId::Outport(_) => Vec::new(),
        }
    }

    /// Lists the schedules of the blocks, then the kinds of marks on the
    /// wires.
    fn legend(&self, scene: &Scene<'_, GraphDiagram<'a>>) -> Vec<Sample> {
        let nodes = self.diagram.nodes().iter();
        let used = nodes.flat_map(|node| match node.item {
            Item::Block(block, interface) => interface.schedules_of_outputs(block),
            Item::Note(_) | Item::Inport | Item::Outport => BTreeSet::new(),
        });
        let used: BTreeSet<&str> = used.collect();
        let schedules = self.diagram.graph().schedules.iter();
        let schedules = schedules
            .map(Named::name)
            .filter(|name| used.contains(name));
        let schedules = schedules.filter_map(|name| {
            let text = match self.annotations.rate(name) {
                Some(rate) => format!("{name}, {rate} Hz"),
                None => name.to_owned(),
            };
            let style = ScheduleStyle::of(self.diagram.graph(), name)?;
            Some(Sample::Schedule(style, text))
        });
        // A wire without a port at an end is not drawn.
        let wires = scene.wires().iter().filter(|wire| {
            let mut ends = [&wire.source, &wire.target].into_iter();
            ends.all(|end| scene.anchor(end).is_ok())
        });
        let marks = wires.flat_map(|wire| self.marks(wire));
        let kinds: BTreeSet<MarkKind> = marks.map(|mark| mark.kind).collect();
        schedules
            .chain(kinds.into_iter().map(Sample::Mark))
            .collect()
    }
}

/// Returns the name of what a block instantiates.
fn kind(block: &Block) -> String {
    match &block.kind {
        BlockKind::Module(module) => module.value.to_string(),
        BlockKind::Graph { reference, .. } => reference.value.to_string(),
    }
}

fn title(block: &Block, interface: Interface<'_>) -> String {
    let prefix = match (interface, &block.kind) {
        (Interface::Unknown(_), BlockKind::Module(_)) => "unknown module ",
        (Interface::Unknown(_), BlockKind::Graph { .. }) => "unknown graph ",
        (Interface::Module(_), _) => "module ",
        (Interface::Graph(_), _) => "graph ",
    };
    let schedules: Vec<&str> = interface.schedules_of_outputs(block).into_iter().collect();
    let schedules = match &schedules[..] {
        [] => String::new(),
        [name] => format!(", schedule {name}"),
        names => format!(", schedules {}", names.join(" ")),
    };
    let (name, kind) = (block.name(), kind(block));
    format!("{name}: {prefix}{kind}{schedules}")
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
    let [red, green, blue] = style.colour();
    let start = format!(r##"<path d="{marks}" fill="#{red:02x}{green:02x}{blue:02x}""##);
    if title.is_empty() {
        format!("{start}/>")
    } else {
        format!("{start}><title>{}</title></path>", escape_xml(title))
    }
}

/// Text with its place.
struct Text {
    line: Line,
    position: Point,
    align: TextAlign,
}

/// Texts of a node, apart from the names of its ports.
#[derive(Default)]
struct Texts {
    inside: Vec<Text>,
    beside: Vec<Text>,
}

impl Texts {
    fn new<'a>(
        block: &BlockOf<'_, GraphDiagram<'a>>,
        node: &Node<'a>,
        stripe: &[StripePart<'_>],
    ) -> Self {
        let rect = block.rect;
        match node.item {
            Item::Note(note) => Self {
                inside: stack(note_lines(note), rect.min(), TextAlign::Start),
                beside: Vec::new(),
            },
            Item::Inport => Self::of_port(rect, &block.name, Side::Left),
            Item::Outport => Self::of_port(rect, &block.name, Side::Right),
            Item::Block(item, _) => {
                let lines = lines(item);
                // As many lines as possible in the block, the first ones first.
                let mut counts = (0..=lines.len()).rev();
                let inside = counts.find_map(|count| stack_inside(block, stripe, &lines[..count]));
                let inside = inside.unwrap_or_default();
                let beside = lines[inside.len()..].to_vec();
                Self {
                    inside,
                    beside: stack_beside(block, beside),
                }
            }
        }
    }

    /// Places the name of an inport or outport in its node, or on `side` of it.
    fn of_port(rect: Rect, name: &str, side: Side) -> Self {
        let line = Line::new(name, SMALL_FONT);
        let center = rect.center();
        let is_inside = line.width() + 2.0 * GAP <= rect.size().x;
        let (x, align) = match side {
            _ if is_inside => (center.x, TextAlign::Middle),
            Side::Left => (rect.min().x - GAP, TextAlign::End),
            _ => (rect.max().x + GAP, TextAlign::Start),
        };
        let position = Point::new(x, center.y);
        let texts = vec![Text {
            line,
            position,
            align,
        }];
        if is_inside {
            Self {
                inside: texts,
                ..Self::default()
            }
        } else {
            Self {
                beside: texts,
                ..Self::default()
            }
        }
    }
}

/// Returns the texts of a block: its name, what it instantiates, and the inputs
/// and params that follow a param of the graph.
fn lines(block: &Block) -> Vec<Line> {
    let mut lines = vec![
        Line::new(block.name(), FONT),
        Line::new(kind(block), SMALL_FONT),
    ];
    let inputs = block.inputs.iter().filter_map(|input| match &input.source {
        Source::Param(param) => Some((input.name(), param)),
        Source::Wire { .. } => None,
    });
    let bindings = match &block.kind {
        BlockKind::Module(_) => None,
        BlockKind::Graph { bindings, .. } => Some(bindings),
    };
    let bindings = bindings.into_iter().flatten();
    let bindings = bindings.map(|binding| (binding.name(), &binding.from));
    let texts = inputs.chain(bindings);
    let texts = texts.map(|(name, param)| format!("{name} = {}", param.value));
    lines.extend(texts.map(|text| Line::new(text, SMALL_FONT)));
    lines
}

/// Places lines in a block: in the middle of the block, else in the middle, at
/// the top or at the bottom of the space that the stripe leaves. `None` when
/// each place meets an edge, a port name or the stripe.
fn stack_inside(
    block: &BlockOf<'_, GraphDiagram<'_>>,
    stripe: &[StripePart<'_>],
    lines: &[Line],
) -> Option<Vec<Text>> {
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return Some(Vec::new());
    };
    let height: f32 = lines.iter().map(Line::height).sum();
    let (inner, center) = (block.rect.expanded(-1.0), block.rect.center());
    // The export draws the port names at these places.
    let names = svg_port_names(block, FONT);
    let names = names.iter().map(|name| name.place.rect());
    let taken: Vec<Rect> = names.chain(stripe.iter().map(|part| part.rect)).collect();
    let is_free = |text: &Text| {
        let place = text.line.place(text.position, text.align);
        // Places that touch are free, whatever their coordinates round to.
        let place = place.expanded(-0.01);
        inner.contains_rect(&place) && !taken.iter().any(|taken| taken.overlaps(&place))
    };
    let (mut start, mut end) = (inner.min().y, inner.max().y);
    if let Some(part) = stripe.first() {
        let (min, max) = (part.rect.min(), part.rect.max());
        // A stripe at the left or right leaves the whole height.
        if max.x - min.x > max.y - min.y {
            if max.y < center.y {
                start = max.y;
            } else {
                end = min.y;
            }
        }
    }
    // The space of the first line above and of the last line below its text.
    let above = (first.height() - first.size) / 2.0;
    let below = (last.height() - last.size) / 2.0;
    let (start, end) = (start - above, end + below);
    let tops = [
        center.y - height / 2.0,
        (start + end - height) / 2.0,
        start,
        end - height,
    ];
    let mut stacks = tops
        .into_iter()
        .map(|top| stack(lines.to_vec(), Point::new(center.x, top), TextAlign::Middle));
    stacks.find(|texts| texts.iter().all(is_free))
}

/// Places lines below each other, from `start` down.
fn stack(lines: Vec<Line>, start: Point, align: TextAlign) -> Vec<Text> {
    let mut top = start.y;
    let texts = lines.into_iter().map(|line| {
        let height = line.height();
        let position = Point::new(start.x, top + height / 2.0);
        top += height;
        Text {
            line,
            position,
            align,
        }
    });
    texts.collect()
}

/// Places lines at the first side of a block without ports, in the order
/// bottom, top, right, left. With ports on every side, they are below the block.
fn stack_beside(block: &BlockOf<'_, GraphDiagram<'_>>, lines: Vec<Line>) -> Vec<Text> {
    let (min, max, center) = (block.rect.min(), block.rect.max(), block.rect.center());
    let height: f32 = lines.iter().map(Line::height).sum();
    let mut sides = [Side::Bottom, Side::Top, Side::Right, Side::Left].into_iter();
    let (start, align) = match sides.find(|side| !block.has_port_on(*side)) {
        Some(Side::Bottom) => (Point::new(center.x, max.y + GAP), TextAlign::Middle),
        Some(Side::Top) => (
            Point::new(center.x, min.y - GAP - height),
            TextAlign::Middle,
        ),
        Some(Side::Right) => (
            Point::new(max.x + GAP, center.y - height / 2.0),
            TextAlign::Start,
        ),
        Some(Side::Left) => (
            Point::new(min.x - GAP, center.y - height / 2.0),
            TextAlign::End,
        ),
        None => (Point::new(center.x, max.y + ARROW), TextAlign::Middle),
    };
    stack(lines, start, align)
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
        self.include(text.line.place(text.position, text.align));
        let element = text.line.element(text.position, text.align, attributes);
        self.elements.push(element);
    }

    /// Draws one symbol per kind on the wire, outwards from the arrowhead.
    fn marks(&mut self, input: Anchor, marks: &[&Mark]) {
        let mut distance = ARROW;
        for group in marks.chunk_by(|a, b| a.kind == b.kind) {
            let half = half(group[0].kind);
            let length = match input.side {
                Side::Left | Side::Right => half.x,
                Side::Top | Side::Bottom => half.y,
            };
            let center = input.position + input.normal() * (distance + length);
            distance += 2.0 * length + 2.0;
            let texts: Vec<&str> = group.iter().map(|mark| mark.text.as_str()).collect();
            self.symbol(group[0].kind, center, &texts.join("; "));
        }
    }

    fn symbol(&mut self, kind: MarkKind, center: Point, title: &str) {
        let half = half(kind);
        let rect = Rect::from_corners(center + half * -1.0, center + half);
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
    fn legend(&mut self, samples: &[Sample], start: Point) {
        for (index, sample) in samples.iter().enumerate() {
            let min = start + Vec2::new(0.0, ROW * index as f32);
            let rect = Rect::from_min_size(min, SAMPLE);
            let text = match sample {
                Sample::Schedule(style, text) => {
                    let start = Point::new(rect.min().x, rect.center().y - STRIPE.y / 2.0);
                    let stripe = Rect::from_min_size(start, STRIPE);
                    self.elements.push(stripe_element(*style, stripe, ""));
                    self.include(rect);
                    text
                }
                Sample::Mark(kind) => {
                    self.symbol(*kind, rect.center(), "");
                    match kind {
                        MarkKind::Delay => "value of the previous run",
                        MarkKind::Rate => "rate transition",
                    }
                }
            };
            let text = Text {
                line: Line::new(text, SMALL_FONT),
                position: Point::new(rect.max().x + GAP, rect.center().y),
                align: TextAlign::Start,
            };
            self.text(&text, "");
        }
    }
}

fn half(kind: MarkKind) -> Vec2 {
    match kind {
        MarkKind::Delay => DELAY,
        MarkKind::Rate => RATE,
    }
}
