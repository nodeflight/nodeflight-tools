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

//! Project as the user or an AI client may see it.
//!
//! What an AI client gets does not depend on the content of a hidden file, as
//! long as the project loads. A diagnostic whose presence or text could depend
//! on one is left out, not only a diagnostic in a hidden file: the text can
//! quote names, types and quantities of the graphs that a file refers to.

use std::collections::BTreeSet;

use nf_core::Shown;
use nf_core::compile::Compiled;
use nf_core::diagnostic::Diagnostic;
use nf_core::format::FileKind;
use nf_core::model::{
    Access, BlockKind, Graph, GraphReference, LoadedProject, ProjectPath, SourceFile, check,
};

use crate::error::{ACCESS, CONFLICT, Error};
use crate::policy::{Origin, Policy};
use crate::revision::{Revision, Revisions};
use crate::storage::Storage;
use crate::workspace::{State, Step, Workspace};

/// Project as an [`Origin`] may see it.
pub struct View<'w, S> {
    pub(crate) workspace: &'w Workspace<S>,
    pub(crate) policy: Policy,
}

/// File of a [`View`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleFile {
    pub path: String,
    /// What the viewer may do with the file: `read` or `edit`. A library or a
    /// catalog file does not change through a project, whatever its level.
    pub access: Access,
}

/// Diagnostics of a [`View`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Findings {
    pub diagnostics: Vec<Diagnostic>,
    /// Whether the project has hidden files, so that diagnostics can be
    /// missing.
    pub has_hidden_files: bool,
}

/// Codes of the diagnostics of a graph file that depend on nothing but the
/// graph, what it refers to, and the project file.
const LOCAL_CODES: [&str; 5] = [
    "reference error",
    "argument error",
    "type error",
    "range error",
    "graph error",
];

impl<'w, S: Storage> View<'w, S> {
    pub(crate) fn new(workspace: &'w Workspace<S>, policy: Policy) -> Self {
        Self { workspace, policy }
    }

    /// Checks that the viewer has access to the project at all.
    pub fn check_access(&self) -> Result<(), Error> {
        self.policy.check_open()
    }

    pub(crate) fn is_hidden(&self, path: &str) -> bool {
        self.policy.is_hidden(path, &self.workspace.storage)
    }

    /// Returns the inputs of the project with their present content.
    fn inputs(&self) -> Vec<(&'w str, &'w [u8])> {
        match &self.workspace.state {
            State::Loaded(project) => {
                let inputs = project.inputs();
                inputs
                    .map(|f| (f.name.as_str(), f.bytes.as_slice()))
                    .collect()
            }
            State::Invalid(_) => {
                let files = self.workspace.files.iter();
                let files = files
                    .filter_map(|(path, file)| Some((path.as_str(), file.present.as_deref()?)));
                files.collect()
            }
        }
    }

    /// Returns the input files of the project that are not hidden, sorted. A
    /// project that does not load has its own files only.
    pub fn files(&self) -> Vec<VisibleFile> {
        let files = self.inputs().into_iter().map(|(path, _)| VisibleFile {
            path: path.to_owned(),
            access: self.policy.access(path, &self.workspace.storage),
        });
        let mut files: Vec<_> = files.filter(|file| file.access != Access::Off).collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files
    }

