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

//! Files that a project names, as far as the files are valid.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nf_core::format::{FileKind, Format};
use nf_kdl::Node;

use super::path;
use super::snapshot::Snapshot;

/// Paths that a project file names, absolute. A node with an error, or one
/// that is left out, gives nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectView {
    /// Path of the `.nfproj` file.
    pub path: String,
    pub directory: String,
    pub top: Option<String>,
    pub hardware: Option<String>,
    pub variables: Vec<String>,
    /// Graphs beside the top graph, by name.
    pub graphs: BTreeMap<String, String>,
    pub libraries: BTreeMap<String, LibraryView>,
    /// Directory of the catalog.
    pub catalog: Option<String>,
    /// Directory of the output on the device.
    pub output: Option<String>,
    /// Files whose content the user accepted.
    locked: BTreeSet<String>,
}

/// Scenario with its project as the scenario runs it.
#[derive(Debug, Clone)]
pub struct ScenarioView {
    /// Path of the `.nfscen` file.
    pub path: String,
    pub project: Arc<ProjectView>,
}

/// Paths of a library of a project, absolute.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryView {
    pub directory: String,
    /// Path of the `.nflib` file.
    pub file: Option<String>,
    pub graphs: BTreeMap<String, String>,
    /// Names of the libraries whose graphs this one can use.
    pub libraries: BTreeSet<String>,
}

/// What gives the names in a file their meaning.
#[derive(Debug, Clone)]
pub enum Scope {
    Project(Arc<ProjectView>),
    /// Library that no project of the workspace uses. The places of the
    /// libraries that it lists are not known.
    Library(Arc<LibraryView>),
}

impl Scope {
    /// Returns the project; `None` for a library alone.
    pub fn project(&self) -> Option<&Arc<ProjectView>> {
        match self {
            Self::Project(project) => Some(project),
            Self::Library(_) => None,
        }
    }

    /// Returns the path of the graph that a block of the graph file `from`
    /// names: `<graph>` or `<library>/<graph>`.
    pub fn graph(&self, from: &str, reference: &str) -> Option<&String> {
        match self {
            Self::Project(project) => project.graph(from, reference),
            Self::Library(library) => library.graphs.get(reference),
        }
    }

    /// Returns the files that a rename may change.
    pub fn own_files(&self) -> Vec<&String> {
        match self {
            Self::Project(project) => project.own_files().collect(),
            Self::Library(library) => library.files().collect(),
        }
    }
}

/// Returns the text of the first argument of a node.
pub fn first_text(node: &Node) -> Option<String> {
    Some(node.args().next()?.value.as_text()?.into_owned())
}

/// Returns the text of a property.
pub fn text_of(node: &Node, key: &str) -> Option<String> {
    Some(node.prop(key)?.value.as_text()?.into_owned())
}

/// Returns the graphs that a project or library file lists.
fn graphs(nodes: &[Node], directory: &str) -> BTreeMap<String, String> {
    let entries = nodes
        .iter()
        .filter(|node| node.name().value.as_str() == "graph");
    let entries = entries.filter_map(|node| {
        let path = node.args().nth(1)?.value.as_text()?;
        Some((first_text(node)?, path::join(directory, &path)))
    });
    entries.collect()
}

impl ProjectView {
    pub fn read(snapshot: &Snapshot, path: &str) -> Self {
        let directory = path::parent(path).unwrap_or("/").to_owned();
        let mut view = Self {
            path: path.to_owned(),
            ..Self::default()
        };
        if let Ok(document) = snapshot.document(path) {
            let nodes = document.nodes();
            view.graphs = graphs(nodes, &directory);
            for node in nodes {
                let file = || Some(path::join(&directory, &first_text(node)?));
                match node.name().value.as_str() {
                    "top" => view.top = file(),
                    "hardware" => view.hardware = file(),
                    "variables" => view.variables.extend(file()),
                    "catalog" => view.catalog = file(),
                    "output" => view.output = text_of(node, "dir"),
                    "ai" => {
                        let locks = node.children().iter();
                        let locks = locks.filter(|node| node.name().value.as_str() == "lock");
                        let paths = locks.filter_map(first_text);
                        view.locked
                            .extend(paths.map(|path| path::join(&directory, &path)));
                    }
                    "library" => {
                        if let (Some(name), Some(path)) = (first_text(node), text_of(node, "path"))
                        {
                            let path = path::join(&directory, &path);
                            view.libraries
                                .insert(name, LibraryView::read(snapshot, path));
                        }
                    }
                    _ => {}
                }
            }
        }
        Self { directory, ..view }
    }

