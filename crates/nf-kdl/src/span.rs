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

//! Positions in a source text.

/// Byte range in the source, `start` inclusive and `end` exclusive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub(crate) fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }
}

/// Item of the tree with its position in the parsed source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spanned<T> {
    pub value: T,
    /// `None` for an item that code has built.
    pub span: Option<Span>,
}

impl<T> Spanned<T> {
    pub(crate) fn parsed(value: T, span: Span) -> Self {
        Self {
            value,
            span: Some(span),
        }
    }

    pub(crate) fn built(value: T) -> Self {
        Self { value, span: None }
    }
}

/// Line and column, both counted from 1. A column is one Unicode character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// Start offsets of the lines of a source, to convert offsets to positions.
#[derive(Debug, Clone)]
pub struct LineIndex<'a> {
    source: &'a [u8],
    starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    /// Indexes the lines of `source`. Takes bytes, so that the position of
    /// invalid UTF-8 has a line and a column as well.
    pub fn new(source: &'a [u8]) -> Self {
        let ends = source.iter().enumerate().filter(|(_, b)| **b == b'\n');
        Self {
            source,
            starts: std::iter::once(0).chain(ends.map(|(i, _)| i + 1)).collect(),
        }
    }

    /// Returns the position of the byte `offset`; an offset after the end of
    /// the source gives the position of the end.
    pub fn position(&self, offset: usize) -> Position {
        let offset = offset.min(self.source.len());
        let line = self.starts.partition_point(|start| *start <= offset);
        let before = &self.source[self.starts[line - 1]..offset];
        // Every byte except a UTF-8 continuation byte starts a character.
        let characters = before.iter().filter(|b| **b & 0xc0 != 0x80).count();
        Position {
            line,
            column: characters + 1,
        }
    }
}
