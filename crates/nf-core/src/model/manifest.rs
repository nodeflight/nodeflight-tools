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

//! Manifest, `.nfman`.

use nf_kdl::Node;

use super::{BuildId, Commit, DevicePath, Digest, Name, ProjectPath, Release, Word};
use crate::schema::field::Tagged;
use crate::schema::{Build, Model, Schema, View, tables};

/// Identity of one netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Name of the project.
    pub project: Name,
    pub tool: Tool,
    pub firmware: Firmware,
    pub config_digest: Digest,
    pub param_digest: Digest,
    /// Netlist files in the order of loading, at least three.
    pub files: Vec<FileDigest<DevicePath>>,
    /// Input files, sorted by path, at least one.
    pub sources: Vec<FileDigest<ProjectPath>>,
}

/// Compiler that wrote a netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub name: Word,
    pub version: Release,
}

/// Firmware build that a netlist is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firmware {
    pub deployment: Word,
    pub commit: Commit,
    pub build_id: BuildId,
}

/// File with the SHA-256 of its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDigest<P> {
    pub path: P,
    pub sha256: Digest,
}

/// Comments of a manifest; line breaks separate comment lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManifestComments<'a> {
    /// Above the format node.
    pub header: &'a str,
    /// Above `config-digest`.
    pub digests: &'a str,
    /// Above the first `source`.
    pub sources: &'a str,
}

impl Manifest {
    /// Returns the canonical text with comments.
    pub fn to_text_with(&self, comments: &ManifestComments<'_>) -> String {
        let mut document = self.to_document();
        for (name, comment) in [
            (Self::SCHEMA.format.node(), comments.header),
            ("config-digest", comments.digests),
            ("source", comments.sources),
        ] {
            let mut nodes = document.nodes_mut().iter_mut();
            if let Some(node) = nodes.find(|node| node.name().value.as_str() == name) {
                node.add_comment(comment);
            }
        }
        document.to_canonical(Self::SCHEMA)
    }
}

impl Model for Manifest {
    const SCHEMA: &'static Schema = &tables::MANIFEST;

    fn read(file: &View<'_>) -> Option<Self> {
        let tool = file.child("tool")?;
        let catalog = file.child("catalog")?;
        Some(Self {
            project: file.child_argument("project")?.value,
            tool: Tool {
                name: tool.argument(0)?.value,
                version: tool.property("version")?.value,
            },
            firmware: Firmware {
                deployment: catalog.property("deployment")?.value,
                commit: catalog.property("firmware-commit")?.value,
                build_id: catalog.property("build-id")?.value,
            },
            config_digest: file.child_argument::<Tagged>("config-digest")?.value.0,
            param_digest: file.child_argument::<Tagged>("param-digest")?.value.0,
            files: file.read_all("file", |node| {
                Some(FileDigest {
                    path: node.argument(0)?.value,
                    sha256: node.property("sha256")?.value,
                })
            })?,
            sources: file.read_all("source", |node| {
                Some(FileDigest {
                    path: node.argument(0)?.value,
                    sha256: node.property("sha256")?.value,
                })
            })?,
        })
    }

    fn write(&self) -> Vec<Node> {
        let mut nodes = vec![
            Node::build("project").argument(&self.project),
            Node::build("tool")
                .argument(&self.tool.name)
                .with("version", &self.tool.version),
            Node::build("catalog")
                .with("deployment", &self.firmware.deployment)
                .with("firmware-commit", &self.firmware.commit)
                .with("build-id", &self.firmware.build_id),
            Node::build("config-digest").argument(&Tagged(self.config_digest)),
            Node::build("param-digest").argument(&Tagged(self.param_digest)),
        ];
        nodes.extend(self.files.iter().map(|file| {
            Node::build("file")
                .argument(&file.path)
                .with("sha256", &file.sha256)
        }));
        // A comment above the first source stays the first one.
        let mut sources: Vec<_> = self.sources.iter().collect();
        sources.sort_by_key(|file| &file.path);
        nodes.extend(sources.into_iter().map(|file| {
            Node::build("source")
                .argument(&file.path)
                .with("sha256", &file.sha256)
        }));
        nodes
    }
}
