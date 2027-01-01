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

use nf_app::{Additions, Applied, Basis, BatchError, Origin, View, Workspace};

use crate::answer::{EditAnswer, Failure, PreviewAnswer, ViewAnswer, ViewFailure};
use crate::arguments::{Batch, Edit, Pointer, StepArguments};
use crate::device::{DeviceAnswer, DeviceQuestion, DeviceValues, ValuesQuestion};
use crate::editor::{Editor, Panel, Picture, Question, Target};
use crate::host::{Held, Host};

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
        self.with_host(|host| host.read(|workspace| ask(&workspace.view(Origin::Ai)?))?)
    }

    /// Applies a batch to a copy of the project.
    pub(crate) fn preview(&self, batch: &Batch) -> Result<PreviewAnswer, Failure> {
        self.with_host(|host| {
            host.read(|workspace| {
                let mut copy = workspace.clone();
                apply(&mut copy, "Preview", batch)?;
                let old = workspace.view(Origin::Ai)?;
                Ok(PreviewAnswer::new(&old, &copy.view(Origin::Ai)?))
            })?
        })
    }

    /// Applies a batch as one step.
    pub(crate) fn apply(&self, edit: &Edit) -> Result<EditAnswer, Failure> {
        let (answer, applied, storage) = self.edit(|workspace| {
            let applied = apply(workspace, edit.label.as_str(), &edit.batch)?;
            let view = workspace.view(Origin::Ai)?;
            let query = view.query();
            let is_changed = !applied.files.is_empty();
            let step = is_changed.then(|| query.steps().undo.into_iter().next());
            // A revision stands for content that the client knows. It has not
            // seen the other files that a rename changes.
            let known = edit.batch.revision.keys();
            let known = known.filter_map(|path| Some((path.clone(), view.revision(path).ok()?)));
            let revisions = known.collect();
            let answer = EditAnswer::new(step.flatten(), revisions, &query);
            Ok((answer, applied, workspace.storage().clone()))
        })?;
        // The search can take a second, in which the host is free for other calls.
        Ok(answer.with_scenarios(applied.scenarios(&storage)))
    }

    pub(crate) fn undo(&self, step: &StepArguments) -> Result<EditAnswer, Failure> {
        self.edit(|workspace| {
            workspace.undo_step(Origin::Ai, step.step)?;
            let view = workspace.view(Origin::Ai)?;
            let query = view.query();
            let undone = query.steps().redo.into_iter().next();
            Ok(EditAnswer::new(undone, [].into(), &query))
        })
    }

    pub(crate) fn redo(&self, step: &StepArguments) -> Result<EditAnswer, Failure> {
        self.edit(|workspace| {
            workspace.redo_step(Origin::Ai, step.step)?;
            let view = workspace.view(Origin::Ai)?;
            let query = view.query();
            let redone = query.steps().undo.into_iter().next();
            Ok(EditAnswer::new(redone, [].into(), &query))
        })
    }

    fn edit<T>(
        &self,
        edit: impl Fn(&mut Workspace<H::Storage>) -> Result<T, BatchError>,
    ) -> Result<T, Failure> {
        self.with_host(|host| {
            let edited = host.edit(|workspace| edit(workspace).map_err(Failure::Refused));
            edited.map_err(Failure::from)
        })
    }

    fn with_host<T>(&self, call: impl FnOnce(&mut H) -> T) -> T {
        // A host is consistent after a panic: an edit that did not end is
        // dropped.
        call(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl<H: Editor> Project<H> {
    /// Applies a batch as one step. One that needs the consent of the user changes nothing;
    /// the editor asks for the consent, and applies the batch itself later.
    pub(crate) fn apply_or_ask(&self, edit: &Edit) -> Result<EditAnswer, Failure> {
        match self.apply(edit) {
            Err(Failure::Refused(BatchError::Unconfirmed(additions))) => {
                self.ask(edit)?;
                Err(Failure::Asked(additions))
            }
            result => result,
        }
    }

    fn ask(&self, edit: &Edit) -> Result<(), Failure> {
        let batch = &edit.batch;
        self.with_host(|host| {
            let asked = host.ask(|workspace| {
                Ok(Question {
                    label: edit.label.as_str().to_owned(),
                    commands: batch.commands.clone(),
                    revisions: batch.revision.clone(),
                    additions: unconfirmed(workspace, edit)?,
                })
            });
            asked.map_err(Failure::from)
        })
    }

    pub(crate) fn sight(&self) -> Result<ViewAnswer, Failure> {
        self.with_host(|host| {
            host.sight(|workspace, sight| {
                let view = workspace.view(Origin::Ai)?;
                Ok(ViewAnswer::new(&view, sight.clone()))
            })?
        })
    }

    /// Takes a picture of the window. It can show any file that the user has open.
    pub(crate) fn screenshot(&self) -> Result<Picture, Failure> {
        self.with_host(|host| {
            host.read(|workspace| workspace.view(Origin::Ai).map(|_| ()))??;
            Ok(host.screenshot()?)
        })
    }

    /// Reads the device of the window, whose values are no part of the project.
    pub(crate) fn device(&self, question: DeviceQuestion) -> Result<DeviceAnswer, Failure> {
        self.with_host(|host| {
            host.read(|workspace| workspace.view(Origin::Ai).map(|_| ()))??;
            Ok(host.read_device(question)?)
        })
    }

    /// Reads live values of the device. Other calls go on in the meantime.
    pub(crate) fn values(&self, question: ValuesQuestion) -> Result<DeviceValues, Failure> {
        let values = self.with_host(|host| {
            host.read(|workspace| workspace.view(Origin::Ai).map(|_| ()))??;
            Ok::<_, Failure>(host.begin_values(question)?)
        })?;
        Ok(values()?)
    }

    /// Points the user to items of a graph.
    pub(crate) fn show(&self, pointer: &Pointer) -> Result<(), Failure> {
        self.with_host(|host| {
            host.show(|workspace| {
                let view = workspace.view(Origin::Ai)?;
                if !view.is_loaded() {
                    return Err(Failure::View(ViewFailure::Invalid));
                }
                let graph = view.query().graph(Some(&pointer.graph))?.head.path;
                if !pointer.revision.contains_key(&graph) {
                    let headline = format!("Missing revision of {graph}");
                    return Err(Failure::Argument(headline));
                }
                view.check_revisions(&pointer.revision)?;
                Ok(Target {
                    graph,
                    items: pointer.items.clone(),
                })
            })
            .map_err(Failure::from)
        })
    }

    pub(crate) fn set_panel(&self, panel: Panel, is_open: bool) -> Result<(), Failure> {
        self.with_host(|host| Ok(host.set_panel(panel, is_open)?))
    }
}

/// Returns the blocks that a batch adds and that the user has to agree to.
fn unconfirmed<S: nf_app::Storage + Clone>(
    workspace: &Workspace<S>,
    edit: &Edit,
) -> Result<Additions, Failure> {
    match apply(&mut workspace.clone(), edit.label.as_str(), &edit.batch) {
        Err(BatchError::Unconfirmed(additions)) => Ok(additions),
        Err(error) => Err(Failure::Refused(error)),
        // The project has the blocks since the refusal of the batch.
        Ok(_) => Err(Failure::Held(Held::Restless)),
    }
}

/// Applies a batch.
fn apply<S: nf_app::Storage>(
    workspace: &mut Workspace<S>,
    label: &str,
    batch: &Batch,
) -> Result<Applied, BatchError> {
    let basis = Basis::Complete(&batch.revision);
    workspace.apply_from(Origin::Ai, label, &batch.commands, basis)
}
