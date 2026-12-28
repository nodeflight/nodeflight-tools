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

//! Project file with the files that it names.

use std::collections::BTreeMap;

use nf_core::digest::Digest;
use nf_core::model::{self, DevicePath, Name, ProjectPath, Release, Requirement};
use serde::{Serialize, Serializer};

use super::{Query, shown};
use crate::command::json;
use crate::policy::{Origin, Policy};
use crate::revision::Revisions;
use crate::storage::Storage;

/// Project file with the access to its files.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Project {
    /// `None` when the project file is hidden or has errors.
    #[serde(flatten)]
    pub declaration: Option<Declaration>,
    /// What commands can do with each file, `read` or `edit`, without the files
    /// of the catalog.
    pub file: BTreeMap<String, Access>,
    /// Revision of the project file.
    #[serde(skip_serializing_if = "Revisions::is_empty")]
    pub revision: Revisions,
}

/// What commands can do with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Also a file of a library, whatever its level.
    Read,
    Edit,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Declaration {
    #[serde(with = "json::one")]
    pub name: Name,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    pub catalog: CatalogEntry,
    #[serde(serialize_with = "shown")]
    pub top: ProjectPath,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hardware: Option<String>,
    /// In the order in which they apply.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub library: Vec<LibraryEntry>,
    /// Graphs beside the top graph.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub graph: Vec<GraphEntry>,
    pub output: Output,
    /// `None` without an `ai` node, which gives AI clients no access.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai: Option<Ai>,
}

/// Access of AI clients, before the consent of the user limits it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ai {
    #[serde(serialize_with = "level")]
    pub default: model::Access,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub level: Vec<LevelEntry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub lock: Vec<LockEntry>,
    /// What commands of an AI client can do with each file, by the levels, the locks and
    /// the owner of the file. `None` when a path of the node cannot be resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<BTreeMap<String, AiAccess>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LevelEntry {
    /// File, or directory with every file below it.
    #[serde(serialize_with = "shown")]
    pub path: ProjectPath,
    #[serde(serialize_with = "level")]
    pub access: model::Access,
}

/// File whose content the user has accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LockEntry {
    #[serde(serialize_with = "shown")]
    pub path: ProjectPath,
    #[serde(serialize_with = "shown")]
    pub sha256: Digest,
}

/// What commands of an AI client can do with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AiAccess {
    Off,
    #[serde(untagged)]
    On(Access),
}

