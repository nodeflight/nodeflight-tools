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

//! Loads a project with every file that it names.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use nf_kdl::Shown;

use super::file::Failure;
use super::{
    At, DevicePath, Digest, File, FileDigest, Graph, GraphEntry, Hardware, HierarchicalName, Items,
    Library, LibraryEntry, Name, Named, Place, Project, ProjectPath, RecordedChannel, Scenario,
    SourceFile, Variables, Waveform, rules,
};
use crate::catalog::{Export, Listing, Origin, Sources};
use crate::diagnostic::{self, Diagnostic, at_start};
use crate::format::{FileKind, Format};
use crate::netlist::{Directory, Files, Keyword, ReadError, WriteError, Writer};
use crate::reader::{self, IO, LIBRARY, Location, NAME, PATH};
use crate::schema::Model;

/// Project with the content of every file that it names.
///
/// The files passed the first two phases of the checks. [`check`](Self::check)
/// runs the third.
///
/// The fields are open to the crate for the test bench of a scenario, which is a
/// changed copy of its project.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedProject {
    pub(crate) project: File<Project>,
    pub(crate) top: File<Graph>,
    /// Graphs that the project lists beside the top graph, by name.
    pub(crate) graphs: BTreeMap<Name, File<Graph>>,
    pub(crate) hardware: Option<File<Hardware>>,
    pub(crate) variables: Vec<File<Variables>>,
    pub(crate) libraries: Items<LoadedLibrary>,
    pub(crate) catalog: Box<Export>,
    inputs: BTreeMap<ProjectPath, Arc<SourceFile>>,
    symbol_files: Vec<SourceFile>,
    pub(crate) order: BlockOrder,
}

/// What decides the execution order of the blocks of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BlockOrder {
    /// The compiler, from the wires.
    Computed,
    /// The project that a test bench is cut from: names of blocks in their order.
    /// Those that one schedule runs in a stage keep it.
    Kept(Vec<HierarchicalName>),
}

/// Library of a loaded project with its graphs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedLibrary {
    entry: LibraryEntry,
    file: File<Library>,
    pub(crate) graphs: BTreeMap<Name, File<Graph>>,
}

impl Named for LoadedLibrary {
    /// Returns the name that the project gives the library.
    fn name(&self) -> &str {
        &self.entry.name.value
    }
}

impl LoadedLibrary {
    /// Returns the node of the project that lists the library.
    pub fn entry(&self) -> &LibraryEntry {
        &self.entry
    }

    /// Returns the `.nflib` file.
    pub fn file(&self) -> &File<Library> {
        &self.file
    }

    /// Returns the graph `name`.
    pub fn graph(&self, name: &str) -> Option<&File<Graph>> {
        self.graphs.get(name)
    }

    /// Returns the graphs with their names, sorted.
    pub fn graphs(&self) -> impl Iterator<Item = (&Name, &File<Graph>)> {
        self.graphs.iter()
    }

    /// Returns the path that annotations of a netlist have for the file of the library at
    /// a project path: the last component of the library path and the path below it.
    pub fn annotation_path(&self, path: &str) -> String {
        let entry = self.entry.path.value.as_str();
        let name = entry.rsplit('/').next().unwrap_or(entry);
        // The library file is directly in the directory.
        let file = self.file.path();
        let directory = file.rsplit_once('/').map_or("", |(directory, _)| directory);
        let inner = path.strip_prefix(directory).unwrap_or(path);
        format!("{name}/{}", inner.trim_start_matches('/'))
    }
}

impl LoadedProject {
    /// Loads the project file at `path` of the host with the files that it
    /// names, as [`load`](Self::load) does.
    pub fn open(path: &Path) -> Result<Self, Vec<Diagnostic>> {
        let (file, directory) = open(path)?;
        Self::load(file, &directory)
    }

