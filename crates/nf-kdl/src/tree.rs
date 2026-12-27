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

//! Lossless tree of a source text.

use std::borrow::Cow;

use crate::span::{Span, Spanned};
use crate::trivia::Trivia;
use crate::value::{Value, Word};

/// Nodes of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub(crate) nodes: Vec<Node>,
    /// Text after the last node.
    pub(crate) tail: Trivia,
}

/// Node with its arguments, properties and children.
///
/// The comments above a node and the one at the end of its line belong to
/// the node and move with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// Text from the end of the line of the previous node on.
    pub(crate) before: Trivia,
    pub(crate) name: Spanned<Word>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) block: Option<Block>,
    /// Text up to the end of the line, or up to the next node on the line.
    pub(crate) after: Trivia,
}

/// Argument or property, in the order of the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Spaces before the entry.
    pub(crate) gap: String,
    pub(crate) item: Item,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Argument(Spanned<Value>),
    Property {
        key: Spanned<Word>,
        /// The `=` with the spaces around it.
        equals: String,
        value: Spanned<Value>,
    },
}

/// Child block.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Block {
    /// Spaces before the `{`.
    pub(crate) gap: String,
    /// From `{` to `}`; `None` for a block that code has built.
    pub(crate) span: Option<Span>,
    /// Text after the `{` up to the end of the line, or up to the first node.
    pub(crate) open: Trivia,
    pub(crate) nodes: Vec<Node>,
    /// Text after the last node.
    pub(crate) tail: Trivia,
}

impl Document {
    /// Returns the top-level nodes.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Returns the top-level nodes to add, move, change or remove them.
    pub fn nodes_mut(&mut self) -> &mut Vec<Node> {
        &mut self.nodes
    }
}

impl Node {
    /// Builds a node without arguments, properties and children.
    pub fn new(name: Word) -> Self {
        Self {
            before: Trivia::default(),
            name: Spanned::built(name),
            entries: Vec::new(),
            block: None,
            after: Trivia::default(),
        }
    }

    /// Returns the name.
    pub fn name(&self) -> &Spanned<Word> {
        &self.name
    }

    /// Returns the range from the name to the last argument or property, or
    /// to the `}`; `None` for a node that code has built.
    pub fn span(&self) -> Option<Span> {
        let start = self.name.span?;
        let entries = self.entries.iter().filter_map(|entry| match &entry.item {
            Item::Argument(value) | Item::Property { value, .. } => value.span,
        });
        let block = self.block.as_ref().and_then(|block| block.span);
        let end = entries.chain(block).map(|span| span.end).max();
        Some(Span::new(start.start, end.unwrap_or(start.end)))
    }

    /// Returns the range from `{` to `}`; `None` without a block in the
    /// source.
    pub fn block_span(&self) -> Option<Span> {
        self.block.as_ref()?.span
    }

    /// Returns the arguments in their order.
    pub fn args(&self) -> impl Iterator<Item = &Spanned<Value>> {
        self.entries.iter().filter_map(|entry| match &entry.item {
            Item::Argument(value) => Some(value),
            Item::Property { .. } => None,
        })
    }

    /// Returns keys and values of the properties, in the order of the source.
    pub fn props(&self) -> impl Iterator<Item = (&Spanned<Word>, &Spanned<Value>)> {
        self.entries.iter().filter_map(|entry| match &entry.item {
            Item::Argument(_) => None,
            Item::Property { key, value, .. } => Some((key, value)),
        })
    }

    /// Returns the value of the property `key`.
    pub fn prop(&self, key: &str) -> Option<&Spanned<Value>> {
        self.props()
            .find_map(|(k, value)| (k.value.as_str() == key).then_some(value))
    }

    /// Returns the nodes of the child block; empty without a block.
    pub fn children(&self) -> &[Node] {
        self.block.as_ref().map_or(&[], |block| &block.nodes)
    }

    /// Returns the nodes of the child block to change them. A block that
    /// stays without nodes and comments is not printed.
    pub fn children_mut(&mut self) -> &mut Vec<Node> {
        &mut self.block.get_or_insert_default().nodes
    }

    /// Removes the child block when it has neither nodes nor comments.
    pub fn remove_empty_block(&mut self) {
        let is_empty = |block: &mut Block| {
            let comments = [block.open.comment(), block.tail.comment()];
            block.nodes.is_empty() && comments.iter().all(Option::is_none)
        };
        self.block.take_if(is_empty);
    }

    /// Adds an argument after the present arguments and properties.
    pub fn push_arg(&mut self, value: Value) {
        self.push(Item::Argument(Spanned::built(value)));
    }

