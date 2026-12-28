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

//! Files of a project, read without the hidden ones.

use std::collections::BTreeMap;

use nf_core::catalog::symbol::Symbol;
use nf_core::catalog::{Catalog, Export, Listing, Units};
use nf_core::diagnostic::Diagnostic;
use nf_core::format::{FileKind, Format};
use nf_core::model::{
    Block, BlockKind, Graph, GraphReference, Hardware, Library, Name, Named, Project, ProjectPath,
    SourceFile, Variables,
};
use nf_core::netlist::{Files, ReadError};

use crate::command::json::graph_reference;
use crate::contents::{Content, Contents};
use crate::revision::{Revision, Revisions};
use crate::shown::{self, Given};
use crate::storage::Storage;
use crate::view::View;
use crate::workspace::{Overlay, State};

/// Content of the files that the viewer may read, each parsed by itself, so
/// that a file with errors leaves the others as they are.
pub(super) struct Sources {
    /// `None` when the project file is hidden or has errors. The files then
    /// have no roles, and graphs are found by their paths only.
    pub(super) project: Option<Project>,
    /// Graph files by path, with the errors of each file by itself.
    graphs: BTreeMap<ProjectPath, Result<Graph, Vec<Diagnostic>>>,
    /// Paths of the graphs that the project and its libraries list.
    names: BTreeMap<GraphReference, ProjectPath>,
    /// What lists each graph file, as far as it is known. The project comes
    /// before a library.
    owners: BTreeMap<ProjectPath, Owner>,
    pub(super) libraries: BTreeMap<Name, Library>,
    /// Paths of the `.nflib` files.
    library_files: Vec<ProjectPath>,
    pub(super) hardware: Option<Hardware>,
    /// Variables files in the order in which they apply, `None` for the content
    /// of one that is hidden or has errors.
    pub(super) variables: Vec<(ProjectPath, Option<Variables>)>,
    pub(super) catalog: Option<Export>,
    /// Revisions of the own files and the graphs.
    revisions: Revisions,
}

/// What lists a graph file. It decides which graph a reference finds.
enum Owner {
    Project,
    Library(Name),
}

/// Result of looking up a graph.
pub(super) enum Found<'a> {
    Graph(&'a ProjectPath, &'a Graph),
    /// The file has errors.
    Invalid(&'a ProjectPath, &'a [Diagnostic]),
}

/// Files of the project as the viewer knows them.
struct Visible<'a, 'w, S> {
    view: &'a View<'w, S>,
    files: Overlay<'a, S>,
}

impl<S: Storage> Files for Visible<'_, '_, S> {
    fn name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        if self.view.is_hidden(path) {
            return Err(ReadError::Missing);
        }
        self.files.read(path)
    }
}

impl<S: Storage> Listing for Visible<'_, '_, S> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        let mut names = self.files.list(directory)?;
        names.retain(|name| !self.view.is_hidden(&format!("{directory}/{name}")));
        Ok(names)
    }
}

/// Files below a directory of the project, with project paths as names.
struct Below<'a, F> {
    files: &'a F,
    directory: &'a ProjectPath,
}

impl<F: Files> Files for Below<'_, F> {
    fn name(&self, path: &str) -> String {
        format!("{}/{path}", self.directory)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.files.read(&self.name(path))
    }
}

impl<F: Listing> Listing for Below<'_, F> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.files.list(&self.name(directory))
    }
}

/// Reads and parses a file; `None` when it is missing.
fn read<T>(
    files: &impl Files,
    path: &str,
    parse: fn(&SourceFile) -> Result<T, Vec<Diagnostic>>,
) -> Option<Result<T, Vec<Diagnostic>>> {
    let file = SourceFile {
        name: path.to_owned(),
        bytes: files.read(path).ok()?,
    };
    Some(parse(&file))
}

/// Reads the only `.nflib` file of a directory.
fn read_library(files: &impl Listing, directory: &ProjectPath) -> Option<(ProjectPath, Library)> {
    let mut names = files.list(directory).ok()?;
    names.retain(|name| FileKind::of_path(name) == Some(FileKind::Kdl(Format::Library)));
    let [name] = &names[..] else {
        return None;
    };
    let path = ProjectPath::new(&format!("{directory}/{name}"))?;
    let library = read(files, &path, Library::parse)?.ok()?;
    Some((path, library))
}

