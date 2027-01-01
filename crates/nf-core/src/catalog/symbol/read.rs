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

//! Reader of symbol files.

use std::collections::{BTreeMap, BTreeSet};

use nf_kdl::{Node, Spanned, Value};

use super::{
    Border, Bubble, CrossedPolygon, Figure, Height, Label, Look, Outline, Point, Points, Port,
    Shape, Size, Stance, Straight, Symbol, segments,
};
use crate::catalog::finish;
use crate::diagnostic::Diagnostic;
use crate::format::Format;
use crate::model::{Orientation, Side};
use crate::netlist::SourceFile;
use crate::reader::{ParsedFile, RANGE, Reader, SCHEMA, integer, property, show};
use crate::schema::field::Keyword;

/// Width and height are multiples of it, so that a port in the middle of a side
/// is on the grid of the editor.
const STEP: i64 = 20;
const MAX_SIZE: i64 = 200;
/// Limit of the nodes of a symbol, without those in a path, and of the nodes in a path.
const MAX_NODES: usize = 64;

const OUTLINES: [&str; 4] = ["circle", "rectangle", "polygon", "path"];
const DRAWING: [&str; 7] = [
    "circle",
    "rectangle",
    "polygon",
    "line",
    "curve",
    "text",
    "param-name",
];

/// Symbols of a file.
#[derive(Debug, Default)]
pub(super) struct Content {
    /// Symbols without errors, by name.
    pub(super) symbols: BTreeMap<String, Symbol>,
    /// Names of the others.
    pub(super) faulty: BTreeSet<String>,
}

/// Reads a symbol file by itself. Returns its symbols by name, or its errors.
pub fn read(file: &SourceFile) -> Result<BTreeMap<String, Symbol>, Vec<Diagnostic>> {
    let file = ParsedFile::parse(file).map_err(|error| vec![error])?;
    let mut errors = Vec::new();
    let content = content(&file, &mut errors);
    finish(content.map(|content| content.symbols), errors)
}

/// Reads the symbols of a file, also of one with errors; `None` when its format
/// node has one.
pub(super) fn content(file: &ParsedFile<'_>, errors: &mut Vec<Diagnostic>) -> Option<Content> {
    let mut result = None;
    file.read(Format::Symbols, errors, |reader, header, nodes| {
        let mut content = Content::default();
        let mut names = BTreeSet::new();
        for node in nodes {
            if node.name().value.as_str() != "symbol" {
                reader.unknown_node(node);
                continue;
            }
            let (name, symbol) = symbol(reader, node);
            let Some(name) = name else {
                continue;
            };
            if !names.insert(name.clone()) {
                reader.duplicate(node.name().span, "symbol", &name);
            } else if let Some(symbol) = symbol {
                content.symbols.insert(name, symbol);
            } else {
                content.faulty.insert(name);
            }
        }
        if nodes.is_empty() {
            reader.missing_node(header, "symbol");
        }
        result = Some(content);
        Some(())
    });
    result
}

/// Reads a symbol. Returns its name also when the symbol has errors.
fn symbol(reader: &mut Reader<'_>, node: &Node) -> (Option<String>, Option<Symbol>) {
    let errors = reader.error_count();
    let argument = reader.arguments(node).map(|[value]| value);
    let name = argument.and_then(|value| reader.identifier(value));
    let (size, height) = size(reader, node);
    let count = node.children().len();
    if count > MAX_NODES {
        let headline = format!("Expected at most {MAX_NODES} nodes, found {count}");
        reader.node_error(node, SCHEMA, headline);
    }

    let mut body = Body {
        size,
        outline: None,
        origin: Some(Point::ZERO),
        drawing: Vec::new(),
        ports: BTreeMap::new(),
        last: "",
    };
    let is_known = |name: &str| {
        DRAWING.contains(&name) || matches!(name, "path" | "bubble" | "origin" | "port")
    };
    let mut children = Vec::new();
    for child in node.children() {
        if is_known(child.name().value.as_str()) {
            children.push(child);
        } else {
            reader.unknown_node(child);
        }
    }
    let mut children = children.into_iter().peekable();
    match children.next_if(|child| OUTLINES.contains(&child.name().value.as_str())) {
        Some(child) => {
            let bubble = children.next_if(|child| child.name().value.as_str() == "bubble");
            if bubble.is_some() {
                body.last = "bubble";
            }
            body.outline = outline(reader, child, bubble, size.zip(height));
        }
        None => {
            let headline = "Missing outline, expected circle, rectangle, polygon or path first";
            reader.node_error(node, SCHEMA, headline.to_owned());
            // A misplaced outline is not a shape relative to the origin.
            body.size = None;
        }
    }
    for child in children {
        body.add(reader, child);
    }
    if reader.error_count() > errors {
        return (name, None);
    }
    let symbol =
        argument
            .zip(body.outline)
            .zip(body.origin)
            .map(|((argument, outline), origin)| Symbol {
                outline,
                origin,
                drawing: body.drawing,
                ports: body.ports,
                location: reader.location(argument),
            });
    (name, symbol)
}

