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

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use nf_core::catalog::symbol::ParamLinks;
use nf_core::catalog::{Direction, Least, Presence, Units};
use nf_core::compile::{Allocation, Compiled, Computed, WireTarget, Wiring, compile, computed};
use nf_core::model::{
    ArgumentValue, Block, BlockKind, Graph, GraphReference, HierarchicalName, Items, LoadedProject,
    Name, Named, Orientation, ParamValue, Point, Size, Source,
};
use nf_layout::{Annotations, Caution, Connections, GraphDiagram, Interface};

use crate::command::{Command, NewBlock, NewBlockKind};
use crate::contents::{self, Content, Contents};
use crate::copy::free_name;
use crate::edit;
use crate::labels;
use crate::misplaced::TopOnly;
use crate::problem::{Faults, Problem};
use crate::revision::{Revision, Revisions};
use crate::shown::{self, Given, Project, Scope};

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
    /// Follows from the project. The window asks for it in each frame.
    allocation: Arc<OnceLock<Allocation>>,
    /// By the path of the graph, for the same reason.
    cautions: Arc<OnceLock<BTreeMap<String, Caution>>>,
    top_only: Arc<OnceLock<TopOnly>>,
}

/// Gives a project of no workspace, such as one that exists in memory only. Its version says
/// nothing.
impl From<LoadedProject> for Snapshot {
    fn from(project: LoadedProject) -> Self {
        Self::new(Version::default(), Arc::new(project))
    }
}

/// Tells whether both are the same state of the same workspace.
impl PartialEq for Snapshot {
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version && Arc::ptr_eq(&self.project, &other.project)
    }
}

impl Contents for Snapshot {
    fn content(&self, path: &str, block: &Block) -> Option<Content<'_>> {
        Some(match &block.kind {
            BlockKind::Module(module) => {
                let catalog = self.project.catalog();
                Content::Module(
                    catalog.modules.get(&module.value)?,
                    catalog.symbol_of(block),
                )
            }
            BlockKind::Graph { reference, .. } => {
                let (holder, _) = self.graph(path)?;
                let (file, graph) = target(&self.project, holder.owner, &reference.value)?;
                Content::Graph(file.path, graph)
            }
        })
    }
}

impl Project for Snapshot {
    fn top(&self) -> Option<(&str, &Graph)> {
        let top = self.project.top();
        Some((top.path(), top.content()))
    }

    fn units(&self) -> Option<&Units> {
        Some(&self.project.catalog().units)
    }

    fn given(&self, name: &str) -> Given<'_> {
        match self.value(name) {
            Some((_, value)) => Given::Value(value),
            None => Given::Missing,
        }
    }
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

impl GraphOwner<'_> {
    /// Returns how a file of the project names the graph; `None` for the top graph, which has
    /// no name, and for a file whose name is not one of a graph.
    pub fn reference(&self) -> Option<GraphReference> {
        match self {
            Self::Top => None,
            Self::Project { name } => Name::new(name).map(GraphReference::Own),
            Self::Library { library, name } => Some(GraphReference::Library {
                library: Name::new(library)?,
                graph: Name::new(name)?,
            }),
        }
    }
}

/// Module or graph that a block can instantiate.
#[derive(Debug, Clone, PartialEq)]
pub struct Part<'a> {
    pub kind: NewBlockKind,
    /// Name without the library.
    pub name: &'a str,
    pub doc: &'a str,
    /// What a user has to know before adding it.
    pub caution: Option<Cow<'a, Caution>>,
}

/// What the compiler finds out about a [`Snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysis {
    /// State that the other fields belong to.
    pub version: Version,
    /// Errors, warnings, then infos, each in the order in which the compiler reports them.
    pub problems: Vec<Problem>,
    /// Errors and warnings by block.
    pub faults: Faults,
    pub computed: Computed,
}

/// Names in a graph that values of the variables files have.
#[derive(Debug, Default)]
pub(crate) struct ValuedNames {
    pub(crate) blocks: BTreeSet<String>,
    pub(crate) params: BTreeSet<String>,
}

