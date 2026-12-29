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

//! Project, `.nfproj`.

use nf_kdl::Node;

use super::items::named;
use super::{
    Access, At, DevicePath, Digest, GraphEntry, Items, Name, Named, Place, ProjectPath, Requirement,
};
use crate::schema::{Build, Model, Schema, View, doc_node, tables};

/// What one build reads and writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub name: At<Name>,
    pub doc: Option<String>,
    /// Directory of the catalog.
    pub catalog: CatalogEntry,
    /// Top graph.
    pub top: At<ProjectPath>,
    pub hardware: Option<At<ProjectPath>>,
    /// Variables files in the order in which they apply.
    pub variables: Vec<At<ProjectPath>>,
    pub libraries: Items<LibraryEntry>,
    /// Graphs beside the top graph.
    pub graphs: Items<GraphEntry<ProjectPath>>,
    pub output: Output,
    /// What AI clients may change; `None` for no file.
    pub ai: Option<Ai>,
}

/// Catalog of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    pub node: Place,
    pub path: At<ProjectPath>,
}

/// Library that a project lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryEntry {
    pub name: At<Name>,
    /// Directory of the library.
    pub path: At<ProjectPath>,
    /// Lowest accepted version.
    pub version: At<Requirement>,
}

/// Netlist to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// Directory on the device.
    pub directory: At<DevicePath>,
    /// Stages in the order of loading. Without one, the netlist has a stage
    /// with the name of the project.
    pub stages: Items<Stage>,
}

/// Stage of the netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    pub node: Place,
    pub name: At<Name>,
    /// Blocks of the stage. A valid project has them in every stage except
    /// the first, which takes the blocks that no other stage names.
    pub include: Option<Include>,
}

/// Blocks that a stage names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Include {
    pub node: Place,
    /// Names, sorted. A name may repeat, which is an error of the stages.
    pub blocks: Vec<At<Name>>,
}

/// What AI clients may change. The default is that of a project without an `ai` node.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ai {
    /// Access to every file without a level.
    pub default: Access,
    pub levels: Items<Level>,
    pub locks: Items<Lock>,
}

/// Access to one file, or to the files below a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Level {
    pub path: At<ProjectPath>,
    pub access: Access,
}

/// Accepted content of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lock {
    pub path: At<ProjectPath>,
    /// SHA-256 of the bytes of the file.
    pub sha256: At<Digest>,
}

named!(LibraryEntry, Stage);

impl Named for Level {
    fn name(&self) -> &str {
        &self.path.value
    }
}

impl Named for Lock {
    fn name(&self) -> &str {
        &self.path.value
    }
}

impl Project {
    /// Returns the access of AI clients to the file at `path`, which is
    /// [`Access::Read`] without an `ai` node.
    ///
    /// The project file has a level like any other file. No level covers its
    /// `ai` node.
    pub fn access(&self, path: &ProjectPath) -> Access {
        let ai = self.ai.as_ref();
        ai.map_or_else(Access::default, |ai| ai.access(path))
    }
}

impl Ai {
    /// Returns the access to the file at `path`: the level of the innermost
    /// path that covers it, else the default.
    pub fn access(&self, path: &ProjectPath) -> Access {
        let levels = self.levels.iter();
        let covering = levels.filter(|level| path.is_within(&level.path.value));
        let innermost = covering.max_by_key(|level| level.path.value.depth());
        innermost.map_or(self.default, |level| level.access)
    }
}

impl Model for Project {
    const SCHEMA: &'static Schema = &tables::PROJECT;

    fn read(file: &View<'_>) -> Option<Self> {
        let catalog = file.child("catalog")?;
        let ai = match file.child("ai") {
            Some(node) => Some(Ai {
                default: node.property("default")?.value,
                levels: Items::new(node.read_all("level", |node| {
                    Some(Level {
                        path: node.argument(0)?,
                        access: node.argument(1)?.value,
                    })
                })?)?,
                locks: Items::new(node.read_all("lock", |node| {
                    Some(Lock {
                        path: node.argument(0)?,
                        sha256: node.property("sha256")?,
                    })
                })?)?,
            }),
            None => None,
        };
        Some(Self {
            name: file.child_argument("name")?,
            doc: file.doc(),
            catalog: CatalogEntry {
                node: catalog.place(),
                path: catalog.argument(0)?,
            },
            top: file.child_argument("top")?,
            hardware: file.child_argument("hardware"),
            variables: file.read_all("variables", |node| node.argument(0))?,
            libraries: Items::new(file.read_all("library", |node| {
                Some(LibraryEntry {
                    name: node.argument(0)?,
                    path: node.property("path")?,
                    version: node.property("version")?,
                })
            })?)?,
            graphs: Items::new(file.read_all("graph", GraphEntry::read)?)?,
            output: output(&file.child("output")?)?,
            ai,
        })
    }

    fn write(&self) -> Vec<Node> {
        let mut nodes = vec![
            Node::build("name").argument(&self.name.value),
            Node::build("catalog").argument(&self.catalog.path.value),
            Node::build("top").argument(&self.top.value),
        ];
        nodes.extend(doc_node(&self.doc));
        let hardware = self.hardware.iter();
        nodes.extend(hardware.map(|path| Node::build("hardware").argument(&path.value)));
        let variables = self.variables.iter();
        nodes.extend(variables.map(|path| Node::build("variables").argument(&path.value)));
        nodes.extend(self.libraries.iter().map(|library| {
            Node::build("library")
                .argument(&library.name.value)
                .with("path", &library.path.value)
                .with("version", &library.version.value)
        }));
        nodes.extend(self.graphs.iter().map(GraphEntry::write));
        let stages = self.output.stages.iter().map(|stage| {
            let include = stage.include.iter().map(|include| {
                let blocks = include.blocks.iter();
                blocks.fold(Node::build("include"), |node, block| {
                    node.argument(&block.value)
                })
            });
            Node::build("stage")
                .argument(&stage.name.value)
                .containing(include)
        });
        nodes.push(
            Node::build("output")
                .with("dir", &self.output.directory.value)
                .containing(stages),
        );
        nodes.extend(self.ai.iter().map(|ai| {
            let levels = ai.levels.iter().map(|level| {
                Node::build("level")
                    .argument(&level.path.value)
                    .argument(&level.access)
            });
            let locks = ai.locks.iter().map(|lock| {
                Node::build("lock")
                    .argument(&lock.path.value)
                    .with("sha256", &lock.sha256.value)
            });
            Node::build("ai")
                .with("default", &ai.default)
                .containing(levels.chain(locks))
        }));
        nodes
    }
}

fn output(node: &View<'_>) -> Option<Output> {
    let stages = node.read_all("stage", |node| {
        let include = match node.child("include") {
            Some(node) => Some(Include {
                node: node.place(),
                blocks: node.arguments()?,
            }),
            None => None,
        };
        Some(Stage {
            node: node.place(),
            name: node.argument(0)?,
            include,
        })
    })?;
    Some(Output {
        directory: node.property("dir")?,
        stages: Items::new(stages)?,
    })
}
