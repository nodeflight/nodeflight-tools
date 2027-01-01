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

//! Symbols of modules, `.nfsym`: the shapes that tools draw for them.
//!
//! A module description names its symbols; [`Export::symbol`] finds them in the
//! file beside it. Points are in pixels at 100 % zoom, `x` to the right and `y`
//! down.
//!
//! No netlist depends on a symbol, so a wrong or missing one is a warning, and
//! the module has none.

mod read;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::export::Export;
use super::module::{Module, Modules};
use crate::diagnostic::{Diagnostic, Severity};
use crate::format::Format;
use crate::model::{Block, BlockKind, Orientation, Side, Source};
use crate::netlist::SourceFile;
use crate::reader::{Location, ParsedFile, SYMBOL_WARNING, diagnostic};

pub use read::read;

/// Point, or distance of two points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Width and height of the box of a symbol.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Point {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    /// Returns the place of a point of a block that faces right after the block
    /// turns around its centre. The sides turn with it, by [`Side::turned`].
    #[must_use]
    pub fn turned(self, orientation: Orientation) -> Self {
        let Self { x, y } = self;
        match orientation {
            Orientation::Right => self,
            Orientation::Left => Self { x: -x, y },
            Orientation::Down => Self { x: y, y: x },
            Orientation::Up => Self { x: y, y: -x },
        }
    }
}

impl fmt::Display for Point {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.x, self.y)
    }
}

impl Size {
    /// Returns the size after the block turns.
    #[must_use]
    pub fn turned(self, orientation: Orientation) -> Self {
        match orientation {
            Orientation::Right | Orientation::Left => self,
            Orientation::Down | Orientation::Up => Self {
                width: self.height,
                height: self.width,
            },
        }
    }

    /// Returns whether a box of the size around 0 0 has the point.
    fn contains(self, point: Point) -> bool {
        point.x.abs() <= self.width / 2.0 && point.y.abs() <= self.height / 2.0
    }
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} x {}", self.width, self.height)
    }
}

/// List of at least `MIN` and at most 64 points.
#[derive(Debug, Clone, PartialEq)]
pub struct Points<const MIN: usize>(Vec<Point>);

impl<const MIN: usize> Points<MIN> {
    const MAX: usize = 64;

    /// Returns the list; `None` for another number of points.
    pub fn new(points: Vec<Point>) -> Option<Self> {
        (MIN..=Self::MAX)
            .contains(&points.len())
            .then_some(Self(points))
    }

    pub fn as_slice(&self) -> &[Point] {
        &self.0
    }
}

/// Closed polygon that each horizontal line between its upper and its lower side crosses
/// twice, with 0 0 inside. It has horizontal edges on these two sides only, and consecutive
/// corners differ. A wire from the left or the right ends at one point of it, also at a
/// concave back.
#[derive(Debug, Clone, PartialEq)]
pub struct CrossedPolygon(Vec<Point>);

impl CrossedPolygon {
    /// Returns the polygon; `None` for corners that break the rule.
    pub fn new(corners: Vec<Point>) -> Option<Self> {
        is_crossed_twice(&corners).then_some(Self(corners))
    }

    pub fn corners(&self) -> &[Point] {
        &self.0
    }
}

/// Returns whether corners are those of a [`CrossedPolygon`]: a chain down and a chain up that
/// meet at the upper and at the lower side only.
fn is_crossed_twice(points: &[Point]) -> bool {
    let next = |index: usize| points[(index + 1) % points.len()];
    let (Point { y: top, .. }, Point { y: bottom, .. }) = span(points);
    if !(top < 0.0 && 0.0 < bottom) || (0..points.len()).any(|index| points[index] == next(index)) {
        return false;
    }
    // From the last corner of the upper side on, so that the chain down comes first.
    let mut indices = 0..points.len();
    let Some(first) = indices.find(|&index| points[index].y == top && next(index).y != top) else {
        return false;
    };
    let (mut down, mut up) = (vec![points[first]], Vec::new());
    // Whether the edges on the two sides lead to the right.
    let (mut upper, mut lower) = (None, None);
    for index in first..first + points.len() {
        let (a, b) = (points[index % points.len()], next(index));
        if a.y == b.y {
            let side = match a.y {
                y if y == top => &mut upper,
                y if y == bottom => &mut lower,
                _ => return false,
            };
            let is_right = a.x < b.x;
            // An edge must not run back along the side.
            if *side.get_or_insert(is_right) != is_right {
                return false;
            }
        } else if a.y < b.y {
            if !up.is_empty() {
                return false;
            }
            down.push(b);
        } else {
            if up.is_empty() {
                up.push(a);
            }
            up.push(b);
        }
    }
    up.reverse();
    let distance = |y: f64| Some(x_at(&down, y)? - x_at(&up, y)?);
    // Between two of these heights, the distance of the chains changes linearly.
    let mut heights: Vec<f64> = points.iter().map(|point| point.y).collect();
    heights.sort_unstable_by(f64::total_cmp);
    heights.dedup();
    let distances: Option<Vec<f64>> = heights.into_iter().map(distance).collect();
    let is_apart = |sign: f64| {
        distances
            .as_deref()
            .is_some_and(|distances| match distances {
                [upper, between @ .., lower] => {
                    upper * sign >= 0.0
                        && lower * sign >= 0.0
                        && between.iter().all(|distance| distance * sign > 0.0)
                }
                _ => false,
            })
    };
    let has_middle = x_at(&down, 0.0)
        .zip(x_at(&up, 0.0))
        .is_some_and(|(a, b)| a * b < 0.0);
    has_middle && (is_apart(1.0) || is_apart(-1.0))
}

