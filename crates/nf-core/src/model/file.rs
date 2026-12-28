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

//! Files with their typed content.

use std::sync::Arc;

use nf_kdl::{Document, LineIndex, Shown, Span};

use super::{
    Graph, Hardware, Library, Manifest, Place, Project, Scenario, SourceFile, Variables, rules,
};
use crate::catalog::{Index, symbol};
use crate::diagnostic::{self, Detail, Diagnostic, Severity};
use crate::format::Format;
use crate::reader::{self, FORMAT, Location, ParsedFile};
use crate::schema::{self, Model, Schema};

/// File with its typed content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File<T> {
    source: Arc<SourceFile>,
    header: Place,
    content: T,
}

/// Errors of a file, of the first phase of the checks that found any.
pub(super) enum Failure {
    /// The text is not in the KDL subset.
    Text(Diagnostic),
    /// The nodes do not fit the table of the format.
    Nodes(Vec<Diagnostic>),
}

impl From<Failure> for Vec<Diagnostic> {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Text(error) => vec![error],
            Failure::Nodes(mut errors) => {
                diagnostic::sort(&mut errors);
                errors
            }
        }
    }
}

impl<T> File<T> {
    pub(super) fn read(source: Arc<SourceFile>) -> Result<Self, Failure>
    where
        T: Model,
    {
        let parsed = ParsedFile::parse(&source).map_err(Failure::Text)?;
        let mut errors = Vec::new();
        let content = schema::read(&parsed, &mut errors);
        let header = parsed.document().nodes().first();
        let header = Place {
            value: (),
            span: header.and_then(|node| node.name().span),
        };
        match content {
            Some(content) => Ok(Self {
                source,
                header,
                content,
            }),
            None => Err(Failure::Nodes(errors)),
        }
    }

    /// Returns the path of the file in diagnostics: the project path in a
    /// loaded project.
    pub fn path(&self) -> &str {
        &self.source.name
    }

    /// Returns the file as read.
    pub fn source(&self) -> &SourceFile {
        &self.source
    }

    /// Returns the typed content.
    pub fn content(&self) -> &T {
        &self.content
    }

    /// Returns the typed content for a change that the source does not have.
    pub(crate) fn content_mut(&mut self) -> &mut T {
        &mut self.content
    }

    /// Returns other content that comes from the same file, so that its
    /// diagnostics point there.
    pub(crate) fn with_content<U>(&self, content: U) -> File<U> {
        File {
            source: Arc::clone(&self.source),
            header: self.header,
            content,
        }
    }

    /// Returns the place of the format node, where missing top-level items
    /// are reported.
    pub fn header(&self) -> Place {
        self.header
    }

    /// Builds a diagnostic at the place of an item of the file.
    pub fn diagnostic(
        &self,
        span: Option<Span>,
        severity: Severity,
        code: &'static str,
        headline: String,
    ) -> Diagnostic {
        Diagnostic {
            path: self.path().to_owned(),
            position: self.location(span).position,
            severity,
            code,
            headline,
            detail: Detail::None,
        }
    }

    /// Builds an error at the place of an item of the file.
    pub fn error(&self, span: Option<Span>, code: &'static str, headline: String) -> Diagnostic {
        self.diagnostic(span, Severity::Error, code, headline)
    }

    /// Returns the place of an item; without `span`, the start of the file.
    pub fn location(&self, span: Option<Span>) -> Location {
        let lines = LineIndex::new(&self.source.bytes);
        Location {
            path: Arc::from(self.path()),
            position: lines.position(span.map_or(0, |span| span.start)),
        }
    }
}

/// Adds the public reader and writer of a format to its type.
macro_rules! format_type {
    ($($type:ty),+) => {
        $(impl $type {
            /// Reads a file, or returns the errors of its text or its nodes.
            pub fn parse(file: &SourceFile) -> Result<Self, Vec<Diagnostic>> {
                let file = File::<Self>::read(Arc::new(file.clone()))?;
                Ok(file.content)
            }

            /// Returns the canonical text of a new file with this content.
            /// Comments of a file that it was read from are not part of it.
            pub fn to_text(&self) -> String {
                self.canonical_text()
            }
        })+
    };
}
format_type!(
    Project, Library, Graph, Hardware, Variables, Manifest, Scenario, Index
);

/// Checks one file by itself: its text, its nodes, and the rules that need no
/// other file. Returns the sorted diagnostics.
///
/// For the formats of `nodeflight-fw`, the check of the nodes covers the format
/// node only, except for symbols.
pub fn check(file: &SourceFile, format: Format) -> Vec<Diagnostic> {
    let mut diagnostics = match format {
        Format::Project => check_with(file, rules::project),
        Format::Library => check_with(file, rules::library),
        Format::Graph => check_with(file, rules::graph),
        Format::Scenario => check_with(file, rules::scenario),
        Format::Symbols => symbol::read(file).err().unwrap_or_default(),
        _ => validated(file, format).err().unwrap_or_default(),
    };
    diagnostic::sort(&mut diagnostics);
    diagnostics
}

fn check_with<T: Model>(
    file: &SourceFile,
    rules: fn(&File<T>, &mut Vec<Diagnostic>),
) -> Vec<Diagnostic> {
    match File::read(Arc::new(file.clone())) {
        Ok(file) => {
            let mut diagnostics = Vec::new();
            rules(&file, &mut diagnostics);
            diagnostics
        }
        Err(failure) => failure.into(),
    }
}

/// Returns the format that the format node of a file names, or the error of
/// its text or its first node.
pub fn format_of(file: &SourceFile) -> Result<Format, Vec<Diagnostic>> {
    let parsed = ParsedFile::parse(file).map_err(|error| vec![error])?;
    let first = parsed.document().nodes().first();
    let name = first.map_or("nothing", |node| node.name().value.as_str());
    Format::of_node(name).ok_or_else(|| {
        let headline = format!("Expected format node, found {}", Shown(name));
        vec![reader::diagnostic(&parsed.location(), FORMAT, headline)]
    })
}

/// Returns the canonical text of a file with its comments, or the errors of
/// its text and its nodes.
///
/// The project formats have a canonical form; the formats of `nodeflight-fw`
/// take the layout-only form.
pub fn canonical(file: &SourceFile, format: Format) -> Result<String, Vec<Diagnostic>> {
    let parsed = validated(file, format)?;
    Ok(canonical_text(parsed.document(), format))
}

/// Returns the text of [`canonical`] for the tree of a file without errors.
pub fn canonical_text(document: &Document, format: Format) -> String {
    match Schema::of(format) {
        Some(schema) => document.to_canonical(schema),
        None => document.to_layout(),
    }
}

fn validated(file: &SourceFile, format: Format) -> Result<ParsedFile<'_>, Vec<Diagnostic>> {
    let parsed = ParsedFile::parse(file).map_err(|error| vec![error])?;
    let mut errors = Vec::new();
    schema::validate(&parsed, format, &mut errors);
    if errors.is_empty() {
        Ok(parsed)
    } else {
        diagnostic::sort(&mut errors);
        Err(errors)
    }
}
