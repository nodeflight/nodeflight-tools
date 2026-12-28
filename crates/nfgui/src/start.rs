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

//! What a start of the program asks for.

use std::path::PathBuf;

use nf_core::model::{HierarchicalName, Name, ProjectPath};

/// Bytes of the path of a graph. An annotation of a netlist has 509 bytes at most.
pub(crate) const MAX_PATH_BYTES: usize = 1024;

/// Project to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub project: PathBuf,
    /// Without one, the window begins with the top graph.
    pub destination: Option<Destination>,
}

impl Start {
    /// Asks for a project as a whole.
    pub fn of(project: PathBuf) -> Self {
        Self {
            project,
            destination: None,
        }
    }
}

/// Graph of a project that the window shows, with a block in it.
///
/// The names have the form of the project formats, and the project can lack them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    graph: ProjectPath,
    instance: Option<HierarchicalName>,
    block: Option<Name>,
}

/// Part of a [`Destination`] whose text is not of its form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Invalid {
    Graph,
    Instance,
    Block,
}

impl Destination {
    /// Checks the texts, which can come from another process. `graph` is a project path, or
    /// the file in an annotation `#@ origin`; `instance` is a hierarchical name.
    pub fn new(graph: &str, instance: Option<&str>, block: Option<&str>) -> Result<Self, Invalid> {
        let path = Some(graph).filter(|graph| graph.len() <= MAX_PATH_BYTES);
        let instance = instance.map(|name| HierarchicalName::new(name).ok_or(Invalid::Instance));
        let block = block.map(|name| Name::new(name).ok_or(Invalid::Block));
        Ok(Self {
            graph: path.and_then(ProjectPath::new).ok_or(Invalid::Graph)?,
            instance: instance.transpose()?,
            block: block.transpose()?,
        })
    }

    pub fn graph(&self) -> &str {
        &self.graph
    }

    pub fn instance(&self) -> Option<&str> {
        self.instance.as_deref()
    }

    pub fn block(&self) -> Option<&str> {
        self.block.as_deref()
    }
}