impl Snapshot {
    pub(crate) fn new(version: Version, project: Arc<LoadedProject>) -> Self {
        Self {
            version,
            project,
            allocation: Arc::default(),
            cautions: Arc::default(),
            top_only: Arc::default(),
        }
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn project(&self) -> &LoadedProject {
        &self.project
    }

    /// Returns the peripherals with the pins and DMA streams that they take.
    pub fn allocation(&self) -> &Allocation {
        self.allocation
            .get_or_init(|| Allocation::of(&self.project))
    }

    /// Runs the compiler. For a thread beside the one of the window.
    pub fn analyse(&self) -> Analysis {
        self.compile().0
    }

    /// Runs the compiler once for its findings and its output, which a project with errors
    /// does not have.
    pub fn compile(&self) -> (Analysis, Option<Compiled>) {
        let (diagnostics, compiled) = match compile(&self.project) {
            Ok(compiled) => (compiled.diagnostics.clone(), Some(compiled)),
            Err(diagnostics) => (diagnostics, None),
        };
        let problems = self.problems(diagnostics, |_| true);
        let analysis = Analysis {
            version: self.version,
            faults: self.faults(&problems),
            problems,
            computed: computed(&self.project),
        };
        (analysis, compiled)
    }

    /// Returns the errors and warnings among findings by block.
    pub fn faults(&self, problems: &[Problem]) -> Faults {
        Faults::new(self, problems, &[])
    }

    /// Returns the faults of findings as [`faults`](Self::faults) does, and those of `notes`,
    /// which are infos that mark their blocks as well.
    pub fn faults_with(&self, problems: &[Problem], notes: &[Problem]) -> Faults {
        Faults::new(self, problems, notes)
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

    /// Returns the project paths of the graphs that `file` means in an annotation
    /// `#@ origin` of a netlist, or as a project path. The graph with that project path
    /// comes first. Files of two libraries can have the same name in annotations.
    pub fn graphs_of(&self, file: &str) -> Vec<&str> {
        let own = self.graph(file).map(|(own, _)| own.path);
        let mut paths: Vec<&str> = own.into_iter().collect();
        for library in self.project.libraries() {
            for (_, graph) in library.graphs() {
                let path = graph.path();
                // A library can list a file under two names.
                if library.annotation_path(path) == file && !paths.contains(&path) {
                    paths.push(path);
                }
            }
        }
        paths
    }

    /// Returns the instances on the way from the top graph to `instance`, a hierarchical
    /// name: the name of each block with the project path of its graph. `None` when the
    /// project has no such instance.
    pub fn instances_to<'a>(&'a self, instance: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
        let mut path = self.project.top().path();
        let blocks = instance.split('/').map(|block| {
            path = self.target(path, block)?;
            Some((block, path))
        });
        blocks.collect()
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

    /// Returns the names in `show` of a block that its module or its graph does not have;
    /// none when neither is known.
    pub fn unknown_shown(&self, path: &str, block: &str) -> Vec<&str> {
        let block = self.graph(path).and_then(|(_, own)| own.blocks.get(block));
        let Some(block) = block else {
            return Vec::new();
        };
        let known: Vec<&str> = match self.content(path, block) {
            Some(Content::Module(module, _)) => module
                .showable(block.input_names())
                .map(|own| own.name)
                .collect(),
            Some(Content::Graph(_, graph)) => graph.showable().collect(),
            None => return Vec::new(),
        };
        let shown = block.shown.iter().map(|name| name.value.as_str());
        shown.filter(|name| !known.contains(name)).collect()
    }

    /// Returns whether it is an error that an input of a block has no source: the file has
    /// the input without one, or does not have an input that the block needs. A list needs
    /// its first input only.
    pub fn lacks_source(&self, path: &str, block: &str, input: &str) -> bool {
        let block = self.graph(path).and_then(|(_, own)| own.blocks.get(block));
        let Some(block) = block else {
            return false;
        };
        if let Some(input) = block.inputs.get(input) {
            return input.source == Source::Open;
        }
        match self.content(path, block) {
            Some(Content::Module(module, _)) => {
                let presence = |name| Some(module.input(name)?.kind.presence());
                match presence(input) {
                    Some(Presence::Required) => true,
                    Some(list @ Presence::List(Least::One)) => {
                        !block.input_names().any(|own| presence(own) == Some(list))
                    }
                    Some(Presence::List(Least::Zero) | Presence::Optional) | None => false,
                }
            }
            Some(Content::Graph(_, graph)) => graph.inports.get(input).is_some(),
            None => false,
        }
    }

    /// Returns whether an input of a block is the free one of a list that needs no further
    /// input.
    pub fn is_spare_input(&self, path: &str, block: &str, input: &str) -> bool {
        let block = self.graph(path).and_then(|(_, own)| own.blocks.get(block));
        block.is_some_and(|block| match self.content(path, block) {
            Some(Content::Module(module, _)) => {
                module.spare_input(block.input_names()) == Some(input)
            }
            Some(Content::Graph(..)) | None => false,
        })
    }

    /// Returns the diagram of the graph at `path`. A block whose module or graph
    /// is not known has the ports that the graph shows.
    pub fn diagram(&self, path: &str) -> Option<GraphDiagram<'_>> {
        let (_, graph) = self.graph(path)?;
        self.diagram_of(path, graph)
    }

    /// Returns the diagram of the graph at `path` with the values that params have in
    /// some of its instances, while [`diagram`](Self::diagram) stands for all.
    pub fn diagram_in(&self, path: &str, scope: Scope<'_>) -> Option<GraphDiagram<'_>> {
        let (_, graph) = self.graph(path)?;
        Some(self.drawn(path, graph, scope))
    }

    /// Returns the diagram of `graph` as if the file at `path` had this content.
    pub fn diagram_of<'a>(&'a self, path: &str, graph: &'a Graph) -> Option<GraphDiagram<'a>> {
        self.graph(path)?;
        let scope = Scope {
            root: path,
            instance: "",
        };
        Some(self.drawn(path, graph, scope))
    }

    fn drawn<'a>(&'a self, path: &str, graph: &'a Graph, scope: Scope<'_>) -> GraphDiagram<'a> {
        let caution = |path: &str, _: &_| self.caution(path).cloned();
        contents::diagram(self, path, graph, scope, caution)
    }