/// Returns the x of a chain, whose y rises, at a height within it.
fn x_at(chain: &[Point], y: f64) -> Option<f64> {
    let (a, b) = chain
        .iter()
        .zip(chain.iter().skip(1))
        .find(|(_, end)| y <= end.y)?;
    // Exact at both ends.
    Some(if y == b.y {
        b.x
    } else {
        a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y))
    })
}

/// Shape of a block that faces right, around its centre. Border and bubble together touch the
/// four sides of the box, on which the ports stand.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    border: Border,
    bubble: Option<Bubble>,
}

/// Outline without its bubble.
#[derive(Debug, Clone, PartialEq)]
pub enum Border {
    /// Its height is always the one of the file.
    Circle {
        centre: Point,
        radius: f64,
    },
    Straight(Straight, Height),
}

/// Border that can have another height without a change of its kind.
#[derive(Debug, Clone, PartialEq)]
pub enum Straight {
    Rectangle {
        /// Upper left corner.
        from: Point,
        /// Lower right corner.
        to: Point,
        /// Radius of the corners, 0 for sharp ones. It does not change with the height.
        radius: f64,
    },
    Polygon(CrossedPolygon),
}

/// Height of a block that faces right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Height {
    /// The one of the file.
    Fixed,
    /// The one that the ports on the left and the right side need, at least the one of the
    /// file. The y of the border and of the origin change in proportion.
    Stretched,
}

/// Circle at the outline, with its centre on the middle line of the block, as at the output of
/// an inverter. Its radius does not change with the height of the block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bubble {
    pub x: f64,
    pub radius: f64,
}

impl Bubble {
    pub fn centre(self) -> Point {
        Point { x: self.x, y: 0.0 }
    }

    /// Returns the least and the greatest coordinates.
    fn span(self) -> (Point, Point) {
        let (left, right) = (self.x - self.radius, self.x + self.radius);
        // Not the radius: the build of the firmware compares this value with the box, without a
        // tolerance.
        let half = (right - left) / 2.0;
        (Point { x: left, y: -half }, Point { x: right, y: half })
    }
}

impl Outline {
    /// Returns the outline; `None` for a gap in x between border and bubble.
    pub fn new(border: Border, bubble: Option<Bubble>) -> Option<Self> {
        let (low, high) = border.span();
        let has_gap = bubble.is_some_and(|bubble| {
            let (left, right) = bubble.span();
            left.x > high.x || right.x < low.x
        });
        (!has_gap).then_some(Self { border, bubble })
    }

    pub fn border(&self) -> &Border {
        &self.border
    }

    pub fn bubble(&self) -> Option<Bubble> {
        self.bubble
    }

    /// Returns the size of the box. A stretched outline can be higher.
    pub fn size(&self) -> Size {
        let (low, high) = self.span();
        Size {
            width: high.x - low.x,
            height: high.y - low.y,
        }
    }

    /// Returns how the height of a block follows from its ports.
    pub fn height(&self) -> Height {
        match self.border {
            Border::Circle { .. } => Height::Fixed,
            Border::Straight(_, height) => height,
        }
    }