/// Writes a level as the word of the file.
fn level<S: Serializer>(access: &model::Access, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(match access {
        model::Access::Off => "off",
        model::Access::Read => "read",
        model::Access::Edit => "edit",
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CatalogEntry {
    /// Directory.
    #[serde(serialize_with = "shown")]
    pub path: ProjectPath,
    /// `None` when the catalog is not known.
    #[serde(flatten)]
    pub firmware: Option<Firmware>,
}

/// Firmware build that a catalog comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Firmware {
    pub deployment: String,
    /// Name of the chip.
    pub target: String,
    /// Newest version of a netlist that the firmware accepts.
    pub format: String,
    #[serde(rename = "firmware")]
    pub build: FirmwareBuild,
}

/// Build as the firmware reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FirmwareBuild {
    pub commit: String,
    #[serde(rename = "build-id")]
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryEntry {
    #[serde(with = "json::one")]
    pub name: Name,
    /// Directory.
    #[serde(serialize_with = "shown")]
    pub path: ProjectPath,
    /// Lowest accepted version.
    #[serde(serialize_with = "shown")]
    pub version: Requirement,
    /// `None` when the library is not known.
    #[serde(flatten)]
    pub content: Option<LibraryContent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryContent {
    /// Version that the library has.
    #[serde(serialize_with = "shown")]
    pub found: Release,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
    /// With the names that a block of the project uses: `<library>/<graph>`.
    pub graph: Vec<GraphEntry>,
}

/// Graph with the name that a block gives as `graph`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GraphEntry {
    pub name: String,
    #[serde(serialize_with = "shown")]
    pub path: ProjectPath,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Output {
    /// Directory on the device.
    #[serde(serialize_with = "shown")]
    pub dir: DevicePath,
    /// In the order of loading.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stage: Vec<Stage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stage {
    #[serde(with = "json::one")]
    pub name: Name,
    /// Blocks that the stage names. The first stage takes those that none
    /// names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
}

impl<S: Storage> Query<'_, '_, S> {
    /// Returns the content of the project file, and the files.
    pub fn project(&self) -> Project {
        let project = self.sources.project.as_ref();
        Project {
            declaration: project.map(|project| self.declaration(project)),
            file: self.accesses(),
            revision: self.sources.revisions([&self.view.workspace.project]),
        }
    }

    fn declaration(&self, project: &model::Project) -> Declaration {
        let catalog = self.sources.catalog.as_ref();
        let libraries = project.libraries.iter().map(|entry| {
            let name = &entry.name.value;
            let directory = &entry.path.value;
            let content = self.sources.libraries.get(name);
            let content = content.map(|library| {
                let graphs = library.graphs.iter().map(|graph| GraphEntry {
                    name: format!("{name}/{}", graph.name.value),
                    path: directory.join(&graph.path.value),
                });
                LibraryContent {
                    found: library.version.value,
                    doc: library.doc.clone(),
                    graph: graphs.collect(),
                }
            });
            LibraryEntry {
                name: name.clone(),
                path: directory.clone(),
                version: entry.version.value,
                content,
            }
        });
        let graphs = project.graphs.iter().map(|graph| GraphEntry {
            name: graph.name.value.to_string(),
            path: graph.path.value.clone(),
        });
        let stages = project.output.stages.iter().map(|stage| {
            let include = stage.include.iter().flat_map(|include| &include.blocks);
            Stage {
                name: stage.name.value.clone(),
                include: include.map(|block| block.value.to_string()).collect(),
            }
        });
        Declaration {
            name: project.name.value.clone(),
            doc: project.doc.clone(),
            catalog: CatalogEntry {
                path: project.catalog.path.value.clone(),
                firmware: catalog.map(|catalog| Firmware {
                    deployment: catalog.index.deployment.to_string(),
                    target: catalog.index.target.to_string(),
                    format: catalog.index.format.to_string(),
                    build: FirmwareBuild {
                        commit: catalog.index.commit.to_string(),
                        id: catalog.index.build_id.to_string(),
                    },
                }),
            },
            top: project.top.value.clone(),
            hardware: project.hardware.as_ref().map(|path| path.value.to_string()),
            variables: project
                .variables
                .iter()
                .map(|path| path.value.to_string())
                .collect(),
            library: libraries.collect(),
            graph: graphs.collect(),
            output: Output {
                dir: project.output.directory.value.clone(),
                stage: stages.collect(),
            },
            ai: project.ai.as_ref().map(|ai| self.ai(project, ai)),
        }
    }

    fn ai(&self, project: &model::Project, ai: &model::Ai) -> Ai {
        let storage = &self.view.workspace.storage;
        let policy = Policy::new(Origin::Ai, Some(project), model::Access::Edit, storage);
        let files = || {
            let access = |(path, is_own)| {
                let access = self.access(&policy, path, is_own);
                (path.to_string(), access.map_or(AiAccess::Off, AiAccess::On))
            };
            self.files().into_iter().map(access).collect()
        };
        let levels = ai.levels.iter().map(|level| LevelEntry {
            path: level.path.value.clone(),
            access: level.access,
        });
        let locks = ai.locks.iter().map(|lock| LockEntry {
            path: lock.path.value.clone(),
            sha256: lock.sha256.value,
        });
        Ai {
            default: ai.default,
            level: levels.collect(),
            lock: locks.collect(),
            file: policy.check_open().is_ok().then(files),
        }
    }

    /// Returns what commands can do with each file outside of the catalog.
    fn accesses(&self) -> BTreeMap<String, Access> {
        let files = self.files().into_iter();
        let accesses = files.filter_map(|(path, is_own)| {
            let access = self.access(&self.view.policy, path, is_own)?;
            Some((path.to_string(), access))
        });
        accesses.collect()
    }

    /// Returns what commands can do with a file under `policy`; `None` for a hidden one.
    fn access(&self, policy: &Policy, path: &ProjectPath, is_own: bool) -> Option<Access> {
        let storage = &self.view.workspace.storage;
        if policy.is_hidden(path, storage) {
            return None;
        }
        Some(if is_own && policy.check_edit(path, storage).is_ok() {
            Access::Edit
        } else {
            Access::Read
        })
    }

    /// Returns the files outside of the catalog that the viewer may read, and whether
    /// each one belongs to the project and not to a library.
    fn files(&self) -> BTreeMap<&ProjectPath, bool> {
        let view = self.view;
        let project = self.sources.project.as_ref();
        let is_library = |path: &ProjectPath| {
            let libraries = project.into_iter().flat_map(|project| &project.libraries);
            let mut directories = libraries.map(|library| &library.path.value);
            directories.any(|directory| path.is_within(directory))
        };
        let own = view.workspace.files.keys();
        let own = own.filter(|path| !view.is_hidden(path));
        let mut files: BTreeMap<_, _> = own.map(|path| (path, !is_library(path))).collect();
        for path in self
            .sources
            .library_files()
            .chain(self.sources.graph_paths())
        {
            files.entry(path).or_insert(false);
        }
        files
    }
}