    /// Replaces the argument `index` and returns the old value; changes
    /// nothing and returns `None` when the node has no such argument.
    pub fn set_arg(&mut self, index: usize, value: Value) -> Option<Value> {
        let arguments = self.entries.iter_mut().enumerate();
        let (at, slot) = arguments
            .filter_map(|(at, entry)| match &mut entry.item {
                Item::Argument(slot) => Some((at, slot)),
                Item::Property { .. } => None,
            })
            .nth(index)?;
        let old = std::mem::replace(slot, Spanned::built(value));
        self.separate(at);
        self.separate(at + 1);
        Some(old.value)
    }

    /// Replaces the value of the property `key`, or adds the property after
    /// the present ones.
    pub fn set_prop(&mut self, key: Word, value: Value) {
        let value = Spanned::built(value);
        let Some(at) = self.position(key.as_str()) else {
            self.push(Item::Property {
                key: Spanned::built(key),
                equals: "=".to_owned(),
                value,
            });
            return;
        };
        if let Item::Property { value: slot, .. } = &mut self.entries[at].item {
            *slot = value;
        }
        self.separate(at + 1);
    }

    /// Removes the property `key` and returns its value.
    pub fn remove_prop(&mut self, key: &str) -> Option<Value> {
        let at = self.position(key)?;
        let entry = self.entries.remove(at);
        self.separate(at);
        match entry.item {
            Item::Argument(value) | Item::Property { value, .. } => Some(value.value),
        }
    }

    /// Removes the argument `index` and returns it; `None` when the node has no
    /// such argument.
    pub fn remove_arg(&mut self, index: usize) -> Option<Value> {
        let entries = self.entries.iter().enumerate();
        let mut arguments = entries.filter(|(_, e)| matches!(e.item, Item::Argument(_)));
        let (at, _) = arguments.nth(index)?;
        let entry = self.entries.remove(at);
        self.separate(at);
        match entry.item {
            Item::Argument(value) | Item::Property { value, .. } => Some(value.value),
        }
    }

    /// Replaces the value of the property `key`, or adds the property directly
    /// before the property `next`; without `next`, after the present ones.
    pub fn insert_prop(&mut self, next: Option<&str>, key: Word, value: Value) {
        let at = next.and_then(|next| self.position(next));
        let (Some(at), None) = (at, self.position(key.as_str())) else {
            self.set_prop(key, value);
            return;
        };
        self.entries.insert(
            at,
            Entry {
                gap: " ".to_owned(),
                item: Item::Property {
                    key: Spanned::built(key),
                    equals: "=".to_owned(),
                    value: Spanned::built(value),
                },
            },
        );
        self.separate(at + 1);
    }

    /// Gives the property `old` the key `new`, at its place and with its
    /// value. Changes nothing and returns `false` when the node lacks `old` or
    /// has `new`.
    pub fn rename_prop(&mut self, old: &str, new: Word) -> bool {
        if self.position(new.as_str()).is_some() {
            return false;
        }
        let Some(at) = self.position(old) else {
            return false;
        };
        if let Item::Property { key, .. } = &mut self.entries[at].item {
            *key = Spanned::built(new);
        }
        true
    }

    /// Adds a comment line per line of `text` directly above the node, below
    /// the comments that are there.
    pub fn add_comment(&mut self, text: &str) {
        self.before.insert_comment(text);
    }

    /// Adds the comments of `other`, above it and at the end of its line,
    /// directly above this node, below the comments that are there. Keeps the
    /// comments of a node that goes away.
    pub fn take_comments(&mut self, other: &Self) {
        let comments = other.before.comments().chain(other.after.comments());
        self.before.insert_lines(comments);
    }

    fn position(&self, key: &str) -> Option<usize> {
        self.entries.iter().position(
            |entry| matches!(&entry.item, Item::Property { key: k, .. } if k.value.as_str() == key),
        )
    }

    fn push(&mut self, item: Item) {
        let gap = " ".to_owned();
        self.entries.push(Entry { gap, item });
    }

    /// Puts a space before the entry `at` when it has none. The source may
    /// join a quoted string to its neighbours; another value there would
    /// merge with them.
    fn separate(&mut self, at: usize) {
        if let Some(entry) = self.entries.get_mut(at)
            && entry.gap.is_empty()
        {
            entry.gap.push(' ');
        }
    }
}

impl Block {
    /// Returns whether the block has neither nodes nor comments.
    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.is_empty() && !self.has_comment()
    }

    /// Returns whether a comment belongs to the block and to none of its
    /// nodes.
    pub(crate) fn has_comment(&self) -> bool {
        self.open.comment().is_some() || self.tail.comment().is_some()
    }
}

/// Returns the text that orders values: the content of a string, else the
/// canonical spelling. The spelling of the source would order printed text
/// differently from its source.
pub(crate) fn sort_key(value: &Value) -> Cow<'_, str> {
    match value {
        Value::Text(text) => text.content(),
        Value::Integer(integer) => Cow::Owned(Value::Integer(integer.canonical()).to_string()),
        Value::Float(float) => Cow::Owned(Value::Float(float.canonical()).to_string()),
        Value::Bool(_) => Cow::Owned(value.to_string()),
    }
}
