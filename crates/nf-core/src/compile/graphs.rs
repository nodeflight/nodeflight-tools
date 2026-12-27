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

//! Graphs of a project and of its libraries, and the instances between them.

use std::collections::{BTreeMap, BTreeSet};

use nf_kdl::Span;

use crate::diagnostic::{Diagnostic, Severity};
use crate::model::{
    At, Block, BlockKind, File, Graph, GraphReference, LoadedLibrary, LoadedProject, Name,
};
use crate::reader::{GRAPH, REFERENCE};

/// Blocks and instances that a graph has with those of its instances. Without
/// a limit, a graph that holds two instances of the next one, and so on, takes
/// time and memory without bound.
const MAX_BLOCKS: u64 = 10_000;

/// Index of a graph in [`Graphs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct GraphId(pub(super) usize);

/// Graph file with the file that lists it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Source<'p> {
    file: &'p File<Graph>,
    scope: Scope<'p>,
}

/// What lists a graph. It decides which graphs a reference finds.
#[derive(Debug, Clone, Copy)]
enum Scope<'p> {
    /// The hardware patch.
    Top,
    /// `graph` node of the project.
    Project,
    Library(&'p LoadedLibrary),
}

impl<'p> Source<'p> {
    /// Returns whether the graph is the hardware patch.
    pub(super) fn is_top(&self) -> bool {
        matches!(self.scope, Scope::Top)
    }

    pub(super) fn file(&self) -> &'p File<Graph> {
        self.file
    }

    pub(super) fn content(&self) -> &'p Graph {
        self.file.content()
    }

    /// Returns the project path of the file.
    pub(super) fn path(&self) -> &'p str {
        self.file.path()
    }

    /// Returns the place of the format node.
    pub(super) fn header(&self) -> Option<Span> {
        self.file.header().span
    }

    /// Builds an error at an item of the file.
    pub(super) fn error(
        &self,
        span: Option<Span>,
        code: &'static str,
        headline: String,
    ) -> Diagnostic {
        self.file.error(span, code, headline)
    }

    /// Builds a diagnostic at an item of the file.
    pub(super) fn diagnostic(
        &self,
        span: Option<Span>,
        severity: Severity,
        code: &'static str,
        headline: String,
    ) -> Diagnostic {
        self.file.diagnostic(span, severity, code, headline)
    }

    /// Returns the path in annotations: the project path, or for a file of a
    /// library the last component of the library path and the path below it.
    pub(super) fn label(&self) -> String {
        let path = self.file.path();
        let Scope::Library(library) = self.scope else {
            return path.to_owned();
        };
        let entry = library.entry().path.value.as_str();
        let name = entry.rsplit('/').next().unwrap_or(entry);
        // The library file is directly in the directory.
        let file = library.file().path();
        let directory = file.rsplit_once('/').map_or("", |(directory, _)| directory);
        let inner = path.strip_prefix(directory).unwrap_or(path);
        format!("{name}/{}", inner.trim_start_matches('/'))
    }
}

/// Every graph that the project and its libraries list, used or not.
pub(super) struct Graphs<'p> {
    /// The top graph is the first one.
    sources: Vec<Source<'p>>,
    /// Graphs beside the top graph.
    ids: Ids<'p>,
    /// Graph of each block that instantiates one, by the name of the block.
    /// A reference with an error is left out.
    targets: BTreeMap<(GraphId, &'p str), GraphId>,
    /// Every graph after those that it instantiates.
    order: Vec<GraphId>,
    /// Graphs above [`MAX_BLOCKS`].
    oversized: BTreeSet<GraphId>,
}

/// Graphs by library, `None` for the project, and name.
type Ids<'p> = BTreeMap<(Option<&'p str>, &'p str), GraphId>;

/// Result of looking up a reference.
enum Found {
    Graph(GraphId),
    Unknown,
    /// The project lacks the library, which has an error of its own.
    MissingLibrary,
}

impl<'p> Graphs<'p> {
    pub(super) const TOP: GraphId = GraphId(0);