/// Reads the properties of a symbol. Each part is `None` after an error in it.
fn size(reader: &mut Reader<'_>, node: &Node) -> (Option<Size>, Option<Height>) {
    reader.properties(node, &["width", "height", "stretch"]);
    let [width, height] = ["width", "height"].map(|key| {
        let value = reader.required(node, key)?;
        let Some(length) = integer(&value.value) else {
            reader.invalid("int", &value);
            return None;
        };
        if length % STEP != 0 || !(STEP..=MAX_SIZE).contains(&length) {
            let shown = show(&value.value);
            let headline = format!(
                "Invalid value {shown} of {key}, expected multiple of {STEP} up to {MAX_SIZE}"
            );
            reader.error(value.span, RANGE, headline);
            return None;
        }
        Some(length as f64)
    });
    let size = width
        .zip(height)
        .map(|(width, height)| Size { width, height });
    let Some(value) = property(node, "stretch") else {
        return (size, Some(Height::Fixed));
    };
    let stretch = reader.bool(&value);
    let is_circle = |child: &Node| child.name().value.as_str() == "circle";
    if stretch == Some(true) && node.children().first().is_some_and(is_circle) {
        let headline = "Unexpected stretch with circle as outline";
        reader.error(value.span, SCHEMA, headline.to_owned());
        return (size, None);
    }
    let height = stretch.map(|is_stretched| {
        if is_stretched {
            Height::Stretched
        } else {
            Height::Fixed
        }
    });
    (size, height)
}

/// Reads an outline with its bubble. Without `size`, its extent is not checked.
fn outline(
    reader: &mut Reader<'_>,
    node: &Node,
    bubble: Option<&Node>,
    size: Option<(Size, Height)>,
) -> Option<Outline> {
    let height = size.map_or(Height::Fixed, |(_, height)| height);
    let border = border(reader, node, height);
    let bubble = bubble.map(|node| (node, self::bubble(reader, node)));
    let border = border?;
    let outline = match bubble {
        None => Outline::new(border, None)?,
        Some((node, bubble)) => {
            let outline = Outline::new(border, Some(bubble?));
            if outline.is_none() {
                let headline = "Invalid bubble, expected no gap to outline";
                reader.node_error(node, RANGE, headline.to_owned());
            }
            outline?
        }
    };
    let (Size { width, height }, _) = size?;
    let corner = Point {
        x: width / 2.0,
        y: height / 2.0,
    };
    let opposite = Point {
        x: -corner.x,
        y: -corner.y,
    };
    if outline.span() != (opposite, corner) {
        let headline = format!(
            "Invalid outline, expected to touch all sides of {width} x {height} around 0 0"
        );
        reader.node_error(node, RANGE, headline);
        return None;
    }
    Some(outline)
}

