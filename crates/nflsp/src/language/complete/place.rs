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

//! Place of a position in the nodes of a KDL text that may have errors.

use nf_core::Span;
use nf_kdl::{Token, TokenKind};

use crate::language::document::{Document, span};

/// Node up to a position.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenNode {
    pub name: String,
    pub arguments: Vec<String>,
    pub properties: Vec<(String, String)>,
    /// Names and first arguments of the nodes in it that end before the
    /// position.
    pub children: Vec<(String, String)>,
}

/// What a text at a position would be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    NodeName,
    /// Argument, or key of a property.
    Entry,
    /// Value of the property.
    Value {
        key: String,
    },
}

/// Position in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Nodes around the position, outermost first. The first one stands for
    /// the file. For [`Slot::Entry`] and [`Slot::Value`] the last one is the
    /// node of the line.
    pub nodes: Vec<OpenNode>,
    pub slot: Slot,
    /// Word that a suggestion replaces, empty between words.
    pub word: Span,
    /// Whether the word starts with a quote.
    pub is_quoted: bool,
}

impl OpenNode {
    pub fn property(&self, key: &str) -> Option<&str> {
        let mut properties = self.properties.iter();
        properties
            .find(|(k, _)| k == key)
            .map(|(_, value)| value.as_str())
    }

    pub fn has_child(&self, name: &str) -> bool {
        self.children.iter().any(|(child, _)| child == name)
    }
}

impl Place {
    /// Returns the names of the nodes around the innermost one.
    pub fn parents(&self) -> Vec<&str> {
        let depth = match self.slot {
            Slot::NodeName => self.nodes.len(),
            Slot::Entry | Slot::Value { .. } => self.nodes.len() - 1,
        };
        let names = self.nodes[1..depth.max(1)].iter();
        names.map(|node| node.name.as_str()).collect()
    }

    /// Returns the innermost node.
    pub fn node(&self) -> &OpenNode {
        // The node of the file is always there.
        &self.nodes[self.nodes.len() - 1]
    }

    /// Finds the place of `offset`; `None` in a comment.
    pub fn find(document: &Document, offset: usize) -> Option<Self> {
        let tokens = document.tokens();
        // The word that contains the position or ends at it.
        let index = tokens.partition_point(|token| token.span.end < offset);
        let touched = tokens.get(index).filter(|token| token.span.start < offset);
        // Else the one that starts at it, which is there to be replaced.
        let next = tokens.partition_point(|token| token.span.start < offset);
        let next = tokens.get(next).filter(|token| token.span.start == offset);
        let word = touched.filter(|token| is_word(token.kind));
        let word = word.or(next.filter(|token| is_word(token.kind)));
        if let Some(token) = touched
            && token.kind == TokenKind::Comment
        {
            return None;
        }
        let end = word.map_or(offset, |token| token.span.start);
        let before = tokens.iter().take_while(|token| token.span.end <= end);

        let mut walk = Walk {
            nodes: vec![OpenNode::default()],
            state: State::Start,
        };
        for token in before {
            walk.token(document, token);
        }
        let text = word.map_or("", |token| document.slice(token.span));
        let word = match word {
            // The rest of a line after a quote without its pair is not a part
            // of the word.
            Some(token) if token.kind == TokenKind::InvalidValue => {
                span(token.span.start, offset.min(token.span.end))
            }
            Some(token) => token.span,
            None => span(offset, offset),
        };
        let slot = match walk.state {
            State::Start => Slot::NodeName,
            State::Line => Slot::Entry,
            State::Key(key) => Slot::Value { key },
        };
        Some(Self {
            nodes: walk.nodes,
            slot,
            word,
            is_quoted: text.starts_with('"'),
        })
    }
}

fn is_word(kind: TokenKind) -> bool {
    use TokenKind::{Bool, Float, Identifier, Integer, InvalidValue, String};
    matches!(
        kind,
        Bool | Float | Identifier | Integer | InvalidValue | String
    )
}

enum State {
    /// Before the name of a node.
    Start,
    /// After the name of the last of the nodes.
    Line,
    /// After `<key>=`.
    Key(String),
}

struct Walk {
    nodes: Vec<OpenNode>,
    state: State,
}

