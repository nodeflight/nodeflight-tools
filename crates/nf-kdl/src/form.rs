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

//! Prints a tree in the layout-only form and in the canonical form.

use crate::span::Spanned;
use crate::tree::{Block, Document, Item, Node, sort_key};
use crate::trivia::{Trivia, TriviaLine};
use crate::value::{Text, Value, Word};

/// Indentation per level.
const INDENT: &str = "    ";

/// Rules of the canonical form of one file format.
///
/// `parents` holds the nodes around `node`, outermost first; it is empty for
/// a top-level node.
pub trait Form {
    /// Returns the group of a top-level node. A blank line separates two
    /// nodes of different groups.
    fn group(&self, node: &Node) -> usize;

    /// Returns the place of a node among the nodes of its parent.
    fn node(&self, parents: &[&Node], node: &Node) -> NodeForm;

    /// Returns the place of a property among the properties of `node`.
    fn property(&self, parents: &[&Node], node: &Node, key: &str, value: &Value) -> PropertyForm;

    /// Returns the spelling of the string `content`, a value of `node`.
    fn text(&self, parents: &[&Node], node: &Node, slot: Slot<'_>, content: &str) -> TextForm;
}

/// Place of a node, and order of its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeForm {
    /// Nodes are in ascending order of their rows.
    pub row: usize,
    /// Order among the nodes of the same row; by the first argument when
    /// sorted. Nodes of one row have the same order.
    pub order: Order,
    pub arguments: Order,
    /// Whether the node is left out, as it says nothing but defaults. A node
    /// with a comment or with a child node that is printed stays.
    pub is_omitted: bool,
}

/// Order of items of one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// The order of the file.
    File,
    /// Ascending by the bytes of the string, or of the spelling of another
    /// value.
    Sorted,
    /// Ascending by the number of the property with this key. Holds for nodes;
    /// arguments keep the order of the file.
    ByNumber(&'static str),
}

/// Place of a property in the canonical form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyForm {
    /// Left out, as its value is the default.
    Omitted,
    /// Properties are in ascending order of their rows, and in the order of
    /// the file within a row.
    Row(usize),
}

/// Place of a value in its node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot<'a> {
    /// Index of an argument, in the order of the file.
    Argument(usize),
    /// Key of a property.
    Property(&'a str),
}

/// Canonical spelling of a string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextForm {
    /// Bare; quoted when the content is no valid bare identifier.
    Bare,
    Quoted,
}

impl Document {
    /// Prints the layout-only form: canonical lines, spaces and comments;
    /// the order of nodes, arguments and properties, the spelling of values and
    /// single blank lines stay.
    pub fn to_layout(&self) -> String {
        Printer::layout().document(self)
    }

    /// Prints the canonical form with the rules of `form`.
    pub fn to_canonical(&self, form: &dyn Form) -> String {
        Printer::new(Mode::Canonical(form)).document(self)
    }
}

#[derive(Clone, Copy)]
enum Mode<'a> {
    Layout,
    Canonical(&'a dyn Form),
}

pub(crate) struct Printer<'a> {
    mode: Mode<'a>,
    out: String,
    /// Nodes around the current one, outermost first.
    parents: Vec<&'a Node>,
}

/// Blank line before the next line of a block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Blank {
    /// None: nothing of the block is printed yet.
    AtStart,
    No,
    Yes,
}

impl Printer<'_> {
    pub(crate) fn indent(depth: usize) -> String {
        INDENT.repeat(depth)
    }
}

impl<'a> Printer<'a> {
    fn new(mode: Mode<'a>) -> Self {
        Self {
            mode,
            out: String::new(),
            parents: Vec::new(),
        }
    }

    pub(crate) fn layout() -> Self {
        Self::new(Mode::Layout)
    }

    /// Prints one node with its comments, `depth` levels deep.
    pub(crate) fn print_node(mut self, node: &'a Node, depth: usize) -> String {
        self.node(node, depth, &mut Blank::AtStart);
        self.out
    }

    fn document(mut self, document: &'a Document) -> String {
        self.nodes(&document.nodes, &document.tail, 0);
        self.out
    }

    /// Prints the nodes of one parent and the comments after the last one.
    fn nodes(&mut self, nodes: &'a [Node], tail: &Trivia, depth: usize) {
        let mut blank = Blank::AtStart;
        let mut group = None;
        for node in self.ordered(nodes) {
            if let Mode::Canonical(form) = self.mode
                && depth == 0
            {
                let next = Some(form.group(node));
                if group.is_some() && group != next {
                    blank = Blank::Yes;
                }
                group = next;
            }
            self.node(node, depth, &mut blank);
        }
        self.own_lines(tail, depth, &mut blank);
    }

