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

//! Text that fits a position, also in an incomplete line.

mod descriptions;
mod kdl;
mod netlist;
mod place;

use nf_core::Span;
use nf_core::format::FileKind;
use nf_kdl::{Text, Value};

use super::edit::TextEdit;
use super::snapshot::Snapshot;

/// Suggested text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub label: String,
    pub kind: CompletionKind,
    /// Facts in one line.
    pub detail: String,
    /// Description in Markdown; empty without one.
    pub documentation: String,
    /// Replaces the word at the position.
    pub edit: TextEdit,
    /// Text that the word at the position is compared with.
    pub filter: String,
}

/// Kind of a suggestion, for its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionKind {
    /// Instruction or node.
    Keyword,
    /// Key of a property.
    Property,
    /// Word of a fixed set.
    Word,
    Module,
    /// Block, param, schedule, port, tag of a peripheral or a label, or parameter.
    Name,
    /// Output of a block.
    Output,
    /// Peripheral, pin or DMA channel of the target.
    Hardware,
    Quantity,
    File,
}

/// Returns the texts that fit at `offset`, each once. The client selects those
/// that match the word that is there.
pub fn complete(snapshot: &Snapshot, path: &str, offset: usize) -> Vec<Completion> {
    let Ok(document) = snapshot.document(path) else {
        return Vec::new();
    };
    match document.kind() {
        Some(FileKind::Netlist) => netlist::complete(snapshot, &document, offset),
        Some(FileKind::Kdl(format)) => kdl::complete(snapshot, &document, format, offset),
        None => Vec::new(),
    }
}

/// Form of a suggested text in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    /// As it is.
    Plain,
    /// KDL string, quoted where the text is not a word.
    Bare,
    /// KDL string that the canonical form quotes.
    Quoted,
    /// Key of a KDL property, with its `=`.
    Key,
}

/// Suggestions for one position.
struct Suggestions {
    /// Word at the position.
    span: Span,
    /// Whether the word starts with a quote.
    is_quoted: bool,
    items: Vec<Completion>,
}

impl Suggestions {
    fn new(span: Span, is_quoted: bool) -> Self {
        Self {
            span,
            is_quoted,
            items: Vec::new(),
        }
    }

    fn add(&mut self, form: Form, kind: CompletionKind, label: &str, detail: &str) {
        self.add_with(form, kind, label, detail, "");
    }

    fn add_with(
        &mut self,
        form: Form,
        kind: CompletionKind,
        label: &str,
        detail: &str,
        documentation: &str,
    ) {
        if self.items.iter().any(|item| item.label == label) {
            return;
        }
        let quoted = || Value::Text(Text::quoted(label)).to_string();
        let text = match form {
            Form::Plain => label.to_owned(),
            Form::Bare if !self.is_quoted => Value::Text(Text::bare(label)).to_string(),
            Form::Bare | Form::Quoted => quoted(),
            Form::Key => format!("{label}="),
        };
        let filter = if self.is_quoted { &text } else { label };
        self.items.push(Completion {
            label: label.to_owned(),
            kind,
            detail: detail.to_owned(),
            documentation: documentation.to_owned(),
            filter: filter.to_owned(),
            edit: TextEdit {
                span: self.span,
                text,
            },
        });
    }
}
