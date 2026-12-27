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

//! Fields of a CSV file.

use std::io::{self, BufRead, Bytes};
use std::iter::Peekable;

use super::read::Position;

/// Field with the place where it starts.
pub(super) struct Field {
    pub(super) position: Position,
    /// Bytes without the quotes around them.
    pub(super) content: Vec<u8>,
}

/// Reads the rows of a file. A row ends at LF, CR or CR LF outside of quotes.
///
/// Quotes count at the start of a field. Two quotes inside of them stand for
/// one. Text after the closing quote belongs to the field, and the end of the
/// file closes a quote.
#[derive(Debug)]
pub(super) struct Rows<R: BufRead> {
    input: Peekable<Bytes<R>>,
    /// Position of the next byte.
    position: Position,
    /// The last byte was CR, so LF ends the same line.
    is_after_cr: bool,
}

/// Part of a field.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Start,
    Plain,
    Quoted,
    /// After a quote inside of quotes: the closing one, or the first of two.
    Closed,
}

impl<R: BufRead> Rows<R> {
    pub(super) fn new(input: R) -> Self {
        Self {
            input: input.bytes().peekable(),
            position: Position { line: 1, column: 1 },
            is_after_cr: false,
        }
    }

    /// Reads a row; `None` at the end of the file. An empty line has no fields.
    pub(super) fn row(&mut self) -> io::Result<Option<Vec<Field>>> {
        let mut fields = Vec::new();
        let mut field = self.field();
        let mut part = Part::Start;
        let mut is_empty = true;
        while let Some(byte) = self.byte()? {
            if matches!(byte, b'\n' | b'\r') && part != Part::Quoted {
                if byte == b'\r' && matches!(self.input.peek(), Some(Ok(b'\n'))) {
                    self.byte()?;
                }
                if !is_empty {
                    fields.push(field);
                }
                return Ok(Some(fields));
            }
            is_empty = false;
            part = match (part, byte) {
                (Part::Start | Part::Plain | Part::Closed, b',') => {
                    fields.push(std::mem::replace(&mut field, self.field()));
                    Part::Start
                }
                (Part::Start, b'"') => Part::Quoted,
                (Part::Quoted, b'"') => Part::Closed,
                (Part::Quoted, _) | (Part::Closed, b'"') => {
                    field.content.push(byte);
                    Part::Quoted
                }
                (Part::Start | Part::Plain | Part::Closed, _) => {
                    field.content.push(byte);
                    Part::Plain
                }
            };
        }
        if is_empty {
            return Ok(None);
        }
        fields.push(field);
        Ok(Some(fields))
    }

    fn field(&self) -> Field {
        Field {
            position: self.position,
            content: Vec::new(),
        }
    }

    fn byte(&mut self) -> io::Result<Option<u8>> {
        let byte = self.input.next().transpose()?;
        match byte {
            Some(b'\n') if self.is_after_cr => {}
            Some(b'\n' | b'\r') => {
                self.position.line += 1;
                self.position.column = 1;
            }
            // Columns count characters: the other bytes of one do not count.
            Some(0x80..=0xbf) | None => {}
            Some(_) => self.position.column += 1,
        }
        self.is_after_cr = byte == Some(b'\r');
        Ok(byte)
    }
}

#[cfg(test)]
mod tests {
    use super::Rows;

    /// Returns the fields of each row, with their positions.
    fn rows(text: &str) -> Vec<Vec<String>> {
        let mut rows = Rows::new(text.as_bytes());
        let mut result = Vec::new();
        while let Some(row) = rows.row().expect("text is readable") {
            let fields = row.into_iter().map(|field| {
                let content = String::from_utf8(field.content).expect("text is UTF-8");
                format!(
                    "{}:{} {content}",
                    field.position.line, field.position.column
                )
            });
            result.push(fields.collect());
        }
        result
    }

    #[test]
    fn rows_have_the_fields_of_csv() {
        for (text, expected) in [
            ("", &[][..]),
            ("a", &[&["1:1 a"][..]]),
            ("a,", &[&["1:1 a", "1:3 "]]),
            (",a\n", &[&["1:1 ", "1:2 a"]]),
            ("a\n\nb\n", &[&["1:1 a"], &[], &["3:1 b"]]),
            (
                "a\r\nb\rc\n\rd",
                &[&["1:1 a"], &["2:1 b"], &["3:1 c"], &[], &["5:1 d"]],
            ),
            ("é,b", &[&["1:1 é", "1:3 b"]]),
            ("\"a,\"\"b\",c", &[&["1:1 a,\"b", "1:9 c"]]),
            ("\"a\r\nb\",c\nd", &[&["1:1 a\r\nb", "2:4 c"], &["3:1 d"]]),
            ("a\"b\",\"c\"d,\"\"", &[&["1:1 a\"b\"", "1:6 cd", "1:11 "]]),
            ("\"a\n", &[&["1:1 a\n"]]),
        ] {
            assert_eq!(rows(text), expected, "{text:?}");
        }
    }
}