    /// Loads the files that `project` names. Its name is the one of the file
    /// without directory, and `files` serves the directory that holds it, by
    /// project paths.
    ///
    /// Returns the sorted errors of the first phase that finds any: files
    /// that cannot be found, read or parsed, then nodes that do not fit the
    /// tables.
    pub fn load(project: SourceFile, files: &impl Listing) -> Result<Self, Vec<Diagnostic>> {
        let (project, mut loader) = Loader::start(project, files)?;
        let parts = loader.parts(&project, "");
        let entry = &project.content().catalog;
        let catalog = loader.catalog(&project, entry.node, &entry.path);
        loader.finish(project, parts, catalog)
    }

    /// Replaces the output directory by `directory`, and the boot file of the
    /// catalog by one that includes the output and nothing else.
    ///
    /// A device without the disk of the project, such as the simulation, loads
    /// the compiled project from there. The config digest covers the `inc`
    /// lines, so it differs from the one of the unchanged project. The param
    /// digest leaves out the `var` lines of the replaced boot file. The input
    /// files keep their bytes, so locks and source digests are those of the
    /// project on disk.
    #[must_use]
    pub fn relocated(mut self, directory: DevicePath) -> Self {
        let mut boot = Writer::default();
        // The path of another netlist of the output exceeds the limit of a line
        // as well, which the compiler reports.
        let main = format!("{directory}/main.nfnet");
        let _: Result<(), WriteError> = boot.instruction(Keyword::Inc, &[main]);
        self.catalog.boot.bytes = boot.finish().into_bytes();
        self.project.content_mut().output.directory.value = directory;
        self
    }

    /// Returns the `.nfproj` file.
    pub fn project(&self) -> &File<Project> {
        &self.project
    }

    /// Returns the top graph.
    pub fn top(&self) -> &File<Graph> {
        &self.top
    }

    /// Returns the graph `name` that the project lists beside the top graph.
    pub fn graph(&self, name: &str) -> Option<&File<Graph>> {
        self.graphs.get(name)
    }

    /// Returns the graphs that the project lists beside the top graph with
    /// their names, sorted.
    pub fn graphs(&self) -> impl Iterator<Item = (&Name, &File<Graph>)> {
        self.graphs.iter()
    }

    /// Returns the hardware file.
    pub fn hardware(&self) -> Option<&File<Hardware>> {
        self.hardware.as_ref()
    }

    /// Returns the variables files in the order in which they apply.
    pub fn variables(&self) -> &[File<Variables>] {
        &self.variables
    }

    /// Returns the libraries, sorted by name.
    pub fn libraries(&self) -> &Items<LoadedLibrary> {
        &self.libraries
    }

    /// Returns the catalog.
    pub fn catalog(&self) -> &Export {
        &self.catalog
    }

    /// Returns every input file once, with its project path as name, sorted. The
    /// output depends on their content.
    pub fn inputs(&self) -> impl Iterator<Item = &SourceFile> {
        self.inputs.values().map(Arc::as_ref)
    }

    /// Returns every file that the project was read from: the input files, then the
    /// symbol files of the catalog, on which no output depends.
    pub fn files(&self) -> impl Iterator<Item = &SourceFile> {
        self.inputs().chain(&self.symbol_files)
    }

    /// Returns path and SHA-256 of every input file, as a manifest lists
    /// them.
    pub fn input_digests(&self) -> Vec<FileDigest<ProjectPath>> {
        let digest = |(path, file): (&ProjectPath, &Arc<SourceFile>)| FileDigest {
            path: path.clone(),
            sha256: Digest::of(&file.bytes),
        };
        self.inputs.iter().map(digest).collect()
    }

    /// Checks the rules within each file, those of the library list, and the
    /// paths and digests of the `ai` node. Returns the sorted diagnostics.
    ///
    /// These are the rules of the third phase that need neither the content
    /// of the catalog nor the netlist. [`compile`](crate::compile::compile) checks them
    /// together with the others.
    pub fn check(&self) -> Vec<Diagnostic> {
        let mut errors = Vec::new();
        rules::project(&self.project, &mut errors);
        rules::access(&self.project, &self.inputs, &mut errors);
        rules::graph(&self.top, &mut errors);
        for graph in self.graphs.values() {
            rules::graph(graph, &mut errors);
        }
        for library in &self.libraries {
            rules::library(&library.file, &mut errors);
            for graph in library.graphs.values() {
                rules::graph(graph, &mut errors);
            }
            self.check_library(library, &mut errors);
        }
        diagnostic::sort(&mut errors);
        errors
    }