/// Reads an outline without its bubble.
fn border(reader: &mut Reader<'_>, node: &Node, height: Height) -> Option<Border> {
    let corners = if node.name().value.as_str() == "path" {
        path(reader, node)?
    } else {
        match figure(reader, node, &[])? {
            Figure::Circle { centre, radius } => return Some(Border::Circle { centre, radius }),
            Figure::Rectangle { from, to, radius } => {
                let rectangle = Straight::Rectangle { from, to, radius };
                return Some(Border::Straight(rectangle, height));
            }
            Figure::Polygon(corners) => corners.0,
            Figure::Line(_) | Figure::Curve(_) => return None,
        }
    };
    let Some(polygon) = CrossedPolygon::new(corners) else {
        let headline = "Invalid outline, expected two crossings at every height and centre inside";
        reader.node_error(node, RANGE, headline.to_owned());
        return None;
    };
    Some(Border::Straight(Straight::Polygon(polygon), height))
}

/// Reads a path. Returns the corners of the polygon that it counts as.
fn path(reader: &mut Reader<'_>, node: &Node) -> Option<Vec<Point>> {
    reader.properties(node, &[]);
    reader.children(node, &["line", "curve"]);
    let start = fixed(reader, node).map(|[start]| start);
    let count = node.children().len();
    let is_counted = (2..=MAX_NODES).contains(&count);
    if !is_counted {
        let headline = format!("Expected 2 to {MAX_NODES} nodes, found {count}");
        reader.node_error(node, SCHEMA, headline);
    }
    let mut parts = Vec::new();
    for child in node.children() {
        let part = match child.name().value.as_str() {
            "line" => fixed(reader, child).map(Part::Line),
            "curve" => fixed(reader, child).map(Part::Curve),
            _ => continue,
        };
        reader.properties(child, &[]);
        reader.children(child, &[]);
        parts.push(part);
    }
    if !is_counted {
        return None;
    }
    let start = start?;
    let (mut corners, mut last) = (vec![start], start);
    for part in parts {
        match part? {
            Part::Line([end]) => {
                corners.push(end);
                last = end;
            }
            Part::Curve([a, b, end]) => {
                corners.extend(segments([last, a, b, end]));
                last = end;
            }
        }
    }
    // The end can close the path itself.
    if last == start {
        corners.pop();
    }
    Some(corners)
}

/// Node in a path, without the point where it starts.
enum Part {
    Line([Point; 1]),
    Curve([Point; 3]),
}

fn bubble(reader: &mut Reader<'_>, node: &Node) -> Option<Bubble> {
    reader.properties(node, &["radius"]);
    reader.children(node, &[]);
    let x = reader
        .arguments(node)
        .and_then(|[value]| number(reader, value));
    let radius = radius(reader, node);
    Some(Bubble {
        x: x?,
        radius: radius?,
    })
}

/// Reads the radius of a circle.
fn radius(reader: &mut Reader<'_>, node: &Node) -> Option<f64> {
    let value = reader.required(node, "radius")?;
    let radius = number(reader, &value)?;
    if radius <= 0.0 {
        let shown = show(&value.value);
        let headline = format!("Invalid value {shown} of radius, expected above 0");
        reader.error(value.span, RANGE, headline);
        return None;
    }
    Some(radius)
}

/// Nodes of a symbol after its outline.
struct Body<'n> {
    /// `None` after an error.
    size: Option<Size>,
    outline: Option<Outline>,
    /// `None` after an error.
    origin: Option<Point>,
    drawing: Vec<Shape>,
    ports: BTreeMap<String, Port>,
    /// Name of the last node; empty at the outline without a bubble.
    last: &'n str,
}

impl<'n> Body<'n> {
    fn add(&mut self, reader: &mut Reader<'_>, node: &'n Node) {
        let name = node.name().value.as_str();
        let last = std::mem::replace(&mut self.last, name);
        match name {
            "port" => {
                self.port(reader, node);
                return;
            }
            "origin" if last == "origin" => {
                reader.duplicate_node(node);
                return;
            }
            "path" => {
                let headline = "Unexpected path in drawing, expected as outline only";
                reader.node_error(node, SCHEMA, headline.to_owned());
                return;
            }
            "bubble" => {
                match last {
                    // The outline is missing, which has an error.
                    "" => {}
                    "bubble" => reader.duplicate_node(node),
                    _ => misplaced(reader, node, last),
                }
                return;
            }
            "origin" if !matches!(last, "" | "bubble") => misplaced(reader, node, last),
            _ if last == "port" => {
                misplaced(reader, node, last);
            }
            _ => {}
        }
        if name == "origin" {
            reader.properties(node, &[]);
            reader.children(node, &[]);
            self.origin = fixed(reader, node).map(|[origin]| origin);
        } else if let Some(shape) = shape(reader, node) {
            self.shape(reader, node, shape);
        }
    }

