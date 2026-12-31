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

//! Scenarios over the open texts of their project.

use std::collections::{BTreeMap, BTreeSet};

use nf_core::diagnostic::Diagnostic;
use nf_core::model::{LoadedScenario, ProjectPath, SourceFile};

use super::search::{join, with_ignored};
use super::{OwnFiles, ScenarioView, catalog_of};
use crate::policy::relative;
use crate::snapshot::Version;
use crate::storage::Storage;
use crate::workspace::{OpenFile, Overlay, Workspace};

/// Search and load of the scenarios of a project.
///
/// It owns the open texts of one [`Version`], so it can work in a thread of its own while the
/// project goes on. For the user only: it has the content of every own file.
#[derive(Debug, Clone)]
pub struct ProjectScenarios {
    version: Version,
    /// Path of the project file.
    pub(super) project: ProjectPath,
    files: BTreeMap<ProjectPath, OpenFile>,
}

/// Scenarios of a project, each group sorted by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScenarioList {
    pub sources: Vec<SourceFile>,
    /// In directories that a `.gitignore` names, such as scenarios that a program has written.
    pub ignored: Vec<SourceFile>,
}

impl ScenarioList {
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty() && self.ignored.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &SourceFile> {
        self.sources.iter().chain(&self.ignored)
    }

    /// Returns the catalogs that the scenarios name, each once and sorted, relative to the
    /// directory of the project.
    pub fn catalogs(&self) -> Vec<ProjectPath> {
        let paths = self.iter().filter_map(|file| {
            let (directory, _) = file.name.rsplit_once('/').unwrap_or(("", &file.name));
            ProjectPath::new(&join(directory, &catalog_of(&file.bytes)?))
        });
        let paths: BTreeSet<_> = paths.collect();
        paths.into_iter().collect()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut SourceFile> {
        self.sources.iter_mut().chain(&mut self.ignored)
    }
}

impl<S: Storage> Workspace<S> {
    /// Returns the access to the scenarios with the present texts, also when these do not load.
    pub fn project_scenarios(&self) -> ProjectScenarios {
        ProjectScenarios {
            version: self.version(),
            project: self.project.clone(),
            files: self.files.clone(),
        }
    }
}

impl ProjectScenarios {
    /// Returns the version of the texts.
    pub fn version(&self) -> Version {
        self.version
    }

    /// Returns the scenarios in the directory of the project file and below it,
    /// without those of other projects. A scenario with an error in its text can be one of this
    /// project. `storage` is the one of the project.
    pub fn list(&self, storage: &impl Storage) -> ScenarioList {
        let own = OwnFiles::new(storage, self.files.keys());
        let read = |name: String| {
            let bytes = storage.read(&name).ok()?;
            let (directory, _) = name.rsplit_once('/').unwrap_or(("", &name));
            let is_own = own.is_of(&self.project, directory, &bytes);
            is_own.then_some(SourceFile { name, bytes })
        };
        let found = with_ignored(storage);
        ScenarioList {
            sources: found.sources.into_iter().filter_map(read).collect(),
            ignored: found.ignored.into_iter().filter_map(read).collect(),
        }
    }

    /// Returns the path that leads from the directory of the project to `path`, which exists;
    /// `None` when no file of a project can have it.
    pub fn path_to(&self, storage: &impl Storage, path: &str) -> Option<ProjectPath> {
        let root = storage.resolve("").ok()?;
        ProjectPath::new(&relative(&root, &storage.resolve(path).ok()?))
    }

    /// Loads a scenario, `file` with a path as [`list`](Self::list) gives it, with the open
    /// texts in place of the saved ones.
    ///
    /// The paths of the result and of the diagnostics are relative to the directory of the
    /// scenario, as [`LoadedScenario::load`] gives them.
    pub fn load(
        &self,
        storage: &impl Storage,
        file: SourceFile,
    ) -> Result<LoadedScenario, Vec<Diagnostic>> {
        let (directory, name) = file.name.rsplit_once('/').unwrap_or(("", &file.name));
        let own = OwnFiles::new(storage, self.files.keys());
        let view = ScenarioView {
            own: &own,
            texts: Overlay::new(storage, &self.files, None),
            directory,
        };
        let scenario = SourceFile {
            name: name.to_owned(),
            bytes: file.bytes,
        };
        LoadedScenario::load(scenario, &view)
    }
}
