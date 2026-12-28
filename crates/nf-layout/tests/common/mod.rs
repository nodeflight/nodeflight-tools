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

//! Graphs, modules and shapes for the tests.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nf_core::catalog::symbol::ParamLinks;
use nf_core::catalog::{Catalog, Descriptions};
use nf_core::model::{
    Block, BlockKind, Graph, GraphReference, Point, Source, SourceFile, WireReference,
};
use nf_layout::{Interface, Shape};

/// Returns the files below a directory of the fixtures with a suffix, sorted by
/// path.
pub fn files(directory: &str, suffix: &str) -> Vec<SourceFile> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut paths = Vec::new();
    collect(&root.join(directory), suffix, &mut paths);
    paths.sort();
    let read = |path: &PathBuf| SourceFile {
        name: path.display().to_string(),
        bytes: fs::read(path).expect("fixture is readable"),
    };
    paths.iter().map(read).collect()
}

fn collect(directory: &Path, suffix: &str, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("fixture directory is readable") {
        let path = entry.expect("fixture entry is readable").path();
        if path.is_dir() {
            collect(&path, suffix, paths);
        } else if path.extension().is_some_and(|e| e == suffix) {
            paths.push(path);
        }
    }
}

/// Modules of the catalog of the native firmware and graphs of the examples.
pub struct World {
    catalog: Catalog,
    /// Graphs by the name of their file without suffix.
    pub graphs: Vec<(String, Graph)>,
}

impl World {
    /// Every module is a rectangle, as with descriptions without a catalog directory.
    pub fn new() -> Self {
        let descriptions =
            Descriptions::read(&files("sim/catalog/modules", "nfmod")).expect("modules are valid");
        Self::of(descriptions.into_catalog(None).expect("no target"))
    }

    /// The modules have the symbols of the catalog directory.
    pub fn with_symbols() -> Self {
        Self::edited(&[])
    }

    /// Does the same after replacements in files of the catalog, each once.
    pub fn edited(edits: &[(&str, &str, &str)]) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/sim/catalog");
        let mut paths = Vec::new();
        for suffix in [
            "nfcat", "nfunits", "nfmod", "nfsym", "nfperiph", "nfchip", "nfnet",
        ] {
            collect(&root, suffix, &mut paths);
        }
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for path in &paths {
            let name = path.strip_prefix(&root).expect("file is in the catalog");
            let name = name.to_str().expect("path is UTF-8").to_owned();
            files.insert(name, fs::read(path).expect("fixture is readable"));
        }
        for (path, from, to) in edits {
            let bytes = files.get_mut(*path).expect("file exists");
            let text = String::from_utf8(bytes.clone()).expect("file is UTF-8");
            assert_eq!(text.matches(from).count(), 1, "{from}");
            *bytes = text.replace(from, to).into_bytes();
        }
        Self::of(Catalog::export(&files).expect("catalog is valid"))
    }

    fn of(catalog: Catalog) -> Self {
        let read = |file: SourceFile| {
            let graph = Graph::parse(&file).expect("graph is valid");
            (file.name, graph)
        };
        Self {
            catalog,
            graphs: files("examples", "nfgraph").into_iter().map(read).collect(),
        }
    }

    /// Returns the description of what a block of `holder` instantiates.
    pub fn interface<'a>(&'a self, holder: &'a Graph, block: &Block) -> Interface<'a> {
        let found = match &block.kind {
            BlockKind::Module(name) => {
                let modules = self.catalog.modules().expect("modules are described");
                let module = modules.get(&name.value);
                module.map(|module| {
                    let links = ParamLinks::of_block(block, module);
                    Interface::Module(module, self.catalog.symbol(&name.value, links))
                })
            }
            BlockKind::Graph { reference, .. } => {
                let (GraphReference::Own(name) | GraphReference::Library { graph: name, .. }) =
                    &reference.value;
                let suffix = format!("/{name}.nfgraph");
                let mut graphs = self.graphs.iter();
                let graph = graphs.find(|(path, _)| path.ends_with(&suffix));
                graph.map(|(_, graph)| Interface::Graph(graph))
            }
        };
        found.unwrap_or(Interface::Unknown(holder))
    }

    /// Returns the shapes of all nodes with their names.
    pub fn shapes(&self, graph: &Graph) -> Vec<(String, Shape)> {
        let inports = graph.inports.iter();
        let inports = inports.map(|p| (format!("inport {}", p.name.value), Shape::of_inport(p)));
        let outports = graph.outports.iter();
        let outports =
            outports.map(|p| (format!("outport {}", p.name.value), Shape::of_outport(p)));
        let blocks = graph.blocks.iter();
        let blocks = blocks.map(|block| {
            let shape = Shape::of_block(block, self.interface(graph, block));
            (block.name.value.to_string(), shape)
        });
        inports.chain(blocks).chain(outports).collect()
    }
}

/// Returns the pairs of nodes that overlap.
pub fn overlaps(shapes: &[(String, Shape)]) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    for (index, (name, shape)) in shapes.iter().enumerate() {
        for (other, second) in &shapes[index + 1..] {
            if shape.rectangle.overlaps(&second.rectangle) {
                found.push((name.as_str(), other.as_str()));
            }
        }
    }
    found
}

/// Wire that the file routes, from the output over the bends to the input.
pub struct Route {
    /// Reading block and input.
    pub name: String,
    pub points: Vec<Point>,
}

impl World {
    /// Returns the wires with bends.
    pub fn routes(&self, graph: &Graph) -> Vec<Route> {
        let shapes = self.shapes(graph);
        let find = |node: &str, port: &str, is_output: bool| {
            let (_, shape) = shapes.iter().find(|(name, _)| name == node)?;
            let ports = if is_output {
                &shape.outputs
            } else {
                &shape.inputs
            };
            ports.iter().find(|p| p.name == port).map(|p| p.position)
        };
        let mut routes = Vec::new();
        for block in &graph.blocks {
            for input in &block.inputs {
                let Source::Wire { from, via, .. } = &input.source else {
                    continue;
                };
                if via.is_empty() {
                    continue;
                }
                let start = match &from.value {
                    WireReference::Inport(name) => find(&format!("inport {name}"), name, true),
                    WireReference::Output { block, output } => find(block, output, true),
                };
                let end = find(&block.name.value, &input.name.value, false);
                let ends = (start.expect("output exists"), end.expect("input exists"));
                routes.push(Route {
                    name: format!("{}.{}", block.name.value, input.name.value),
                    points: [&[ends.0], &via[..], &[ends.1]].concat(),
                });
            }
        }
        routes
    }
}

/// Parses the nodes of a graph.
pub fn graph(nodes: &str) -> Graph {
    let file = SourceFile {
        name: "a.nfgraph".to_owned(),
        bytes: format!("nodeflight-graph version=1\n{nodes}").into_bytes(),
    };
    Graph::parse(&file).unwrap_or_else(|errors| panic!("{errors:#?}\n{nodes}"))
}
