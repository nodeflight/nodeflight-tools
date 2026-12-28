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

//! Conversions between the types of the features and those of the protocol.

use std::collections::BTreeMap;

use nf_core::diagnostic::Severity;
use nf_core::{LineIndex, Span, Utf16Position};
use tower_lsp::lsp_types as lsp;

use crate::language::complete::{Completion, CompletionKind};
use crate::language::diagnostics::Finding;
use crate::language::document::{Document, span};
use crate::language::hint::{Hint, Side};
use crate::language::outline::Item;
use crate::language::path;
use crate::language::tokens::{WordKind, WordToken};

/// Source of the diagnostics.
const SOURCE: &str = "nflsp";

/// Returns the absolute path of a `file:` URI; `None` for another scheme or a
/// path that is not valid UTF-8.
pub fn to_path(uri: &lsp::Url) -> Option<String> {
    if uri.scheme() != "file" {
        return None;
    }
    let path = uri
        .to_file_path()
        .ok()?
        .into_os_string()
        .into_string()
        .ok()?;
    let path = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path
    };
    Some(path::normalize(&path))
}

pub fn to_uri(path: &str) -> Option<lsp::Url> {
    lsp::Url::from_file_path(path).ok()
}

fn number(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// Converts offsets of a document to positions. Offsets in ascending order on
/// one line need one pass over the line.
pub struct Positions<'d> {
    bytes: &'d [u8],
    lines: LineIndex<'d>,
    last: (usize, Utf16Position),
}

impl<'d> Positions<'d> {
    pub fn new(document: &'d Document) -> Self {
        Self {
            bytes: document.bytes(),
            lines: document.lines(),
            last: (0, Utf16Position::default()),
        }
    }

    pub fn position(&mut self, offset: usize) -> lsp::Position {
        let (start, mut position) = self.last;
        let between = self.bytes.get(start..offset);
        let between = between.and_then(|bytes| std::str::from_utf8(bytes).ok());
        match between.filter(|text| !text.contains('\n')) {
            Some(text) => position.column += text.encode_utf16().count(),
            None => position = self.lines.utf16_position(offset),
        }
        self.last = (offset, position);
        lsp::Position::new(number(position.line), number(position.column))
    }

    pub fn range(&mut self, span: Span) -> lsp::Range {
        let start = self.position(span.start);
        lsp::Range::new(start, self.position(span.end))
    }
}

/// Returns the offset of a position; a position outside of the text gives the
/// nearest one in it.
pub fn offset(lines: &LineIndex<'_>, position: lsp::Position) -> usize {
    let index = |value: u32| usize::try_from(value).unwrap_or(usize::MAX);
    lines.utf16_offset(Utf16Position {
        line: index(position.line),
        column: index(position.character),
    })
}

pub fn to_span(lines: &LineIndex<'_>, range: lsp::Range) -> Span {
    let (start, end) = (offset(lines, range.start), offset(lines, range.end));
    span(start.min(end), start.max(end))
}

/// Applies the changes of a notification in their order.
pub fn changed(mut text: String, changes: Vec<lsp::TextDocumentContentChangeEvent>) -> String {
    for change in changes {
        match change.range {
            None => text = change.text,
            Some(range) => {
                let span = to_span(&LineIndex::new(text.as_bytes()), range);
                text.replace_range(span.start..span.end, &change.text);
            }
        }
    }
    text
}

pub fn diagnostics(document: Option<&Document>, findings: &[Finding]) -> Vec<lsp::Diagnostic> {
    let mut positions = document.map(Positions::new);
    let diagnostic = |finding: &Finding| lsp::Diagnostic {
        range: positions
            .as_mut()
            .map_or_else(lsp::Range::default, |p| p.range(finding.span)),
        severity: Some(match finding.severity {
            Severity::Error => lsp::DiagnosticSeverity::ERROR,
            Severity::Warning => lsp::DiagnosticSeverity::WARNING,
            Severity::Info => lsp::DiagnosticSeverity::INFORMATION,
        }),
        code: Some(lsp::NumberOrString::String(finding.code.to_owned())),
        source: Some(SOURCE.to_owned()),
        message: finding.headline.clone(),
        ..lsp::Diagnostic::default()
    };
    findings.iter().map(diagnostic).collect()
}

fn markdown(value: String) -> lsp::MarkupContent {
    lsp::MarkupContent {
        kind: lsp::MarkupKind::Markdown,
        value,
    }
}

pub fn hover(document: &Document, hover: crate::language::hover::Hover) -> lsp::Hover {
    lsp::Hover {
        contents: lsp::HoverContents::Markup(markdown(hover.text)),
        range: Some(Positions::new(document).range(hover.span)),
    }
}

