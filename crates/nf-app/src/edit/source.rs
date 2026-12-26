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

//! Files that a batch can change.

use std::sync::Arc;

use nf_core::diagnostic::Diagnostic;
use nf_core::format::Format;
use nf_core::model::{Graph, Hardware, Project, ProjectPath, SourceFile, Variables, canonical};
use nf_kdl::Document;

/// File with its tree and its typed content.
#[derive(Debug)]
pub struct Source {
    pub file: SourceFile,
    pub document: Document,
    pub content: Content,
}

/// Typed content of a [`Source`].
#[derive(Debug)]
pub enum Content {
    Project(Box<Project>),
    Graph(Graph),
    Hardware(Hardware),
    Variables(Variables),
}

/// Kind of a [`Source`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Project,
    Graph,
    Hardware,
    Variables,
}

impl Kind {
    pub fn format(self) -> Format {
        match self {
            Self::Project => Format::Project,
            Self::Graph => Format::Graph,
            Self::Hardware => Format::Hardware,
            Self::Variables => Format::Variables,
        }
    }
}

impl Source {
    pub fn parse(
        path: &ProjectPath,
        bytes: Vec<u8>,
        kind: Kind,
    ) -> Result<Arc<Self>, Vec<Diagnostic>> {
        let file = SourceFile {
            name: path.to_string(),
            bytes,
        };
        let content = match kind {
            Kind::Project => Content::Project(Box::new(Project::parse(&file)?)),
            Kind::Graph => Content::Graph(Graph::parse(&file)?),
            Kind::Hardware => Content::Hardware(Hardware::parse(&file)?),
            Kind::Variables => Content::Variables(Variables::parse(&file)?),
        };
        // The typed reader has accepted the text, so the tree has no errors.
        let text = String::from_utf8_lossy(&file.bytes);
        let document = nf_kdl::parse(&text).document;
        Ok(Arc::new(Self {
            file,
            document,
            content,
        }))
    }

    pub fn kind(&self) -> Kind {
        match self.content {
            Content::Project(_) => Kind::Project,
            Content::Graph(_) => Kind::Graph,
            Content::Hardware(_) => Kind::Hardware,
            Content::Variables(_) => Kind::Variables,
        }
    }

    /// Returns the file with another tree. It is canonical when this one is.
    pub fn with(
        &self,
        path: &ProjectPath,
        document: &Document,
    ) -> Result<Arc<Self>, Vec<Diagnostic>> {
        let kind = self.kind();
        let mut file = SourceFile {
            name: path.to_string(),
            bytes: document.to_source().into_bytes(),
        };
        let is_canonical = |text: String| text.as_bytes() == self.file.bytes;
        if canonical(&self.file, kind.format()).is_ok_and(is_canonical) {
            file.bytes = canonical(&file, kind.format())?.into_bytes();
        }
        Self::parse(path, file.bytes, kind)
    }
}