    /// Returns the factor of the y of border and origin in a block that is `height` high
    /// while it faces right.
    pub fn stretch(&self, height: f64) -> f64 {
        match self.height() {
            Height::Fixed => 1.0,
            Height::Stretched => height / self.size().height,
        }
    }

    /// Returns the least and the greatest coordinates.
    fn span(&self) -> (Point, Point) {
        let (low, high) = self.border.span();
        match self.bubble {
            None => (low, high),
            Some(bubble) => {
                let (from, to) = bubble.span();
                span(&[low, high, from, to])
            }
        }
    }
}

impl Border {
    /// Returns the least and the greatest coordinates.
    fn span(&self) -> (Point, Point) {
        match self {
            Self::Circle { centre, radius } => around(*centre, *radius),
            Self::Straight(Straight::Rectangle { from, to, .. }, _) => (*from, *to),
            Self::Straight(Straight::Polygon(polygon), _) => span(polygon.corners()),
        }
    }
}

/// Returns the upper left and the lower right corner of the box of a circle.
fn around(Point { x, y }: Point, radius: f64) -> (Point, Point) {
    let low = Point {
        x: x - radius,
        y: y - radius,
    };
    let high = Point {
        x: x + radius,
        y: y + radius,
    };
    (low, high)
}

/// Number of the segments that a curve of an outline counts as.
const SEGMENTS: u8 = 16;

/// Returns the ends of the segments that a cubic Bézier curve of an outline counts as, at
/// t = i/16.
fn segments([start, a, b, end]: [Point; 4]) -> impl Iterator<Item = Point> {
    let points = (1..SEGMENTS).map(move |index| {
        let t = f64::from(index) / f64::from(SEGMENTS);
        let u = 1.0 - t;
        let at = |of: fn(Point) -> f64| {
            u * u * u * of(start)
                + 3.0 * u * u * t * of(a)
                + 3.0 * u * t * t * of(b)
                + t * t * t * of(end)
        };
        Point {
            x: at(|p| p.x),
            y: at(|p| p.y),
        }
    });
    // The end itself: the outline is compared with the box without a tolerance.
    points.chain([end])
}

/// Returns the least and the greatest coordinates of `points`.
fn span(points: &[Point]) -> (Point, Point) {
    let least = |of: fn(&Point) -> f64| points.iter().map(of).fold(f64::INFINITY, f64::min);
    let greatest = |of: fn(&Point) -> f64| points.iter().map(of).fold(f64::NEG_INFINITY, f64::max);
    let low = Point {
        x: least(|p| p.x),
        y: least(|p| p.y),
    };
    let high = Point {
        x: greatest(|p| p.x),
        y: greatest(|p| p.y),
    };
    (low, high)
}

/// Text of 1 to 16 characters, not only spaces and without control characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label(String);

impl Label {
    const MAX: usize = 16;

    /// Returns the text; `None` for one that breaks the limits.
    pub fn new(text: &str) -> Option<Self> {
        let is_valid = !text.trim().is_empty()
            && text.chars().count() <= Self::MAX
            && !text.contains(char::is_control);
        is_valid.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Part of the drawing. Its points are relative to the origin. A text stays upright
/// when the block turns.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Figure(Figure, Stance),
    /// Text centred on a point.
    Text {
        centre: Point,
        text: Label,
    },
    /// Name of the param that the block reads, centred on a point.
    ParamName {
        centre: Point,
    },
}

/// What a figure of the drawing does when the block turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stance {
    Upright,
    /// It turns around the origin, as the outline does around the centre.
    Turning,
}

impl Stance {
    /// Returns the place of a point that is relative to the origin.
    #[must_use]
    pub fn place(self, point: Point, orientation: Orientation) -> Point {
        match self {
            Self::Upright => point,
            Self::Turning => point.turned(orientation),
        }
    }
}

/// Shape without a text.
#[derive(Debug, Clone, PartialEq)]
pub enum Figure {
    Circle {
        centre: Point,
        radius: f64,
    },
    Rectangle {
        /// Upper left corner.
        from: Point,
        /// Lower right corner.
        to: Point,
        /// Radius of the corners, 0 for sharp ones.
        radius: f64,
    },
    Polygon(Points<3>),
    /// Open line.
    Line(Points<2>),
    /// Cubic Bézier curve: start, two control points, end.
    Curve([Point; 4]),
}

impl Shape {
    fn stance(&self) -> Stance {
        match self {
            Self::Figure(_, stance) => *stance,
            Self::Text { .. } | Self::ParamName { .. } => Stance::Upright,
        }
    }

