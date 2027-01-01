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

//! Checks that the readers of all KDL formats share.

use std::fmt::Display;
use std::sync::Arc;

use nf_kdl::{Document, LineIndex, Node, Position, Shown, Span, Spanned, Value, Word};

use crate::catalog::Number;
use crate::diagnostic::{Detail, Diagnostic, Severity};
use crate::format::Format;
use crate::netlist::SourceFile;

/// Place of an item in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// Path of the file in diagnostics.
    pub path: Arc<str>,
    pub position: Position,
}

pub(crate) const FORMAT: &str = "format error";
pub(crate) const SCHEMA: &str = "schema error";
pub(crate) const NAME: &str = "name error";
pub(crate) const RANGE: &str = "range error";
pub(crate) const REFERENCE: &str = "reference error";
pub(crate) const HARDWARE: &str = "hardware error";
pub(crate) const CATALOG: &str = "catalog error";
pub(crate) const IO: &str = "io error";
pub(crate) const PATH: &str = "path error";
pub(crate) const LIBRARY: &str = "library error";
pub(crate) const STAGE: &str = "stage error";
pub(crate) const SCHEDULE: &str = "schedule error";
pub(crate) const AI: &str = "ai error";
pub(crate) const SCENARIO: &str = "scenario error";
pub(crate) const GRAPH: &str = "graph error";
pub(crate) const ARGUMENT: &str = "argument error";
pub(crate) const TYPE: &str = "type error";
pub(crate) const QUANTITY: &str = "quantity error";
pub(crate) const OUTPUT: &str = "output error";
pub(crate) const INTERNAL: &str = "internal error";
pub(crate) const MODULE_WARNING: &str = "module warning";
pub(crate) const SYMBOL_WARNING: &str = "symbol warning";
pub(crate) const SHOW_INFO: &str = "show info";
pub(crate) const SYMBOL_INFO: &str = "symbol info";
pub(crate) const LABEL_INFO: &str = "label info";

/// Parsed file of a KDL format.
#[derive(Debug)]
pub(crate) struct ParsedFile<'s> {
    path: Arc<str>,
    text: &'s str,
    document: Document,
}

impl<'s> ParsedFile<'s> {
    /// Decodes and parses `file`. Its only diagnostic is the first error of
    /// the text.
    pub(crate) fn parse(file: &'s SourceFile) -> Result<Self, Diagnostic> {
        let fail = |error: nf_kdl::Error| {
            let text = error.kind.to_string();
            // An error of the parser displays as `[<code>]: <headline>`.
            let headline = text.split_once("]: ").map_or("", |(_, headline)| headline);
            Diagnostic {
                path: file.name.clone(),
                position: LineIndex::new(&file.bytes).position(error.span.start),
                severity: Severity::Error,
                code: match error.kind {
                    nf_kdl::ErrorKind::InvalidUtf8 | nf_kdl::ErrorKind::ByteOrderMark => {
                        "encoding error"
                    }
                    _ => "kdl error",
                },
                headline: headline.to_owned(),
                detail: Detail::None,
            }
        };
        let text = nf_kdl::decode(&file.bytes).map_err(fail)?;
        let mut parsed = nf_kdl::parse(text);
        if !parsed.errors.is_empty() {
            return Err(fail(parsed.errors.swap_remove(0)));
        }
        Ok(Self {
            path: Arc::from(file.name.as_str()),
            text,
            document: parsed.document,
        })
    }

    /// Returns the tree of the file.
    pub(crate) fn document(&self) -> &Document {
        &self.document
    }

    /// Returns the path of the file.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// Returns the place of the format node.
    pub(crate) fn location(&self) -> Location {
        let span = self
            .document
            .nodes()
            .first()
            .and_then(|node| node.name().span);
        let start = span.map_or(0, |span| span.start);
        Location {
            path: Arc::clone(&self.path),
            position: LineIndex::new(self.text.as_bytes()).position(start),
        }
    }

