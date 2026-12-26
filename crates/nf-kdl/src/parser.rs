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

//! Parser with recovery.

use std::collections::BTreeSet;

use crate::error::{Construct, Error, ErrorKind};
use crate::lexer::{Token, TokenKind, lex};
use crate::span::{Span, Spanned};
use crate::tree::{Block, Document, Entry, Item, Node};
use crate::trivia::Trivia;
use crate::value::{BYTE_ORDER_MARK, Float, Integer, Quoted, Text, Value, Word};

/// Deepest nesting of child blocks. Every recursion over the tree has this
/// depth, so a file cannot exhaust the stack.
pub const MAX_DEPTH: usize = 128;

/// Result of [`parse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    /// Nodes of the text. With errors, the parts at fault are missing.
    pub document: Document,
    /// Errors in the order of their positions.
    pub errors: Vec<Error>,
}

impl Parsed {
    /// Returns the document of a text without errors, else the errors.
    pub fn into_result(self) -> Result<Document, Vec<Error>> {
        if self.errors.is_empty() {
            Ok(self.document)
        } else {
            Err(self.errors)
        }
    }
}

/// Checks that `bytes`, the content of a file, are UTF-8.
pub fn decode(bytes: &[u8]) -> Result<&str, Error> {
    std::str::from_utf8(bytes).map_err(|error| {
        let start = error.valid_up_to();
        let len = error.error_len().unwrap_or(bytes.len() - start);
        Error {
            kind: ErrorKind::InvalidUtf8,
            span: Span::new(start, start + len),
        }
    })
}

/// Parses `text`. After an error the parser continues within the line where
/// that is possible, else at the next line, `;`, `{` or `}`.
pub fn parse(text: &str) -> Parsed {
    let mark = if text.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK.len_utf8()
    } else {
        0
    };
    let (mut tokens, mut errors) = lex(&text[mark..]);
    for token in &mut tokens {
        token.span = shift(token.span, mark);
    }
    for error in &mut errors {
        error.span = shift(error.span, mark);
    }
    if mark > 0 {
        errors.push(Error {
            kind: ErrorKind::ByteOrderMark,
            span: Span::new(0, mark),
        });
    }
    let mut parser = Parser {
        text,
        tokens,
        pos: 0,
        errors,
    };
    let (nodes, tail) = parser.nodes(0);
    let mut errors = parser.errors;
    errors.sort_by_key(|error| error.span.start);
    Parsed {
        document: Document { nodes, tail },
        errors,
    }
}

fn shift(span: Span, by: usize) -> Span {
    Span::new(span.start + by, span.end + by)
}

struct Parser<'a> {
    text: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    errors: Vec<Error>,
}

impl<'a> Parser<'a> {
    /// Returns the kind of the next token; `None` at the end of the text.
    fn peek(&self) -> Option<TokenKind> {
        self.tokens.get(self.pos).map(|token| token.kind)
    }

    /// Returns the range of the next token, empty at the end of the text.
    fn span(&self) -> Span {
        let end = Span::new(self.text.len(), self.text.len());
        self.tokens.get(self.pos).map_or(end, |token| token.span)
    }