pub fn completion(positions: &mut Positions<'_>, item: Completion) -> lsp::CompletionItem {
    let kind = match item.kind {
        CompletionKind::Keyword => lsp::CompletionItemKind::KEYWORD,
        CompletionKind::Property => lsp::CompletionItemKind::PROPERTY,
        CompletionKind::Word => lsp::CompletionItemKind::VALUE,
        CompletionKind::Module => lsp::CompletionItemKind::CLASS,
        CompletionKind::Name => lsp::CompletionItemKind::VARIABLE,
        CompletionKind::Output => lsp::CompletionItemKind::FIELD,
        CompletionKind::Hardware => lsp::CompletionItemKind::CONSTANT,
        CompletionKind::Quantity => lsp::CompletionItemKind::UNIT,
        CompletionKind::File => lsp::CompletionItemKind::FILE,
    };
    let documentation = Some(item.documentation).filter(|text| !text.is_empty());
    lsp::CompletionItem {
        label: item.label,
        kind: Some(kind),
        detail: Some(item.detail),
        documentation: documentation.map(|t| lsp::Documentation::MarkupContent(markdown(t))),
        filter_text: Some(item.filter),
        text_edit: Some(lsp::CompletionTextEdit::Edit(lsp::TextEdit {
            range: positions.range(item.edit.span),
            new_text: item.edit.text,
        })),
        ..lsp::CompletionItem::default()
    }
}

pub fn text_edits(
    document: &Document,
    edits: Vec<crate::language::edit::TextEdit>,
) -> Vec<lsp::TextEdit> {
    let mut positions = Positions::new(document);
    let edits = edits.into_iter();
    edits
        .map(|edit| lsp::TextEdit {
            range: positions.range(edit.span),
            new_text: edit.text,
        })
        .collect()
}

pub fn hint(positions: &mut Positions<'_>, hint: Hint) -> lsp::InlayHint {
    lsp::InlayHint {
        position: positions.position(hint.offset),
        label: lsp::InlayHintLabel::String(hint.label),
        kind: Some(match hint.side {
            Side::Before => lsp::InlayHintKind::PARAMETER,
            Side::After => lsp::InlayHintKind::TYPE,
        }),
        text_edits: None,
        tooltip: None,
        padding_left: Some(hint.side == Side::After),
        padding_right: Some(hint.side == Side::Before),
        data: None,
    }
}

/// Types of the semantic tokens; a token holds the index of its type.
pub const TOKEN_TYPES: [lsp::SemanticTokenType; 12] = [
    lsp::SemanticTokenType::COMMENT,
    lsp::SemanticTokenType::KEYWORD,
    lsp::SemanticTokenType::NUMBER,
    lsp::SemanticTokenType::STRING,
    lsp::SemanticTokenType::ENUM_MEMBER,
    lsp::SemanticTokenType::PROPERTY,
    lsp::SemanticTokenType::TYPE,
    lsp::SemanticTokenType::VARIABLE,
    lsp::SemanticTokenType::PARAMETER,
    lsp::SemanticTokenType::EVENT,
    lsp::SemanticTokenType::INTERFACE,
    lsp::SemanticTokenType::NAMESPACE,
];

/// Modifiers of the semantic tokens, by bit.
pub const TOKEN_MODIFIERS: [lsp::SemanticTokenModifier; 1] =
    [lsp::SemanticTokenModifier::DEFINITION];

fn token_type(kind: WordKind) -> u32 {
    match kind {
        WordKind::Comment => 0,
        WordKind::Keyword => 1,
        WordKind::Number => 2,
        WordKind::String => 3,
        WordKind::Constant => 4,
        WordKind::Property => 5,
        WordKind::Type => 6,
        WordKind::Block => 7,
        WordKind::Param => 8,
        WordKind::Schedule => 9,
        WordKind::Peripheral => 10,
        WordKind::File => 11,
    }
}

pub fn tokens(document: &Document, words: &[WordToken]) -> Vec<lsp::SemanticToken> {
    let mut positions = Positions::new(document);
    let mut last = lsp::Position::default();
    let token = |word: &WordToken| {
        let range = positions.range(word.span);
        let delta_line = range.start.line - last.line;
        let base = if delta_line == 0 { last.character } else { 0 };
        last = range.start;
        lsp::SemanticToken {
            delta_line,
            delta_start: range.start.character - base,
            length: range.end.character - range.start.character,
            token_type: token_type(word.kind),
            token_modifiers_bitset: u32::from(word.is_definition),
        }
    };
    words.iter().map(token).collect()
}

/// Converts the items of a file and those in them.
pub fn symbols(document: &Document, items: Vec<Item>) -> Vec<lsp::DocumentSymbol> {
    let mut positions = Positions::new(document);
    items
        .into_iter()
        .map(|item| symbol(&mut positions, item))
        .collect()
}

