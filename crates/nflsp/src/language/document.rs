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

//! Files with their parsed content.

use std::sync::OnceLock;

use nf_core::format::{FileKind, Format};
use nf_core::netlist::{Netlist, SourceFile};
use nf_core::{LineIndex, Span};
use nf_kdl::{Node, Parsed, Spanned, Token, Value};

/// Builds a range of bytes.
pub fn span(start: usize, end: usize) -> Span {
    Span { start, end }
}

/// Text of a file at one time. Every form of the text is parsed once, when it
/// is first needed.
#[derive(Debug)]
pub struct Document {
    path: String,
    bytes: Vec<u8>,
    tree: OnceLock<Parsed>,
    tokens: OnceLock<Vec<Token>>,
    netlist: OnceLock<Netlist>,
}

impl Document {
    /// Builds a document from the path and the bytes of a file.
    pub fn new(path: &str, bytes: Vec<u8>) -> Self {
        Self {
            path: path.to_owned(),
            bytes,
            tree: OnceLock::new(),
            tokens: OnceLock::new(),
            netlist: OnceLock::new(),
        }
    }

    /// Returns the absolute path.
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Returns the text; empty when the file is not valid UTF-8.
    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes).unwrap_or_default()
    }

    /// Returns the part of the text in `span`.
    pub fn slice(&self, span: Span) -> &str {
        self.text().get(span.start..span.end).unwrap_or_default()
    }

    /// Returns the kind that the suffix names.
    pub fn kind(&self) -> Option<FileKind> {
        FileKind::of_path(&self.path)
    }

    /// Returns the format of a KDL file.
    pub fn format(&self) -> Option<Format> {
        match self.kind()? {
            FileKind::Kdl(format) => Some(format),
            FileKind::Netlist => None,
        }
    }

    pub fn lines(&self) -> LineIndex<'_> {
        LineIndex::new(&self.bytes)
    }

    /// Returns the file for the functions of `nf-core`.
    pub fn source(&self) -> SourceFile {
        SourceFile {
            name: self.path.clone(),
            bytes: self.bytes.clone(),
        }
    }

    /// Returns the KDL nodes, without those that an error hides.
    pub fn nodes(&self) -> &[Node] {
        self.parsed().document.nodes()
    }

    /// Returns whether the text is valid UTF-8 in the KDL subset.
    pub fn has_valid_syntax(&self) -> bool {
        nf_kdl::decode(&self.bytes).is_ok() && self.parsed().errors.is_empty()
    }

    fn parsed(&self) -> &Parsed {
        self.tree.get_or_init(|| nf_kdl::parse(self.text()))
    }

    /// Returns the KDL tokens, which cover the text.
    pub fn tokens(&self) -> &[Token] {
        self.tokens.get_or_init(|| nf_kdl::lex(self.text()).0)
    }

    /// Returns the lines of a netlist.
    pub fn netlist(&self) -> &Netlist {
        self.netlist
            .get_or_init(|| Netlist::parse(self.bytes.clone()))
    }

    /// Returns the content of a string or a word with its place, without
    /// quotes. An escape sequence in the string has no place of its own, and
    /// such a string gives `None`.
    pub fn string(&self, value: &Spanned<Value>) -> Option<(String, Span)> {
        let text = value.value.as_text()?.into_owned();
        self.inner(&text, value.span?).map(|span| (text, span))
    }

    /// Returns the place of `text` in `whole`, without the quotes around it.
    pub fn inner(&self, text: &str, whole: Span) -> Option<Span> {
        if self.bytes.get(whole.start..whole.end)? == text.as_bytes() {
            return Some(whole);
        }
        let inner = whole.start + 1..whole.end.checked_sub(1)?;
        let is_plain = self.bytes.get(inner.clone())? == text.as_bytes();
        is_plain.then(|| span(inner.start, inner.end))
    }
}
