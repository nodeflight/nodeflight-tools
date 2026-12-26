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

//! Lines and words of a netlist, split as the loader does.

use nf_kdl::Span;

use super::fault::{Fault, FaultKind};
use super::{MAX_LINE_BYTES, MAX_WORDS};

/// Text of a netlist with its lines. The spans of the lines cover the text
/// without gaps, and the text between two words of a line is spaces, so
/// nothing of the source is lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Netlist {
    source: Vec<u8>,
    lines: Vec<Line>,
}

/// Line of a netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Range of the line, its newline included.
    pub span: Span,
    pub content: Content,
    /// Error that keeps the loader from splitting the line into words;
    /// applies to comments and blank lines as well. `content` holds what the
    /// line has nevertheless.
    pub fault: Option<Fault>,
}

/// Meaning of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Blank,
    Comment(Comment),
    Statement(Statement),
}

/// Line whose first word starts with `#`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub marker: Word,
    pub words: Vec<Word>,
}

/// Line that the loader executes, valid or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    /// Word that names the instruction.
    pub name: Word,
    pub arguments: Vec<Word>,
}

/// Word of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    /// Text of the word without its quotes. A byte outside ASCII, which is an
    /// error, is replaced where it is not part of valid UTF-8.
    pub value: String,
    /// Range of the word, its quotes included.
    pub span: Span,
}

impl Word {
    /// Builds an error at the word, with the text of the word.
    pub(super) fn fault(&self, kind: impl FnOnce(String) -> FaultKind) -> Fault {
        Fault {
            kind: kind(self.value.clone()),
            span: self.span,
        }
    }
}

impl Comment {
    /// Returns the words of an annotation, a comment that starts with the
    /// word `#@`; `None` for another comment.
    pub fn annotation(&self) -> Option<&[Word]> {
        (self.marker.value == "#@").then_some(self.words.as_slice())
    }
}

impl Statement {
    /// Returns every word of the line.
    pub fn words(&self) -> impl Iterator<Item = &Word> {
        std::iter::once(&self.name).chain(&self.arguments)
    }
}

impl Netlist {
    /// Parses a file. Every line is parsed, also after an error.
    pub fn parse(source: impl Into<Vec<u8>>) -> Self {
        let source = source.into();
        let mut lines = Vec::new();
        let mut start = 0;
        for text in source.split_inclusive(|byte| *byte == b'\n') {
            lines.push(Line::parse(text, start));
            start += text.len();
        }
        Self { source, lines }
    }

    /// Returns the bytes of the file.
    pub fn source(&self) -> &[u8] {
        &self.source
    }

    /// Returns the lines in their order.
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Returns the lines that are neither blank nor comments.
    pub fn statements(&self) -> impl Iterator<Item = &Statement> {
        self.lines.iter().filter_map(|line| match &line.content {
            Content::Statement(statement) => Some(statement),
            Content::Blank | Content::Comment(_) => None,
        })
    }

    /// Returns the canonical stream of the file, the input of the config
    /// digest: per statement its words, joined by a space, and a newline.
    pub fn canonical_stream(&self) -> String {
        let mut stream = String::new();
        for statement in self.statements() {
            for (index, word) in statement.words().enumerate() {
                if index > 0 {
                    stream.push(' ');
                }
                stream.push_str(&word.value);
            }
            stream.push('\n');
        }
        stream
    }
}

impl Line {
    /// Parses `text`, a line with its newline, which starts at the offset
    /// `start` of the file.
    pub(super) fn parse(text: &[u8], start: usize) -> Self {
        let mut words = split(text, start);
        let fault = fault(text, start, &words);
        let content = if words.is_empty() {
            Content::Blank
        } else {
            let first = words.remove(0);
            if first.value.starts_with('#') {
                Content::Comment(Comment {
                    marker: first,
                    words,
                })
            } else {
                Content::Statement(Statement {
                    name: first,
                    arguments: words,
                })
            }
        };
        let end = start + text.len();
        Self {
            span: Span { start, end },
            content,
            fault,
        }
    }
}

/// Splits a line as `strops_split_argv()` of `nodeflight-fw` does, without
/// the limit of the number of words.
///
/// Only a space separates words. A `"` anywhere opens or closes a quoted part
/// and is dropped; without a closing quote, the quoted part includes the
/// newline. The line reader of the loader drops NUL bytes.
fn split(text: &[u8], start: usize) -> Vec<Word> {
    let mut bytes = text
        .iter()
        .enumerate()
        .map(|(at, byte)| (start + at, *byte))
        .filter(|(_, byte)| *byte != 0)
        .peekable();
    let mut words = Vec::new();
    loop {
        while bytes.next_if(|(_, byte)| *byte == b' ').is_some() {}
        let Some((first, _)) = bytes.next_if(|(_, byte)| *byte != b'\n') else {
            return words;
        };
        let mut value = Vec::new();
        let mut quoted = false;
        let mut end = first;
        let mut next = Some((first, text[first - start]));
        while let Some((at, byte)) = next {
            end = at + 1;
            if byte == b'"' {
                quoted = !quoted;
            } else {
                value.push(byte);
            }
            next = bytes.next_if(|(_, byte)| quoted || !matches!(byte, b' ' | b'\n'));
        }
        words.push(Word {
            value: String::from_utf8_lossy(&value).into_owned(),
            span: Span { start: first, end },
        });
    }
}

/// Returns the first error of the reader of the lines.
fn fault(text: &[u8], start: usize, words: &[Word]) -> Option<Fault> {
    let at = |kind, offset| Fault {
        kind,
        span: Span {
            start: start + offset,
            end: start + offset + 1,
        },
    };
    if let Some(offset) = text.iter().position(|byte| !byte.is_ascii()) {
        return Some(at(FaultKind::NonAscii(text[offset]), offset));
    }
    // The loader reads until its buffer is full, dropping NUL bytes, and then
    // accepts only a newline or the end of the file: a NUL there is an error.
    let kept = text.iter().enumerate().filter(|(_, byte)| **byte != 0);
    if let Some((last, byte)) = kept.take(MAX_LINE_BYTES).last()
        && *byte != b'\n'
        && let Some(next) = text.get(last + 1)
        && *next != b'\n'
        && text[..=last].iter().filter(|byte| **byte != 0).count() == MAX_LINE_BYTES
    {
        return Some(at(FaultKind::LineTooLong, last + 1));
    }
    words.get(MAX_WORDS).map(|word| Fault {
        kind: FaultKind::TooManyWords,
        span: word.span,
    })
}