    /// Checks name and version of a library, and the libraries that it needs.
    fn check_library(&self, library: &LoadedLibrary, errors: &mut Vec<Diagnostic>) {
        let entry = &library.entry;
        let content = library.file.content();
        let (expected, found) = (&entry.name, &content.name.value);
        if expected.value != *found {
            let headline = format!("Expected library {}, found {found}", expected.value);
            errors.push(self.project.error(expected.span, LIBRARY, headline));
        }
        let release = content.version.value;
        let required = entry.version.value;
        if !required.accepts(release) {
            let headline = format!("Expected version {required}, found {release}");
            errors.push(self.project.error(entry.version.span, LIBRARY, headline));
        }
        for needed in &content.libraries {
            // A library that names itself has an error of its own.
            if needed.name.value == *found {
                continue;
            }
            let name = &needed.name.value;
            let Some(other) = self.libraries.get(name) else {
                let headline = format!("Missing library {name}, used by {found}");
                let place = self.project.header();
                errors.push(self.project.error(place.span, LIBRARY, headline));
                continue;
            };
            let release = other.file.content().version.value;
            let required = needed.version.value;
            if !required.accepts(release) {
                let headline = format!("Expected version {required}, found {release}");
                errors.push(library.file.error(needed.version.span, LIBRARY, headline));
            }
        }
    }
}

/// Scenario with its project and the content of every file that the two name.
///
/// The files passed the first two phases of the checks.
/// [`resolve`](crate::compile::scenario::resolve) runs the third.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedScenario {
    scenario: File<Scenario>,
    project: LoadedProject,
}

impl LoadedScenario {
    /// Loads the scenario file at `path` of the host with the files that it
    /// names, as [`load`](Self::load) does.
    pub fn open(path: &Path) -> Result<Self, Vec<Diagnostic>> {
        let (file, directory) = open(path)?;
        Self::load(file, &directory)
    }

    /// Loads the files that `scenario` and its project name. The name of the
    /// file is the one without directory, and `files` serves the directory that
    /// holds it. Every path, those of the project included, becomes relative to
    /// this directory.
    ///
    /// Returns the errors as [`LoadedProject::load`] does. A record is not read:
    /// its directory has to list it.
    pub fn load(scenario: SourceFile, files: &impl Listing) -> Result<Self, Vec<Diagnostic>> {
        let (scenario, mut loader): (File<Scenario>, _) = Loader::start(scenario, files)?;
        let content = scenario.content();
        if !rules::scenario_suffixes(&scenario, &mut loader.phases[0]) {
            return Err(loader.into_errors());
        }
        let path = &content.project;
        let project: Option<File<Project>> = loader.file(&scenario, path, &path.value);
        let base = parent(&path.value);
        let parts = project
            .as_ref()
            .map(|project| loader.parts(project, base))
            .unwrap_or_default();
        let graphs = loader.graphs(&scenario, &content.graphs, ProjectPath::clone);
        for stimulus in &content.stimuli {
            if let Waveform::Playback(RecordedChannel { path, .. }) = &stimulus.waveform {
                loader.listed(&scenario, path);
            }
        }
        let entry = &content.catalog;
        let catalog = loader.catalog(&scenario, entry.node, &entry.path);
        let Some(mut project) = project else {
            return Err(loader.into_errors());
        };
        // The access of AI clients is a matter of the project, and its paths
        // are not relative to the scenario.
        project.content_mut().ai = None;
        let mut project = loader.finish(project, parts, catalog)?;

        let mut errors = Vec::new();
        for (name, graph) in graphs {
            match project.graphs.entry(name) {
                Entry::Vacant(place) => drop(place.insert(graph)),
                Entry::Occupied(place) => {
                    let name = place.key();
                    let span = content.graphs.get(name).and_then(|entry| entry.name.span);
                    let path = project.project.path();
                    let headline = format!("Duplicate graph {name}, also {path}");
                    errors.push(scenario.error(span, NAME, headline));
                }
            }
        }
        if errors.is_empty() {
            Ok(Self { scenario, project })
        } else {
            diagnostic::sort(&mut errors);
            Err(errors)
        }
    }