impl Sources {
    pub(super) fn read<S: Storage>(view: &View<'_, S>) -> Self {
        let workspace = view.workspace;
        // An answer does not mix two states of a library or the catalog.
        let base = match &workspace.state {
            State::Loaded(project) => Some(&**project),
            State::Invalid(_) => None,
        };
        let files = Visible {
            view,
            files: Overlay::new(&workspace.storage, &workspace.files, base),
        };
        let mut sources = Self {
            project: read(&files, &workspace.project, Project::parse).and_then(Result::ok),
            graphs: BTreeMap::new(),
            names: BTreeMap::new(),
            owners: BTreeMap::new(),
            libraries: BTreeMap::new(),
            library_files: Vec::new(),
            hardware: None,
            variables: Vec::new(),
            catalog: None,
            revisions: Revisions::new(),
        };
        let is_graph = |path: &str| FileKind::of_path(path) == Some(FileKind::Kdl(Format::Graph));
        let mut paths: Vec<ProjectPath> = view
            .files()
            .iter()
            .filter(|file| is_graph(&file.path))
            .filter_map(|file| ProjectPath::new(&file.path))
            .collect();
        if let Some(project) = &sources.project {
            let top = project.top.value.clone();
            sources.owners.insert(top, Owner::Project);
            for graph in &project.graphs {
                let name = GraphReference::Own(graph.name.value.clone());
                let path = graph.path.value.clone();
                sources.owners.insert(path, Owner::Project);
                sources.names.insert(name, graph.path.value.clone());
            }
            for entry in &project.libraries {
                let directory = &entry.path.value;
                let Some((path, library)) = read_library(&files, directory) else {
                    continue;
                };
                sources.library_files.push(path);
                for graph in &library.graphs {
                    let name = GraphReference::Library {
                        library: entry.name.value.clone(),
                        graph: graph.name.value.clone(),
                    };
                    let path = directory.join(&graph.path.value);
                    let owner = Owner::Library(entry.name.value.clone());
                    sources.owners.entry(path.clone()).or_insert(owner);
                    paths.push(path.clone());
                    sources.names.insert(name, path);
                }
                sources.libraries.insert(entry.name.value.clone(), library);
            }
            let hardware = project.hardware.as_ref();
            let hardware = hardware.and_then(|path| read(&files, &path.value, Hardware::parse));
            sources.hardware = hardware.and_then(Result::ok);
            let variables = project.variables.iter().map(|path| {
                let content = read(&files, &path.value, Variables::parse);
                (path.value.clone(), content.and_then(Result::ok))
            });
            sources.variables = variables.collect();
            let catalog = Catalog::export(&Below {
                files: &files,
                directory: &project.catalog.path.value,
            });
            sources.catalog = match catalog {
                Ok(Catalog::Export(export)) => Some(*export),
                _ => None,
            };
        }
        let own = view.workspace.files.keys();
        for path in own.chain(&paths) {
            if let Ok(bytes) = files.read(path) {
                sources
                    .revisions
                    .insert(path.to_string(), Revision::of(bytes));
            }
        }
        for path in paths {
            if let Some(graph) = read(&files, &path, Graph::parse) {
                sources.graphs.insert(path, graph);
            }
        }
        sources
    }

    pub(super) fn library_files(&self) -> impl Iterator<Item = &ProjectPath> {
        self.library_files.iter()
    }

    /// Returns the paths of the graph files, sorted.
    pub(super) fn graph_paths(&self) -> impl Iterator<Item = &ProjectPath> {
        self.graphs.keys()
    }

    pub(super) fn top(&self) -> Option<&ProjectPath> {
        Some(&self.project.as_ref()?.top.value)
    }

