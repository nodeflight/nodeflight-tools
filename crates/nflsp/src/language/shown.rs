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

//! Names that the instances of a graph show, when a param or an inport of the
//! graph gets another name.

use nf_core::Span;
use nf_kdl::{Node, Spanned, TokenKind, Value};

use super::document::{Document, span};
use super::edit::TextEdit;

/// Name that a param or an inport gets.
#[derive(Clone, Copy)]
pub struct NewName<'a> {
    pub text: &'a str,
    /// Whether the item is an inport and a param has the name. In `show`, the
    /// name stands for the param.
    pub is_covered: bool,
}

/// Returns the edits, sorted, that rename an item at `places` in a document.
///
/// A `show` node must not have a name twice, so the item leaves a node that has
/// the new name for another item, and the node goes with its last name.
pub fn edits(document: &Document, mut places: Vec<Span>, new: NewName<'_>) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    let blocks = document.nodes().iter().flat_map(Node::children);
    for show in blocks.filter(|node| node.name().value.as_str() == "show") {
        let is_item = |value: &&Spanned<Value>| {
            let whole = value.span;
            whole.is_some_and(|whole| places.iter().any(|place| is_inside(*place, whole)))
        };
        let (own, others): (Vec<_>, Vec<_>) = show.args().partition(is_item);
        let has_name = |value: &&Spanned<Value>| {
            let text = value.value.as_text();
            text.is_some_and(|text| text == new.text)
        };
        if own.is_empty() || !(new.is_covered || others.iter().any(has_name)) {
            continue;
        }
        let removed: Vec<Span> = if others.is_empty() {
            show.span()
                .map(|span| node_range(document, span))
                .into_iter()
                .collect()
        } else {
            let names = own.iter().filter_map(|value| value.span);
            names.map(|name| name_range(document, name)).collect()
        };
        places.retain(|place| !removed.iter().any(|range| is_inside(*place, *range)));
        edits.extend(removed.into_iter().map(|range| {
            // Quotes can separate two names without a space.
            let is_joined = others
                .iter()
                .any(|value| value.span.is_some_and(|other| other.start == range.end));
            TextEdit {
                span: range,
                text: if is_joined { " " } else { "" }.to_owned(),
            }
        }));
    }
    edits.extend(places.into_iter().map(|span| TextEdit {
        span,
        text: new.text.to_owned(),
    }));
    edits.sort_by_key(|edit| edit.span.start);
    edits
}

fn is_inside(inner: Span, outer: Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

/// Returns the start of the spaces that end at an offset.
fn before_spaces(document: &Document, offset: usize) -> usize {
    let text = document.slice(span(0, offset));
    text.trim_end_matches([' ', '\t']).len()
}

/// Returns the range of a name with the space before it.
fn name_range(document: &Document, name: Span) -> Span {
    span(before_spaces(document, name.start), name.end)
}

/// Returns the range to remove for a node: its line, or on a line with other
/// nodes the node with its semicolon and the space on one side.
fn node_range(document: &Document, node: Span) -> Span {
    let start = before_spaces(document, node.start);
    let text = document.slice(span(0, start));
    let is_first = text.is_empty() || text.ends_with('\n');

    let tokens = document.tokens().iter();
    let mut tokens = tokens
        .skip_while(|token| token.span.start < node.end)
        .peekable();
    let mut skip = |kind: TokenKind| tokens.next_if(|token| token.kind == kind);
    let mut end = node.end;
    let space = skip(TokenKind::Space);
    if let Some(semicolon) = skip(TokenKind::Semicolon) {
        end = semicolon.span.end;
    }
    if !is_first {
        return span(start, end);
    }
    let space = skip(TokenKind::Space).or(space);
    let after_space = space.map_or(end, |space| space.span.end.max(end));
    let comment = skip(TokenKind::Comment);
    if let Some(newline) = skip(TokenKind::Newline) {
        return span(start, newline.span.end);
    }
    match (comment, tokens.next()) {
        // The last line has no newline.
        (Some(comment), None) => span(start, comment.span.end),
        _ => span(node.start, after_space),
    }
}
