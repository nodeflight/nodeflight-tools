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

//! Scenarios of a project: those that use the old name of a renamed item, and the load of one
//! over the open texts.

mod draft;
mod open;
mod search;

use std::collections::{BTreeMap, BTreeSet};

use nf_core::catalog::Listing;
use nf_core::compile::{bench, compile, scenario};
use nf_core::diagnostic::{Diagnostic, Severity};
use nf_core::format::{FileKind, Format};
use nf_core::model::{LoadedScenario, ProjectPath, SourceFile};
use nf_core::netlist::{Files, ReadError};
use nf_kdl::Position;

use crate::command::Command;
use crate::storage::Storage;
use crate::workspace::{OpenFile, Overlay};
use search::join;

pub use draft::{Draft, DraftNeeds, Extent, Missing, Recorded};
pub use open::{ProjectScenarios, ScenarioList};

/// Scenario that a rename leaves as it is, although it has the old name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScenarioUse {
    /// Path of the file, relative to the directory of the project file.
    pub path: String,
    pub state: ScenarioState,
}

/// What is known about a [`ScenarioUse`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScenarioState {
    /// The scenario uses the old name, and has an error since the rename.
    Outdated,
    /// The scenario or a graph that only it lists has the old name as a word, and errors
    /// before and after the rename that do not tell whether it uses the name.
    Unchecked,
}

/// Returns the names that a batch takes from items which a scenario can name.
fn old_names(commands: &[Command]) -> BTreeSet<String> {
    let names = commands.iter().filter_map(|command| match command {
        Command::RenameBlock { name, .. }
        | Command::RenameParam { name, .. }
        | Command::RenameSchedule { name, .. }
        | Command::RenameInport { name, .. }
        | Command::RenameOutport { name, .. } => Some(name.as_str().to_owned()),
        _ => None,
    });
    names.collect()
}

/// Search for the scenarios that a batch leaves with an old name.
///
/// It reads every directory of the project, and compiles the scenarios that have the name.
/// It owns what it compares, so it can run in a thread of its own while the project goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScenarioSearch {
    /// Path of the project file.
    project: ProjectPath,
    /// Old names, at least one.
    names: BTreeSet<String>,
    /// Own files before the batch.
    files: BTreeMap<ProjectPath, OpenFile>,
    /// Contents of the changed files after the batch.
    texts: BTreeMap<ProjectPath, Option<Vec<u8>>>,
}

impl ScenarioSearch {
    /// Returns the search after `commands`, which change `files` to `texts`; `None` without
    /// a rename.
    pub(crate) fn of(
        project: &ProjectPath,
        commands: &[Command],
        files: &BTreeMap<ProjectPath, OpenFile>,
        texts: &BTreeMap<ProjectPath, Option<Vec<u8>>>,
    ) -> Option<Self> {
        let names = old_names(commands);
        (!names.is_empty()).then(|| Self {
            project: project.clone(),
            names,
            files: files.clone(),
            texts: texts.clone(),
        })
    }

    /// Returns the scenarios with an old name, sorted by path. `storage` is the one of the
    /// project.
    pub fn run(&self, storage: &impl Storage) -> Vec<ScenarioUse> {
        let mut after = self.files.clone();
        for (path, text) in &self.texts {
            let file = after.entry(path.clone()).or_default();
            file.present.clone_from(text);
        }
        let comparison = Comparison {
            own: OwnFiles::new(storage, after.keys()),
            project: &self.project,
            before: &self.files,
            after: &after,
        };
        let scenarios = search::scenarios(storage).into_iter();
        let left = scenarios.filter_map(|path| {
            let bytes = storage.read(&path).ok()?;
            let is_candidate =
                has_word(&bytes, &self.names) || comparison.has_graph(&path, &bytes, &self.names);
            let state = is_candidate.then(|| comparison.state(&path, &bytes))??;
            Some(ScenarioUse { path, state })
        });
        left.collect()
    }
}

fn has_word(bytes: &[u8], names: &BTreeSet<String>) -> bool {
    // The text can have bytes that are not UTF-8.
    let text = String::from_utf8_lossy(bytes);
    let mut words = text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    words.any(|word| names.contains(word))
}

/// Returns the paths of the graphs that a scenario lists, also in a file with an error
/// elsewhere.
fn graphs_of(scenario: &[u8]) -> Vec<ProjectPath> {
    let Ok(text) = nf_kdl::decode(scenario) else {
        return Vec::new();
    };
    let parsed = nf_kdl::parse(text);
    let nodes = parsed.document.nodes().iter();
    let graphs = nodes.filter(|node| node.name().value.as_str() == "graph");
    // The name of the graph comes first.
    let paths = graphs.filter_map(|node| ProjectPath::new(&node.args().nth(1)?.value.as_text()?));
    paths.collect()
}

/// Returns the path that the node `project` has, also in a file with an error elsewhere.
fn project_of(scenario: &[u8]) -> Option<ProjectPath> {
    path_of(scenario, "project")
}

fn path_of(scenario: &[u8], name: &str) -> Option<ProjectPath> {
    let parsed = nf_kdl::parse(nf_kdl::decode(scenario).ok()?);
    let mut nodes = parsed.document.nodes().iter();
    let node = nodes.find(|node| node.name().value.as_str() == name)?;
    ProjectPath::new(&node.args().next()?.value.as_text()?)
}

/// Returns the path that the node `catalog` has, as [`project_of`] does.
fn catalog_of(scenario: &[u8]) -> Option<ProjectPath> {
    path_of(scenario, "catalog")
}

