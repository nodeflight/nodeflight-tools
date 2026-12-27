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

//! State of a project that a program keeps or hands to another thread.

use std::sync::Arc;

use nf_core::compile::{Computed, Wiring, compile, computed};
use nf_core::diagnostic::Diagnostic;
use nf_core::model::{BlockKind, Graph, GraphReference, LoadedProject};
use nf_layout::{Annotations, Connections, GraphDiagram, Interface};

/// Number of a state of a [`Workspace`](crate::Workspace). Each change of the
/// loaded texts gives a new one, an undo as well.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u64);

impl Version {
    pub(crate) fn advance(&mut self) {
        self.0 += 1;
    }
}

/// Loaded project of one [`Version`]. A clone shares the content.
///
/// For the user only: it has the content of every file.
#[derive(Debug, Clone)]
pub struct Snapshot {
    version: Version,
    project: Arc<LoadedProject>,
}

/// Graph file of a [`Snapshot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphFile<'a> {
    /// Project path of the file.
    pub path: &'a str,
    pub owner: GraphOwner<'a>,
}

/// What lists a graph file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphOwner<'a> {
    /// The graph that the project instantiates once.
    Top,
    /// The project, under a name.
    Project { name: &'a str },
    /// A library, under a name. Such a graph does not change through the project.
    Library { library: &'a str, name: &'a str },
}

/// What the compiler finds out about a [`Snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysis {
    /// State that the other fields belong to.
    pub version: Version,
    /// Sorted as the compiler reports them.
    pub diagnostics: Vec<Diagnostic>,
    pub computed: Computed,
}

impl Snapshot {
    pub(crate) fn new(version: Version, project: Arc<LoadedProject>) -> Self {
        Self { version, project }
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn project(&self) -> &LoadedProject {
        &self.project
    }

    /// Runs the compiler. For a thread beside the one of the window.
    pub fn analyse(&self) -> Analysis {
        let diagnostics = match compile(&self.project) {
            Ok(compiled) => compiled.diagnostics,
            Err(diagnostics) => diagnostics,
        };
        Analysis {
            version: self.version,
            diagnostics,
            computed: computed(&self.project),
        }
    }

    /// Lists the graph files: the top graph, those of the project, then those of
    /// each library, both sorted by name. A file with two names is there twice.
    pub fn graphs(&self) -> Vec<GraphFile<'_>> {
        list(&self.project)
            .into_iter()
            .map(|(file, _)| file)
            .collect()
    }

    /// Returns the graph file with a project path.
    pub fn graph(&self, path: &str) -> Option<(GraphFile<'_>, &Graph)> {
        find(&self.project, path)
    }

    /// Returns the path of the graph that `block` of the graph at `path`
    /// instantiates; `None` for a module.
    pub fn target(&self, path: &str, block: &str) -> Option<&str> {
        let (file, graph) = self.graph(path)?;
        let block = graph.blocks.get(block)?;
        let BlockKind::Graph { reference, .. } = &block.kind else {
            return None;
        };
        let (target, _) = target(&self.project, file.owner, &reference.value)?;
        Some(target.path)
    }

    /// Returns the diagram of the graph at `path`. A block whose module or graph
    /// is not known has the ports that the graph shows.
    pub fn diagram(&self, path: &str) -> Option<GraphDiagram<'_>> {
        let (file, graph) = self.graph(path)?;
        let modules = &self.project.catalog().modules;
        Some(GraphDiagram::new(graph, |block| match &block.kind {
            BlockKind::Module(module) => {
                let module = modules.get(&module.value);
                module.map_or(Interface::Unknown(graph), Interface::Module)
            }
            BlockKind::Graph { reference, .. } => {
                let target = target(&self.project, file.owner, &reference.value);
                target.map_or(Interface::Unknown(graph), |(_, graph)| {
                    Interface::Graph(graph)
                })
            }
        }))
    }

    /// Returns the check of new wires of the graph at `path`.
    pub fn connections(&self, path: &str) -> Option<Connections> {
        Wiring::of(&self.project, path).map(Connections::new)
    }

    /// Selects the computed values of the graph at `path`.
    pub fn annotations(&self, path: &str, computed: &Computed) -> Annotations {
        if path == self.project.top().path() {
            Annotations::of_top(computed)
        } else {
            Annotations::of_instances(computed, path)
        }
    }
}

/// Lists the graph files of a project with their contents.
fn list(project: &LoadedProject) -> Vec<(GraphFile<'_>, &Graph)> {
    let top = project.top();
    let file = |path, owner, graph| (GraphFile { path, owner }, graph);
    let mut graphs = vec![file(top.path(), GraphOwner::Top, top.content())];
    graphs.extend(project.graphs().map(|(name, graph)| {
        let owner = GraphOwner::Project { name };
        file(graph.path(), owner, graph.content())
    }));
    for library in project.libraries() {
        let entry = library.entry().name.value.as_str();
        graphs.extend(library.graphs().map(|(name, graph)| {
            let library = entry;
            let owner = GraphOwner::Library { library, name };
            file(graph.path(), owner, graph.content())
        }));
    }
    graphs
}

pub(crate) fn find<'p>(
    project: &'p LoadedProject,
    path: &str,
) -> Option<(GraphFile<'p>, &'p Graph)> {
    list(project).into_iter().find(|(own, _)| own.path == path)
}

/// Finds the graph that a reference in a graph of `holder` names.
pub(crate) fn target<'p>(
    project: &'p LoadedProject,
    holder: GraphOwner<'_>,
    reference: &GraphReference,
) -> Option<(GraphFile<'p>, &'p Graph)> {
    let own = match holder {
        GraphOwner::Top | GraphOwner::Project { .. } => None,
        GraphOwner::Library { library, .. } => Some(library),
    };
    let (library, name) = match reference {
        GraphReference::Own(name) => (own, name),
        GraphReference::Library { library, graph } => (Some(library.as_str()), graph),
    };
    let Some(library) = library else {
        let (name, file) = project.graphs().find(|(own, _)| *own == name)?;
        let owner = GraphOwner::Project { name };
        let path = file.path();
        return Some((GraphFile { path, owner }, file.content()));
    };
    let entry = project.libraries().get(library)?;
    let (name, file) = entry.graphs().find(|(own, _)| *own == name)?;
    let library = entry.entry().name.value.as_str();
    let owner = GraphOwner::Library { library, name };
    let path = file.path();
    Some((GraphFile { path, owner }, file.content()))
}