    /// Checks the format node and reads the nodes after it with `read`, which
    /// gets the format node as the place of missing nodes. Returns `None`
    /// when the file has an error, which is in `diagnostics`.
    pub(crate) fn read<T>(
        &self,
        format: Format,
        diagnostics: &mut Vec<Diagnostic>,
        read: impl FnOnce(&mut Reader<'s>, &Node, &[Node]) -> Option<T>,
    ) -> Option<T> {
        let mut reader = Reader {
            path: Arc::clone(&self.path),
            lines: LineIndex::new(self.text.as_bytes()),
            errors: Vec::new(),
        };
        let expected = format.node();
        let result = match self.document.nodes().split_first() {
            Some((header, nodes)) if header.name().value.as_str() == expected => {
                let known = reader.version(header, format);
                // Another version may have other nodes.
                known.then(|| read(&mut reader, header, nodes)).flatten()
            }
            first => {
                let found = first.map_or("nothing", |(node, _)| node.name().value.as_str());
                let span = first.and_then(|(node, _)| node.name().span);
                let headline = format!("Expected {expected}, found {}", Shown(found));
                reader.error(span, FORMAT, headline);
                None
            }
        };
        let valid = reader.errors.is_empty();
        diagnostics.append(&mut reader.errors);
        result.filter(|_| valid)
    }
}

/// Checks the nodes of one file and collects their errors.
///
/// The methods that read a part of a node report its errors and return `None`
/// for it, so that the caller goes on with the next part.
pub(crate) struct Reader<'s> {
    path: Arc<str>,
    lines: LineIndex<'s>,
    errors: Vec<Diagnostic>,
}