    /// Returns the `.nfscen` file.
    pub fn scenario(&self) -> &File<Scenario> {
        &self.scenario
    }

    /// Returns the project with the catalog and the graphs of the scenario. Its
    /// paths are relative to the directory of the scenario, except those that
    /// the content of its files has.
    pub fn project(&self) -> &LoadedProject {
        &self.project
    }

    /// Checks the rules within each file, as [`LoadedProject::check`] does.
    /// Returns the sorted diagnostics.
    pub(crate) fn check(&self) -> Vec<Diagnostic> {
        let mut errors = self.project.check();
        rules::scenario(&self.scenario, &mut errors);
        diagnostic::sort(&mut errors);
        errors
    }
}

/// Reads a file of the host. Returns it under its name without directory, with
/// the directory that holds it.
fn open(path: &Path) -> Result<(SourceFile, Directory), Vec<Diagnostic>> {
    let Ok(bytes) = fs::read(path) else {
        let path = path.display().to_string();
        let headline = format!("Cannot read {}", Shown(&path));
        return Err(vec![at_start(path, IO, headline)]);
    };
    // A file that can be read has a name.
    let name = path.file_name().unwrap_or_default().display().to_string();
    let directory = path.parent().unwrap_or(Path::new(""));
    Ok((SourceFile { name, bytes }, Directory(directory.to_owned())))
}

/// Files that a project names, without the catalog.
#[derive(Default)]
struct Parts {
    /// `None` after an error.
    top: Option<File<Graph>>,
    graphs: BTreeMap<Name, File<Graph>>,
    hardware: Option<File<Hardware>>,
    variables: Vec<File<Variables>>,
    libraries: Vec<LoadedLibrary>,
}

/// Reads the files of a project.
struct Loader<'f, F> {
    files: &'f F,
    /// Files read so far. A file is read once, so that its bytes are the same
    /// wherever the project uses it.
    inputs: BTreeMap<ProjectPath, Arc<SourceFile>>,
    symbol_files: Vec<SourceFile>,
    /// Errors of the first two phases of the checks.
    phases: [Vec<Diagnostic>; 2],
}

impl<'f, F: Listing> Loader<'f, F> {
    /// Reads the file that names the others, directly or not.
    fn start<T: Model>(file: SourceFile, files: &'f F) -> Result<(File<T>, Self), Vec<Diagnostic>> {
        let Some(path) = ProjectPath::new(&file.name) else {
            let headline = invalid_name(&file.name);
            return Err(vec![at_start(file.name, PATH, headline)]);
        };
        let source = Arc::new(file);
        let file = File::read(Arc::clone(&source))?;
        let loader = Self {
            files,
            inputs: BTreeMap::from([(path, source)]),
            symbol_files: Vec::new(),
            phases: [Vec::new(), Vec::new()],
        };
        Ok((file, loader))
    }

    /// Reads the files of a project whose file is in the directory `base`.
    fn parts(&mut self, project: &File<Project>, base: &str) -> Parts {
        if !rules::project_suffixes(project, &mut self.phases[0]) {
            return Parts::default();
        }
        let content = project.content();
        let path = |path: &ProjectPath| below(base, path);
        let hardware = content.hardware.as_ref();
        let variables = content.variables.iter();
        let libraries = content.libraries.iter();
        Parts {
            top: self.file(project, &content.top, &path(&content.top.value)),
            graphs: self.graphs(project, &content.graphs, path),
            hardware: hardware.and_then(|named| self.file(project, named, &path(&named.value))),
            variables: variables
                .filter_map(|named| self.file(project, named, &path(&named.value)))
                .collect(),
            libraries: libraries
                .filter_map(|entry| self.library(project, entry, base))
                .collect(),
        }
    }