    /// Reads the project of a scenario as the scenario runs it: with the graph
    /// of the test as top graph, and with its catalog and its graphs. `None`
    /// for a file that names no project.
    pub fn of_scenario(snapshot: &Snapshot, path: &str) -> Option<Self> {
        let directory = path::parent(path).unwrap_or("/");
        let document = snapshot.document(path).ok()?;
        let nodes = document.nodes();
        let named = |name: &str| {
            let mut nodes = nodes.iter();
            nodes.find(|node| node.name().value.as_str() == name)
        };
        let file = |name| Some(path::join(directory, &first_text(named(name)?)?));
        let mut view = Self::clone(&*snapshot.view(&file("project")?));
        view.catalog = file("catalog");
        view.graphs.extend(graphs(nodes, directory));
        if let Some(test) = named("test") {
            let graph = first_text(test).and_then(|name| view.listed(&name).cloned());
            view.top = graph;
        }
        Some(view)
    }

    /// Returns every graph that the project can name beside the top graph, with
    /// its reference and its path.
    pub fn all_graphs(&self) -> impl Iterator<Item = (String, &String)> {
        let own = self.graphs.iter();
        let own = own.map(|(name, path)| (name.clone(), path));
        let libraries = self.libraries.iter().flat_map(|(library, content)| {
            let graphs = content.graphs.iter();
            graphs.map(move |(graph, path)| (format!("{library}/{graph}"), path))
        });
        own.chain(libraries)
    }

    /// Returns the path of a graph that the project can name.
    fn listed(&self, reference: &str) -> Option<&String> {
        match reference.split_once('/') {
            Some((library, graph)) => self.libraries.get(library)?.graphs.get(graph),
            None => self.graphs.get(reference),
        }
    }

    /// Returns the files that belong to the project itself.
    pub fn own_files(&self) -> impl Iterator<Item = &String> {
        let single = [Some(&self.path), self.top.as_ref(), self.hardware.as_ref()];
        let graphs = self.graphs.values();
        single
            .into_iter()
            .flatten()
            .chain(&self.variables)
            .chain(graphs)
    }

    /// Returns the files of the libraries, which the project must not change.
    pub fn library_files(&self) -> impl Iterator<Item = &String> {
        let libraries = self.libraries.values();
        libraries.flat_map(LibraryView::files)
    }

    /// Returns whether the project uses a file, its catalog aside.
    pub fn contains(&self, path: &str) -> bool {
        self.own_files()
            .chain(self.library_files())
            .any(|file| file == path)
    }

    /// Returns the library that lists a graph file which the project does not
    /// have as its own.
    pub fn library_of(&self, graph: &str) -> Option<&LibraryView> {
        if self.own_files().any(|file| file == graph) {
            return None;
        }
        let mut libraries = self.libraries.values();
        libraries.find(|library| library.graphs.values().any(|file| file == graph))
    }

    fn graph(&self, from: &str, reference: &str) -> Option<&String> {
        match self.library_of(from) {
            Some(library) if !reference.contains('/') => library.graphs.get(reference),
            _ => self.listed(reference),
        }
    }

    /// Returns whether an `ai` node of the project locks the content of a file.
    pub fn locks(&self, path: &str) -> bool {
        self.locked.contains(path)
    }
}

impl LibraryView {
    /// Reads the library in a directory.
    pub fn read(snapshot: &Snapshot, directory: String) -> Self {
        let names = snapshot.list(&directory).unwrap_or_default();
        let kind = Some(FileKind::Kdl(Format::Library));
        let mut files = names.iter().filter(|name| FileKind::of_path(name) == kind);
        let file = files.next().map(|name| path::join(&directory, name));
        let document = file.as_ref().and_then(|file| snapshot.document(file).ok());
        let nodes = document.as_ref().map_or(&[][..], |d| d.nodes());
        let libraries = nodes.iter();
        let libraries = libraries.filter(|node| node.name().value.as_str() == "library");
        Self {
            graphs: graphs(nodes, &directory),
            libraries: libraries.filter_map(first_text).collect(),
            file,
            directory,
        }
    }

    /// Returns the files of the library.
    pub fn files(&self) -> impl Iterator<Item = &String> {
        self.file.iter().chain(self.graphs.values())
    }
}
