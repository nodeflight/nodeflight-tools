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

//! Changes of KDL trees.
//!
//! A change keeps the text of everything that it does not name. New nodes go
//! to their place in the canonical order, so that a file that is not
//! canonical stays close to it.

use nf_core::model::{ArgumentValue, Literal, Name, Point, Size};
use nf_kdl::{Float, Integer, Node, Text, Value, Word};

use crate::command::Constant;
use crate::error::Refusal;

/// Nodes of a graph file in canonical order.
pub const GRAPH: &[&str] = &[
    "nodeflight-graph",
    "doc",
    "schedule",
    "param",
    "inport",
    "outport",
    "label",
    "block",
    "note",
];
/// Nodes of a block, a param, a schedule or a port in canonical order.
pub const ITEM: &[&str] = &[
    "at", "size", "doc", "arg", "show", "param", "input", "output",
];
/// Nodes of a label in canonical order.
pub const LABEL: &[&str] = &["at", "doc", "via", "tag"];
pub const PROJECT: &[&str] = &[
    "nodeflight-project",
    "name",
    "doc",
    "catalog",
    "top",
    "hardware",
    "variables",
    "library",
    "graph",
    "output",
    "ai",
];
pub const AI: &[&str] = &["level", "lock"];
pub const HARDWARE: &[&str] = &["nodeflight-hw", "doc", "peripheral"];
pub const VARIABLES: &[&str] = &["nodeflight-vars", "value"];

/// Place of a new node among the nodes of its kind.
#[derive(Debug, Clone, Copy)]
pub enum Slot {
    Index(usize),
    /// By the first argument.
    Sorted,
    Last,
}

type Change = Result<(), Refusal>;

/// Returns the name of a node, the first word.
pub fn kind(node: &Node) -> &str {
    node.name().value.as_str()
}

/// Returns the text of the argument `index`.
pub fn argument(node: &Node, index: usize) -> Option<String> {
    let value = node.args().nth(index)?;
    value.value.as_text().map(|text| text.into_owned())
}

/// Returns the first argument, the name of an item.
pub fn label(node: &Node) -> Option<String> {
    argument(node, 0)
}

/// Returns the text of the property `key`.
pub fn text(node: &Node, key: &str) -> Option<String> {
    let value = node.prop(key)?;
    value.value.as_text().map(|text| text.into_owned())
}

/// Returns the index of the item `name`.
pub fn position(nodes: &[Node], of_kind: &str, name: &str) -> Option<usize> {
    nodes
        .iter()
        .position(|node| kind(node) == of_kind && label(node).as_deref() == Some(name))
}

/// Returns the item `name`.
pub fn find<'n>(nodes: &'n mut [Node], of_kind: &str, name: &str) -> Option<&'n mut Node> {
    let at = position(nodes, of_kind, name)?;
    nodes.get_mut(at)
}

/// Returns the first node of a kind.
pub fn child<'n>(nodes: &'n mut [Node], of_kind: &str) -> Option<&'n mut Node> {
    nodes.iter_mut().find(|node| kind(node) == of_kind)
}

pub fn word(text: &str) -> Result<Word, Refusal> {
    Word::new(text).ok_or_else(|| Refusal::new(format!("Invalid name {}", nf_core::Shown(text))))
}

pub fn node(kind: &str) -> Result<Node, Refusal> {
    word(kind).map(Node::new)
}

/// Builds a node with one string as argument.
pub fn named(kind: &str, name: &Name) -> Result<Node, Refusal> {
    let mut node = node(kind)?;
    node.push_arg(bare(name));
    Ok(node)
}

pub fn bare(text: &str) -> Value {
    Value::Text(Text::bare(text))
}

pub fn quoted(text: &str) -> Value {
    Value::Text(Text::quoted(text))
}

fn integer(value: i32) -> Value {
    Value::Integer(Integer::from(i64::from(value)))
}

/// Returns the KDL value of a number.
pub fn number(literal: &Literal) -> Result<Value, Refusal> {
    match literal.to_i32() {
        Some(value) => Ok(integer(value)),
        None => real(literal),
    }
}

/// Returns the KDL value of a number with a fraction.
pub fn real(literal: &Literal) -> Result<Value, Refusal> {
    let float = literal.to_f32().and_then(Float::from_f32);
    let error = || Refusal::new(format!("Invalid number {literal}"));
    float.map(Value::Float).ok_or_else(error)
}

pub fn constant(constant: &Constant) -> Result<Value, Refusal> {
    match constant {
        Constant::Number(literal) => number(literal),
        Constant::Bool(value) => Ok(Value::Bool(*value)),
    }
}

/// Returns the KDL value of an argument. A string is bare when it is a name.
pub fn argument_value(value: &ArgumentValue) -> Result<Value, Refusal> {
    match value {
        ArgumentValue::Text(text) if Name::new(text).is_some() => Ok(bare(text)),
        ArgumentValue::Text(text) => Ok(quoted(text)),
        ArgumentValue::Number(literal) => number(literal),
        ArgumentValue::Bool(value) => Ok(Value::Bool(*value)),
    }
}

/// Returns `text` in the spelling of the value that it replaces.
fn like(old: Option<&Value>, text: &str) -> Value {
    match old {
        Some(Value::Text(Text::Quoted(_))) => quoted(text),
        _ => bare(text),
    }
}

/// Replaces the string argument `index`, quoted when the old one is.
pub fn respell_argument(node: &mut Node, index: usize, text: &str) {
    let value = like(node.args().nth(index).map(|value| &value.value), text);
    node.set_arg(index, value);
}

