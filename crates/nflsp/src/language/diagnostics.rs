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

//! Findings of the open documents, those that `nfutil check` reports.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::Span;
use nf_core::catalog::read_board;
use nf_core::diagnostic::{Diagnostic, Severity};
use nf_core::format::{FileKind, Format};
use nf_core::model;
use nf_kdl::{Token, TokenKind};

use super::document::{Document, span};
use super::snapshot::Snapshot;

/// Finding in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub span: Span,
    pub severity: Severity,
    pub code: &'static str,
    pub headline: String,
}

/// Checks everything that the open documents are a part of: their projects,
/// loads and catalogs. Returns the findings by file, also of files that are
/// not open.
pub fn check(snapshot: &Snapshot) -> BTreeMap<String, Vec<Finding>> {
    let mut found = BTreeSet::new();
    for document in snapshot.open_documents() {
        collect(snapshot, document, &mut found);
    }
    let mut files: BTreeMap<String, Vec<Finding>> = BTreeMap::new();
    for diagnostic in found {
        let place = snapshot
            .document(&diagnostic.path)
            .map_or(span(0, 0), |document| place(&document, &diagnostic));
        files.entry(diagnostic.path).or_default().push(Finding {
            span: place,
            severity: diagnostic.severity,
            code: diagnostic.code,
            headline: diagnostic.headline,
        });
    }
    files
}

fn collect(snapshot: &Snapshot, document: &Document, found: &mut BTreeSet<Diagnostic>) {
    let path = document.path();
    let format = match document.kind() {
        None => return,
        Some(FileKind::Netlist) => {
            found.extend(snapshot.load_of(path).diagnostics().iter().cloned());
            if let Some(catalog) = snapshot.catalog_of(path) {
                found.extend(catalog.findings().iter().cloned());
            }
            return;
        }
        Some(FileKind::Kdl(format)) => format,
    };
    match format {
        Format::Project => {
            found.extend(snapshot.analysis(path).diagnostics().iter().cloned());
        }
        Format::Library | Format::Graph | Format::Hardware | Format::Variables => {
            for project in snapshot.projects_of(path).iter() {
                let analysis = snapshot.analysis(&project.path);
                found.extend(analysis.diagnostics().iter().cloned());
            }
            for scenario in snapshot.scenarios_of(path).iter() {
                found.extend(
                    snapshot
                        .scenario_diagnostics(&scenario.path)
                        .iter()
                        .cloned(),
                );
            }
        }
        Format::Scenario => found.extend(snapshot.scenario_diagnostics(path).iter().cloned()),
        Format::Board => {
            found.extend(read_board(&document.source()).err().unwrap_or_default());
        }
        _ => {}
    }
    let catalog = snapshot
        .catalog_of(path)
        .filter(|catalog| catalog.paths().any(|other| other == path));
    match catalog {
        Some(catalog) => found.extend(catalog.findings().iter().cloned()),
        // The rules within the file hold also when an error of another file
        // hides the rest.
        None if format != Format::Board => {
            found.extend(model::check(&document.source(), format));
        }
        None => {}
    }
}

/// Returns the word at the position of a diagnostic, which has a start only.
fn place(document: &Document, diagnostic: &Diagnostic) -> Span {
    let offset = document.lines().offset(diagnostic.position);
    match document.kind() {
        Some(FileKind::Netlist) => netlist_place(document, offset),
        _ => kdl_place(document, offset),
    }
}

fn netlist_place(document: &Document, offset: usize) -> Span {
    let lines = document.netlist().lines();
    let index = lines.partition_point(|line| line.span.end <= offset);
    let Some(line) = lines.get(index).or(lines.last()) else {
        return span(0, 0);
    };
    let text = &document.bytes()[line.span.start..line.span.end];
    let is_text = |byte: &u8| !byte.is_ascii_whitespace();
    let start = text.iter().position(is_text).unwrap_or(0);
    let end = text.iter().rposition(is_text).map_or(0, |last| last + 1);
    let whole = span(line.span.start + start, line.span.start + end);
    if let nf_core::netlist::Content::Statement(statement) = &line.content {
        let mut words = statement.words().map(|word| word.span);
        let word = words.find(|word| word.start <= offset && offset < word.end);
        return word.unwrap_or(whole);
    }
    whole
}

fn kdl_place(document: &Document, offset: usize) -> Span {
    let tokens = document.tokens();
    let is_blank = |token: &Token| matches!(token.kind, TokenKind::Space | TokenKind::Newline);
    let is_mark = |token: &Token| {
        use TokenKind::{CloseBrace, Equals, OpenBrace, Semicolon};
        let is_quote =
            token.kind == TokenKind::InvalidValue && token.span.end - token.span.start == 1;
        is_quote || matches!(token.kind, CloseBrace | Equals | OpenBrace | Semicolon)
    };
    let index = tokens.partition_point(|token| token.span.end <= offset);
    let found = tokens.get(index).filter(|token| !is_blank(token));
    if let Some(token) = found.filter(|token| !is_mark(token)) {
        // The position of a property is its key.
        let value = match tokens.get(index + 1..) {
            Some([equals, value, ..]) if equals.kind == TokenKind::Equals && !is_blank(value) => {
                Some(value)
            }
            _ => None,
        };
        return span(token.span.start, value.unwrap_or(token).span.end);
    }
    // The end of a line and a single character are hard to see, so the range
    // starts with the word before.
    let last = if found.is_some() {
        Some(index)
    } else {
        tokens[..index].iter().rposition(|token| !is_blank(token))
    };
    let Some(last) = last else {
        return span(offset, offset);
    };
    let line = tokens[..=last].iter().rev();
    let mut line = line.take_while(|token| token.kind != TokenKind::Newline);
    let start = line.find(|token| !is_blank(token) && !is_mark(token));
    let end = &tokens[last];
    span(start.unwrap_or(end).span.start, end.span.end)
}
