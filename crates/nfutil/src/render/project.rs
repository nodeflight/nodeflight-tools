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

//! Drawing of a graph of a project, which may have errors.

use std::collections::BTreeMap;
use std::path::Path;

use nf_core::Shown;
use nf_core::catalog::{Catalog, Listing};
use nf_core::compile::{compile, computed};
use nf_core::diagnostic::Diagnostic;
use nf_core::format::{FileKind, Format};
use nf_core::model::{
    Block, BlockKind, Graph, GraphReference, Library, LoadedProject, Named, Project, ProjectPath,
    SourceFile,
};
use nf_core::netlist::{Directory, Files};
use nf_layout::{Annotations, GraphDiagram, Interface, render_svg};

use super::Drawing;
use crate::Failure;

/// Draws the graph `reference` of a project, by default the top graph.
pub(super) fn draw(path: &Path, reference: Option<&str>) -> Result<Drawing, Failure> {
    let loaded = LoadedProject::open(path);
    let mut errors = match &loaded {
        Ok(project) => compile(project).err().unwrap_or_default(),
        Err(errors) => errors.clone(),
    };
    let directory = Directory(path.parent().unwrap_or(Path::new("")).to_owned());
    let name = path.file_name().unwrap_or_default().display().to_string();
    let Ok(sources) = Sources::read(&directory, &name) else {
        // The errors are those of the project file.
        return Ok(Drawing::failed(errors));
    };

    let key = match reference {
        None => Key::Top,
        Some(text) => match text.split_once('/') {
            Some((library, graph)) => Key::Library(library, graph),
            None => Key::Project(text),
        },
    };
    let source = match sources.graphs.get(&key.owned()) {
        Some(source) => source,
        None => {
            let reference = Shown(reference.unwrap_or_default());
            let headline = format!("Unknown graph {reference} of {}", Shown(&name));
            return Err(Failure::Usage(headline));
        }
    };
    let graph = match &source.graph {
        Ok(graph) => graph,
        Err(found) => {
            // The errors of the project are those of its first faulty phase.
            errors.extend(found.iter().cloned());
            return Ok(Drawing::failed(errors));
        }
    };
    let annotations = match (&loaded, key) {
        (Err(_), _) => Annotations::default(),
        (Ok(project), Key::Top) => Annotations::of_top(&computed(project)),
        (Ok(project), _) => Annotations::of_instances(&computed(project), &source.path),
    };
    let diagram = GraphDiagram::new(graph, |block| sources.interface(key, graph, block));
    Ok(Drawing::new(
        Some(render_svg(&diagram, &annotations)),
        errors,
    ))
}

/// Place of a graph in a project, with the names of library and graph.
#[derive(Debug, Clone, Copy)]
enum Key<'a> {
    Top,
    Project(&'a str),
    Library(&'a str, &'a str),
}

/// [`Key`] with its own names: library and graph, `None` for the top graph.
type OwnedKey = Option<(Option<String>, String)>;

impl Key<'_> {
    fn owned(self) -> OwnedKey {
        match self {
            Self::Top => None,
            Self::Project(graph) => Some((None, graph.to_owned())),
            Self::Library(library, graph) => Some((Some(library.to_owned()), graph.to_owned())),
        }
    }
}

/// Graphs and catalog of a project, each read by itself: a file with an error
/// leaves the others as they are.
struct Sources {
    graphs: BTreeMap<OwnedKey, Source>,
    /// `None` when it has an error.
    catalog: Option<Catalog>,
}

struct Source {
    /// Project path of the file.
    path: ProjectPath,
    graph: Result<Graph, Vec<Diagnostic>>,
}

impl Sources {
    /// Reads the files that the project file `name` lists.
    fn read(directory: &Directory, name: &str) -> Result<Self, Vec<Diagnostic>> {
        let project = Project::parse(&read(directory, name)?)?;
        let mut graphs = BTreeMap::new();
        let mut add = |key: Key<'_>, path: ProjectPath| {
            let graph = read(directory, &path).and_then(|file| Graph::parse(&file));
            graphs.insert(key.owned(), Source { path, graph });
        };
        add(Key::Top, project.top.value.clone());
        for entry in &project.graphs {
            add(Key::Project(entry.name()), entry.path.value.clone());
        }
        for library in &project.libraries {
            let root = &library.path.value;
            let Some(content) = read_library(directory, root) else {
                continue;
            };
            for entry in &content.graphs {
                let path = root.join(&entry.path.value);
                add(Key::Library(library.name(), entry.name()), path);
            }
        }
        let catalog = directory.0.join(project.catalog.path.value.as_str());
        Ok(Self {
            graphs,
            catalog: Catalog::export(&Directory(catalog)).ok(),
        })
    }

    /// Returns the description of what a block of the graph `holder` with the
    /// place `key` instantiates.
    fn interface<'a>(&'a self, key: Key<'_>, holder: &'a Graph, block: &Block) -> Interface<'a> {
        let found = match &block.kind {
            BlockKind::Module(module) => {
                let modules = self.catalog.as_ref().and_then(Catalog::modules);
                let module = modules.and_then(|modules| modules.get(&module.value));
                module.map(Interface::Module)
            }
            BlockKind::Graph { reference, .. } => {
                let target = match (&reference.value, key) {
                    (GraphReference::Own(graph), Key::Library(library, _)) => {
                        Key::Library(library, graph)
                    }
                    (GraphReference::Own(graph), Key::Top | Key::Project(_)) => Key::Project(graph),
                    (GraphReference::Library { library, graph }, _) => Key::Library(library, graph),
                };
                let source = self.graphs.get(&target.owned());
                let graph = source.and_then(|source| source.graph.as_ref().ok());
                graph.map(Interface::Graph)
            }
        };
        found.unwrap_or(Interface::Unknown(holder))
    }
}

/// Reads a file by its project path. A file that cannot be read gives no
/// error here: those of the project have it, at the item that names the file.
fn read(directory: &Directory, path: &str) -> Result<SourceFile, Vec<Diagnostic>> {
    let bytes = directory.read(path).map_err(|_| Vec::new())?;
    let name = path.to_owned();
    Ok(SourceFile { name, bytes })
}

/// Reads the only `.nflib` file of a directory; `None` for any error.
fn read_library(directory: &Directory, root: &ProjectPath) -> Option<Library> {
    let mut names = directory.list(root).ok()?;
    names.retain(|name| FileKind::of_path(name) == Some(FileKind::Kdl(Format::Library)));
    let [name] = &names[..] else {
        return None;
    };
    let file = read(directory, &format!("{root}/{name}")).ok()?;
    Library::parse(&file).ok()
}