    fn ordered(&self, nodes: &'a [Node]) -> Vec<&'a Node> {
        let mut ordered: Vec<&Node> = nodes.iter().filter(|node| !self.omits(node)).collect();
        if let Mode::Canonical(form) = self.mode {
            ordered.sort_by_cached_key(|node| {
                let place = form.node(&self.parents, node);
                let mut arguments = node.args().map(|arg| sort_key(&arg.value));
                let (name, number) = match place.order {
                    Order::File => (None, None),
                    // The first argument as it is printed.
                    Order::Sorted if place.arguments == Order::Sorted => (arguments.min(), None),
                    Order::Sorted => (arguments.next(), None),
                    Order::ByNumber(key) => {
                        let value = node.prop(key);
                        (None, value.and_then(|value| value.value.magnitude()))
                    }
                };
                (place.row, name, number)
            });
        }
        ordered
    }

    /// Returns whether a node of the innermost of `parents` is left out.
    fn omits(&self, node: &Node) -> bool {
        match self.mode {
            Mode::Layout => false,
            Mode::Canonical(form) => is_omitted(form, &self.parents, node),
        }
    }

    fn start_line(&mut self, depth: usize, blank: &mut Blank) {
        if *blank == Blank::Yes {
            self.out.push('\n');
        }
        *blank = Blank::No;
        self.out.push_str(&Self::indent(depth));
    }

    /// Prints the comments on lines of their own.
    fn own_lines(&mut self, trivia: &Trivia, depth: usize, blank: &mut Blank) {
        for line in trivia.lines() {
            match line {
                TriviaLine::Blank => {
                    if matches!(self.mode, Mode::Layout) && *blank == Blank::No {
                        *blank = Blank::Yes;
                    }
                }
                TriviaLine::Comment(comment) => {
                    self.start_line(depth, blank);
                    self.out.push_str(comment);
                    self.out.push('\n');
                }
            }
        }
    }

    /// Ends a line with the comment that follows on it.
    fn end_line(&mut self, trivia: &Trivia) {
        if let Some(comment) = trivia.comment() {
            self.out.push(' ');
            self.out.push_str(comment);
        }
        self.out.push('\n');
    }

    fn node(&mut self, node: &'a Node, depth: usize, blank: &mut Blank) {
        self.own_lines(&node.before, depth, blank);
        self.start_line(depth, blank);
        self.out.push_str(node.name.value.as_str());
        self.entries(node);
        if let Some(block) = &node.block {
            self.block(node, block, depth);
        }
        self.end_line(&node.after);
    }

    /// Prints a child block, unless nothing of it is printed.
    fn block(&mut self, node: &'a Node, block: &'a Block, depth: usize) {
        self.parents.push(node);
        if block.has_comment() || block.nodes.iter().any(|node| !self.omits(node)) {
            self.open_block(block, depth);
        }
        self.parents.pop();
    }

    fn open_block(&mut self, block: &'a Block, depth: usize) {
        self.out.push_str(" {");
        self.end_line(&block.open);
        self.nodes(&block.nodes, &block.tail, depth + 1);
        self.out.push_str(&Self::indent(depth));
        self.out.push('}');
    }

    /// Prints arguments and properties: in the order of the source in the
    /// layout-only form, arguments first in the canonical form.
    fn entries(&mut self, node: &'a Node) {
        let Mode::Canonical(form) = self.mode else {
            for entry in &node.entries {
                match &entry.item {
                    Item::Argument(value) => self.argument(&value.value.to_string()),
                    Item::Property { key, value, .. } => {
                        self.property(&key.value, &value.value.to_string());
                    }
                }
            }
            return;
        };

        let mut arguments: Vec<(usize, &Spanned<Value>)> = node.args().enumerate().collect();
        if form.node(&self.parents, node).arguments == Order::Sorted {
            arguments.sort_by_cached_key(|(_, value)| sort_key(&value.value));
        }
        for (index, value) in arguments {
            let slot = Slot::Argument(index);
            self.argument(&self.canonical(form, node, slot, &value.value));
        }

        let mut properties: Vec<(usize, &Word, &Value)> = Vec::new();
        for (key, value) in node.props() {
            let (key, value) = (&key.value, &value.value);
            let place = form.property(&self.parents, node, key.as_str(), value);
            if let PropertyForm::Row(row) = place {
                properties.push((row, key, value));
            }
        }
        properties.sort_by_key(|(row, ..)| *row);
        for (_, key, value) in properties {
            let slot = Slot::Property(key.as_str());
            self.property(key, &self.canonical(form, node, slot, value));
        }
    }

    fn argument(&mut self, spelling: &str) {
        self.out.push(' ');
        self.out.push_str(spelling);
    }

    fn property(&mut self, key: &Word, spelling: &str) {
        self.out.push(' ');
        self.out.push_str(key.as_str());
        self.out.push('=');
        self.out.push_str(spelling);
    }

    /// Returns the canonical spelling of a value.
    fn canonical(&self, form: &dyn Form, node: &Node, slot: Slot<'_>, value: &Value) -> String {
        let canonical = match value {
            Value::Text(text) => {
                let content = text.content();
                Value::Text(match form.text(&self.parents, node, slot, &content) {
                    TextForm::Bare => Text::bare(&content),
                    TextForm::Quoted => Text::quoted(&content),
                })
            }
            Value::Integer(integer) => Value::Integer(integer.canonical()),
            Value::Float(float) => Value::Float(float.canonical()),
            Value::Bool(value) => Value::Bool(*value),
        };
        canonical.to_string()
    }
}

fn is_omitted(form: &dyn Form, parents: &[&Node], node: &Node) -> bool {
    let is_empty = |block: &Block| {
        let parents = [parents, &[node]].concat();
        let mut nodes = block.nodes.iter();
        !block.has_comment() && nodes.all(|node| is_omitted(form, &parents, node))
    };
    form.node(parents, node).is_omitted
        && node.before.comment().is_none()
        && node.after.comment().is_none()
        && node.block.as_ref().is_none_or(is_empty)
}