/// Own files of a project before and after a batch.
struct Comparison<'a, S> {
    own: OwnFiles<'a, S>,
    /// Path of the project file.
    project: &'a ProjectPath,
    before: &'a BTreeMap<ProjectPath, OpenFile>,
    after: &'a BTreeMap<ProjectPath, OpenFile>,
}

impl<S: Storage> Comparison<'_, S> {
    /// Returns whether a graph that only the scenario at `path` lists has one of `names`.
    fn has_graph(&self, path: &str, bytes: &[u8], names: &BTreeSet<String>) -> bool {
        let (directory, _) = path.rsplit_once('/').unwrap_or(("", path));
        graphs_of(bytes).iter().any(|graph| {
            let graph = join(directory, graph);
            // The batch itself takes care of an own file.
            self.own.find(&graph).is_none()
                && self
                    .own
                    .storage
                    .read(&graph)
                    .is_ok_and(|bytes| has_word(&bytes, names))
        })
    }

    /// Returns what the batch does to the scenario at `path`; `None` when it belongs to
    /// another project or does not use an old name.
    fn state(&self, path: &str, bytes: &[u8]) -> Option<ScenarioState> {
        let (directory, name) = path.rsplit_once('/').unwrap_or(("", path));
        if !self.own.is_of(self.project, directory, bytes) {
            return None;
        }
        let file = SourceFile {
            name: name.to_owned(),
            bytes: bytes.to_vec(),
        };
        let after = self.errors(&file, directory, self.after);
        if after.is_empty() {
            return None;
        }
        let before = self.errors(&file, directory, self.before);
        let known: BTreeSet<_> = before.iter().map(|error| finding(error, name)).collect();
        let is_new = |error: &&Diagnostic| {
            // An error of an own file can quote the renamed item, which makes it another
            // text and no other error.
            self.own.find(&join(directory, &error.path)).is_none()
                && !known.contains(&finding(error, name))
        };
        let is_outdated = before.is_empty() || after.iter().any(|error| is_new(&error));
        Some(if is_outdated {
            ScenarioState::Outdated
        } else {
            ScenarioState::Unchecked
        })
    }

    /// Returns the errors that keep a scenario of `directory` from running with the own
    /// files `files`.
    fn errors(
        &self,
        scenario: &SourceFile,
        directory: &str,
        files: &BTreeMap<ProjectPath, OpenFile>,
    ) -> Vec<Diagnostic> {
        let view = ScenarioView {
            own: &self.own,
            // What it records is dropped: a scenario is no input of the project.
            texts: Overlay::new(self.own.storage, files, None),
            directory,
        };
        let Err(mut errors) = runnable(scenario.clone(), &view) else {
            return Vec::new();
        };
        errors.retain(|error| error.severity == Severity::Error);
        errors
    }
}

/// Own files of a project by their places in the storage.
struct OwnFiles<'a, S> {
    storage: &'a S,
    /// Paths of the files by resolved path.
    places: BTreeMap<String, &'a ProjectPath>,
}

impl<'a, S: Storage> OwnFiles<'a, S> {
    fn new(storage: &'a S, paths: impl Iterator<Item = &'a ProjectPath>) -> Self {
        let places = paths.filter_map(|path| Some((storage.resolve(path).ok()?, path)));
        let places = places.collect();
        Self { storage, places }
    }

    /// Returns whether a scenario of `directory` belongs to `project`. One whose project is
    /// not known can be one of it.
    fn is_of(&self, project: &ProjectPath, directory: &str, scenario: &[u8]) -> bool {
        project_of(scenario).is_none_or(|path| self.find(&join(directory, &path)) == Some(project))
    }

    /// Returns the own file that a path relative to the directory of the project leads to,
    /// also through a symbolic link or by another spelling.
    fn find(&self, path: &str) -> Option<&'a ProjectPath> {
        // The other files, most of them of a catalog, are not worth the look-up.
        let is_known = matches!(
            FileKind::of_path(path)?,
            FileKind::Kdl(Format::Project | Format::Graph | Format::Hardware | Format::Variables)
        );
        if !is_known {
            return None;
        }
        let mut own = self.places.values();
        own.find(|own| own.as_str() == path)
            .or_else(|| self.places.get(&self.storage.resolve(path).ok()?))
            .copied()
    }
}

/// Fails with the diagnostics of a scenario that does not run. Only its bench has the wires
/// and arguments of the graphs that no project lists.
fn runnable(scenario: SourceFile, files: &impl Listing) -> Result<(), Vec<Diagnostic>> {
    let loaded = LoadedScenario::load(scenario, files)?;
    let resolved = scenario::resolve(&loaded)?;
    let bench = bench::build(&loaded, &resolved)?;
    compile(&bench.project).map(drop)
}

/// Returns what tells an error from another one. A rename can move the lines of a graph, but
/// not those of the scenario `name`.
fn finding<'d>(error: &'d Diagnostic, name: &str) -> (&'d str, Option<Position>, &'d str, &'d str) {
    let position = (error.path == name).then_some(error.position);
    (&error.path, position, error.code, &error.headline)
}

/// Files by their paths relative to the directory of a scenario.
struct ScenarioView<'a, S> {
    own: &'a OwnFiles<'a, S>,
    texts: Overlay<'a, S>,
    directory: &'a str,
}

impl<S: Storage> Files for ScenarioView<'_, S> {
    fn name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let path = join(self.directory, path);
        let own = self.own.find(&path);
        self.texts.read(own.map_or(&path, |own| own.as_str()))
    }
}

impl<S: Storage> Listing for ScenarioView<'_, S> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.texts.list(&join(self.directory, directory))
    }
}
