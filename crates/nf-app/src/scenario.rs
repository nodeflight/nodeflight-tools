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

//! Scenarios that use the old name of a renamed item.

mod search;

use std::collections::{BTreeMap, BTreeSet};

use nf_core::catalog::Listing;
use nf_core::compile::scenario;
use nf_core::diagnostic::Diagnostic;
use nf_core::format::{FileKind, Format};
use nf_core::model::{LoadedScenario, ProjectPath, SourceFile};
use nf_core::netlist::{Files, ReadError};
use nf_kdl::Position;

use crate::command::Command;
use crate::storage::Storage;
use crate::workspace::{OpenFile, Overlay};
use search::join;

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
    /// The scenario has the old name as a word, and errors before and after the rename
    /// that do not tell whether it uses the name.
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
/// It reads every directory of the project, and loads the scenarios that have the name.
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
            storage,
            project: &self.project,
            before: &self.files,
            after: &after,
            places: places(storage, after.keys()),
        };
        let scenarios = search::scenarios(storage).into_iter();
        let left = scenarios.filter_map(|path| {
            let bytes = storage.read(&path).ok()?;
            let state =
                has_word(&bytes, &self.names).then(|| comparison.state(&path, &bytes))??;
            Some(ScenarioUse { path, state })
        });
        left.collect()
    }
}

/// Returns the own files by the paths that the storage resolves them to.
fn places<'a>(
    storage: &impl Storage,
    paths: impl Iterator<Item = &'a ProjectPath>,
) -> BTreeMap<String, &'a ProjectPath> {
    let places = paths.filter_map(|path| Some((storage.resolve(path).ok()?, path)));
    places.collect()
}

fn has_word(bytes: &[u8], names: &BTreeSet<String>) -> bool {
    // The text can have bytes that are not UTF-8.
    let text = String::from_utf8_lossy(bytes);
    let mut words = text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    words.any(|word| names.contains(word))
}

/// Returns the path that the node `project` has, also in a file with an error elsewhere.
fn project_of(scenario: &[u8]) -> Option<ProjectPath> {
    let parsed = nf_kdl::parse(nf_kdl::decode(scenario).ok()?);
    let mut nodes = parsed.document.nodes().iter();
    let node = nodes.find(|node| node.name().value.as_str() == "project")?;
    ProjectPath::new(&node.args().next()?.value.as_text()?)
}

/// Own files of a project before and after a batch.
struct Comparison<'a, S> {
    storage: &'a S,
    /// Path of the project file.
    project: &'a ProjectPath,
    before: &'a BTreeMap<ProjectPath, OpenFile>,
    after: &'a BTreeMap<ProjectPath, OpenFile>,
    /// Paths of the own files by resolved path.
    places: BTreeMap<String, &'a ProjectPath>,
}

impl<S: Storage> Comparison<'_, S> {
    /// Returns what the batch does to the scenario at `path`; `None` when it belongs to
    /// another project or does not use an old name.
    fn state(&self, path: &str, bytes: &[u8]) -> Option<ScenarioState> {
        let (directory, name) = path.rsplit_once('/').unwrap_or(("", path));
        // A scenario whose project is not known can be one of this project.
        if let Some(project) = project_of(bytes)
            && self.own(&join(directory, &project)) != Some(self.project)
        {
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
            self.own(&join(directory, &error.path)).is_none()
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
            comparison: self,
            // What it records is dropped: a scenario is no input of the project.
            texts: Overlay::new(self.storage, files, None),
            directory,
        };
        let loaded = LoadedScenario::load(scenario.clone(), &view);
        let resolved = loaded.and_then(|loaded| scenario::resolve(&loaded).map(drop));
        resolved.err().unwrap_or_default()
    }

    /// Returns the own file that a path relative to the directory of the project leads to,
    /// also through a symbolic link or by another spelling.
    fn own(&self, path: &str) -> Option<&ProjectPath> {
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

/// Returns what tells an error from another one. A rename can move the lines of a graph, but
/// not those of the scenario `name`.
fn finding<'d>(error: &'d Diagnostic, name: &str) -> (&'d str, Option<Position>, &'d str, &'d str) {
    let position = (error.path == name).then_some(error.position);
    (&error.path, position, error.code, &error.headline)
}

/// Files by their paths relative to the directory of a scenario.
struct ScenarioView<'a, S> {
    comparison: &'a Comparison<'a, S>,
    texts: Overlay<'a, S>,
    directory: &'a str,
}

impl<S: Storage> Files for ScenarioView<'_, S> {
    fn name(&self, path: &str) -> String {
        path.to_owned()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        let path = join(self.directory, path);
        let own = self.comparison.own(&path);
        self.texts.read(own.map_or(&path, |own| own.as_str()))
    }
}

impl<S: Storage> Listing for ScenarioView<'_, S> {
    fn list(&self, directory: &str) -> Result<Vec<String>, ReadError> {
        self.texts.list(&join(self.directory, directory))
    }
}