impl Walk {
    fn token(&mut self, document: &Document, token: &Token) {
        let text = document.slice(token.span);
        match token.kind {
            TokenKind::Space | TokenKind::Comment | TokenKind::Skipped => {}
            TokenKind::Newline | TokenKind::Semicolon => self.end_node(),
            TokenKind::OpenBrace => match self.state {
                // A brace without a node: the nodes in it have no parent.
                State::Start => self.nodes.push(OpenNode::default()),
                State::Line | State::Key(_) => self.state = State::Start,
            },
            TokenKind::CloseBrace => {
                self.end_node();
                self.close();
            }
            TokenKind::Equals => {
                // The key was taken for an argument.
                if let Some(node) = self.nodes.last_mut()
                    && matches!(self.state, State::Line)
                    && let Some(key) = node.arguments.pop()
                {
                    self.state = State::Key(key);
                }
            }
            _ => self.word(content(text)),
        }
    }

    fn word(&mut self, text: String) {
        let state = std::mem::replace(&mut self.state, State::Line);
        if let State::Start = state {
            self.nodes.push(OpenNode {
                name: text,
                ..OpenNode::default()
            });
            return;
        }
        let Some(node) = self.nodes.last_mut() else {
            return;
        };
        match state {
            State::Key(key) => node.properties.push((key, text)),
            State::Start | State::Line => node.arguments.push(text),
        }
    }

    /// Ends the node of the line, if one is open.
    fn end_node(&mut self) {
        if !matches!(self.state, State::Start) {
            self.close();
        }
        self.state = State::Start;
    }

    /// Moves the innermost node to the children of its parent.
    fn close(&mut self) {
        // The node of the file stays when a brace has no pair.
        if self.nodes.len() > 1
            && let Some(node) = self.nodes.pop()
            && let Some(parent) = self.nodes.last_mut()
        {
            let argument = node.arguments.into_iter().next();
            parent
                .children
                .push((node.name, argument.unwrap_or_default()));
        }
    }
}

/// Returns the content of a word without quotes.
fn content(text: &str) -> String {
    let text = text.strip_prefix('"').unwrap_or(text);
    text.strip_suffix('"').unwrap_or(text).to_owned()
}

#[cfg(test)]
mod tests {
    use super::{Place, Slot};
    use crate::language::document::Document;

    fn place(text: &str) -> Option<Place> {
        let offset = text.find('|').expect("text has a cursor");
        let text = text.replacen('|', "", 1);
        Place::find(&Document::new("/a.nfgraph", text.into_bytes()), offset)
    }

    #[test]
    fn incomplete_text_has_a_place() {
        let names = |place: &Place| -> Vec<String> {
            place.nodes[1..].iter().map(|n| n.name.clone()).collect()
        };
        let value = |key: &str| Slot::Value {
            key: key.to_owned(),
        };
        for (text, nodes, slot, word) in [
            ("|", &[][..], Slot::NodeName, 0),
            ("blo|", &[], Slot::NodeName, 3),
            ("block a mod|ule=x", &["block"], Slot::Entry, 6),
            ("block a module=|", &["block"], value("module"), 0),
            ("block a module=m|", &["block"], value("module"), 1),
            (
                "block a module=\"m|\nblock b",
                &["block"],
                value("module"),
                2,
            ),
            ("block a {\n  arg s=1\n  in|", &["block"], Slot::NodeName, 2),
            (
                "block a {\n  input in from=\"x.|\"",
                &["block", "input"],
                value("from"),
                4,
            ),
            ("a { b }; c |", &["c"], Slot::Entry, 0),
            ("a b=|cd", &["a"], value("b"), 2),
            ("a }\n} b|", &[], Slot::NodeName, 1),
            ("a { b { c 1\n|", &["a", "b"], Slot::NodeName, 0),
        ] {
            let place = place(text).expect("place is not in a comment");
            assert_eq!(names(&place), nodes, "{text}");
            assert_eq!(place.slot, slot, "{text}");
            assert_eq!(place.word.end - place.word.start, word, "{text}");
        }
        assert!(place("a // b|").is_none());
        let place = place("block a {\n arg s=1; at 0 0\n|").expect("place is found");
        let node = place.node();
        assert!(node.has_child("arg") && node.has_child("at") && !node.has_child("s"));
        assert_eq!(node.arguments, ["a"]);
    }
}
