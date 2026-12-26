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

use std::collections::{BTreeMap, BTreeSet};

use egui_flowgraph_geom::{
    self as geom, Anchor, BlockBody, BlockOf, Diagram, MazeRouter, Point, PortRefOf, Rect, Route,
    Router, Scene, Side, SimpleRouter, SvgStyle, Vec2, WireOf, escape_xml,
};
use nf_core::model::{Block, BlockKind, Named, Source};

use crate::annotations::{Annotations, Mark, MarkKind};
use crate::diagram::{GraphDiagram, Item, Node, NodeId, PortId, WireId, note_lines};
use crate::shape::Interface;
use crate::text::{Align, FONT, Line, PortName, SMALL_FONT, number, port_names, upright};

/// Outline and fill of the blocks of a schedule. The schedules of a graph take
/// them in the order of the file, and start again after the last one.
const PALETTE: [Colour; 8] = [
    Colour::new("#1f5fa8", "#e6eff9"),
    Colour::new("#b45309", "#fdf0e1"),
    Colour::new("#1a7f5a", "#e3f4ec"),
    Colour::new("#7b3fa0", "#f1e8f7"),
    Colour::new("#b3262e", "#fbe7e8"),
    Colour::new("#0b7285", "#dff4f8"),
    Colour::new("#6b6b00", "#f5f5d9"),
    Colour::new("#7a4a2b", "#f3eae3"),
];
/// Block that belongs to no schedule, or to several.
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
const SAMPLE: Vec2 = Vec2::new(18.0, 12.0);
const ROW: f32 = 18.0;

/// Largest distance of a node or a bend from the origin on each axis, and
/// number of bends of a wire, for a route around the blocks.
const MAX_DISTANCE: f32 = 100_000.0;
const MAX_BENDS: usize = 500;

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
/// Wires without bends are routed automatically, around the blocks unless the
/// graph is larger than any that a person draws. A wire whose source or input
/// has no port is left out. `annotations` adds the marks of the wires and the
/// rates of the schedules.
pub fn render_svg(diagram: &GraphDiagram<'_>, annotations: &Annotations) -> String {
    let drawing = Drawing(diagram);
    let scene = Scene::new(&drawing);
    let nodes = diagram.nodes().iter().map(|node| (node.id, node));
    let style = Style {
        diagram,
        nodes: nodes.collect(),
    };
    let router: &dyn Router = if is_searchable(&scene) {
        &MazeRouter::default()
    } else {
        &SimpleRouter::default()
    };
    let document = geom::render_svg(&scene, router, &style);

    let mut overlay = Overlay::default();
    for (block, node) in scene.blocks().iter().zip(diagram.nodes()) {
        for text in Texts::new(block, node).beside {
            overlay.text(&text, HALO);
        }
    }
    let mut kinds = Vec::new();
    for wire in scene.wires() {
        let (Ok(_), Ok(input)) = (scene.anchor(&wire.source), scene.anchor(&wire.target)) else {
            continue;
        };
        let (NodeId::Block(block), geom::Endpoint { port, .. }) = (wire.target.block, wire.target)
        else {
            continue;
        };
        let marks: Vec<&Mark> = annotations.marks(block, port.name()).collect();
        overlay.marks(input, &marks);
        kinds.extend(marks.iter().map(|mark| mark.kind));
    }
    kinds.sort_unstable();
    kinds.dedup();
    finish(document, overlay, &legend(diagram, annotations, &kinds))
}

/// Returns whether [`MazeRouter`] takes a diagram. It adds up the lengths of the
/// wires of an output in an integer, which overflows from 2^28 units on.
fn is_searchable(scene: &Scene<'_, Drawing<'_, '_>>) -> bool {
    let is_near = |point: Point| point.x.abs().max(point.y.abs()) <= MAX_DISTANCE;
    let mut blocks = scene.blocks().iter();
    let mut wires = scene.wires().iter();
    blocks.all(|block| is_near(block.rect.min()) && is_near(block.rect.max()))
        && wires.all(|wire| match &wire.route {
            Route::Automatic => true,
            Route::Manual(bends) => {
                let points = bends.points();
                points.len() <= MAX_BENDS && points.iter().copied().all(is_near)
            }
        })
}

/// Entry of the legend.
enum Sample {
    Schedule(Colour, String),
    Mark(MarkKind),
}