    /// Returns the points that have to lie within the box.
    fn extent(&self) -> Vec<Point> {
        match self {
            Self::Figure(figure, _) => figure.extent(),
            Self::Text { centre, .. } | Self::ParamName { centre } => vec![*centre],
        }
    }
}

impl Figure {
    /// Returns the points of the figure, of a circle the corners of its box.
    fn extent(&self) -> Vec<Point> {
        match self {
            Self::Circle { centre, radius } => {
                let (low, high) = around(*centre, *radius);
                vec![low, high]
            }
            Self::Rectangle { from, to, .. } => vec![*from, *to],
            Self::Polygon(points) => points.as_slice().to_vec(),
            Self::Line(points) => points.as_slice().to_vec(),
            Self::Curve(points) => points.to_vec(),
        }
    }
}

/// What a symbol states for the port of an argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    look: Look,
    location: Location,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Look {
    Sign(Label),
    Side(Side),
    Both(Label, Side),
}

impl Port {
    /// Returns the sign that stands at the port. It moves with the port to
    /// another side.
    pub fn sign(&self) -> Option<&str> {
        match &self.look {
            Look::Sign(sign) | Look::Both(sign, _) => Some(sign.as_str()),
            Look::Side(_) => None,
        }
    }

    /// Returns the side of the port in a new block that faces right; `None` for
    /// the default side.
    pub fn side(&self) -> Option<Side> {
        match &self.look {
            Look::Side(side) | Look::Both(_, side) => Some(*side),
            Look::Sign(_) => None,
        }
    }
}

/// Symbol of a module.
#[derive(Debug, Clone, PartialEq)]
pub struct Symbol {
    outline: Outline,
    origin: Point,
    drawing: Vec<Shape>,
    ports: BTreeMap<String, Port>,
    location: Location,
}

impl Symbol {
    /// Returns the size of a block that faces right: multiples of 20. A block with a
    /// [stretched](Height::Stretched) outline can be higher.
    pub fn size(&self) -> Size {
        self.outline.size()
    }

    pub fn outline(&self) -> &Outline {
        &self.outline
    }

    /// Returns the origin of the drawing, relative to the centre of a block that
    /// faces right. Its y changes with the [stretch](Outline::stretch) of the outline.
    pub fn origin(&self) -> Point {
        self.origin
    }

    /// Returns the shapes in the order in which they are drawn.
    pub fn drawing(&self) -> &[Shape] {
        &self.drawing
    }

    /// Returns what the symbol states for the port of the argument `name`.
    pub fn port(&self, name: &str) -> Option<&Port> {
        self.ports.get(name)
    }

    /// Returns the ports with the names of their arguments, sorted.
    pub fn ports(&self) -> impl Iterator<Item = (&str, &Port)> {
        self.ports.iter().map(|(name, port)| (name.as_str(), port))
    }

    /// Returns the place of the name in the symbol file.
    pub fn location(&self) -> &Location {
        &self.location
    }

    /// Returns the reasons why a module cannot have the symbol, which it names
    /// with `named` for blocks with `links`.
    fn misfits(&self, module: &Module, named: &SymbolName, links: ParamLinks) -> Vec<Diagnostic> {
        let is_link = |name: &str| module.links().any(|argument| argument.name == name);
        let unknown = self.ports().filter(|(name, _)| !is_link(name));
        let mut misfits: Vec<_> = unknown
            .map(|(name, port)| {
                let module = &module.name;
                let headline = format!("Unknown port {name}, no link argument of module {module}");
                warning(&port.location, headline)
            })
            .collect();
        let has_name = |shape: &Shape| matches!(shape, Shape::ParamName { .. });
        if links == ParamLinks::Other && self.drawing.iter().any(has_name) {
            let name = &named.name;
            let headline = format!("Invalid symbol {name} without when=param, has param-name");
            misfits.push(warning(&named.location, headline));
        }
        misfits
    }
}

/// Number of the link arguments of a block that read a param, as far as it
/// selects the symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamLinks {
    One,
    /// None, or several.
    Other,
}

impl ParamLinks {
    /// Returns the case of a block with `count` such arguments.
    pub fn of_count(count: usize) -> Self {
        if count == 1 { Self::One } else { Self::Other }
    }

