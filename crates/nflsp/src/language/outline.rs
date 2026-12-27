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

//! Items of a file, for a list.

use nf_core::Span;
use nf_core::format::FileKind;
use nf_core::netlist::Keyword;
use nf_kdl::Node;

use super::document::{Document, span};
use super::project::first_text;
use super::symbol::kdl::name_span;

/// Item of a file with the items in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    /// Instruction or name of the node.
    pub kind: String,
    /// Range of the item, which contains those of the items in it.
    pub span: Span,
    /// Range of the name, in `span`.
    pub name_span: Span,
    pub items: Vec<Item>,
}

/// Returns the named items of a document.
pub fn outline(document: &Document) -> Vec<Item> {
    match document.kind() {
        Some(FileKind::Kdl(_)) => nodes(document.nodes()),
        Some(FileKind::Netlist) => netlist(document),
        None => Vec::new(),
    }
}

fn nodes(nodes: &[Node]) -> Vec<Item> {
    let item = |node: &Node| {
        let kind = node.name().value.as_str();
        if matches!(kind, "doc" | "note" | "class" | "warning") {
            return None;
        }
        // The name of a symbol in a module, unlike the symbol itself.
        if kind == "symbol" && node.children().is_empty() {
            return None;
        }
        let items = self::nodes(node.children());
        let name = match first_text(node) {
            Some(name) => name,
            None if items.is_empty() => return None,
            None => kind.to_owned(),
        };
        Some(Item {
            name,
            kind: kind.to_owned(),
            span: node.span()?,
            name_span: name_span(node)?,
            items,
        })
    };
    nodes.iter().filter_map(item).collect()
}

fn netlist(document: &Document) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    // Index of the stage that is open.
    let mut stage: Option<usize> = None;
    for statement in document.netlist().statements() {
        let (Ok(keyword), Some(name)) = (statement.keyword(), statement.arguments.first()) else {
            continue;
        };
        let end = statement
            .words()
            .last()
            .map_or(name.span.end, |w| w.span.end);
        let line = span(statement.name.span.start, end);
        if let Some(stage) = stage {
            items[stage].span.end = end;
        }
        if keyword == Keyword::End {
            stage = None;
            continue;
        }
        let module = statement
            .arguments
            .get(1)
            .filter(|_| keyword == Keyword::Mod);
        let name = module.filter(|_| name.value == "-").unwrap_or(name);
        let item = Item {
            name: name.value.clone(),
            kind: keyword.as_str().to_owned(),
            span: line,
            name_span: name.span,
            items: Vec::new(),
        };
        match (keyword, stage) {
            (Keyword::Begin, _) => {
                stage = Some(items.len());
                items.push(item);
            }
            (_, Some(stage)) => items[stage].items.push(item),
            (_, None) => items.push(item),
        }
    }
    items
}
