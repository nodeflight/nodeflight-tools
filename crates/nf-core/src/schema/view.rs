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

//! Access to checked nodes for the typed models, and the way back.

use nf_kdl::{Document, Node, Order};

use super::field::Field;
use super::types::{At, Place, Real};
use super::{Arguments, NodeRule, Properties, Schema, find};
use crate::diagnostic::Diagnostic;
use crate::format::Format;
use crate::reader::{ParsedFile, property};

/// Typed content of a format.
pub(crate) trait Model: Sized {
    const SCHEMA: &'static Schema;

    /// Reads the nodes of a file, which fit the table. `None` stands for a
    /// node that does not, so it never reaches a caller.
    fn read(file: &View<'_>) -> Option<Self>;

    /// Returns the nodes after the format node, in any order.
    fn write(&self) -> Vec<Node>;

    /// Returns the tree of a new file.
    fn to_document(&self) -> Document {
        let format = Self::SCHEMA.format;
        let header = Node::build(format.node()).with("version", &format.newest_version());
        let mut document = Document::default();
        document.nodes_mut().push(header);
        document.nodes_mut().extend(self.write());
        document
    }

    /// Returns the canonical text of a new file.
    fn canonical_text(&self) -> String {
        self.to_document().to_canonical(Self::SCHEMA)
    }
}

/// Checks the format node of a file, and the other nodes when the format has
/// a table.
pub(crate) fn validate(file: &ParsedFile<'_>, format: Format, errors: &mut Vec<Diagnostic>) {
    file.read(format, errors, |reader, header, nodes| {
        if let Some(schema) = Schema::of(format) {
            schema.check(reader, header, nodes);
        }
        Some(())
    });
}

/// Checks a file against the table of `M` and reads it.
pub(crate) fn read<M: Model>(file: &ParsedFile<'_>, errors: &mut Vec<Diagnostic>) -> Option<M> {
    file.read(M::SCHEMA.format, errors, |reader, header, nodes| {
        M::SCHEMA.check(reader, header, nodes);
        let file = View {
            node: header,
            children: nodes,
            arguments: Arguments::Fixed(&[]),
            properties: Properties::Fixed(&[]),
            rules: M::SCHEMA.nodes,
        };
        if reader.error_count() > 0 {
            return None;
        }
        let model = M::read(&file);
        debug_assert!(model.is_some(), "file that fits the table has a model");
        model
    })
}

/// Node that fits its row, or a file, whose own node is the format node.
///
/// Children and list arguments come in canonical order, so the model of a
/// file equals the one of its canonical form.
pub(crate) struct View<'a> {
    node: &'a Node,
    children: &'a [Node],
    arguments: Arguments,
    properties: Properties,
    rules: &'static [NodeRule],
}

impl<'a> View<'a> {
    /// Returns the place of the node.
    pub(crate) fn place(&self) -> Place {
        At {
            value: (),
            span: self.node.name().span,
        }
    }

    /// Returns the argument `index`.
    pub(crate) fn argument<T: Field>(&self, index: usize) -> Option<At<T>> {
        let argument = self.node.args().nth(index)?;
        Some(At {
            value: T::from_value(&argument.value)?,
            span: argument.span,
        })
    }

    /// Returns every argument.
    pub(crate) fn arguments<T: Field>(&self) -> Option<Vec<At<T>>> {
        let mut arguments: Vec<_> = self.node.args().collect();
        let is_sorted = |arguments| {
            let order = Order::Sorted;
            matches!(arguments, Arguments::List { order: found, .. } if found == order)
        };
        if is_sorted(self.arguments) {
            arguments.sort_by_cached_key(|argument| argument.value.as_text());
        }
        let read = |argument: &nf_kdl::Spanned<nf_kdl::Value>| {
            Some(At {
                value: T::from_value(&argument.value)?,
                span: argument.span,
            })
        };
        arguments.into_iter().map(read).collect()
    }

    /// Returns the value of the property `key`; `None` when it is left out.
    pub(crate) fn property<T: Field>(&self, key: &str) -> Option<At<T>> {
        let value = property(self.node, key)?;
        Some(At {
            value: T::from_value(&value.value)?,
            span: value.span,
        })
    }

