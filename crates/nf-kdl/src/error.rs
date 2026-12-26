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

//! Errors of the decoder and the parser.

use std::fmt;

use crate::parser::MAX_DEPTH;
use crate::span::Span;
use crate::value::BYTE_ORDER_MARK;

/// Error in a source text. `Display` writes `[<code>]: <headline>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    /// Text at fault; its start is the position of the diagnostic.
    pub span: Span,
}

/// Condition of an [`Error`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    InvalidUtf8,
    ByteOrderMark,
    Unsupported(Construct),
    InvalidCharacter(char),
    InvalidIdentifier(String),
    UnterminatedString,
    ExpectedNodeName,
    ExpectedValue { key: String },
    ExpectedEnd { node: String },
    DuplicateProperty { key: String },
    MissingBrace,
}

/// Construct of KDL v2 outside the subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Construct {
    BlockComment,
    SlashdashComment,
    TypeAnnotation,
    RawString,
    MultiLineString,
    LineContinuation,
    /// The character after the backslash; `None` at the end of the file.
    Escape(Option<char>),
    /// The word with its `#`.
    Keyword(String),
    Number(String),
    PropertyKey,
    /// A child block below [`MAX_DEPTH`] others.
    Nesting,
}

/// Text of the source inside a one-line message: control characters and byte
/// order marks are escaped, so that a file cannot break a line or control a terminal.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a>(pub &'a str);

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.chars().try_for_each(|c| {
            if c.is_control() || c == BYTE_ORDER_MARK {
                write!(f, "{}", c.escape_default())
            } else {
                write!(f, "{c}")
            }
        })
    }
}

impl fmt::Display for Construct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlockComment => f.write_str("block comment"),
            Self::SlashdashComment => f.write_str("slashdash comment"),
            Self::TypeAnnotation => f.write_str("type annotation"),
            Self::RawString => f.write_str("raw string"),
            Self::MultiLineString => f.write_str("multi-line string"),
            Self::LineContinuation => f.write_str("line continuation"),
            Self::Escape(None) => f.write_str("escape \\"),
            Self::Escape(Some(c)) => write!(f, "escape \\{}", Shown(c.encode_utf8(&mut [0; 4]))),
            Self::Keyword(word) => write!(f, "keyword {}", Shown(word)),
            Self::Number(word) => write!(f, "number {}", Shown(word)),
            Self::PropertyKey => f.write_str("property key"),
            Self::Nesting => write!(f, "nesting above {MAX_DEPTH} levels"),
        }
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUtf8 => f.write_str("[encoding error]: Invalid UTF-8"),
            Self::ByteOrderMark => f.write_str("[encoding error]: Invalid byte order mark"),
            Self::Unsupported(construct) => write!(f, "[kdl error]: Unsupported KDL: {construct}"),
            Self::InvalidCharacter(c) => write!(
                f,
                "[kdl error]: Invalid character {}",
                Shown(c.encode_utf8(&mut [0; 4]))
            ),
            Self::InvalidIdentifier(word) => {
                write!(f, "[kdl error]: Invalid identifier {}", Shown(word))
            }
            Self::UnterminatedString => f.write_str("[kdl error]: Unterminated string"),
            Self::ExpectedNodeName => f.write_str("[kdl error]: Expected node name"),
            Self::ExpectedValue { key } => {
                write!(f, "[kdl error]: Expected value of property {}", Shown(key))
            }
            Self::ExpectedEnd { node } => {
                write!(f, "[kdl error]: Expected end of node {}", Shown(node))
            }
            Self::DuplicateProperty { key } => {
                write!(f, "[kdl error]: Duplicate property {}", Shown(key))
            }
            Self::MissingBrace => f.write_str("[kdl error]: Missing }"),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind.fmt(f)
    }
}

impl std::error::Error for Error {}