    /// Collects the graphs and checks the references between them.
    pub(super) fn read(project: &'p LoadedProject, diagnostics: &mut Vec<Diagnostic>) -> Self {
        let mut sources = vec![Source {
            file: project.top(),
            scope: Scope::Top,
        }];
        let mut ids = Ids::new();
        let own = project.graphs().map(|graph| (None, Scope::Project, graph));
        let libraries = project.libraries().iter().flat_map(|library| {
            let name = library.entry().name.value.as_str();
            let graphs = library.graphs();
            graphs.map(move |graph| (Some(name), Scope::Library(library), graph))
        });
        for (library, scope, (name, file)) in own.chain(libraries) {
            ids.insert((library, name.as_str()), GraphId(sources.len()));
            sources.push(Source { file, scope });
        }

        let mut graphs = Self {
            sources,
            ids,
            targets: BTreeMap::new(),
            order: Vec::new(),
            oversized: BTreeSet::new(),
        };
        for (index, source) in graphs.sources.iter().enumerate() {
            for (block, reference) in instances(source.content()) {
                match find(project, &graphs.ids, source.scope, &reference.value) {
                    Found::Graph(target) => {
                        let key = (GraphId(index), block.name.value.as_str());
                        graphs.targets.insert(key, target);
                    }
                    Found::Unknown => {
                        let headline = format!("Unknown graph {}", reference.value);
                        diagnostics.push(source.error(reference.span, REFERENCE, headline));
                    }
                    Found::MissingLibrary => {}
                }
            }
        }
        graphs.sort(diagnostics);
        graphs.limit(diagnostics);
        graphs
    }

    /// Returns the graph that a reference of the project names.
    pub(super) fn get(&self, reference: &GraphReference) -> Option<GraphId> {
        let key = match reference {
            GraphReference::Own(graph) => (None, graph.as_str()),
            GraphReference::Library { library, graph } => (Some(library.as_str()), graph.as_str()),
        };
        self.ids.get(&key).copied()
    }

    /// Returns the reference by which the project names a graph; `None` for the
    /// top graph.
    pub(super) fn reference(&self, id: GraphId) -> Option<GraphReference> {
        let (key, _) = self.ids.iter().find(|(_, other)| **other == id)?;
        let (library, graph) = key;
        let graph = Name::new(graph)?;
        Some(match library {
            None => GraphReference::Own(graph),
            Some(library) => GraphReference::Library {
                library: Name::new(library)?,
                graph,
            },
        })
    }