impl Reader<'_> {
    /// Reports an error at `span`, or at the start of the file without one.
    pub(crate) fn error(&mut self, span: Option<Span>, code: &'static str, headline: String) {
        let place = Location {
            path: Arc::clone(&self.path),
            position: self.position(span),
        };
        self.errors.push(diagnostic(&place, code, headline));
    }

    /// Reports an error at the name of `node`.
    pub(crate) fn node_error(&mut self, node: &Node, code: &'static str, headline: String) {
        self.error(node.name().span, code, headline);
    }

    /// Returns the number of errors so far, to find out whether a part had any.
    pub(crate) fn error_count(&self) -> usize {
        self.errors.len()
    }

    /// Returns the place of `item`.
    pub(crate) fn location<T>(&self, item: &Spanned<T>) -> Location {
        Location {
            path: Arc::clone(&self.path),
            position: self.position(item.span),
        }
    }

    fn position(&self, span: Option<Span>) -> Position {
        self.lines.position(span.map_or(0, |span| span.start))
    }

    /// Checks a format node. Returns whether its version is known.
    fn version(&mut self, header: &Node, format: Format) -> bool {
        self.arguments::<0>(header);
        self.properties(header, &["version"]);
        self.children(header, &[]);
        let Some(value) = self.required(header, "version") else {
            return false;
        };
        let Some(version) = self.integer(&value) else {
            return false;
        };
        let known = 1..=format.newest_version();
        let is_known = known.clone().any(|known| i64::from(known) == version);
        if !is_known {
            let known: Vec<_> = known.map(|version| version.to_string()).collect();
            let headline = format!("Unknown version {version}, expected {}", known.join(" or "));
            self.error(value.span, FORMAT, headline);
        }
        is_known
    }

    /// Returns the arguments of a node that takes `N` of them.
    pub(crate) fn arguments<'n, const N: usize>(
        &mut self,
        node: &'n Node,
    ) -> Option<[&'n Spanned<Value>; N]> {
        let arguments: Vec<_> = node.args().collect();
        let count = arguments.len();
        let result = arguments.try_into().ok();
        if result.is_none() {
            self.argument_count(node, N, count);
        }
        result
    }

    /// Reports a wrong number of arguments.
    pub(crate) fn argument_count(&mut self, node: &Node, expected: usize, found: usize) {
        let headline = format!("Expected {expected} arguments, found {found}");
        self.node_error(node, SCHEMA, headline);
    }

    /// Returns the arguments of a node that takes at least one.
    pub(crate) fn argument_list<'n>(&mut self, node: &'n Node) -> Vec<&'n Spanned<Value>> {
        let arguments: Vec<_> = node.args().collect();
        if arguments.is_empty() {
            let headline = "Expected 1 or more arguments, found 0".to_owned();
            self.node_error(node, SCHEMA, headline);
        }
        arguments
    }

    /// Reports every property that is not in `allowed`.
    pub(crate) fn properties(&mut self, node: &Node, allowed: &[&str]) {
        for (key, _) in node.props() {
            if !allowed.contains(&key.value.as_str()) {
                self.unknown_property(key);
            }
        }
    }

    pub(crate) fn unknown_property(&mut self, key: &Spanned<Word>) {
        let headline = format!("Unknown property {}", Shown(key.value.as_str()));
        self.error(key.span, SCHEMA, headline);
    }

    /// Returns the value of a property that the node needs.
    pub(crate) fn required(&mut self, node: &Node, key: &str) -> Option<Spanned<Value>> {
        let value = property(node, key);
        if value.is_none() {
            self.missing_property(node, key);
        }
        value
    }

    pub(crate) fn missing_property(&mut self, node: &Node, key: &str) {
        self.node_error(node, SCHEMA, format!("Missing property {key}"));
    }

    /// Reports every child whose name is not in `allowed`.
    pub(crate) fn children(&mut self, node: &Node, allowed: &[&str]) {
        for child in node.children() {
            if !allowed.contains(&child.name().value.as_str()) {
                self.unknown_node(child);
            }
        }
    }

    pub(crate) fn unknown_node(&mut self, node: &Node) {
        let name = Shown(node.name().value.as_str());
        self.node_error(node, SCHEMA, format!("Unknown node {name}"));
    }

    pub(crate) fn missing_node(&mut self, parent: &Node, name: &str) {
        self.node_error(parent, SCHEMA, format!("Missing node {name}"));
    }

    pub(crate) fn duplicate_node(&mut self, node: &Node) {
        let name = Shown(node.name().value.as_str());
        self.node_error(node, SCHEMA, format!("Duplicate node {name}"));
    }

    /// Checks that children of the names `order` come in this order. Reports
    /// the first one that does not.
    pub(crate) fn order(&mut self, node: &Node, order: &[&str]) {
        let mut last = 0;
        for child in node.children() {
            let name = child.name().value.as_str();
            let Some(rank) = order.iter().position(|n| *n == name) else {
                continue;
            };
            if rank < last {
                let headline = format!("Invalid order of {name}, expected before {}", order[last]);
                self.node_error(child, SCHEMA, headline);
                return;
            }
            last = rank;
        }
    }

    /// Returns the only child of the name, which the node needs.
    pub(crate) fn single<'n>(&mut self, node: &'n Node, name: &str) -> Option<&'n Node> {
        let first = self.at_most_one(node, name);
        if first.is_none() {
            self.missing_node(node, name);
        }
        first
    }

    /// Returns the only child of the name, which the node can have.
    pub(crate) fn at_most_one<'n>(&mut self, node: &'n Node, name: &str) -> Option<&'n Node> {
        let children = node.children();
        let mut found = children.iter().filter(|c| c.name().value.as_str() == name);
        let first = found.next();
        for child in found {
            self.duplicate_node(child);
        }
        first
    }

    /// Returns the text of the `doc` node that `node` needs.
    pub(crate) fn doc(&mut self, node: &Node) -> Option<String> {
        let doc = self.single(node, "doc")?;
        let value = self.lone_argument(doc)?;
        self.filled_text(value, "doc")
    }

    /// Returns the content of a node that has one argument and nothing else.
    pub(crate) fn lone_argument<'n>(&mut self, node: &'n Node) -> Option<&'n Spanned<Value>> {
        self.properties(node, &[]);
        self.children(node, &[]);
        self.arguments(node).map(|[value]| value)
    }

    /// Reads the string that is the content of `item`, not only spaces.
    pub(crate) fn filled_text(&mut self, value: &Spanned<Value>, item: &str) -> Option<String> {
        let text = self.text(value)?;
        if text.trim().is_empty() {
            self.error(value.span, SCHEMA, format!("Missing text of {item}"));
            return None;
        }
        Some(text)
    }

    /// Reports a value that is not of `kind`.
    pub(crate) fn invalid(&mut self, kind: &str, value: &Spanned<Value>) {
        let headline = format!("Invalid {kind} {}", show(&value.value));
        self.error(value.span, SCHEMA, headline);
    }

    /// Reads any string.
    pub(crate) fn text(&mut self, value: &Spanned<Value>) -> Option<String> {
        self.parse("text", value, |v| v.as_text().map(|text| text.into_owned()))
    }

    /// Reads a C identifier.
    pub(crate) fn identifier(&mut self, value: &Spanned<Value>) -> Option<String> {
        self.parse("name", value, identifier)
    }

    /// Reads an integer.
    fn integer(&mut self, value: &Spanned<Value>) -> Option<i64> {
        self.parse("int", value, integer)
    }

    pub(crate) fn bool(&mut self, value: &Spanned<Value>) -> Option<bool> {
        self.parse("bool", value, |v| match v {
            Value::Bool(value) => Some(*value),
            _ => None,
        })
    }

    /// Reads a number of the type `T`.
    pub(crate) fn number<T: Number>(&mut self, value: &Spanned<Value>) -> Option<T> {
        self.parse(T::TYPE, value, T::from_value)
    }

    /// Reads a value of the type `kind` with `parse`.
    pub(crate) fn parse<T>(
        &mut self,
        kind: &str,
        value: &Spanned<Value>,
        parse: impl FnOnce(&Value) -> Option<T>,
    ) -> Option<T> {
        let result = parse(&value.value);
        if result.is_none() {
            self.invalid(kind, value);
        }
        result
    }

    /// Reads the property `key`, an integer from `min` to `max`.
    pub(crate) fn integer_within(
        &mut self,
        key: &str,
        value: &Spanned<Value>,
        min: i64,
        max: i64,
    ) -> Option<i64> {
        let number = self.integer(value)?;
        if !(min..=max).contains(&number) {
            let range = format!("{min} to {max}");
            self.outside(key, value, &range);
            return None;
        }
        Some(number)
    }

    /// Reports a number outside the range of `name`.
    pub(crate) fn outside(&mut self, name: &str, value: &Spanned<Value>, range: &dyn Display) {
        let shown = show(&value.value);
        let headline = format!("Invalid value {shown} of {name}, range {range}");
        self.error(value.span, RANGE, headline);
    }

    /// Reads one of the keywords of `table`.
    pub(crate) fn keyword<T: Copy>(
        &mut self,
        value: &Spanned<Value>,
        table: &[(&str, T)],
    ) -> Option<T> {
        let text = value.value.as_text();
        let found = table
            .iter()
            .find(|(word, _)| text.as_deref() == Some(*word));
        if found.is_none() {
            let words: Vec<_> = table.iter().map(|(word, _)| *word).collect();
            self.invalid_keyword(value, &words);
        }
        found.map(|(_, result)| *result)
    }

    /// Reports a value that is none of the keywords `words`.
    pub(crate) fn invalid_keyword(&mut self, value: &Spanned<Value>, words: &[&str]) {
        let shown = show(&value.value);
        let headline = format!("Invalid keyword {shown}, expected {}", words.join(", "));
        self.error(value.span, SCHEMA, headline);
    }

    /// Reports a name that another item of its kind has.
    pub(crate) fn duplicate(&mut self, span: Option<Span>, kind: &str, name: &str) {
        self.error(span, NAME, format!("Duplicate {kind} {}", Shown(name)));
    }
}