    fn slice(&self, span: Span) -> &'a str {
        &self.text[span.start..span.end]
    }

    fn error(&mut self, kind: ErrorKind, span: Span) {
        self.errors.push(Error { kind, span });
    }

    /// Parses nodes up to the `}` that closes the block, or to the end of the
    /// text. Returns them with the text after the last one.
    fn nodes(&mut self, depth: usize) -> (Vec<Node>, Trivia) {
        let mut nodes = Vec::new();
        loop {
            let before = self.between_nodes();
            match self.peek() {
                None => return (nodes, before),
                Some(TokenKind::CloseBrace) if depth > 0 => return (nodes, before),
                Some(TokenKind::CloseBrace) => {
                    self.error(ErrorKind::ExpectedNodeName, self.span());
                    self.pos += 1;
                }
                Some(TokenKind::Identifier) => nodes.push(self.node(before, depth)),
                Some(kind) => {
                    if kind != TokenKind::InvalidValue {
                        self.error(ErrorKind::ExpectedNodeName, self.span());
                    }
                    self.skip_node(depth);
                }
            }
        }
    }

    /// Reads the text up to the next node or `}`.
    fn between_nodes(&mut self) -> Trivia {
        let mut trivia = Trivia::default();
        while let Some(kind) = self.peek() {
            match kind {
                TokenKind::Space
                | TokenKind::Newline
                | TokenKind::Semicolon
                | TokenKind::Comment => trivia.push_str(self.slice(self.span())),
                TokenKind::Skipped => {}
                _ => break,
            }
            self.pos += 1;
        }
        trivia
    }

    /// Reads the text after a node or a `{` that belongs to its line: up to
    /// the newline or, when a node or `}` follows on the line, up to the
    /// last semicolon.
    fn line_end(&mut self) -> Trivia {
        let start = self.pos;
        let mut end = start;
        let mut pos = start;
        loop {
            match self.tokens.get(pos).map(|token| token.kind) {
                Some(TokenKind::Space | TokenKind::Skipped) => {}
                Some(TokenKind::Semicolon | TokenKind::Comment) => end = pos + 1,
                Some(TokenKind::Newline) => {
                    end = pos + 1;
                    break;
                }
                Some(_) => break,
                None => {
                    end = pos;
                    break;
                }
            }
            pos += 1;
        }
        self.pos = end;
        let mut trivia = Trivia::default();
        for token in &self.tokens[start..end] {
            if token.kind != TokenKind::Skipped {
                trivia.push_str(self.slice(token.span));
            }
        }
        trivia
    }

    /// Reads the spaces before an item of a node.
    fn gap(&mut self) -> String {
        let mut gap = String::new();
        while let Some(TokenKind::Space | TokenKind::Skipped) = self.peek() {
            if self.peek() == Some(TokenKind::Space) {
                gap.push_str(self.slice(self.span()));
            }
            self.pos += 1;
        }
        gap
    }

    /// Parses the node whose name is the next token.
    fn node(&mut self, before: Trivia, depth: usize) -> Node {
        let name_span = self.span();
        let name = self.slice(name_span);
        self.pos += 1;

        let mut entries = Vec::new();
        let mut keys = BTreeSet::new();
        let mut block = None;
        loop {
            let start = self.pos;
            let gap = self.gap();
            match self.peek() {
                Some(TokenKind::OpenBrace) => {
                    block = Some(self.block(gap, depth + 1));
                    self.end_of_node(name, depth);
                    break;
                }
                Some(TokenKind::Equals) => {
                    let node = name.to_owned();
                    self.error(ErrorKind::ExpectedEnd { node }, self.span());
                    self.skip_line();
                }
                Some(kind) if is_value(kind) => {
                    if let Some(item) = self.item(&mut keys) {
                        entries.push(Entry { gap, item });
                    }
                }
                // The end of the node; its line takes the spaces as well.
                _ => {
                    self.pos = start;
                    break;
                }
            }
        }
        Node {
            before,
            name: Spanned::parsed(Word::from_token(name), name_span),
            entries,
            block,
            after: self.line_end(),
        }
    }

    /// Parses an argument or a property that starts at the next token;
    /// `None` when it has an error.
    fn item(&mut self, keys: &mut BTreeSet<&'a str>) -> Option<Item> {
        let first_kind = self.peek()?;
        let first_span = self.span();
        let first = self.slice(first_span);
        self.pos += 1;

        let after_first = self.pos;
        let mut equals = self.gap();
        if self.peek() != Some(TokenKind::Equals) {
            self.pos = after_first;
            let value = to_value(first_kind, first)?;
            return Some(Item::Argument(Spanned::parsed(value, first_span)));
        }
        equals.push('=');
        self.pos += 1;
        equals.push_str(&self.gap());

        let is_key = first_kind == TokenKind::Identifier;
        if !is_key && first_kind != TokenKind::InvalidValue {
            let kind = ErrorKind::Unsupported(Construct::PropertyKey);
            self.error(kind, first_span);
        }
        let Some(kind) = self.peek().filter(|kind| is_value(*kind)) else {
            if self.peek() == Some(TokenKind::Comment) {
                self.pos += 1;
            }
            let key = first.to_owned();
            self.error(ErrorKind::ExpectedValue { key }, self.span());
            self.skip_line();
            return None;
        };
        let span = self.span();
        self.pos += 1;
        if !is_key {
            return None;
        }
        if !keys.insert(first) {
            let key = first.to_owned();
            self.error(ErrorKind::DuplicateProperty { key }, first_span);
            return None;
        }
        Some(Item::Property {
            key: Spanned::parsed(Word::from_token(first), first_span),
            equals,
            value: Spanned::parsed(to_value(kind, self.slice(span))?, span),
        })
    }

    /// Parses the block whose `{` is the next token. `depth` counts the
    /// blocks around its nodes.
    fn block(&mut self, gap: String, depth: usize) -> Block {
        let start = self.span();
        if depth > MAX_DEPTH {
            let kind = ErrorKind::Unsupported(Construct::Nesting);
            self.error(kind, start);
            self.skip_block();
            return Block::default();
        }
        self.pos += 1;
        let open = self.line_end();
        let (nodes, tail) = self.nodes(depth);
        let end = self.span();
        self.close_block();
        Block {
            gap,
            span: Some(Span::new(start.start, end.end)),
            open,
            nodes,
            tail,
        }
    }

    /// Passes over the `}` of a block; at the end of the text it is missing.
    fn close_block(&mut self) {
        if self.peek().is_some() {
            self.pos += 1;
            return;
        }
        // Several open blocks end at the same position: one error.
        let missing = |error: &Error| error.kind == ErrorKind::MissingBrace;
        if !self.errors.last().is_some_and(missing) {
            self.error(ErrorKind::MissingBrace, self.span());
        }
    }

    /// Checks that the node ends after its block.
    fn end_of_node(&mut self, name: &str, depth: usize) {
        let start = self.pos;
        self.gap();
        if self.at_node_end() {
            // The line of the node takes the spaces.
            self.pos = start;
            return;
        }
        if self.peek() != Some(TokenKind::InvalidValue) {
            let node = name.to_owned();
            self.error(ErrorKind::ExpectedEnd { node }, self.span());
        }
        self.skip_node(depth);
    }

    fn at_node_end(&self) -> bool {
        matches!(
            self.peek(),
            None | Some(
                TokenKind::Newline
                    | TokenKind::Semicolon
                    | TokenKind::Comment
                    | TokenKind::CloseBrace
            )
        )
    }

    /// Passes over the rest of a node up to its block or its end.
    fn skip_line(&mut self) {
        while !self.at_node_end() && self.peek() != Some(TokenKind::OpenBrace) {
            self.pos += 1;
        }
    }

    /// Passes over the rest of a node with its blocks, whose errors are
    /// reported.
    fn skip_node(&mut self, depth: usize) {
        loop {
            self.skip_line();
            if self.peek() != Some(TokenKind::OpenBrace) {
                return;
            }
            self.block(String::new(), depth + 1);
        }
    }

    /// Passes over a block by counting braces, without recursion.
    fn skip_block(&mut self) {
        let mut open = 0;
        while let Some(kind) = self.peek() {
            match kind {
                TokenKind::OpenBrace => open += 1,
                TokenKind::CloseBrace => open -= 1,
                _ => {}
            }
            if open == 0 {
                break;
            }
            self.pos += 1;
        }
        self.close_block();
    }
}

/// Returns whether a token stands in the place of a value.
fn is_value(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Identifier
            | TokenKind::String
            | TokenKind::Integer
            | TokenKind::Float
            | TokenKind::Bool
            | TokenKind::InvalidValue
    )
}

/// Returns the value of a token; `None` for a token that has none.
fn to_value(kind: TokenKind, text: &str) -> Option<Value> {
    match kind {
        TokenKind::Identifier => Some(Value::Text(Text::Bare(Word::from_token(text)))),
        TokenKind::String => Some(Value::Text(Text::Quoted(Quoted::from_token(text)))),
        TokenKind::Integer => Some(Value::Integer(Integer::from_token(text))),
        TokenKind::Float => Some(Value::Float(Float::from_token(text))),
        TokenKind::Bool => Some(Value::Bool(text == "#true")),
        _ => None,
    }
}
