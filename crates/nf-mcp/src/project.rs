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
//! Access of the tools to the project.
//!
//! [`Project`] keeps the host to itself, so that no tool reaches what the
//! workspace has for the user only.

use std::sync::{Mutex, PoisonError};

use nf_app::{Basis, BatchError, Origin, View, Workspace};

use crate::answer::{EditAnswer, Failure, PreviewAnswer};
use crate::arguments::{Batch, Edit, StepArguments};
use crate::host::{EditError, Host};

/// Project with the operations of an AI client.
pub(crate) struct Project<H>(Mutex<H>);

impl<H: Host> Project<H> {
    pub(crate) fn new(host: H) -> Self {
        Self(Mutex::new(host))
    }

    /// Asks about the project. Fails without access, before `ask` runs.
    pub(crate) fn read<T>(
        &self,
        ask: impl FnOnce(&View<'_, H::Storage>) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.with_host(|host| {
            host.read(|workspace| {
                let view = workspace.view(Origin::Ai);
                view.check_access()?;
                ask(&view)
            })?
        })
    }

    /// Applies a batch to a copy of the project.
    pub(crate) fn preview(&self, batch: &Batch) -> Result<PreviewAnswer, Failure> {
        self.with_host(|host| {
            host.read(|workspace| {
                let mut copy = workspace.clone();
                apply(&mut copy, "Preview", batch)?;
                let [old, new] = [workspace, &copy].map(|w| w.view(Origin::Ai));
                PreviewAnswer::new(&old, &new)
            })?
        })
    }

    /// Applies a batch as one step.
    pub(crate) fn apply(&self, edit: &Edit) -> Result<EditAnswer, Failure> {
        self.edit(|workspace| {
            let is_changed = apply(workspace, edit.label.as_str(), &edit.batch)?;
            let view = workspace.view(Origin::Ai);
            let query = view.query()?;
            let step = is_changed.then(|| query.steps().undo.into_iter().next());
            // A revision stands for content that the client knows. It has not
            // seen the other files that a rename changes.
            let known = edit.batch.revision.keys();
            let known = known.filter_map(|path| Some((path.clone(), view.revision(path).ok()?)));
            let revisions = known.collect();
            Ok(EditAnswer::new(step.flatten(), revisions, &query))
        })
    }

    pub(crate) fn undo(&self, step: &StepArguments) -> Result<EditAnswer, Failure> {
        self.edit(|workspace| {
            workspace.undo_step(Origin::Ai, step.step)?;
            let view = workspace.view(Origin::Ai);
            let query = view.query()?;
            let undone = query.steps().redo.into_iter().next();
            Ok(EditAnswer::new(undone, [].into(), &query))
        })
    }

    pub(crate) fn redo(&self, step: &StepArguments) -> Result<EditAnswer, Failure> {
        self.edit(|workspace| {
            workspace.redo_step(Origin::Ai, step.step)?;
            let view = workspace.view(Origin::Ai);
            let query = view.query()?;
            let redone = query.steps().undo.into_iter().next();
            Ok(EditAnswer::new(redone, [].into(), &query))
        })
    }

    fn edit<T>(
        &self,
        edit: impl FnOnce(&mut Workspace<H::Storage>) -> Result<T, BatchError>,
    ) -> Result<T, Failure> {
        self.with_host(|host| {
            host.edit(edit).map_err(|error| match error {
                EditError::Unavailable => Failure::Unavailable,
                EditError::Refused(error) => Failure::Refused(error),
                EditError::NotSaved(error) => Failure::NotSaved(error),
            })
        })
    }

    fn with_host<T>(&self, call: impl FnOnce(&mut H) -> T) -> T {
        // A host is consistent after a panic: an edit that did not end is
        // dropped.
        call(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Applies a batch, and returns whether it changes a file.
fn apply<S: nf_app::Storage>(
    workspace: &mut Workspace<S>,
    label: &str,
    batch: &Batch,
) -> Result<bool, BatchError> {
    let basis = Basis::Complete(&batch.revision);
    let applied = workspace.apply_from(Origin::Ai, label, &batch.commands, basis)?;
    Ok(!applied.files.is_empty())
}