    /// Returns what a user has to know about the blocks in the graph at `path`, those in
    /// its instances included.
    pub fn caution(&self, path: &str) -> Option<&Caution> {
        let cautions = self.cautions.get_or_init(|| {
            let graphs = list(&self.project).into_iter();
            contents::cautions(self, graphs.map(|(file, graph)| (file.path, graph)))
        });
        cautions.get(path)
    }

    pub(crate) fn top_only(&self) -> &TopOnly {
        self.top_only.get_or_init(|| TopOnly::of(self))
    }

    /// Returns the content that the graph at `path` has after commands; `None`
    /// when they do not apply. The state stays.
    ///
    /// Only the checks of the single commands run, so the commands can still be
    /// refused.
    pub fn preview(&self, path: &str, commands: &[Command]) -> Option<Graph> {
        edit::preview(&self.project, path, commands)
    }

    /// Returns the revisions of the files that an edit of the graph at `path`
    /// depends on: the graph itself, and the graphs that its blocks instantiate,
    /// which give the names of their ports.
    pub fn revisions(&self, path: &str) -> Revisions {
        let blocks = self.graph(path).into_iter();
        let blocks = blocks.flat_map(|(_, graph)| &graph.blocks);
        let targets = blocks.filter_map(|block| self.target(path, block.name()));
        let mut paths: BTreeSet<&str> = targets.collect();
        paths.insert(path);
        let revision = |path: &str| Some((path.to_owned(), self.revision(path)?));
        paths.into_iter().filter_map(revision).collect()
    }

    /// Returns the revisions of the project file and of the files that it lists, without
    /// those of the catalog and of libraries.
    pub fn own_revisions(&self) -> Revisions {
        let file = self.project.project();
        let own = edit::own_files(file.content()).map(|(path, _)| path.as_str());
        let paths = own.chain([file.path()]);
        let revision = |path: &str| Some((path.to_owned(), self.revision(path)?));
        paths.filter_map(revision).collect()
    }

    /// Returns the param of the project that `param` of an instance stands for. A
    /// bound one stands for the param that it is bound to. `instance` has the names
    /// of the blocks from the top graph down, joined by `/`, and is empty for the
    /// top graph. `None` when a block is no instance.
    pub fn project_param(&self, instance: &str, param: &str) -> Option<HierarchicalName> {
        HierarchicalName::new(&shown::origin(self, instance, param)?.name)
    }

    /// Returns the value that the variables files give a param of the project, with
    /// the path of the file. The last file with a value applies.
    pub fn value(&self, param: &str) -> Option<(&str, &ParamValue)> {
        self.project.variables().iter().rev().find_map(|file| {
            let value = file.content().values.get(param)?;
            Some((file.path(), &value.value.value))
        })
    }

