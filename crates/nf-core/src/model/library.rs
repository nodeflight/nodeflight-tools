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

//! Library, `.nflib`.

use nf_kdl::Node;

use super::items::named;
use super::{At, InnerPath, Items, Name, ProjectPath, Release, Requirement};
use crate::schema::field::Field;
use crate::schema::{Build, Model, Schema, View, doc_node, tables};

/// Graphs that several projects share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    pub name: At<Name>,
    pub version: At<Release>,
    pub doc: Option<String>,
    /// Libraries that the graphs of this one use.
    pub libraries: Items<LibraryRequirement>,
    pub graphs: Items<GraphEntry<InnerPath>>,
}

/// Library that another one uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryRequirement {
    pub name: At<Name>,
    /// Lowest accepted version.
    pub version: At<Requirement>,
}

/// Graph that a project or a library lists. `P` is the type of its path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphEntry<P> {
    pub name: At<Name>,
    pub path: At<P>,
}

named!(
    LibraryRequirement,
    GraphEntry<InnerPath>,
    GraphEntry<ProjectPath>
);

impl<P> GraphEntry<P> {
    pub(super) fn read(node: &View<'_>) -> Option<Self>
    where
        P: Field,
    {
        Some(Self {
            name: node.argument(0)?,
            path: node.argument(1)?,
        })
    }

    pub(super) fn write(&self) -> Node
    where
        P: Field,
    {
        Node::build("graph")
            .argument(&self.name.value)
            .argument(&self.path.value)
    }
}

impl Model for Library {
    const SCHEMA: &'static Schema = &tables::LIBRARY;

    fn read(file: &View<'_>) -> Option<Self> {
        Some(Self {
            name: file.child_argument("name")?,
            version: file.child_argument("version")?,
            doc: file.doc(),
            libraries: Items::new(file.read_all("library", |node| {
                Some(LibraryRequirement {
                    name: node.argument(0)?,
                    version: node.property("version")?,
                })
            })?)?,
            graphs: Items::new(file.read_all("graph", GraphEntry::read)?)?,
        })
    }

    fn write(&self) -> Vec<Node> {
        let mut nodes = vec![
            Node::build("name").argument(&self.name.value),
            Node::build("version").argument(&self.version.value),
        ];
        nodes.extend(doc_node(&self.doc));
        nodes.extend(self.libraries.iter().map(|library| {
            Node::build("library")
                .argument(&library.name.value)
                .with("version", &library.version.value)
        }));
        nodes.extend(self.graphs.iter().map(GraphEntry::write));
        nodes
    }
}