    /// Checks that a shape lies within the box, whichever way the block faces. One that turns
    /// with the block is inside for all directions or for none.
    fn shape(&mut self, reader: &mut Reader<'_>, node: &Node, shape: Shape) {
        let is_name = |shape: &Shape| matches!(shape, Shape::ParamName { .. });
        if is_name(&shape) && self.drawing.iter().any(is_name) {
            reader.duplicate_node(node);
        }
        if let (Some(size), Some(origin)) = (self.size, self.origin) {
            let turns = Orientation::TABLE.iter().map(|(_, turn)| *turn);
            let (points, stance) = (shape.extent(), shape.stance());
            let outside = turns.into_iter().find_map(|turn| {
                let (size, origin) = (size.turned(turn), origin.turned(turn));
                let is_outside = |point: &&Point| {
                    let point = stance.place(**point, turn);
                    !size.contains(Point {
                        x: origin.x + point.x,
                        y: origin.y + point.y,
                    })
                };
                Some((points.iter().find(is_outside)?, size, turn))
            });
            if let Some((point, size, turn)) = outside {
                let name = node.name().value.as_str();
                let headline =
                    format!("Invalid point {point} of {name}, outside {size} facing {turn}");
                reader.node_error(node, RANGE, headline);
            }
        }
        self.drawing.push(shape);
    }

    fn port(&mut self, reader: &mut Reader<'_>, node: &Node) {
        let argument = reader.arguments(node).map(|[value]| value);
        let name = argument.and_then(|value| reader.identifier(value));
        reader.properties(node, &["text", "side"]);
        reader.children(node, &[]);
        let sign = property(node, "text").map(|value| label(reader, &value));
        let side = property(node, "side").map(|value| reader.keyword(&value, Side::TABLE));
        let look = match (sign, side) {
            (None, None) => {
                reader.node_error(node, SCHEMA, "Missing text or side of port".to_owned());
                None
            }
            (Some(sign), None) => sign.map(Look::Sign),
            (None, Some(side)) => side.map(Look::Side),
            (Some(sign), Some(side)) => sign.zip(side).map(|(sign, side)| Look::Both(sign, side)),
        };
        let (Some(argument), Some(name), Some(look)) = (argument, name, look) else {
            return;
        };
        if self.ports.contains_key(&name) {
            reader.duplicate(node.name().span, "port", &name);
        }
        let location = reader.location(argument);
        self.ports.insert(name, Port { look, location });
    }
}

fn misplaced(reader: &mut Reader<'_>, node: &Node, last: &str) {
    let name = node.name().value.as_str();
    let headline = format!("Invalid order of {name}, expected before {last}");
    reader.node_error(node, SCHEMA, headline);
}

/// Reads a node of [`DRAWING`].
fn shape(reader: &mut Reader<'_>, node: &Node) -> Option<Shape> {
    let name = node.name().value.as_str();
    if !matches!(name, "text" | "param-name") {
        let figure = figure(reader, node, &["turn"]);
        let stance = match property(node, "turn") {
            Some(value) if reader.bool(&value)? => Stance::Turning,
            _ => Stance::Upright,
        };
        return Some(Shape::Figure(figure?, stance));
    }
    reader.children(node, &[]);
    reader.properties(node, &[]);
    Some(if name == "text" {
        let [x, y, text] = reader.arguments(node)?;
        let centre = point(reader, x, y);
        let text = label(reader, text);
        Shape::Text {
            centre: centre?,
            text: text?,
        }
    } else {
        let [centre] = fixed(reader, node)?;
        Shape::ParamName { centre }
    })
}