/// Replaces the string value of a property, quoted when the old one is.
pub fn respell_property(node: &mut Node, key: &str, text: &str) -> Change {
    let value = like(node.prop(key).map(|value| &value.value), text);
    node.set_prop(word(key)?, value);
    Ok(())
}

/// Sets a property. A new one goes before the first property that follows it
/// in `order`.
pub fn set_property(node: &mut Node, order: &[&str], key: &str, value: Value) -> Change {
    let rank = order.iter().position(|other| *other == key);
    let next = rank.and_then(|rank| {
        let mut keys = node.props().map(|(key, _)| key.value.as_str());
        keys.find(|key| order[rank + 1..].contains(key))
            .map(str::to_owned)
    });
    node.insert_prop(next.as_deref(), word(key)?, value);
    Ok(())
}

/// Adds a node. `order` holds the kinds of the parent in canonical order.
pub fn insert(nodes: &mut Vec<Node>, order: &[&str], node: Node, slot: Slot) -> Change {
    let own = kind(&node);
    let peers: Vec<usize> = nodes
        .iter()
        .enumerate()
        .filter(|(_, other)| kind(other) == own)
        .map(|(at, _)| at)
        .collect();
    let index = match slot {
        Slot::Last => peers.len(),
        Slot::Index(index) if index > peers.len() => {
            let headline = format!("Invalid index {index} of {own}, range 0 to {}", peers.len());
            return Err(Refusal::new(headline));
        }
        Slot::Index(index) => index,
        Slot::Sorted => {
            let name = label(&node);
            let later = peers.iter().position(|at| label(&nodes[*at]) > name);
            later.unwrap_or(peers.len())
        }
    };
    let rank = |node: &Node| order.iter().position(|kind| *kind == self::kind(node));
    let at = match (peers.get(index), peers.last()) {
        (Some(at), _) => *at,
        (None, Some(last)) => last + 1,
        (None, None) => {
            let own = rank(&node);
            let later = nodes.iter().position(|other| rank(other) > own);
            later.unwrap_or(nodes.len())
        }
    };
    nodes.insert(at, node);
    Ok(())
}

/// Moves the item `name` to the place `index` among its kind.
pub fn reorder(
    nodes: &mut Vec<Node>,
    order: &[&str],
    of_kind: &str,
    name: &str,
    index: usize,
) -> Change {
    let Some(at) = position(nodes, of_kind, name) else {
        return Ok(());
    };
    let node = nodes.remove(at);
    insert(nodes, order, node, Slot::Index(index))
}

/// Sets the description of an item or a file, or removes it.
pub fn set_doc(nodes: &mut Vec<Node>, order: &[&str], doc: Option<&str>) -> Change {
    match (doc, child(nodes, "doc")) {
        (Some(text), Some(node)) => {
            node.set_arg(0, quoted(text));
            Ok(())
        }
        (Some(text), None) => {
            let mut node = node("doc")?;
            node.push_arg(quoted(text));
            insert(nodes, order, node, Slot::Last)
        }
        (None, _) => {
            nodes.retain(|node| kind(node) != "doc");
            Ok(())
        }
    }
}

/// Builds a node with two integers as arguments.
pub fn pair(kind: &str, first: i32, second: i32) -> Result<Node, Refusal> {
    let mut node = node(kind)?;
    node.push_arg(integer(first));
    node.push_arg(integer(second));
    Ok(node)
}

fn set_pair(item: &mut Node, kind: &str, first: i32, second: i32) -> Change {
    if let Some(node) = child(item.children_mut(), kind) {
        node.set_arg(0, integer(first));
        node.set_arg(1, integer(second));
        return Ok(());
    }
    let node = pair(kind, first, second)?;
    insert(item.children_mut(), ITEM, node, Slot::Last)
}

/// Sets the place of an item.
pub fn set_at(item: &mut Node, at: Point) -> Change {
    set_pair(item, "at", at.x, at.y)
}

pub fn set_size(item: &mut Node, size: Option<Size>) -> Change {
    let Some(size) = size else {
        item.children_mut().retain(|node| kind(node) != "size");
        return Ok(());
    };
    set_pair(item, "size", size.width(), size.height())
}

/// Returns the names in the `show` node of a block.
pub fn shown(block: &Node) -> Vec<String> {
    let mut children = block.children().iter();
    let node = children.find(|node| kind(node) == "show");
    let names = node.into_iter().flat_map(Node::args);
    names
        .filter_map(|name| Some(name.value.as_text()?.into_owned()))
        .collect()
}

/// Replaces the names in the `show` node of a block. A block without a name has no
/// such node.
pub fn set_shown(block: &mut Node, names: &[String]) -> Change {
    let children = block.children_mut();
    if names.is_empty() {
        children.retain(|node| kind(node) != "show");
        return Ok(());
    }
    if child(children, "show").is_none() {
        insert(children, ITEM, node("show")?, Slot::Last)?;
    }
    let Some(node) = child(children, "show") else {
        return Ok(());
    };
    while node.args().count() > names.len() {
        node.remove_arg(names.len());
    }
    for (index, name) in names.iter().enumerate() {
        if argument(node, index).as_deref() == Some(name) {
            continue;
        }
        if node.set_arg(index, bare(name)).is_none() {
            node.push_arg(bare(name));
        }
    }
    Ok(())
}

/// Replaces the bends of the wire to an input, a label or an outport.
pub fn set_via(reader: &mut Node, via: &[Point]) -> Change {
    if reader.children().is_empty() && via.is_empty() {
        return Ok(());
    }
    let children = reader.children_mut();
    children.retain(|node| kind(node) != "via");
    for point in via {
        let node = pair("via", point.x, point.y)?;
        // An input has no other children.
        insert(children, LABEL, node, Slot::Last)?;
    }
    reader.remove_empty_block();
    Ok(())
}
