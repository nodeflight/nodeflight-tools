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

/// Closed polygon whose corners all turn the same way, once around.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvexPolygon(Points<3>);

impl ConvexPolygon {
    /// Returns the polygon; `None` for one with an inward or a straight corner,
    /// and for one that crosses itself.
    pub fn new(corners: Points<3>) -> Option<Self> {
        let points = corners.as_slice();
        let next = |index: usize| points[index % points.len()];
        let mut sum = 0.0;
        let (mut left, mut right) = (false, false);
        for index in 0..points.len() {
            let (a, b, c) = (next(index), next(index + 1), next(index + 2));
            let (ux, uy) = (b.x - a.x, b.y - a.y);
            let (vx, vy) = (c.x - b.x, c.y - b.y);
            let cross = ux * vy - uy * vx;
            left |= cross <= 0.0;
            right |= cross >= 0.0;
            sum += cross.atan2(ux * vx + uy * vy);
        }
        // The corners of a star turn the same way, but more than once around.
        let is_once = (sum.abs() - std::f64::consts::TAU).abs() < 1e-6;
        (left != right && is_once).then_some(Self(corners))
    }

    pub fn corners(&self) -> &[Point] {
        self.0.as_slice()
    }
}

/// Border of a block that faces right, around its centre. It touches the four
/// sides of its box, on which the ports stand.
#[derive(Debug, Clone, PartialEq)]
pub enum Outline {
    Circle {
        radius: f64,
    },
    Rectangle {
        size: Size,
        /// Radius of the corners, 0 for sharp ones.
        radius: f64,
    },
    Polygon(ConvexPolygon),
}

impl Outline {
    /// Returns the size of the box.
    pub fn size(&self) -> Size {
        match self {
            Self::Circle { radius } => Size {
                width: 2.0 * radius,
                height: 2.0 * radius,
            },
            Self::Rectangle { size, .. } => *size,
            Self::Polygon(polygon) => {
                let (low, high) = span(polygon.corners());
                Size {
                    width: high.x - low.x,
                    height: high.y - low.y,
                }
            }
        }
    }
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

/// Part of the drawing. Its points are relative to the origin, and it stays
/// upright when the block turns.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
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

impl Shape {
    /// Returns the points that have to lie within the box: those of the shape, of
    /// a circle the corners of its box.
    fn extent(&self) -> Vec<Point> {
        match self {
            Self::Circle {
                centre: Point { x, y },
                radius,
            } => vec![
                Point {
                    x: x - radius,
                    y: y - radius,
                },
                Point {
                    x: x + radius,
                    y: y + radius,
                },
            ],
            Self::Rectangle { from, to, .. } => vec![*from, *to],
            Self::Polygon(points) => points.as_slice().to_vec(),
            Self::Line(points) => points.as_slice().to_vec(),
            Self::Curve(points) => points.to_vec(),
            Self::Text { centre, .. } | Self::ParamName { centre } => vec![*centre],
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
    /// Returns the size of a block that faces right: multiples of 20.
    pub fn size(&self) -> Size {
        self.outline.size()
    }

    pub fn outline(&self) -> &Outline {
        &self.outline
    }

    /// Returns the origin of the drawing, relative to the centre of a block that
    /// faces right.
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
    use super::{ConvexPolygon, Label, Point, Points, Size};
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

    fn polygon(corners: &[(f64, f64)]) -> Option<ConvexPolygon> {
        let points = corners.iter().map(|&(x, y)| Point { x, y });
        ConvexPolygon::new(Points::new(points.collect())?)
    }

    #[test]
    fn a_convex_polygon_turns_once_around() {
        let triangle = [(-1.0, -1.0), (-1.0, 1.0), (1.0, 0.0)];
        assert!(polygon(&triangle).is_some());
        let reversed: Vec<_> = triangle.into_iter().rev().collect();
        assert!(polygon(&reversed).is_some());
        let star = [0, 2, 4, 1, 3].map(|corner| {
            let angle = f64::from(corner) * std::f64::consts::TAU / 5.0;
            (angle.cos(), angle.sin())
        });
        let invalid: [&[(f64, f64)]; 5] = [
            &star,
            // Inward, straight and repeated corners, and a single line.
            &[(-1.0, -1.0), (0.0, 0.0), (-1.0, 1.0), (1.0, 0.0)],
            &[(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (0.0, 1.0)],
            &[(-1.0, -1.0), (-1.0, -1.0), (1.0, -1.0), (0.0, 1.0)],
            &[(0.0, 0.0), (1.0, 1.0), (2.0, 2.0)],
        ];
        for corners in invalid {
            assert_eq!(polygon(corners), None, "{corners:?}");
        }
    }

    #[test]
    fn a_label_counts_characters() {
        assert!(Label::new(&"−".repeat(16)).is_some());
        for text in ["", " ", "a\nb", "a\u{85}", &"−".repeat(17)] {
            assert_eq!(Label::new(text), None, "{text:?}");
        }
    }
}
