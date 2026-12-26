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

use std::collections::BTreeMap;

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
}

/// Paths of a library of a project, absolute.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryView {
    pub directory: String,
    /// Path of the `.nflib` file.
    pub file: Option<String>,
    pub graphs: BTreeMap<String, String>,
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
        libraries.flat_map(|library| library.file.iter().chain(library.graphs.values()))
    }

    /// Returns whether the project uses a file, its catalog aside.
    pub fn contains(&self, path: &str) -> bool {
        self.own_files()
            .chain(self.library_files())
            .any(|file| file == path)
    }

    /// Returns the path of the graph that a block of the graph file `from`
    /// names: `<graph>` or `<library>/<graph>`.
    pub fn graph(&self, from: &str, reference: &str) -> Option<&String> {
        if let Some((library, graph)) = reference.split_once('/') {
            return self.libraries.get(library)?.graphs.get(graph);
        }
        let own = self.own_files().any(|file| file == from);
        let mut libraries = self.libraries.values();
        let library = libraries.find(|library| library.graphs.values().any(|file| file == from));
        match library {
            Some(library) if !own => library.graphs.get(reference),
            _ => self.graphs.get(reference),
        }
    }
}

impl LibraryView {
    fn read(snapshot: &Snapshot, directory: String) -> Self {
        let names = snapshot.list(&directory).unwrap_or_default();
        let kind = Some(FileKind::Kdl(Format::Library));
        let mut files = names.iter().filter(|name| FileKind::of_path(name) == kind);
        let file = files.next().map(|name| path::join(&directory, name));
        let document = file.as_ref().and_then(|file| snapshot.document(file).ok());
        Self {
            graphs: document.map_or_else(BTreeMap::new, |d| graphs(d.nodes(), &directory)),
            file,
            directory,
        }
    }
}