    /// Returns the case of a block of `module`. An input that the module does not
    /// have does not count.
    pub fn of_block(block: &Block, module: &Module) -> Self {
        let reads_param = |name: &str| {
            let input = block.inputs.get(name);
            input.is_some_and(|input| matches!(input.source, Source::Param(_)))
        };
        let operands = module.operands(block.input_names());
        Self::of_count(operands.filter(|own| reads_param(own.name)).count())
    }
}

/// Symbols that a module description names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolNames {
    /// Applies when `param` does not.
    pub otherwise: SymbolName,
    /// Applies while exactly one input reads a param.
    pub param: Option<SymbolName>,
}

/// Name of a symbol in a module description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolName {
    pub name: String,
    pub location: Location,
}

impl SymbolNames {
    /// Returns the symbol for a block with `links`, with the case that it was
    /// named for.
    fn select(&self, links: ParamLinks) -> (&SymbolName, ParamLinks) {
        match (links, &self.param) {
            (ParamLinks::One, Some(named)) => (named, ParamLinks::One),
            _ => (&self.otherwise, ParamLinks::Other),
        }
    }

    fn iter(&self) -> impl Iterator<Item = (&SymbolName, ParamLinks)> {
        let param = self.param.iter().map(|named| (named, ParamLinks::One));
        [(&self.otherwise, ParamLinks::Other)]
            .into_iter()
            .chain(param)
    }
}

/// Symbol files of a catalog directory.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Symbols {
    /// Symbols by name, by the path of their file without its suffix, which is
    /// the one of the module descriptions that name them.
    files: BTreeMap<String, BTreeMap<String, Symbol>>,
    findings: Vec<Diagnostic>,
}

impl Symbols {
    /// Reads the symbol files beside the descriptions of `modules`. An `Err` is
    /// the finding of a file that cannot be read.
    pub(super) fn read(sources: &[Result<SourceFile, Diagnostic>], modules: &Modules) -> Self {
        let mut files = BTreeMap::new();
        let mut findings = Vec::new();
        for source in sources {
            let mut errors = Vec::new();
            let (path, content) = match source {
                Ok(file) => {
                    let content = match ParsedFile::parse(file) {
                        Ok(parsed) => read::content(&parsed, &mut errors),
                        Err(error) => {
                            errors.push(error);
                            None
                        }
                    };
                    (&file.name, content)
                }
                Err(finding) => {
                    errors.push(finding.clone());
                    (&finding.path, None)
                }
            };
            findings.extend(errors.into_iter().map(|error| Diagnostic {
                severity: Severity::Warning,
                code: SYMBOL_WARNING,
                ..error
            }));
            files.insert(stem(path).to_owned(), content);
        }
        check(&files, modules, &mut findings);
        crate::diagnostic::sort(&mut findings);
        let files = files.into_iter();
        let files = files.filter_map(|(stem, content)| Some((stem, content?.symbols)));
        Self {
            files: files.collect(),
            findings,
        }
    }

    fn get(&self, module: &Module, named: &SymbolName) -> Option<&Symbol> {
        let file = self.files.get(stem(&module.location.path))?;
        file.get(&named.name)
    }
}

/// Checks the names in the descriptions against the symbols of the files, `None`
/// for a file that has no known content.
fn check(
    files: &BTreeMap<String, Option<read::Content>>,
    modules: &Modules,
    findings: &mut Vec<Diagnostic>,
) {
    let mut used = BTreeSet::new();
    for module in modules.iter() {
        let stem = stem(&module.location.path);
        for (named, links) in module.symbols.iter().flat_map(SymbolNames::iter) {
            used.insert((stem, named.name.as_str()));
            let content = match files.get(stem) {
                Some(Some(content)) => Some(content),
                // The file has a finding of its own.
                Some(None) => continue,
                None => None,
            };
            match content.and_then(|content| content.symbols.get(&named.name)) {
                Some(symbol) => findings.extend(symbol.misfits(module, named, links)),
                None if content.is_some_and(|content| content.faulty.contains(&named.name)) => {}
                None => {
                    let (name, suffix) = (&named.name, Format::Symbols.suffix());
                    let stem = nf_kdl::Shown(stem);
                    let headline = format!("Unknown symbol {name}, expected in {stem}.{suffix}");
                    findings.push(warning(&named.location, headline));
                }
            }
        }
    }
    for (stem, content) in files {
        for (name, symbol) in content.iter().flat_map(|content| &content.symbols) {
            if !used.contains(&(stem.as_str(), name.as_str())) {
                let headline = format!("Unused symbol {name}");
                findings.push(warning(&symbol.location, headline));
            }
        }
    }
}