/// Lists the schedules that colour a block, then the kinds of marks.
fn legend(
    diagram: &GraphDiagram<'_>,
    annotations: &Annotations,
    kinds: &[MarkKind],
) -> Vec<Sample> {
    let nodes = diagram.nodes().iter();
    let used = nodes.filter_map(|node| match node.item {
        Item::Block(block, interface) => interface.schedule(block),
        Item::Note(_) | Item::Inport | Item::Outport => None,
    });
    let used: BTreeSet<&str> = used.collect();
    let schedules = diagram.graph().schedules.iter().enumerate();
    let schedules = schedules.filter(|(_, schedule)| used.contains(schedule.name()));
    let schedules = schedules.map(|(index, schedule)| {
        let name = schedule.name();
        let text = match annotations.rate(name) {
            Some(rate) => format!("{name}, {rate} Hz"),
            None => name.to_owned(),
        };
        Sample::Schedule(PALETTE[index % PALETTE.len()], text)
    });
    let marks = kinds.iter().copied().map(Sample::Mark);
    schedules.chain(marks).collect()
}

/// Diagram for the export of the widget, which writes every port name level. It
/// has no name for a port whose name the drawing writes upright.
struct Drawing<'d, 'a>(&'d GraphDiagram<'a>);

impl<'a> Diagram for Drawing<'_, 'a> {
    type BlockId = NodeId<'a>;
    type PortId = PortId<'a>;
    type WireId = WireId<'a>;
    type PortType = ();

    fn blocks(&self) -> impl Iterator<Item = BlockOf<'_, Self>> {
        self.0.blocks().map(|mut block| {
            let names = port_names(&block);
            for (port, name) in block.ports.iter_mut().zip(names) {
                if let PortName::Upright(_) = name {
                    port.name = "".into();
                }
            }
            block
        })
    }

    fn wires(&self) -> impl Iterator<Item = WireOf<'_, Self>> {
        self.0.wires()
    }

    fn can_connect(
        &self,
        source: PortRefOf<'_, Self>,
        target: PortRefOf<'_, Self>,
        replaced: Option<&Self::WireId>,
    ) -> bool {
        self.0.can_connect(source, target, replaced)
    }
}

/// Appearance of the nodes in the export of the widget.
struct Style<'d, 'a> {
    diagram: &'d GraphDiagram<'a>,
    nodes: BTreeMap<NodeId<'a>, &'d Node<'a>>,
}

impl<'a> SvgStyle<Drawing<'_, 'a>> for Style<'_, 'a> {
    fn block(&self, block: &BlockOf<'_, Drawing<'_, 'a>>) -> BlockBody {
        let Some(node) = self.nodes.get(&block.id) else {
            return BlockBody::Rectangle;
        };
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
                let schedule = interface.schedule(item);
                let dash = match interface {
                    Interface::Module(_) => r#" rx="4" stroke-width="1.5""#,
                    Interface::Graph(_) => r#" rx="4" stroke-width="3""#,
                    Interface::Unknown(_) => r#" rx="4" stroke-width="1.5" stroke-dasharray="4 3""#,
                };
                let title = title(item, interface, schedule);
                vec![rectangle(block.rect, self.colour(schedule), dash, &title)]
            }
        };
        let attributes = match node.item {
            Item::Note(_) => NOTE,
            _ => "",
        };
        let texts = Texts::new(block, node).inside.into_iter();
        elements.extend(texts.map(|text| text.line.element(text.position, text.align, attributes)));
        if let Item::Block(..) = node.item {
            for (port, name) in block.ports.iter().zip(port_names(block)) {
                if let PortName::Upright(place) = name {
                    elements.push(upright(place, port.id.name()));
                }
            }
        }
        BlockBody::Custom(elements.join("\n"))
    }

    fn font_size(&self) -> f32 {
        FONT
    }
}

impl Style<'_, '_> {
    fn colour(&self, schedule: Option<&str>) -> Colour {
        let schedules = &self.diagram.graph().schedules;
        let index = schedules
            .iter()
            .position(|own| Some(own.name()) == schedule);
        index.map_or(NEUTRAL, |index| PALETTE[index % PALETTE.len()])
    }
}

/// Returns the name of what a block instantiates.
fn kind(block: &Block) -> String {
    match &block.kind {
        BlockKind::Module(module) => module.value.to_string(),
        BlockKind::Graph { reference, .. } => reference.value.to_string(),
    }
}