// The field `deprecated` has no default, and its type requires a value.
#[allow(deprecated)]
fn symbol(positions: &mut Positions<'_>, item: Item) -> lsp::DocumentSymbol {
    let kind = match item.kind.as_str() {
        "module" | "begin" | "family" | "chip" => lsp::SymbolKind::MODULE,
        "block" | "label" | "mod" => lsp::SymbolKind::OBJECT,
        "param" | "var" | "value" | "arg" => lsp::SymbolKind::VARIABLE,
        "schedule" | "sch" => lsp::SymbolKind::EVENT,
        "inport" | "outport" | "input" | "output" | "tag" => lsp::SymbolKind::FIELD,
        "peripheral" | "per" => lsp::SymbolKind::INTERFACE,
        "graph" | "library" | "inc" | "top" | "hardware" | "variables" => lsp::SymbolKind::FILE,
        _ => lsp::SymbolKind::PROPERTY,
    };
    let range = positions.range(item.span);
    let selection_range = positions.range(item.name_span);
    let children = item.items.into_iter();
    let children: Vec<_> = children.map(|item| symbol(positions, item)).collect();
    lsp::DocumentSymbol {
        // An empty name is an error of the protocol.
        name: if item.name.is_empty() {
            item.kind.clone()
        } else {
            item.name
        },
        detail: Some(item.kind),
        kind,
        tags: None,
        deprecated: None,
        range,
        selection_range,
        children: (!children.is_empty()).then_some(children),
    }
}

/// Edits of several files. Those of open documents name the version that they
/// apply to, so that the client can refuse them after a change.
pub fn workspace_edit(
    files: Vec<(lsp::Url, Option<i32>, Vec<lsp::TextEdit>)>,
    has_versions: bool,
) -> lsp::WorkspaceEdit {
    if !has_versions {
        let changes: BTreeMap<_, _> = files.into_iter().map(|(uri, _, e)| (uri, e)).collect();
        return lsp::WorkspaceEdit::new(changes.into_iter().collect());
    }
    let edit = |(uri, version, edits): (_, _, Vec<lsp::TextEdit>)| lsp::TextDocumentEdit {
        text_document: lsp::OptionalVersionedTextDocumentIdentifier { uri, version },
        edits: edits.into_iter().map(lsp::OneOf::Left).collect(),
    };
    let edits = files.into_iter().map(edit).collect();
    lsp::WorkspaceEdit {
        document_changes: Some(lsp::DocumentChanges::Edits(edits)),
        ..lsp::WorkspaceEdit::default()
    }
}

#[cfg(test)]
mod tests {
    use tower_lsp::lsp_types as lsp;

    use super::{changed, symbols, to_path, to_uri};
    use crate::language::document::Document;
    use crate::language::outline::outline;

    #[test]
    fn labels_have_the_kinds_of_blocks_and_ports() {
        let text = "nodeflight-graph version=1\nlabel l from=\"a.out\" { at 0 0; tag t { at 0 0; }; }\nblock a module=m { at 0 0; }\n";
        let document = Document::new("/w/g.nfgraph", text.into());
        let found = symbols(&document, outline(&document));
        let [label, block] = &found[..] else {
            panic!("{found:?}");
        };
        assert_eq!(label.kind, block.kind);
        let tags = label.children.as_ref().expect("label has a tag");
        assert_eq!(
            (tags[0].name.as_str(), tags[0].kind),
            ("t", lsp::SymbolKind::FIELD)
        );
    }

    #[test]
    fn changes_count_utf16_units() {
        let change = |start: (u32, u32), end: (u32, u32), text: &str| {
            let position = |(line, column)| lsp::Position::new(line, column);
            lsp::TextDocumentContentChangeEvent {
                range: Some(lsp::Range::new(position(start), position(end))),
                range_length: None,
                text: text.to_owned(),
            }
        };
        let text = "a\n𝄞b\n".to_owned();
        let changes = [
            change((1, 2), (1, 3), "ä𝄞"),
            change((1, 5), (1, 5), "c"),
            change((9, 9), (0, 1), "!"),
        ];
        assert_eq!(changed(text, changes[..2].to_vec()), "a\n𝄞ä𝄞c\n");
        assert_eq!(changed("a\nb".to_owned(), changes[2..].to_vec()), "a!");
    }

    #[test]
    fn paths_and_uris_convert_both_ways() {
        let uri = lsp::Url::parse("file:///w/a%20b/%C3%A4.nfnet").expect("URI is valid");
        assert_eq!(to_path(&uri).as_deref(), Some("/w/a b/ä.nfnet"));
        assert_eq!(to_uri("/w/a b/ä.nfnet"), Some(uri));
        let other = lsp::Url::parse("untitled:Untitled-1").expect("URI is valid");
        assert_eq!(to_path(&other), None);
    }
}