fn warning(place: &Location, headline: String) -> Diagnostic {
    Diagnostic {
        severity: Severity::Warning,
        ..diagnostic(place, SYMBOL_WARNING, headline)
    }
}

/// Returns a path without the suffix of the file.
pub(super) fn stem(path: &str) -> &str {
    path.rsplit_once('.').map_or(path, |(stem, _)| stem)
}

impl Export {
    /// Returns the symbol of a block of the module `module` with `links`. `None`
    /// for a rectangle: the module names no symbol, or a wrong or missing one,
    /// which [`symbol_findings`](Self::symbol_findings) reports.
    pub fn symbol(&self, module: &str, links: ParamLinks) -> Option<&Symbol> {
        let module = self.modules.get(module)?;
        let (named, links) = module.symbols.as_ref()?.select(links);
        let symbol = self.symbols.get(module, named)?;
        let fits = symbol.misfits(module, named, links).is_empty();
        fits.then_some(symbol)
    }

    /// Returns the symbol of `block`, by its module and the inputs that read a
    /// param. `None` for a rectangle, as [`symbol`](Self::symbol), and for an
    /// instance of a graph.
    pub fn symbol_of(&self, block: &Block) -> Option<&Symbol> {
        let BlockKind::Module(name) = &block.kind else {
            return None;
        };
        let module = self.modules.get(&name.value)?;
        self.symbol(&module.name, ParamLinks::of_block(block, module))
    }

    /// Returns what the symbol of `block` states for the port of an input. Every input of
    /// a list has the port of the list.
    pub fn symbol_port_of(&self, block: &Block, input: &str) -> Option<&Port> {
        let symbol = self.symbol_of(block)?;
        let BlockKind::Module(name) = &block.kind else {
            return None;
        };
        let module = self.modules.get(&name.value)?;
        symbol.port(&module.input(input)?.name)
    }

    /// Returns the warnings about the symbols of the catalog, sorted.
    pub fn symbol_findings(&self) -> &[Diagnostic] {
        &self.symbols.findings
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Border, Bubble, CrossedPolygon, Height, Label, Outline, Point, Size, Straight, segments,
    };
    use crate::model::{Orientation, Side};

    const ORIENTATIONS: [Orientation; 4] = [
        Orientation::Right,
        Orientation::Left,
        Orientation::Up,
        Orientation::Down,
    ];

    /// Returns the middle of a side of a box.
    fn middle(side: Side, size: Size) -> Point {
        let (x, y) = (size.width / 2.0, size.height / 2.0);
        match side {
            Side::Left => Point { x: -x, y: 0.0 },
            Side::Right => Point { x, y: 0.0 },
            Side::Top => Point { x: 0.0, y: -y },
            Side::Bottom => Point { x: 0.0, y },
        }
    }

    #[test]
    fn points_turn_with_the_sides() {
        let size = Size {
            width: 80.0,
            height: 40.0,
        };
        for orientation in ORIENTATIONS {
            for side in Side::ALL {
                assert_eq!(
                    middle(side, size).turned(orientation),
                    middle(side.turned(orientation), size.turned(orientation)),
                    "{side} {orientation}"
                );
            }
        }
        let point = Point { x: 1.0, y: 2.0 };
        let turned = ORIENTATIONS.map(|orientation| point.turned(orientation).to_string());
        assert_eq!(turned, ["1 2", "-1 2", "2 -1", "2 1"]);
    }

    fn points(corners: &[(f64, f64)]) -> Vec<Point> {
        let points = corners.iter().map(|&(x, y)| Point { x, y });
        points.collect()
    }

    fn is_valid(corners: &[(f64, f64)]) -> bool {
        let corners = points(corners);
        let polygon = CrossedPolygon::new(corners.clone());
        assert!(polygon.as_ref().is_none_or(|own| own.corners() == corners));
        polygon.is_some()
    }