/// Returns the value of a property with the place of its key, which is where
/// its errors are reported.
pub(crate) fn property(node: &Node, key: &str) -> Option<Spanned<Value>> {
    let mut properties = node.props();
    let (key, value) = properties.find(|(name, _)| name.value.as_str() == key)?;
    Some(Spanned {
        value: value.value.clone(),
        span: key.span,
    })
}

/// Builds an error at the place of an item.
pub(crate) fn diagnostic(place: &Location, code: &'static str, headline: String) -> Diagnostic {
    Diagnostic {
        path: place.path.to_string(),
        position: place.position,
        severity: Severity::Error,
        code,
        headline,
        detail: Detail::None,
    }
}

/// Returns the text of a value in a message: the content of a string, else
/// the spelling. An empty string is `""`.
pub(crate) fn show(value: &Value) -> String {
    let text = value
        .as_text()
        .map_or_else(|| value.to_string(), |text| text.into_owned());
    if text.is_empty() {
        "\"\"".to_owned()
    } else {
        Shown(&text).to_string()
    }
}

/// Returns the integer of a value; `None` for another value and outside the
/// range of `i64`.
pub(crate) fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::Integer(integer) => integer.to_i64(),
        _ => None,
    }
}

/// Returns the content of a string that is a C identifier.
pub(crate) fn identifier(value: &Value) -> Option<String> {
    let text = value.as_text()?;
    is_identifier(&text).then(|| text.into_owned())
}

/// Returns whether `text` is a C identifier.
pub(crate) fn is_identifier(text: &str) -> bool {
    !text.starts_with(|c: char| c.is_ascii_digit())
        && !text.is_empty()
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