    /// Puts a project together, or returns the errors.
    fn finish(
        self,
        project: File<Project>,
        parts: Parts,
        catalog: Option<Export>,
    ) -> Result<LoadedProject, Vec<Diagnostic>> {
        let has_errors = self.phases.iter().any(|errors| !errors.is_empty());
        match (parts.top, Items::new(parts.libraries), catalog) {
            (Some(top), Some(libraries), Some(catalog)) if !has_errors => Ok(LoadedProject {
                top,
                graphs: parts.graphs,
                hardware: parts.hardware,
                variables: parts.variables,
                libraries,
                catalog: Box::new(catalog),
                inputs: self.inputs,
                symbol_files: self.symbol_files,
                project,
                order: BlockOrder::Computed,
            }),
            _ => Err(self.into_errors()),
        }
    }

    fn into_errors(self) -> Vec<Diagnostic> {
        let [reading, nodes] = self.phases;
        let mut errors = if reading.is_empty() { nodes } else { reading };
        diagnostic::sort(&mut errors);
        errors
    }

    /// Reports an error of the first phase.
    fn error(&mut self, place: &Location, code: &'static str, headline: String) {
        self.phases[0].push(reader::diagnostic(place, code, headline));
    }

    /// Reads the file `path`, which the item `named` of the file `parent`
    /// names.
    fn file<T: Model, P, C>(
        &mut self,
        parent: &File<P>,
        named: &At<C>,
        path: &ProjectPath,
    ) -> Option<File<T>> {
        let source = match self.inputs.get(path) {
            Some(source) => Arc::clone(source),
            None => {
                let Ok(bytes) = self.files.read(path) else {
                    let place = parent.location(named.span);
                    self.error(&place, IO, format!("Cannot read {path}"));
                    return None;
                };
                let name = path.to_string();
                let source = Arc::new(SourceFile { name, bytes });
                self.inputs.insert(path.clone(), Arc::clone(&source));
                source
            }
        };
        match File::read(source) {
            Ok(file) => Some(file),
            Err(Failure::Text(error)) => {
                self.phases[0].push(error);
                None
            }
            Err(Failure::Nodes(errors)) => {
                self.phases[1].extend(errors);
                None
            }
        }
    }

    /// Reads the graphs that a file lists. `project_path` converts their
    /// paths.
    fn graphs<T, P>(
        &mut self,
        parent: &File<T>,
        entries: &Items<GraphEntry<P>>,
        project_path: impl Fn(&P) -> ProjectPath,
    ) -> BTreeMap<Name, File<Graph>> {
        let entries = entries.iter();
        let graphs = entries.filter_map(|entry| {
            let path = project_path(&entry.path.value);
            let graph = self.file(parent, &entry.path, &path)?;
            Some((entry.name.value.clone(), graph))
        });
        graphs.collect()
    }

    /// Checks that the file at `path` of the file `parent` exists.
    fn listed<T>(&mut self, parent: &File<T>, path: &At<ProjectPath>) {
        let (directory, name) = split(&path.value);
        let names = self.files.list(directory).unwrap_or_default();
        if !names.iter().any(|found| found == name) {
            let place = parent.location(path.span);
            self.error(&place, IO, format!("Cannot read {}", path.value));
        }
    }