    /// Returns the revisions of the files that a change of the value of a param of
    /// the project depends on: the variables files, and the graphs that its name
    /// leads through.
    pub fn value_revisions(&self, param: &str) -> Revisions {
        let files = self.project.variables().iter().map(|file| file.path());
        let mut paths: BTreeSet<&str> = files.collect();
        let mut path = Some(self.project.top().path());
        for name in param.split('/') {
            let Some(present) = path else { break };
            paths.insert(present);
            path = self.target(present, name);
        }
        let revision = |path: &str| Some((path.to_owned(), self.revision(path)?));
        paths.into_iter().filter_map(revision).collect()
    }

    /// Returns the revision of an input file.
    pub fn revision(&self, path: &str) -> Option<Revision> {
        let mut inputs = self.project.inputs();
        let input = inputs.find(|file| file.name == path)?;
        Some(Revision::of(&input.bytes))
    }

    /// Lists what a block can instantiate: the modules of the catalog, the graphs
    /// of the project, then those of each library, all sorted by name.
    pub fn parts(&self) -> Vec<Part<'_>> {
        let modules = self.project.catalog().modules.iter();
        let modules = modules.filter_map(|module| {
            Some(Part {
                kind: NewBlockKind::Module(Name::new(&module.name)?),
                name: &module.name,
                doc: &module.doc,
                caution: Caution::of_module(module).map(Cow::Owned),
            })
        });
        let graphs = list(&self.project).into_iter();
        let graphs = graphs.filter_map(|(file, graph)| {
            let (GraphOwner::Project { name } | GraphOwner::Library { name, .. }) = file.owner
            else {
                return None;
            };
            let reference = file.owner.reference()?;
            let params = BTreeMap::new();
            Some(Part {
                kind: NewBlockKind::Graph { reference, params },
                name,
                doc: graph.doc.as_deref().unwrap_or_default(),
                caution: self.caution(file.path).map(Cow::Borrowed),
            })
        });
        modules.chain(graphs).collect()
    }

    /// Returns a graph that has only a new block of a part, with the name of the part and
    /// without a schedule. [`diagram_of`](Self::diagram_of) draws it for a list of parts.
    pub fn sample(&self, part: &Part<'_>) -> Option<Graph> {
        let block = edit::bare(&Name::new(part.name)?, &part.kind);
        Some(Graph {
            doc: None,
            schedules: Items::default(),
            params: Items::default(),
            inports: Items::default(),
            outports: Items::default(),
            labels: Items::default(),
            blocks: Items::new(vec![block])?,
            notes: Vec::new(),
        })
    }

    /// Returns the project paths of the graphs that contain an instance of the graph at
    /// `path`, at any depth, and this path. A block of the graph that instantiates one of
    /// them would make the graph contain itself, which the compiler refuses.
    pub fn containers<'a>(&'a self, path: &'a str) -> BTreeSet<&'a str> {
        let mut holders: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (file, graph) in list(&self.project) {
            for block in &graph.blocks {
                if let BlockKind::Graph { reference, .. } = &block.kind
                    && let Some((inner, _)) = target(&self.project, file.owner, &reference.value)
                {
                    holders.entry(inner.path).or_default().push(file.path);
                }
            }
        }
        let mut found = BTreeSet::new();
        let mut open = vec![path];
        while let Some(path) = open.pop() {
            if found.insert(path) {
                open.extend(holders.get(path).into_iter().flatten());
            }
        }
        found
    }

    /// Returns the project path of the graph that a block of `kind` in the graph at
    /// `path` instantiates; `None` for a module and for an unknown graph.
    pub fn part_path(&self, path: &str, kind: &NewBlockKind) -> Option<&str> {
        let NewBlockKind::Graph { reference, .. } = kind else {
            return None;
        };
        let (holder, _) = self.graph(path)?;
        let (file, _) = target(&self.project, holder.owner, reference)?;
        Some(file.path)
    }

    /// Returns the revision of the file that a new block of the graph at `path`
    /// takes its ports from; `None` for a module.
    pub fn part_revision(&self, path: &str, kind: &NewBlockKind) -> Option<(String, Revision)> {
        let file = self.part_path(path, kind)?;
        Some((file.to_owned(), self.revision(file)?))
    }

    /// Returns a block of `kind` for the graph at `path`, with a name that is
    /// free, and its size in the diagram. `None` when the graph or the kind is
    /// not known.
    ///
    /// A block runs on the schedule of the graph when there is only one. Every
    /// other argument without a default is left out: the graph stays a valid
    /// file, and the compiler reports what is missing.
    pub fn new_block(&self, path: &str, kind: NewBlockKind, at: Point) -> Option<(NewBlock, Size)> {
        let (holder, graph) = self.graph(path)?;
        let (interface, base, runs_on): (_, _, Vec<&str>) = match &kind {
            NewBlockKind::Module(name) => {
                let catalog = self.project.catalog();
                let module = catalog.modules.get(name)?;
                // The new block reads no param.
                let symbol = catalog.symbol(name, ParamLinks::of_count(0));
                let arguments = module.arguments.iter().filter(|argument| {
                    let direction = Direction::In;
                    argument.kind.direction() == Some(direction) && !argument.kind.is_optional()
                });
                let names = arguments.map(|argument| argument.name.as_str());
                (Interface::Module(module, symbol), name, names.collect())
            }
            NewBlockKind::Graph { reference, .. } => {
                let (_, content) = target(&self.project, holder.owner, reference)?;
                let (GraphReference::Own(name) | GraphReference::Library { graph: name, .. }) =
                    reference;
                let names = content.schedules.iter().map(|port| port.name());
                (Interface::Graph(content), name, names.collect())
            }
        };
        let schedule = match graph.schedules.as_slice() {
            [schedule] => Some(schedule.name()),
            _ => None,
        };
        let arguments = runs_on.into_iter().filter_map(|argument| {
            let schedule = ArgumentValue::Text(schedule?.to_owned());
            Some((Name::new(argument)?, schedule))
        });
        let taken = self.taken_names(path, graph);
        let block = NewBlock {
            graph: path.to_owned(),
            name: free_name(base, "block", |name| !taken.contains(name))?,
            at,
            orient: Orientation::default(),
            size: None,
            doc: None,
            arguments: arguments.collect(),
            shown: BTreeSet::new(),
            inputs: BTreeMap::new(),
            outputs: BTreeMap::new(),
            kind,
        };
        Some((block, interface.default_size()))
    }

    /// Returns a name for a new label of the graph at `path` that no block and no label
    /// has: `base`, or `base` with a number.
    pub fn free_label(&self, path: &str, base: &str) -> Option<Name> {
        let (_, graph) = self.graph(path)?;
        let taken = self.taken_names(path, graph);
        free_name(base, "label", |name| !taken.contains(name))
    }

    /// Returns the readers of each tag of a label that has one, in the order of the
    /// tags. A removal of the tag or of the label leaves these inputs without a source.
    pub fn label_readers(&self, path: &str, label: &str) -> Vec<(&Name, Vec<WireTarget>)> {
        let Some((_, graph)) = self.graph(path) else {
            return Vec::new();
        };
        let label = graph.labels.get(label).into_iter();
        label
            .flat_map(|label| labels::tag_readers(graph, label))
            .collect()
    }

    /// Returns the names that a new block of the graph at `path` cannot have, those of
    /// labels among them. A name that a stage lists or that a value leads through is one
    /// of them: neither was meant for the new block.
    pub(crate) fn taken_names(&self, path: &str, graph: &Graph) -> BTreeSet<String> {
        let is_top = path == self.project.top().path();
        let stages = self.project.project().content().output.stages.iter();
        let stages = stages.filter(|_| is_top).filter_map(|s| s.include.as_ref());
        let included = stages.flat_map(|include| &include.blocks);
        let included = included.map(|block| block.value.to_string());
        let labels = graph.labels.iter().map(Named::name);
        let present = graph.blocks.iter().map(Named::name).chain(labels);
        let present = present.map(ToOwned::to_owned);
        let names = present.chain(included).collect::<BTreeSet<_>>();
        &names | &self.valued_names(path).blocks
    }

    /// Returns the names of blocks and params that the values of the variables files
    /// lead through in the graph at `path`, whether it has them or not.
    pub(crate) fn valued_names(&self, path: &str) -> ValuedNames {
        let files = self.project.variables().iter();
        let values = files.flat_map(|file| &file.content().values);
        let mut names = ValuedNames::default();
        for value in values {
            let mut present = Some(self.project.top().path());
            let mut segments = value.name().split('/').peekable();
            while let (Some(graph), Some(name)) = (present, segments.next()) {
                let is_block = segments.peek().is_some();
                if graph == path {
                    let kind = if is_block {
                        &mut names.blocks
                    } else {
                        &mut names.params
                    };
                    kind.insert(name.to_owned());
                }
                present = self.target(graph, name);
            }
        }
        names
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
