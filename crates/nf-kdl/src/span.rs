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

/// Line and column, both counted from 0. A column is one UTF-16 code unit, as
/// editors count them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Utf16Position {
    pub line: usize,
    pub column: usize,
}

/// Start offsets of the lines of a source, to convert between offsets and
/// positions.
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

    /// Returns the offset of `position`. A position after the end of its line
    /// gives the end of the line, before its newline, and one after the last
    /// line the end of the source.
    pub fn offset(&self, position: Position) -> usize {
        let line = position.line.saturating_sub(1);
        self.advance(line, position.column.saturating_sub(1), |_| 1)
    }

    /// Returns the position of the byte `offset` in UTF-16 code units. An
    /// offset inside a character gives the position of the character.
    pub fn utf16_position(&self, offset: usize) -> Utf16Position {
        let offset = offset.min(self.source.len());
        let line = self.starts.partition_point(|start| *start <= offset) - 1;
        let mut at = self.starts[line];
        let mut column = 0;
        while at < offset {
            let len = self.character_len(at);
            if at + len > offset {
                break;
            }
            column += utf16_len(len);
            at += len;
        }
        Utf16Position { line, column }
    }

    /// Returns the offset of a position in UTF-16 code units, with the limits
    /// of [`offset`](Self::offset). A position inside a character gives the
    /// start of the character.
    pub fn utf16_offset(&self, position: Utf16Position) -> usize {
        self.advance(position.line, position.column, utf16_len)
    }

    /// Returns the offset that is `columns` after the start of a line, counted
    /// from 0. `width` gives the columns of a character by its length in bytes.
    fn advance(&self, line: usize, columns: usize, width: impl Fn(usize) -> usize) -> usize {
        let Some(start) = self.starts.get(line) else {
            return self.source.len();
        };
        let end = self.line_end(line);
        let mut at = *start;
        let mut left = columns;
        while at < end {
            let len = self.character_len(at);
            let width = width(len);
            if width > left {
                break;
            }
            left -= width;
            at += len;
        }
        at
    }

    /// Returns the end of a line without its newline.
    fn line_end(&self, line: usize) -> usize {
        let Some(next) = self.starts.get(line + 1) else {
            return self.source.len();
        };
        let start = self.starts[line];
        let end = next - 1;
        let has_return = end > start && self.source[end - 1] == b'\r';
        end - usize::from(has_return)
    }

    /// Returns the length of the character at `at`; a byte that is not part
    /// of valid UTF-8 counts with the continuation bytes after it.
    fn character_len(&self, at: usize) -> usize {
        let rest = &self.source[at + 1..];
        1 + rest.iter().take_while(|b| **b & 0xc0 == 0x80).count()
    }
}

/// Returns the UTF-16 code units of a character with `len` bytes in UTF-8.
fn utf16_len(len: usize) -> usize {
    if len > 3 { 2 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::{LineIndex, Position, Utf16Position};

    const TEXT: &str = "a\r\nä𝄞b\n\n𝄞";

    #[test]
    fn offsets_and_positions_convert_both_ways() {
        let lines = LineIndex::new(TEXT.as_bytes());
        for (offset, line, character, unit) in [
            (0, 0, 0, 0),
            (1, 0, 1, 1),
            (3, 1, 0, 0),
            (5, 1, 1, 1),
            (9, 1, 2, 3),
            (10, 1, 3, 4),
            (11, 2, 0, 0),
            (12, 3, 0, 0),
            (16, 3, 1, 2),
        ] {
            let position = Position {
                line: line + 1,
                column: character + 1,
            };
            assert_eq!(lines.position(offset), position, "{offset}");
            assert_eq!(lines.offset(position), offset, "{offset}");
            let position = Utf16Position { line, column: unit };
            assert_eq!(lines.utf16_position(offset), position, "{offset}");
            assert_eq!(lines.utf16_offset(position), offset, "{offset}");
        }
    }

    #[test]
    fn positions_outside_the_text_are_limited() {
        let lines = LineIndex::new(TEXT.as_bytes());
        for (line, column, offset) in [
            // Before the carriage return.
            (0, 9, 1),
            // Inside the surrogate pair.
            (1, 2, 5),
            (1, 9, 10),
            (2, 1, 11),
            (3, 9, 16),
            (4, 0, 16),
            (usize::MAX, usize::MAX, 16),
        ] {
            let position = Utf16Position { line, column };
            assert_eq!(lines.utf16_offset(position), offset, "{position:?}");
        }
        assert_eq!(lines.offset(Position { line: 0, column: 0 }), 0);
        assert_eq!(lines.utf16_position(7), lines.utf16_position(5));
        assert_eq!(lines.utf16_position(99), lines.utf16_position(16));
        // Every byte of invalid UTF-8 has a position.
        let lines = LineIndex::new(b"\xff\x80\xc3\n\xf0");
        for offset in 0..6 {
            lines.utf16_offset(lines.utf16_position(offset));
        }
    }
}