fn title(block: &Block, interface: Interface<'_>, schedule: Option<&str>) -> String {
    let prefix = match (interface, &block.kind) {
        (Interface::Unknown(_), BlockKind::Module(_)) => "unknown module ",
        (Interface::Unknown(_), BlockKind::Graph { .. }) => "unknown graph ",
        (Interface::Module(_), _) => "module ",
        (Interface::Graph(_), _) => "graph ",
    };
    let schedule = schedule.map(|name| format!(", schedule {name}"));
    let (name, kind) = (block.name(), kind(block));
    format!("{name}: {prefix}{kind}{}", schedule.unwrap_or_default())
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

/// Text with its place.
struct Text {
    line: Line,
    position: Point,
    align: Align,
}

/// Texts of a node, apart from the names of its ports.
#[derive(Default)]
struct Texts {
    inside: Vec<Text>,
    beside: Vec<Text>,
}

impl Texts {
    fn new<'a>(block: &BlockOf<'_, GraphDiagram<'a>>, node: &Node<'a>) -> Self {
        let rect = block.rect;
        match node.item {
            Item::Note(note) => Self {
                inside: stack(note_lines(note), rect.min(), Align::Start),
                beside: Vec::new(),
            },
            Item::Inport => Self::of_port(rect, &block.name, Side::Left),
            Item::Outport => Self::of_port(rect, &block.name, Side::Right),
            Item::Block(item, _) => {
                let lines = lines(item);
                // As many lines as possible in the block, the first ones first.
                let mut counts = (0..=lines.len()).rev();
                let inside = counts.find_map(|count| stack_inside(block, &lines[..count]));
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
            _ if is_inside => (center.x, Align::Middle),
            Side::Left => (rect.min().x - GAP, Align::End),
            _ => (rect.max().x + GAP, Align::Start),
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

/// Places lines in a block: in the middle, else at the top or the bottom. `None`
/// when each place meets an edge or a port name.
fn stack_inside(block: &BlockOf<'_, GraphDiagram<'_>>, lines: &[Line]) -> Option<Vec<Text>> {
    let height: f32 = lines.iter().map(Line::height).sum();
    let (inner, center) = (block.rect.expanded(-1.0), block.rect.center());
    let names = port_names(block);
    let is_free = |text: &Text| {
        let place = text.line.place(text.position, text.align);
        inner.contains_rect(&place) && !names.iter().any(|name| name.place().overlaps(&place))
    };
    let tops = [
        center.y - height / 2.0,
        inner.min().y,
        inner.max().y - height,
    ];
    let mut stacks = tops
        .into_iter()
        .map(|top| stack(lines.to_vec(), Point::new(center.x, top), Align::Middle));
    stacks.find(|texts| texts.iter().all(is_free))
}

/// Places lines below each other, from `start` down.
fn stack(lines: Vec<Line>, start: Point, align: Align) -> Vec<Text> {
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
        Some(Side::Bottom) => (Point::new(center.x, max.y + GAP), Align::Middle),
        Some(Side::Top) => (Point::new(center.x, min.y - GAP - height), Align::Middle),
        Some(Side::Right) => (
            Point::new(max.x + GAP, center.y - height / 2.0),
            Align::Start,
        ),
        Some(Side::Left) => (Point::new(min.x - GAP, center.y - height / 2.0), Align::End),
        None => (Point::new(center.x, max.y + ARROW), Align::Middle),
    };
    stack(lines, start, align)
}

/// Elements above the wires.
#[derive(Default)]
struct Overlay {
    elements: Vec<String>,
    bounds: Option<Rect>,
}

impl Overlay {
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
                Sample::Schedule(colour, text) => {
                    let attributes = r#" rx="3" stroke-width="1.5""#;
                    self.elements.push(rectangle(rect, *colour, attributes, ""));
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
                align: Align::Start,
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

/// Adds the overlay, the legend and a background to a document of the widget,
/// and extends its view to them. The export of the widget has no place for
/// elements that belong to no block.
fn finish(document: String, mut overlay: Overlay, samples: &[Sample]) -> String {
    let Some((view, body)) = parts(&document) else {
        return document;
    };
    // The margin of the view is the font size.
    let mut bounds = view.expanded(-FONT);
    if let Some(added) = overlay.bounds {
        bounds = bounds.union(&added);
    }
    if !samples.is_empty() {
        let start = Point::new(bounds.min().x, bounds.max().y + ROW);
        overlay.legend(samples, start);
        if let Some(added) = overlay.bounds {
            bounds = bounds.union(&added);
        }
    }
    let view = bounds.expanded(FONT);
    let [x, y] = [view.min().x, view.min().y].map(number);
    let [width, height] = [view.size().x, view.size().y].map(number);
    let overlay = overlay
        .elements
        .iter()
        .map(|element| format!("{element}\n"));
    let overlay: String = overlay.collect();
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x} {y} {width} {height}" width="{width}" height="{height}" font-family="sans-serif">
<rect x="{x}" y="{y}" width="{width}" height="{height}" fill="#ffffff"/>
{body}{overlay}</svg>
"##
    )
}

/// Splits a document of the widget into its view and its elements.
fn parts(document: &str) -> Option<(Rect, &str)> {
    let (head, rest) = document.split_once('\n')?;
    let body = rest.strip_suffix("</svg>\n")?;
    let (_, view) = head.split_once("viewBox=\"")?;
    let (view, _) = view.split_once('"')?;
    let numbers: Result<Vec<f32>, _> = view.split(' ').map(str::parse).collect();
    let &[x, y, width, height] = numbers.ok()?.as_slice() else {
        return None;
    };
    let rect = Rect::from_min_size(Point::new(x, y), Vec2::new(width, height));
    Some((rect, body))
}