    pub(super) fn source(&self, id: GraphId) -> Source<'p> {
        self.sources[id.0]
    }

    /// Returns the number of graphs, whose indices count from 0.
    pub(super) fn len(&self) -> usize {
        self.sources.len()
    }

    /// Returns the graphs, each after those that it instantiates.
    pub(super) fn order(&self) -> &[GraphId] {
        &self.order
    }

    /// Returns the graph that a block instantiates; `None` when the reference
    /// or the graph has an error that keeps it from being instantiated.
    pub(super) fn target(&self, graph: GraphId, block: &str) -> Option<GraphId> {
        self.targets.get(&(graph, block)).copied()
    }

    /// Returns whether a graph has more blocks than the compiler takes.
    pub(super) fn is_oversized(&self, graph: GraphId) -> bool {
        self.oversized.contains(&graph)
    }

    /// Returns the graphs beside the top graph that no graph instantiates,
    /// without the library graphs that [`foreign`](Self::foreign) returns.
    pub(super) fn unused(&self) -> impl Iterator<Item = GraphId> {
        let used: BTreeSet<GraphId> = self.targets.values().copied().collect();
        let foreign = self.foreign();
        let ids = (1..self.sources.len()).map(GraphId);
        ids.filter(move |id| !used.contains(id) && !foreign.contains(id) && !self.is_oversized(*id))
    }

    /// Returns the library graphs that no graph of the project uses, directly
    /// or not. A library can have graphs for modules of other boards.
    pub(super) fn foreign(&self) -> BTreeSet<GraphId> {
        let ids = (0..self.sources.len()).map(GraphId);
        let is_library = |id: &GraphId| matches!(self.sources[id.0].scope, Scope::Library(_));
        let mut foreign: BTreeSet<GraphId> = ids.filter(is_library).collect();
        // A graph comes after those that it instantiates.
        for user in self.order.iter().rev() {
            if !foreign.contains(user) {
                let targets = self.targets.range((*user, "")..);
                let targets = targets.take_while(|((graph, _), _)| graph == user);
                for (_, target) in targets {
                    foreign.remove(target);
                }
            }
        }
        foreign
    }

    /// Finds the order of the graphs with a depth-first search. A reference to
    /// a graph on the path closes a loop: it is an error and no target.
    fn sort(&mut self, diagnostics: &mut Vec<Diagnostic>) {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum State {
            New,
            OnPath,
            Done,
        }
        let mut states = vec![State::New; self.sources.len()];
        for root in (0..self.sources.len()).map(GraphId) {
            if states[root.0] != State::New {
                continue;
            }
            states[root.0] = State::OnPath;
            // A path of its own, as nothing limits the depth of the files.
            let mut path = vec![(root, instances(self.source(root).content()))];
            while let Some((graph, blocks)) = path.last_mut() {
                let graph = *graph;
                let Some((block, reference)) = blocks.next() else {
                    states[graph.0] = State::Done;
                    self.order.push(graph);
                    path.pop();
                    continue;
                };
                let name = block.name.value.as_str();
                let Some(target) = self.target(graph, name) else {
                    continue;
                };
                match states[target.0] {
                    State::New => {
                        states[target.0] = State::OnPath;
                        path.push((target, instances(self.source(target).content())));
                    }
                    State::OnPath => {
                        self.targets.remove(&(graph, name));
                        let headline = format!("Recursive graph {}", reference.value);
                        let source = self.source(graph);
                        diagnostics.push(source.error(reference.span, GRAPH, headline));
                    }
                    State::Done => {}
                }
            }
        }
    }

    /// Reports the graphs above the limit of blocks. They have no instances,
    /// so a graph that holds them has no error.
    fn limit(&mut self, diagnostics: &mut Vec<Diagnostic>) {
        let mut sizes = vec![0_u64; self.sources.len()];
        for graph in &self.order {
            let source = self.sources[graph.0];
            let mut size = source.content().blocks.len() as u64;
            for (block, _) in instances(source.content()) {
                if let Some(target) = self.targets.get(&(*graph, block.name.value.as_str())) {
                    size = size.saturating_add(sizes[target.0]);
                }
            }
            if size > MAX_BLOCKS {
                let headline = format!("Expected at most {MAX_BLOCKS} blocks, found {size}");
                diagnostics.push(source.error(source.header(), GRAPH, headline));
                self.oversized.insert(*graph);
            } else {
                sizes[graph.0] = size;
            }
        }
        let oversized = &self.oversized;
        self.targets.retain(|_, target| !oversized.contains(target));
    }
}

/// Returns the blocks that instantiate graphs.
fn instances(graph: &Graph) -> impl Iterator<Item = (&Block, &At<GraphReference>)> {
    graph.blocks.iter().filter_map(|block| match &block.kind {
        BlockKind::Graph { reference, .. } => Some((block, reference)),
        BlockKind::Module(_) => None,
    })
}

fn find(
    project: &LoadedProject,
    ids: &Ids<'_>,
    scope: Scope<'_>,
    reference: &GraphReference,
) -> Found {
    let get = |library, graph: &str| match ids.get(&(library, graph)) {
        Some(id) => Found::Graph(*id),
        None => Found::Unknown,
    };
    match (scope, reference) {
        (Scope::Library(library), GraphReference::Own(graph)) => {
            get(Some(library.entry().name.value.as_str()), graph)
        }
        (_, GraphReference::Own(graph)) => get(None, graph),
        (Scope::Library(own), GraphReference::Library { library, graph }) => {
            if own.file().content().libraries.get(library).is_none() {
                return Found::Unknown;
            }
            if project.libraries().get(library).is_none() {
                return Found::MissingLibrary;
            }
            get(Some(library.as_str()), graph)
        }
        (_, GraphReference::Library { library, graph }) => get(Some(library.as_str()), graph),
    }
}
