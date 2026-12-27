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

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{Context, Id, Key, Label, Modal, RichText, TextEdit, Ui};

use crate::bars::counted;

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

/// Answer to the question for a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameAnswer {
    Create,
    Cancel,
}

/// Field of a dialog for a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameField {
    pub text: String,
    /// Reason why the project has not taken the name.
    pub refusal: Option<String>,
    /// The field gets the focus in the next frame, with the text selected.
    is_due: bool,
}

impl NameField {
    pub fn new(text: String) -> Self {
        Self {
            text,
            refusal: None,
            is_due: true,
        }
    }

    /// Shows a reason and gives the field the focus back.
    pub fn refuse(&mut self, reason: String) {
        self.refusal = Some(reason);
        self.is_due = true;
    }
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

/// Asks for the name of the graph that takes `count` blocks.
pub fn subsystem(ctx: &Context, count: usize, field: &mut NameField) -> Option<NameAnswer> {
    let blocks = counted(count, "block");
    let text = format!("A new graph takes {blocks}. One instance takes their place.");
    let label = "Name of the graph and the instance";
    name(ctx, "Create subsystem", &text, label, field)
}

/// Asks for the name of an empty graph.
pub fn new_graph(ctx: &Context, field: &mut NameField) -> Option<NameAnswer> {
    let text = "The project gets an empty graph. Its file has the same name.";
    name(ctx, "New graph", text, "Name of the graph", field)
}

fn name(
    ctx: &Context,
    title: &str,
    text: &str,
    label: &str,
    field: &mut NameField,
) -> Option<NameAnswer> {
    let mut entered = None;
    let answer = ask(
        ctx,
        title,
        |ui| {
            ui.label(text);
            ui.add_space(8.0);
            ui.label(label);
            let edit = TextEdit::singleline(&mut field.text).desired_width(f32::INFINITY);
            let shown = edit.show(ui);
            let response = &shown.response;
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_label("Name"));
            if response.changed() {
                field.refusal = None;
            }
            if response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
                entered = Some(NameAnswer::Create);
            }
            if std::mem::take(&mut field.is_due) {
                let end = CCursor::new(field.text.chars().count());
                let mut state = shown.state;
                let range = CCursorRange::two(CCursor::new(0), end);
                state.cursor.set_char_range(Some(range));
                state.store(ui.ctx(), response.id);
                response.request_focus();
            }
            if let Some(reason) = &field.refusal {
                let reason = RichText::new(reason).color(ui.visuals().error_fg_color);
                ui.add(Label::new(reason).wrap());
            }
        },
        &[
            ("Create", "Enter", NameAnswer::Create),
            ("Cancel", "Escape", NameAnswer::Cancel),
        ],
        Some(NameAnswer::Cancel),
    );
    entered.or(answer)
}