    /// Reads a library of a project whose file is in the directory `base`.
    fn library(
        &mut self,
        project: &File<Project>,
        entry: &LibraryEntry,
        base: &str,
    ) -> Option<LoadedLibrary> {
        let directory = &resolved(base, &entry.path.value);
        let place = project.location(entry.path.span);
        let shown = shown_directory(directory);
        let Ok(mut names) = self.files.list(directory) else {
            self.error(&place, IO, format!("Cannot read {shown}"));
            return None;
        };
        names.retain(|name| FileKind::of_path(name) == Some(FileKind::Kdl(Format::Library)));
        let [name] = &names[..] else {
            let count = names.len();
            let headline = format!("Expected one .nflib file in {shown}, found {count}");
            self.error(&place, LIBRARY, headline);
            return None;
        };
        let path = joined(directory, name);
        let Some(path) = ProjectPath::new(&path) else {
            self.error(&place, PATH, invalid_name(&path));
            return None;
        };
        let file: File<Library> = self.file(project, &entry.path, &path)?;
        if !rules::library_suffixes(&file, &mut self.phases[0]) {
            return None;
        }
        let graphs = &file.content().graphs;
        Some(LoadedLibrary {
            entry: entry.clone(),
            graphs: self.graphs(&file, graphs, |path| below(directory, path)),
            file,
        })
    }

    /// Reads the catalog at `path`, which the node `node` of the file `parent`
    /// names.
    fn catalog<T>(
        &mut self,
        parent: &File<T>,
        node: Place,
        path: &At<ProjectPath>,
    ) -> Option<Export> {
        let directory = &path.value;
        let origin = Origin {
            node: parent.location(node.span),
            path: parent.location(path.span),
        };
        if self.files.list(directory).is_err() {
            self.error(&origin.path, IO, format!("Cannot read {directory}"));
            return None;
        }
        let files = Subdirectory {
            files: self.files,
            path: directory,
        };
        let sources = match Sources::collect(&files, Some(&origin)) {
            Ok(sources) => sources,
            Err(errors) => {
                self.phases[0].extend(errors);
                return None;
            }
        };
        for file in sources.files() {
            match ProjectPath::new(&file.name) {
                Some(path) => drop(self.inputs.insert(path, Arc::new(file.clone()))),
                None => self.error(&origin.path, PATH, invalid_name(&file.name)),
            }
        }
        self.symbol_files.extend(sources.symbol_files().cloned());
        let parsed = match sources.parse() {
            Ok(parsed) => parsed,
            Err(errors) => {
                self.phases[0].extend(errors);
                return None;
            }
        };
        match parsed.read() {
            Ok(export) => Some(export),
            Err(errors) => {
                self.phases[1].extend(errors);
                None
            }
        }
    }
}

/// Returns the directory and the name of a file. The directory of the root is
/// empty.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn parent(path: &str) -> &str {
    split(path).0
}

fn joined(directory: &str, path: &str) -> String {
    if directory.is_empty() {
        path.to_owned()
    } else {
        format!("{directory}/{path}")
    }
}

/// Returns the path `path` of a file in the directory `base`, relative to the
/// directory that `base` is relative to. It is empty for that directory itself.
///
/// The names alone count: `..` leaves a directory that is a symbolic link by
/// its name.
fn resolved(base: &str, path: &str) -> String {
    let mut directory: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for component in path.split('/') {
        if component == ".." && directory.last().is_some_and(|last| *last != "..") {
            directory.pop();
        } else {
            directory.push(component);
        }
    }
    directory.join("/")
}

/// Returns the path of a file below the directory `base`.
fn below(base: &str, path: &str) -> ProjectPath {
    ProjectPath::new(&resolved(base, path)).expect("path with a file name stays a path")
}

/// Returns the text of a directory in messages.
fn shown_directory(directory: &str) -> &str {
    if directory.is_empty() { "." } else { directory }
}

fn invalid_name(path: &str) -> String {
    format!("Invalid file name {}", Shown(path))
}

/// Files below a directory of a project. Their names are project paths.
struct Subdirectory<'f, F> {
    files: &'f F,
    path: &'f ProjectPath,
}

impl<F: Files> Files for Subdirectory<'_, F> {
    fn name(&self, path: &str) -> String {
        format!("{}/{path}", self.path)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.files.read(&self.name(path))
    }
}

impl<F: Listing> Listing for Subdirectory<'_, F> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.files.list(&self.name(directory))
    }
}