    /// Returns the present content of an input file. A hidden file is as
    /// unknown as one that does not exist.
    pub fn read(&self, path: &str) -> Result<&'w [u8], Error> {
        let mut inputs = self.inputs().into_iter();
        let input = inputs.find(|(input, _)| *input == path);
        match input.filter(|_| !self.is_hidden(path)) {
            Some((_, bytes)) => Ok(bytes),
            None => Err(Error::new(ACCESS, format!("Unknown file {}", Shown(path)))),
        }
    }

    /// Returns the revision of an input file, under the rules of
    /// [`read`](Self::read).
    pub fn revision(&self, path: &str) -> Result<Revision, Error> {
        self.read(path).map(Revision::of)
    }

    /// Checks that files have the content that a client has read.
    pub(crate) fn check_revisions(&self, revisions: &Revisions) -> Result<(), Error> {
        for (path, revision) in revisions {
            if self.revision(path)? != *revision {
                let headline = format!("Changed file {path}, read it again");
                return Err(Error::new(CONFLICT, headline));
            }
        }
        Ok(())
    }

    /// Returns the steps that can be undone, the last one first; for an AI
    /// client those of AI clients.
    pub fn undo_steps(&self) -> impl Iterator<Item = &'w Step> {
        self.visible(self.workspace.undo_steps())
    }

    /// Returns the steps that can be redone, the next one first; for an AI
    /// client those of AI clients.
    pub fn redo_steps(&self) -> impl Iterator<Item = &'w Step> {
        self.visible(self.workspace.redo_steps())
    }

    fn visible(&self, steps: impl Iterator<Item = &'w Step>) -> impl Iterator<Item = &'w Step> {
        let is_restricted = !matches!(self.policy, Policy::Unrestricted);
        steps.filter(move |step| !is_restricted || step.origin() == Origin::Ai)
    }

    /// Returns the diagnostics that disclose nothing about hidden files.
    pub fn diagnostics(&self) -> Findings {
        let diagnostics = self.workspace.diagnostics();
        let has_hidden_files = self.has_hidden_files();
        if !has_hidden_files {
            return Findings {
                diagnostics,
                has_hidden_files,
            };
        }
        let visible = diagnostics.into_iter().filter(|found| {
            !self.is_hidden(&found.path) && (self.is_own(found) || self.is_local(found))
        });
        Findings {
            diagnostics: visible.collect(),
            has_hidden_files,
        }
    }

    pub(crate) fn has_hidden_files(&self) -> bool {
        match self.workspace.state {
            State::Loaded(_) => {
                let mut inputs = self.inputs().into_iter();
                inputs.any(|(path, _)| self.is_hidden(path))
            }
            // The inputs are not all known.
            State::Invalid(_) => self.policy.may_hide(),
        }
    }

    /// Returns whether the check of the file by itself has the diagnostic.
    fn is_own(&self, found: &Diagnostic) -> bool {
        let Some(FileKind::Kdl(format)) = FileKind::of_path(&found.path) else {
            return false;
        };
        let mut inputs = self.inputs().into_iter();
        let input = inputs.find(|(path, _)| *path == found.path);
        input.is_some_and(|(path, bytes)| {
            let file = SourceFile {
                name: path.to_owned(),
                bytes: bytes.to_vec(),
            };
            check(&file, format).contains(found)
        })
    }

    /// Returns whether a diagnostic depends on visible files only.
    fn is_local(&self, found: &Diagnostic) -> bool {
        let State::Loaded(project) = &self.workspace.state else {
            return false;
        };
        LOCAL_CODES.contains(&found.code) && self.is_visible_below(project, &found.path)
    }

    /// Returns whether a graph is visible with everything that its resolution
    /// reads: the graphs that it instantiates at any depth, the project file,
    /// the libraries, the hardware and the catalog. Values of params are no
    /// part of it.
    pub(crate) fn is_visible_below(&self, project: &LoadedProject, graph: &str) -> bool {
        let Some(files) = referenced(project, graph) else {
            return false;
        };
        let hardware = project.hardware().map(|file| file.path());
        let libraries = project.libraries().iter().map(|l| l.file().path());
        let catalog = &project.project().content().catalog.path.value;
        let catalog = project
            .inputs()
            .map(|file| file.name.as_str())
            .filter(|path| ProjectPath::new(path).is_some_and(|path| path.is_within(catalog)));
        let files = files
            .into_iter()
            .chain(hardware)
            .chain(libraries)
            .chain(catalog);
        let mut files = files.chain([project.project().path()]);
        !files.any(|path| self.is_hidden(path))
    }

    /// Compiles the present texts, or returns the diagnostics of a project with
    /// errors. The output has the content of every file, so there is none
    /// while the project has hidden ones.
    pub fn compile(&self) -> Result<Result<Compiled, Vec<Diagnostic>>, Error> {
        if self.has_hidden_files() {
            let headline = "Cannot compile project, hidden file involved";
            return Err(Error::new(ACCESS, headline.to_owned()));
        }
        Ok(self.workspace.compile())
    }
}

/// Returns the paths of a graph file and of the graphs that it instantiates,
/// at any depth; `None` for a path that is no graph.
fn referenced<'p>(project: &'p LoadedProject, path: &str) -> Option<BTreeSet<&'p str>> {
    // Graphs with the library that their references start from.
    let mut graphs: Vec<(Option<&'p str>, &'p str, &'p Graph)> = Vec::new();
    let top = project.top();
    graphs.push((None, top.path(), top.content()));
    graphs.extend(
        project
            .graphs()
            .map(|(_, file)| (None, file.path(), file.content())),
    );
    for library in project.libraries() {
        let name = library.entry().name.value.as_str();
        let files = library.graphs();
        graphs.extend(files.map(|(_, file)| (Some(name), file.path(), file.content())));
    }
    let mut open = vec![*graphs.iter().find(|(_, own, _)| *own == path)?];
    let mut found = BTreeSet::new();
    while let Some((library, path, graph)) = open.pop() {
        if !found.insert(path) {
            continue;
        }
        for block in &graph.blocks {
            let BlockKind::Graph { reference, .. } = &block.kind else {
                continue;
            };
            let target = match &reference.value {
                GraphReference::Own(name) => match library {
                    None => project.graph(name).map(|file| (None, file)),
                    Some(library) => {
                        let entry = project.libraries().get(library);
                        entry.and_then(|entry| Some((Some(library), entry.graph(name)?)))
                    }
                },
                GraphReference::Library { library, graph } => {
                    let entry = project.libraries().get(library);
                    entry.and_then(|entry| {
                        let name = entry.entry().name.value.as_str();
                        Some((Some(name), entry.graph(graph)?))
                    })
                }
            };
            open.extend(target.map(|(library, file)| (library, file.path(), file.content())));
        }
    }
    Some(found)
}