    /// Returns the revisions of files, without those that are not known.
    pub(super) fn revisions<'a>(
        &self,
        paths: impl IntoIterator<Item = &'a ProjectPath>,
    ) -> Revisions {
        let known = paths.into_iter().filter_map(|path| {
            let (path, revision) = self.revisions.get_key_value(path.as_str())?;
            Some((path.clone(), *revision))
        });
        known.collect()
    }

    /// Finds a graph as the field `in` of a command names it, or by its name in
    /// a library.
    pub(super) fn find(&self, target: &str) -> Option<Found<'_>> {
        let by_path = self.graphs.get_key_value(target);
        let (path, graph) = match by_path {
            Some(found) => found,
            None => {
                let path = self.names.get(&graph_reference(target)?)?;
                self.graphs.get_key_value(path)?
            }
        };
        Some(match graph {
            Ok(graph) => Found::Graph(path, graph),
            Err(errors) => Found::Invalid(path, errors),
        })
    }

    /// Returns the graph at `path`.
    pub(super) fn graph(&self, path: &ProjectPath) -> Option<&Graph> {
        self.graphs.get(path)?.as_ref().ok()
    }

    /// Returns the graph that a block of the graph at `holder` instantiates.
    pub(super) fn target(
        &self,
        holder: &ProjectPath,
        reference: &GraphReference,
    ) -> Option<(&ProjectPath, &Graph)> {
        let path = match (reference, self.owners.get(holder)?) {
            (GraphReference::Own(graph), Owner::Library(library)) => {
                self.names.get(&GraphReference::Library {
                    library: library.clone(),
                    graph: graph.clone(),
                })
            }
            (GraphReference::Library { library, .. }, Owner::Library(owner)) => {
                // A library lists those that it uses.
                let own = self.libraries.get(owner)?;
                own.libraries.get(library)?;
                self.names.get(reference)
            }
            (_, Owner::Project) => self.names.get(reference),
        }?;
        Some((path, self.graph(path)?))
    }

    /// Returns the description of what a block instantiates.
    pub(super) fn interface<'a>(
        &'a self,
        holder: &ProjectPath,
        block: &Block,
    ) -> Option<Described<'a>> {
        Some(match &block.kind {
            BlockKind::Module(module) => {
                let catalog = self.catalog.as_ref()?;
                Described::Module(
                    catalog.modules.get(&module.value)?,
                    catalog.symbol_of(block),
                )
            }
            BlockKind::Graph { reference, .. } => {
                let (path, graph) = self.target(holder, &reference.value)?;
                Described::Graph(path, graph)
            }
        })
    }

    /// Returns the name of the block's module or the reference to its graph.
    pub(super) fn shown(block: &Block) -> String {
        match &block.kind {
            BlockKind::Module(module) => module.value.to_string(),
            BlockKind::Graph { reference, .. } => reference.value.to_string(),
        }
    }
}

/// What a block instantiates.
#[derive(Clone, Copy)]
pub(super) enum Described<'a> {
    /// Module, and the symbol of the block, if any.
    Module(&'a nf_core::catalog::Module, Option<&'a Symbol>),
    Graph(&'a ProjectPath, &'a Graph),
}

impl<'a> Described<'a> {
    /// Returns the path of a graph; `None` for a module.
    pub(super) fn graph_path(self) -> Option<&'a ProjectPath> {
        match self {
            Self::Module(..) => None,
            Self::Graph(path, _) => Some(path),
        }
    }
}

impl<'a> From<Described<'a>> for nf_layout::Interface<'a> {
    fn from(described: Described<'a>) -> Self {
        Content::from(described).into()
    }
}

impl<'a> From<Described<'a>> for Content<'a> {
    fn from(described: Described<'a>) -> Self {
        match described {
            Described::Module(module, symbol) => Self::Module(module, symbol),
            Described::Graph(path, graph) => Self::Graph(path, graph),
        }
    }
}

impl Contents for Sources {
    fn content(&self, path: &str, block: &Block) -> Option<Content<'_>> {
        let (path, _) = self.graphs.get_key_value(path)?;
        self.interface(path, block).map(Into::into)
    }
}

impl shown::Project for Sources {
    fn top(&self) -> Option<(&str, &Graph)> {
        let path = self.top()?;
        Some((path, self.graph(path)?))
    }

    fn units(&self) -> Option<&Units> {
        Some(&self.catalog.as_ref()?.units)
    }

    fn given(&self, name: &str) -> Given<'_> {
        // The last file with a value applies.
        for (_, content) in self.variables.iter().rev() {
            let Some(content) = content else {
                return Given::Unknown;
            };
            if let Some(value) = content.values.get(name) {
                return Given::Value(&value.value.value);
            }
        }
        Given::Missing
    }
}

/// Returns the names of items in their order.
pub(super) fn names<'a, T: Named + 'a>(items: impl IntoIterator<Item = &'a T>) -> Vec<String> {
    let names = items.into_iter().map(|item| item.name().to_owned());
    names.collect()
}
