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

//! Questions that the user answers before anything else happens.

use eframe::egui::{Context, Id, Modal, Ui};

/// Answer to the question about unsaved changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedAnswer {
    Save,
    Discard,
    Cancel,
}

/// Answer to the question about files that others have changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictAnswer {
    Reload,
    KeepMine,
    Later,
}

/// Answer to the question about the unsaved texts of an earlier run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftAnswer {
    Restore,
    Discard,
}

const WIDTH: f32 = 440.0;

/// Shows a dialog with a button per answer, the default one first. Returns the
/// answer. `escape` is the one of the Escape key and of a click beside the dialog;
/// without it, both do nothing.
fn ask<T: Copy>(
    ctx: &Context,
    title: &str,
    text: impl FnOnce(&mut Ui),
    answers: &[(&str, &str, T)],
    escape: Option<T>,
) -> Option<T> {
    let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
        ui.set_width(WIDTH);
        ui.heading(title);
        ui.add_space(8.0);
        text(ui);
        ui.add_space(12.0);
        let mut chosen = None;
        ui.horizontal(|ui| {
            for (name, hint, answer) in answers {
                if ui.button(*name).on_hover_text(*hint).clicked() {
                    chosen = Some(*answer);
                }
            }
        });
        chosen
    });
    let closed = if modal.should_close() { escape } else { None };
    modal.inner.or(closed)
}

fn files(ui: &mut Ui, files: &[String]) {
    for file in files {
        ui.label(format!("- {file}"));
    }
}

/// Asks what happens with unsaved changes before the project closes.
pub fn unsaved(ctx: &Context, project: &str, unsaved: &[String]) -> Option<UnsavedAnswer> {
    ask(
        ctx,
        &format!("Save changes of {project}?"),
        |ui| files(ui, unsaved),
        &[
            ("Save", "Write the files", UnsavedAnswer::Save),
            ("Discard", "Lose the changes", UnsavedAnswer::Discard),
            ("Cancel", "Continue to edit", UnsavedAnswer::Cancel),
        ],
        Some(UnsavedAnswer::Cancel),
    )
}

/// Asks what happens with files that others have changed beside unsaved changes.
pub fn conflict(ctx: &Context, changed: &[&str]) -> Option<ConflictAnswer> {
    let changed: Vec<String> = changed.iter().map(|path| (*path).to_owned()).collect();
    ask(
        ctx,
        "Files changed on disk",
        |ui| {
            files(ui, &changed);
            ui.add_space(8.0);
            ui.label("The project has unsaved changes.");
        },
        &[
            (
                "Reload",
                "Load the files. Undo brings the own changes back.",
                ConflictAnswer::Reload,
            ),
            (
                "Keep mine",
                "The next save overwrites the files.",
                ConflictAnswer::KeepMine,
            ),
            (
                "Decide later",
                "The project cannot be saved until then.",
                ConflictAnswer::Later,
            ),
        ],
        Some(ConflictAnswer::Later),
    )
}

/// Asks what happens with unsaved texts of an earlier run. `changed` are the files
/// that others have changed since.
pub fn left(ctx: &Context, texts: &[String], changed: &[String]) -> Option<LeftAnswer> {
    ask(
        ctx,
        "Restore unsaved changes?",
        |ui| {
            ui.label("The program ended without saving these files:");
            files(ui, texts);
            if !changed.is_empty() {
                ui.add_space(8.0);
                ui.label("These files on disk have changed since:");
                files(ui, changed);
            }
        },
        &[
            (
                "Restore",
                "Undo brings the files on disk back.",
                LeftAnswer::Restore,
            ),
            ("Discard", "Lose the changes", LeftAnswer::Discard),
        ],
        None,
    )
}
