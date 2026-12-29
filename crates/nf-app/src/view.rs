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

//! Project as the user or an AI client reads it.

use nf_core::Shown;
use nf_core::compile::Compiled;
use nf_core::diagnostic::Diagnostic;
use nf_core::model::Access;

use crate::error::{ACCESS, CONFLICT, Error};
use crate::policy::{Origin, Policy};
use crate::revision::{Revision, Revisions};
use crate::storage::Storage;
use crate::workspace::{State, Step, Workspace};

/// Project as an [`Origin`] with access reads it.
pub struct View<'w, S> {
    pub(crate) workspace: &'w Workspace<S>,
    pub(crate) policy: Policy,
}

/// Input file of a [`View`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputFile {
    pub path: String,
    /// What the origin of the view may do with the file: `read` or `edit`. A library or a
    /// catalog file does not change through a project, whatever its level.
    pub access: Access,
}

impl<'w, S: Storage> View<'w, S> {
    pub(crate) fn new(workspace: &'w Workspace<S>, policy: Policy) -> Self {
        Self { workspace, policy }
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

    /// Returns whether the present texts load as a project.
    pub fn is_loaded(&self) -> bool {
        matches!(self.workspace.state, State::Loaded(_))
    }

    /// Returns the input files of the project, sorted. A project that does not load has
    /// its own files only.
    pub fn files(&self) -> Vec<InputFile> {
        let files = self.inputs().into_iter().map(|(path, _)| InputFile {
            path: path.to_owned(),
            access: self.policy.access(path, &self.workspace.storage),
        });
        let mut files: Vec<_> = files.collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        files
    }

    /// Returns the present content of an input file. Any other file is unknown, also
    /// one that exists.
    pub fn read(&self, path: &str) -> Result<&'w [u8], Error> {
        let mut inputs = self.inputs().into_iter();
        match inputs.find(|(input, _)| *input == path) {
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
    pub fn check_revisions(&self, revisions: &Revisions) -> Result<(), Error> {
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
        self.own_steps(self.workspace.undo_steps())
    }

    /// Returns the steps that can be redone, the next one first; for an AI
    /// client those of AI clients.
    pub fn redo_steps(&self) -> impl Iterator<Item = &'w Step> {
        self.own_steps(self.workspace.redo_steps())
    }

    fn own_steps(&self, steps: impl Iterator<Item = &'w Step>) -> impl Iterator<Item = &'w Step> {
        let is_restricted = !matches!(self.policy, Policy::Unrestricted);
        steps.filter(move |step| !is_restricted || step.origin() == Origin::Ai)
    }

    /// Returns the diagnostics of the compiler, sorted.
    pub fn diagnostics(&self) -> Vec<Diagnostic> {
        self.workspace.diagnostics()
    }

    /// Compiles the present texts, or returns the diagnostics of a project with
    /// errors.
    pub fn compile(&self) -> Result<Compiled, Vec<Diagnostic>> {
        self.workspace.compile()
    }
}
