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

//! Prints a tree with the text of its source.

use crate::form::Printer;
use crate::tree::{Block, Document, Item, Node};
use crate::trivia::Trivia;

impl Document {
    /// Prints the document with the layout of its source. Gives the bytes of
    /// the source for an unchanged document that was parsed without errors.
    /// Nodes that code has built take the layout-only form.
    pub fn to_source(&self) -> String {
        let mut out = String::new();
        nodes(&mut out, &self.nodes, &self.tail, 0);
        out.push_str(self.tail.as_str());
        out
    }
}

fn is_built(node: &Node) -> bool {
    node.name.span.is_none()
}

/// Prints `nodes`, which `tail` follows. The added newlines and indentations
/// apply only where code has added, moved or removed nodes.
fn nodes(out: &mut String, nodes: &[Node], tail: &Trivia, depth: usize) {
    let mut previous: Option<&Node> = None;
    for node in nodes {
        if is_built(node) {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            let printed = Printer::layout().print_node(node, depth);
            out.push_str(&printed);
        } else {
            let joined = previous.is_some_and(|p| !is_built(p) && !p.after.ends_node());
            let in_line = !out.is_empty() && !out.ends_with('\n');
            // A comment above the node must not end up behind the previous.
            if joined || (in_line && node.before.starts_with_comment()) {
                out.push('\n');
            }
            parsed_node(out, node, depth);
        }
        previous = Some(node);
    }
    let Some(last) = previous else { return };
    if is_built(last) {
        if tail.as_str().is_empty() && depth > 0 {
            out.push_str(&Printer::indent(depth - 1));
        }
    } else if last.after.has_open_comment() && depth > 0 {
        out.push('\n');
    }
}

fn parsed_node(out: &mut String, node: &Node, depth: usize) {
    out.push_str(node.before.as_str());
    out.push_str(node.name.value.as_str());
    for entry in &node.entries {
        out.push_str(&entry.gap);
        match &entry.item {
            Item::Argument(value) => out.push_str(&value.value.to_string()),
            Item::Property { key, equals, value } => {
                out.push_str(key.value.as_str());
                out.push_str(equals);
                out.push_str(&value.value.to_string());
            }
        }
    }
    if let Some(block) = &node.block {
        block_of(out, block, depth);
    }
    out.push_str(node.after.as_str());
}

fn block_of(out: &mut String, block: &Block, depth: usize) {
    if block.span.is_some() {
        out.push_str(&block.gap);
        out.push('{');
        out.push_str(block.open.as_str());
    } else if block.is_empty() {
        return;
    } else {
        out.push_str(" {\n");
    }
    nodes(out, &block.nodes, &block.tail, depth + 1);
    out.push_str(block.tail.as_str());
    out.push('}');
}
