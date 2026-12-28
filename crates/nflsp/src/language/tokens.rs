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

//! Kinds of the words of a file, for colours.

use nf_core::Span;
use nf_core::format::FileKind;
use nf_core::netlist::{Content, Keyword};
use nf_kdl::TokenKind;

use super::document::{Document, span};
use super::snapshot::Snapshot;
use super::symbol::{Local, LocalKind, Occurrence, Role, Symbol};

/// Kind of a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordKind {
    Comment,
    /// Instruction of a netlist, or name of a node.
    Keyword,
    Number,
    String,
    /// Boolean, or bare word that no table gives a meaning.
    Constant,
    /// Key of a property, name of an argument, an output, a slot, a port or a tag.
    Property,
    /// Module type, peripheral type, quantity or target.
    Type,
    /// Block, label or instance.
    Block,
    Param,
    Schedule,
    /// Peripheral, its tag, or a resource.
    Peripheral,
    /// Stage or file.
    File,
}

/// Word with its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordToken {
    pub span: Span,
    pub kind: WordKind,
    pub is_definition: bool,
}

/// Returns the words of a document in their order. None of them spans lines
/// or overlaps another one.
pub fn tokens(snapshot: &Snapshot, document: &Document) -> Vec<WordToken> {
    let words = match document.kind() {
        Some(FileKind::Netlist) => netlist(document),
        Some(FileKind::Kdl(_)) => kdl(document),
        None => return Vec::new(),
    };
    let occurrences = snapshot.occurrences(document.path());
    let names: Vec<&Occurrence> = occurrences
        .iter()
        .filter(|o| o.role != Role::Value)
        .collect();
    let mut tokens = Vec::new();
    for (word, kind) in words {
        let first = names.partition_point(|name| name.span.start < word.start);
        let mut at = word.start;
        let mut push = |start: usize, end: usize, kind, is_definition| {
            if start < end {
                tokens.push(WordToken {
                    span: span(start, end),
                    kind,
                    is_definition,
                });
            }
        };
        let inside = names[first..]
            .iter()
            .take_while(|name| name.span.end <= word.end);
        for name in inside {
            if name.span.start < at {
                continue;
            }
            push(at, name.span.start, kind, false);
            let is_definition = name.role == Role::Definition;
            push(
                name.span.start,
                name.span.end,
                of_symbol(&name.symbol),
                is_definition,
            );
            at = name.span.end;
        }
        push(at, word.end, kind, false);
    }
    tokens
}

fn of_symbol(symbol: &Symbol) -> WordKind {
    match symbol {
        Symbol::Module(_) | Symbol::PeripheralType(_) | Symbol::Quantity(_) | Symbol::Target(_) => {
            WordKind::Type
        }
        Symbol::Argument { .. } | Symbol::Output { .. } | Symbol::Slot { .. } | Symbol::Tag(_) => {
            WordKind::Property
        }
        Symbol::Instance(_) | Symbol::Resource(_) => WordKind::Peripheral,
        Symbol::File(_) => WordKind::File,
        Symbol::Local(Local { kind, .. }) => match kind {
            LocalKind::Block | LocalKind::Label => WordKind::Block,
            LocalKind::Param => WordKind::Param,
            LocalKind::Schedule => WordKind::Schedule,
            LocalKind::Inport | LocalKind::Outport => WordKind::Property,
            LocalKind::Peripheral => WordKind::Peripheral,
            LocalKind::Stage => WordKind::File,
        },
    }
}

fn netlist(document: &Document) -> Vec<(Span, WordKind)> {
    let mut words = Vec::new();
    for line in document.netlist().lines() {
        match &line.content {
            Content::Blank => {}
            Content::Comment(comment) => {
                let end = comment.words.last().unwrap_or(&comment.marker).span.end;
                words.push((span(comment.marker.span.start, end), WordKind::Comment));
            }
            Content::Statement(statement) => {
                let keyword = statement.keyword();
                if keyword.is_ok() {
                    words.push((statement.name.span, WordKind::Keyword));
                }
                for (index, word) in statement.arguments.iter().enumerate() {
                    let text = word.value.as_str();
                    let digits = text.trim_start_matches(['-', '+']);
                    let kind = if digits.starts_with(|c: char| c.is_ascii_digit()) {
                        WordKind::Number
                    } else if keyword == Ok(Keyword::Var) && index == 1 {
                        WordKind::Type
                    } else if text.starts_with('/') || word.span.end - word.span.start > text.len()
                    {
                        WordKind::String
                    } else {
                        WordKind::Constant
                    };
                    words.push((word.span, kind));
                }
            }
        }
    }
    words
}

fn kdl(document: &Document) -> Vec<(Span, WordKind)> {
    let tokens = document.tokens();
    let mut words = Vec::new();
    let mut is_start = true;
    for (index, token) in tokens.iter().enumerate() {
        let kind = match token.kind {
            TokenKind::Space | TokenKind::Skipped => continue,
            TokenKind::Newline
            | TokenKind::Semicolon
            | TokenKind::OpenBrace
            | TokenKind::CloseBrace => {
                is_start = true;
                continue;
            }
            TokenKind::Equals => continue,
            TokenKind::Comment => WordKind::Comment,
            TokenKind::Identifier if is_start => WordKind::Keyword,
            TokenKind::Identifier => {
                let next = tokens.get(index + 1).map(|token| token.kind);
                if next == Some(TokenKind::Equals) {
                    WordKind::Property
                } else {
                    WordKind::Constant
                }
            }
            TokenKind::String | TokenKind::InvalidValue => WordKind::String,
            TokenKind::Integer | TokenKind::Float => WordKind::Number,
            TokenKind::Bool => WordKind::Constant,
        };
        is_start = false;
        // An unsupported string can span lines, which a token must not.
        if !document.slice(token.span).contains('\n') {
            words.push((token.span, kind));
        }
    }
    words
}