    /// Returns the number of the property `key`, which is 0 when it is left out.
    pub(crate) fn number_or_zero(&self, key: &str) -> At<Real> {
        let number: Option<At<Real>> = self.property(key);
        // Every spelling of 0 gives the same model.
        let number = number.filter(|number| !number.value.is_zero());
        number.unwrap_or_else(|| Real::from(0).into())
    }

    /// Returns the keys of the properties without a row of their own, in the
    /// order of the file.
    pub(crate) fn open_keys(&self) -> Vec<&'a nf_kdl::Word> {
        let Properties::Open { fixed, .. } = self.properties else {
            return Vec::new();
        };
        let is_open = |key: &str| fixed.iter().all(|rule| rule.key != key);
        let properties = self.node.props();
        properties
            .filter(|(key, _)| is_open(key.value.as_str()))
            .map(|(key, _)| &key.value)
            .collect()
    }

    /// Returns the children with a name, in canonical order.
    pub(crate) fn children(&self, name: &str) -> Vec<View<'a>> {
        debug_assert!(self.rules.iter().any(|rule| rule.name == name));
        let mut found: Vec<_> = self
            .children
            .iter()
            .filter(|node| node.name().value.as_str() == name)
            .filter_map(|node| find(self.rules, node).map(|(row, rule)| (row, rule, node)))
            .collect();
        found.sort_by_cached_key(|(row, rule, node)| {
            let (name, number) = match rule.order {
                Order::File => (None, None),
                Order::Sorted => (node.args().next(), None),
                Order::ByNumber(key) => (None, node.prop(key)),
            };
            let name = name.and_then(|name| name.value.as_text());
            (*row, name, number.and_then(|value| value.value.magnitude()))
        });
        let view = |(_, rule, node): (usize, &'static NodeRule, &'a Node)| View {
            node,
            children: node.children(),
            arguments: rule.arguments,
            properties: rule.properties,
            rules: rule.children,
        };
        found.into_iter().map(view).collect()
    }

    /// Returns the only child with a name.
    pub(crate) fn child(&self, name: &str) -> Option<View<'a>> {
        self.children(name).into_iter().next()
    }

    /// Returns the first argument of the only child with a name.
    pub(crate) fn child_argument<T: Field>(&self, name: &str) -> Option<At<T>> {
        self.child(name)?.argument(0)
    }

    /// Returns the text of the `doc` node.
    pub(crate) fn doc(&self) -> Option<String> {
        self.child_argument("doc").map(|doc| doc.value)
    }

    /// Reads every child with a name.
    pub(crate) fn read_all<T, C: FromIterator<T>>(
        &self,
        name: &str,
        read: impl Fn(&View<'a>) -> Option<T>,
    ) -> Option<C> {
        self.children(name).iter().map(read).collect()
    }
}

/// Builds nodes from typed values.
pub(crate) trait Build: Sized {
    /// Builds a node without arguments, properties and children.
    fn build(name: &str) -> Self;

    /// Adds an argument.
    fn argument(self, value: &impl Field) -> Self;

    /// Adds a property.
    fn with(self, key: &str, value: &impl Field) -> Self;

    /// Adds children.
    fn containing(self, children: impl IntoIterator<Item = Node>) -> Self;

    /// Adds a property that may be left out.
    fn with_optional(self, key: &str, value: Option<&impl Field>) -> Self {
        match value {
            Some(value) => self.with(key, value),
            None => self,
        }
    }

    /// Adds the `doc` node of a text.
    fn with_doc(self, doc: &Option<String>) -> Self {
        self.containing(doc_node(doc))
    }
}

/// Returns the `doc` node of a text.
pub(crate) fn doc_node(doc: &Option<String>) -> Option<Node> {
    doc.as_ref().map(|doc| Node::build("doc").argument(doc))
}

impl Build for Node {
    fn build(name: &str) -> Self {
        Self::new(word(name))
    }

    fn argument(mut self, value: &impl Field) -> Self {
        self.push_arg(value.to_value());
        self
    }

    fn with(mut self, key: &str, value: &impl Field) -> Self {
        self.set_prop(word(key), value.to_value());
        self
    }

    fn containing(mut self, children: impl IntoIterator<Item = Node>) -> Self {
        self.children_mut().extend(children);
        self
    }
}

/// Returns a node name or a property key: a word of a table, or one that a
/// model holds as [`nf_kdl::Word`] or a name.
fn word(text: &str) -> nf_kdl::Word {
    nf_kdl::Word::new(text).expect("names and keys are bare identifiers")
}