    #[test]
    fn a_polygon_is_crossed_twice_at_every_height() {
        let valid: [&[(f64, f64)]; 5] = [
            &[(-1.0, -1.0), (-1.0, 1.0), (1.0, 0.0)],
            // Straight corners at a side and between the sides, and a concave back.
            &[(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (0.0, 1.0)],
            &[
                (-1.0, -1.0),
                (1.0, -1.0),
                (1.0, 0.0),
                (1.0, 1.0),
                (-1.0, 1.0),
            ],
            &[
                (-2.0, -1.0),
                (2.0, -1.0),
                (2.0, 1.0),
                (-2.0, 1.0),
                (-1.0, 0.0),
            ],
            // The middle is outside the box of the two ends.
            &[
                (1.0, -1.0),
                (2.0, -1.0),
                (1.0, 0.0),
                (2.0, 1.0),
                (1.0, 1.0),
                (-1.0, 0.0),
            ],
        ];
        for corners in valid {
            for start in 0..corners.len() {
                let mut corners = corners.to_vec();
                corners.rotate_left(start);
                assert!(is_valid(&corners), "{corners:?}");
                corners.reverse();
                assert!(is_valid(&corners), "{corners:?}");
            }
        }
        let star = [0, 2, 4, 1, 3].map(|corner| {
            let angle = f64::from(corner) * std::f64::consts::TAU / 5.0;
            (angle.sin(), -angle.cos())
        });
        let invalid: [&[(f64, f64)]; 12] = [
            &[],
            &[(0.0, 1.0)],
            &[(-1.0, -1.0), (1.0, 1.0)],
            &star,
            // The middle is outside, and on the line.
            &[(-1.0, -1.0), (0.5, 0.0), (-1.0, 1.0), (1.0, 0.0)],
            &[(-1.0, -1.0), (0.0, 0.0), (-1.0, 1.0), (1.0, 0.0)],
            // A repeated corner.
            &[(-1.0, -1.0), (-1.0, -1.0), (1.0, -1.0), (0.0, 1.0)],
            // A bow tie, two notches, a level edge between the sides, and one that runs back.
            &[(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)],
            &[
                (-1.0, -1.0),
                (0.0, 0.5),
                (1.0, -1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
            ],
            &[
                (-1.0, -1.0),
                (1.0, -1.0),
                (1.0, 0.0),
                (0.5, 0.0),
                (0.5, 1.0),
                (-1.0, 1.0),
            ],
            &[
                (-1.0, -1.0),
                (1.0, -1.0),
                (0.5, -1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
            ],
            &[(-1.0, 0.0), (0.0, 0.0), (1.0, 0.0)],
        ];
        for corners in invalid {
            assert!(!is_valid(corners), "{corners:?}");
        }
    }

    /// Returns whether a polygon with corners at whole coordinates follows the rule, by its
    /// crossings alone. Between two whole heights, no corner changes them.
    fn has_two_crossings(corners: &[(i32, i32)]) -> bool {
        let count = corners.len();
        let edges: Vec<_> = (0..count)
            .map(|index| (corners[index], corners[(index + 1) % count]))
            .collect();
        let (low, high) = (
            corners.iter().map(|c| c.1).min().unwrap_or(0),
            corners.iter().map(|c| c.1).max().unwrap_or(0),
        );
        let x = |((ax, ay), (bx, by)): ((i32, i32), (i32, i32)), y: f64| {
            let part = (y - f64::from(ay)) / f64::from(by - ay);
            f64::from(ax) + f64::from(bx - ax) * part
        };
        // Close to a whole height and in the middle between two, so that edges which touch or
        // cross between them change their order.
        let crossings = |y: f64| -> Vec<f64> {
            let crossed = edges.iter().filter(|(a, b)| {
                let (from, to) = (f64::from(a.1.min(b.1)), f64::from(a.1.max(b.1)));
                from < y && y < to
            });
            crossed.map(|edge| x(*edge, y)).collect()
        };
        if low >= 0 || high <= 0 || edges.iter().any(|(a, b)| a == b) {
            return false;
        }
        let mut sign = 0.0;
        for step in low..high {
            for part in [1e-6, 0.5, 1.0 - 1e-6] {
                let [a, b] = crossings(f64::from(step) + part)[..] else {
                    return false;
                };
                // The first of the two is always the edge that comes first in the list, so the
                // chain is known by the direction of the edge.
                let first = edges
                    .iter()
                    .find(|(from, to)| from.1.min(to.1) <= step && step < from.1.max(to.1));
                let is_down = first.is_some_and(|(from, to)| from.1 < to.1);
                let distance = if is_down { a - b } else { b - a };
                if sign == 0.0 {
                    sign = distance.signum();
                }
                if distance * sign <= 1e-9 {
                    return false;
                }
            }
        }
        // The chains also stay apart at each height between the sides.
        for y in low + 1..high {
            let mut at: Vec<f64> = Vec::new();
            for edge in &edges {
                let (a, b) = edge;
                if a.1 == b.1 {
                    if a.1 == y {
                        return false;
                    }
                } else if a.1.min(b.1) <= y && y < a.1.max(b.1) {
                    at.push(x(*edge, f64::from(y)));
                }
            }
            if at.len() != 2 || (at[0] - at[1]).abs() < 1e-9 {
                return false;
            }
            if y == 0 && at[0] * at[1] >= -1e-9 {
                return false;
            }
        }
        // No point of a side is on two of its edges.
        [low, high].into_iter().all(|side| {
            let level: Vec<_> = edges
                .iter()
                .filter(|(a, b)| a.1 == side && b.1 == side)
                .map(|(a, b)| (a.0.min(b.0), a.0.max(b.0)))
                .collect();
            let is_apart = |(index, a): (usize, &(i32, i32))| {
                level[index + 1..].iter().all(|b| a.1 <= b.0 || b.1 <= a.0)
            };
            level.iter().enumerate().all(is_apart)
        })
    }

    #[test]
    fn the_rule_agrees_with_a_count_of_crossings() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut random = |count: i32| {
            // Xorshift.
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            i32::try_from((state >> 16) % count.unsigned_abs() as u64).expect("small number")
        };
        let mut found = [0; 2];
        for round in 0..200_000 {
            let mut corners: Vec<(i32, i32)> = if round % 2 == 0 {
                let count = 3 + random(5);
                (0..count).map(|_| (random(9) - 4, random(7) - 3)).collect()
            } else {
                // Two chains with their own heights, most of which follow the rule.
                let mut chain = |from: i32| -> Vec<(i32, i32)> {
                    (-3..=3)
                        .filter_map(|y| {
                            let is_corner = y == -3 || y == 3 || random(2) == 0;
                            is_corner.then(|| (from + random(4), y))
                        })
                        .collect()
                };
                let (left, right) = (chain(-3), chain(-1));
                left.into_iter().rev().chain(right).collect()
            };
            if random(2) == 0 {
                corners.reverse();
            }
            let expected = has_two_crossings(&corners);
            let exact: Vec<_> = corners
                .iter()
                .map(|&(x, y)| (f64::from(x), f64::from(y)))
                .collect();
            assert_eq!(is_valid(&exact), expected, "{corners:?}");
            found[usize::from(expected)] += 1;
        }
        assert!(found.iter().all(|count| *count > 20_000), "{found:?}");
    }

    #[test]
    fn a_curve_is_16_segments() {
        let [start, a, b, end] =
            [(0.0, 0.0), (0.1, 0.2), (0.3, 0.7), (0.7, 0.9)].map(|(x, y)| Point { x, y });
        let ends: Vec<Point> = segments([start, a, b, end]).collect();
        assert_eq!(ends.len(), 16);
        assert_eq!(ends[15], end);
        // The middle: (start + 3 a + 3 b + end) / 8.
        assert!((ends[7].x - 1.9 / 8.0).abs() < 1e-12 && (ends[7].y - 3.6 / 8.0).abs() < 1e-12);
    }

    #[test]
    fn only_y_of_a_straight_border_is_stretched() {
        let corners = points(&[(-3.0, -2.0), (-3.0, 2.0), (3.0, 0.0)]);
        let polygon = CrossedPolygon::new(corners).expect("polygon is valid");
        let outline = |height| {
            let border = Border::Straight(Straight::Polygon(polygon.clone()), height);
            Outline::new(border, None).expect("outline has no bubble")
        };
        assert_eq!(outline(Height::Fixed).stretch(8.0), 1.0);
        assert_eq!(outline(Height::Stretched).stretch(8.0), 2.0);
        let circle = Border::Circle {
            centre: Point::ZERO,
            radius: 2.0,
        };
        let bubble = |x| Some(Bubble { x, radius: 1.0 });
        let outline = Outline::new(circle.clone(), bubble(3.0)).expect("bubble touches");
        assert_eq!(outline.stretch(8.0), 1.0);
        assert_eq!(outline.size().to_string(), "6 x 4");
        assert_eq!(Outline::new(circle.clone(), bubble(3.5)), None);
        assert_eq!(Outline::new(circle, bubble(-3.5)), None);
    }

    #[test]
    fn a_label_counts_characters() {
        assert!(Label::new(&"−".repeat(16)).is_some());
        for text in ["", " ", "a\nb", "a\u{85}", &"−".repeat(17)] {
            assert_eq!(Label::new(text), None, "{text:?}");
        }
    }
}