/// Reads a figure, which can have the properties `more` beside its own.
fn figure(reader: &mut Reader<'_>, node: &Node, more: &[&str]) -> Option<Figure> {
    reader.children(node, &[]);
    let name = node.name().value.as_str();
    let radius_of = matches!(name, "circle" | "rectangle").then_some("radius");
    let properties: Vec<&str> = radius_of.into_iter().chain(more.iter().copied()).collect();
    reader.properties(node, &properties);
    Some(match name {
        "circle" => {
            let centre = fixed(reader, node);
            let radius = radius(reader, node)?;
            let [centre] = centre?;
            Figure::Circle { centre, radius }
        }
        "rectangle" => {
            let [from, to] = fixed(reader, node)?;
            if from.x >= to.x || from.y >= to.y {
                let headline = "Invalid rectangle, expected upper left corner first";
                reader.node_error(node, RANGE, headline.to_owned());
                return None;
            }
            let radius = match property(node, "radius") {
                Some(value) => {
                    let radius = number(reader, &value)?;
                    let max = (to.x - from.x).min(to.y - from.y) / 2.0;
                    if !(0.0..=max).contains(&radius) {
                        reader.outside("radius", &value, &format!("0 to {max}"));
                        return None;
                    }
                    radius
                }
                None => 0.0,
            };
            Figure::Rectangle { from, to, radius }
        }
        "polygon" => Figure::Polygon(points(reader, node)?),
        "line" => Figure::Line(points(reader, node)?),
        "curve" => Figure::Curve(fixed(reader, node)?),
        _ => return None,
    })
}

/// Reads the arguments of a node that takes `N` points.
fn fixed<const N: usize>(reader: &mut Reader<'_>, node: &Node) -> Option<[Point; N]> {
    let values: Vec<_> = node.args().collect();
    if values.len() != 2 * N {
        reader.argument_count(node, 2 * N, values.len());
        return None;
    }
    pairs(reader, &values)?.try_into().ok()
}

/// Reads the arguments of a node that takes a list of points.
fn points<const MIN: usize>(reader: &mut Reader<'_>, node: &Node) -> Option<Points<MIN>> {
    let values: Vec<_> = node.args().collect();
    let count = values.len();
    if !count.is_multiple_of(2) {
        let headline = format!("Expected pairs of x and y, found {count} arguments");
        reader.node_error(node, SCHEMA, headline);
        return None;
    }
    let result = Points::new(pairs(reader, &values)?);
    if result.is_none() {
        let (max, count) = (Points::<MIN>::MAX, count / 2);
        let headline = format!("Expected {MIN} to {max} points, found {count}");
        reader.node_error(node, SCHEMA, headline);
    }
    result
}

/// Reads an even number of values. Reports each one that is no number.
fn pairs(reader: &mut Reader<'_>, values: &[&Spanned<Value>]) -> Option<Vec<Point>> {
    let (pairs, _) = values.as_chunks();
    let points: Vec<_> = pairs.iter().map(|[x, y]| point(reader, x, y)).collect();
    points.into_iter().collect()
}

fn point(reader: &mut Reader<'_>, x: &Spanned<Value>, y: &Spanned<Value>) -> Option<Point> {
    let (x, y) = (number(reader, x), number(reader, y));
    Some(Point { x: x?, y: y? })
}

/// Reads a finite number.
fn number(reader: &mut Reader<'_>, value: &Spanned<Value>) -> Option<f64> {
    reader.parse("number", value, |value| {
        let number = match value {
            Value::Integer(integer) => match integer.to_i64() {
                Some(integer) => integer as f64,
                None => value.to_string().parse().ok()?,
            },
            Value::Float(_) => value.to_string().parse().ok()?,
            Value::Text(_) | Value::Bool(_) => return None,
        };
        number.is_finite().then_some(number)
    })
}

fn label(reader: &mut Reader<'_>, value: &Spanned<Value>) -> Option<Label> {
    let text = reader.text(value)?;
    let label = Label::new(&text);
    if label.is_none() {
        let headline = format!(
            "Invalid text {}, expected 1 to {} characters",
            show(&value.value),
            Label::MAX
        );
        reader.error(value.span, SCHEMA, headline);
    }
    label
}
