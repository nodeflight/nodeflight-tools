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

//! Dialog for a new project without blocks.

use std::path::{Path, PathBuf};

use eframe::egui::{Button, Context, Id, Key, Label, Modal, Response, RichText, TextEdit, Ui};
use nf_app::create::{CreateError, NewProjectError, new_project};
use nf_core::Shown;

use crate::host::DirectoryUse;

const WIDTH: f32 = 440.0;
/// Room for the button beside the field of a directory.
const CHOOSE_WIDTH: f32 = 80.0;

/// Answer to the dialog for a new project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewProjectAnswer {
    Create,
    /// The user wants the dialog of the system for a directory.
    Choose(Target),
    Cancel,
}

/// Directory that a new project needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Project,
    Catalog,
}

impl Target {
    pub fn directory_use(self) -> DirectoryUse {
        match self {
            Self::Project => DirectoryUse::Project,
            Self::Catalog => DirectoryUse::Catalog,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Project => "Directory of the project",
            Self::Catalog => "Directory of the catalog",
        }
    }

    /// Returns the name of the button for the dialog of the system.
    fn choose(self) -> &'static str {
        match self {
            Self::Project => "Choose directory of the project",
            Self::Catalog => "Choose directory of the catalog",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Project => {
                "The directory must be empty, or new in an existing one. It becomes the \
                 directory of the project and gets all of its files."
            }
            Self::Catalog => "Catalog of a firmware build. The project gets a copy.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Path(Target),
}

/// Entries for a new project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProjectDialog {
    name: String,
    project: String,
    catalog: String,
    /// Reason why there is no project from these entries.
    refusal: Option<String>,
    /// Field that gets the focus in the next frame.
    due: Option<Field>,
}

impl Default for NewProjectDialog {
    fn default() -> Self {
        Self {
            name: String::new(),
            project: String::new(),
            catalog: String::new(),
            refusal: None,
            due: Some(Field::Name),
        }
    }
}

impl NewProjectDialog {
    /// Returns the first field without an entry, and the reason why it is in the way.
    fn missing(&self) -> Option<(Field, &'static str)> {
        let fields = [
            (&self.name, Field::Name, "No name"),
            (
                &self.project,
                Field::Path(Target::Project),
                "No directory of the project",
            ),
            (
                &self.catalog,
                Field::Path(Target::Catalog),
                "No directory of the catalog",
            ),
        ];
        let mut missing = fields.into_iter().filter(|(text, ..)| text.is_empty());
        missing.next().map(|(_, field, reason)| (field, reason))
    }

    fn path_mut(&mut self, target: Target) -> &mut String {
        match target {
            Target::Project => &mut self.project,
            Target::Catalog => &mut self.catalog,
        }
    }

    /// Returns the existing directory closest to the entry, where the dialog of the system
    /// starts.
    pub fn start(&self, target: Target) -> Option<PathBuf> {
        let text = match target {
            Target::Project => &self.project,
            Target::Catalog => &self.catalog,
        };
        let path = absolute(text, target).ok()?;
        let mut existing = path.ancestors();
        existing.find(|path| path.is_dir()).map(Path::to_owned)
    }

    /// Takes the answer of the dialog of the system, which is `None` after a cancel.
    pub fn chosen(&mut self, target: Target, path: Option<PathBuf>) {
        self.due = Some(Field::Path(target));
        let Some(path) = path else {
            return;
        };
        // A field cannot hold another text, and a replaced character names another directory.
        match path.into_os_string().into_string() {
            Ok(text) => {
                *self.path_mut(target) = text;
                self.refusal = None;
            }
            Err(path) => {
                let path = path.to_string_lossy();
                self.refusal = Some(format!("[path error]: Invalid UTF-8 in {}", Shown(&path)));
            }
        }
    }

    /// Creates the project and returns the path of its file. Without one, the dialog shows
    /// the reason.
    pub fn create(&mut self) -> Option<PathBuf> {
        match self.attempt() {
            Ok(path) => Some(path),
            Err((field, reason)) => {
                self.refusal = Some(reason);
                self.due = Some(field);
                None
            }
        }
    }

    fn attempt(&self) -> Result<PathBuf, (Field, String)> {
        let entry =
            |text, target| absolute(text, target).map_err(|reason| (Field::Path(target), reason));
        let project = entry(&self.project, Target::Project)?;
        let catalog = entry(&self.catalog, Target::Catalog)?;
        new_project(&self.name, catalog, project).map_err(|error| {
            let field = match &error {
                NewProjectError::Name(_) => Field::Name,
                NewProjectError::Catalog(_) | NewProjectError::Project(_) => {
                    Field::Path(Target::Catalog)
                }
                NewProjectError::Create(CreateError::Input(path)) if path == catalog => {
                    Field::Path(Target::Catalog)
                }
                NewProjectError::Create(_) => Field::Path(Target::Project),
            };
            (field, error.to_string())
        })
    }

    pub fn ask(&mut self, ctx: &Context) -> Option<NewProjectAnswer> {
        let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.heading("New project");
            ui.add_space(8.0);
            let due = self.due.take();
            let mut answer = None;
            let label = ui.label("Name of the project");
            let edit = TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY);
            let field = ui.add(edit).labelled_by(label.id);
            if due == Some(Field::Name) {
                field.request_focus();
            }
            let mut is_changed = field.changed();
            let is_enter = ui.input(|input| input.key_pressed(Key::Enter));
            let mut is_entered = field.lost_focus() && is_enter;
            for target in [Target::Project, Target::Catalog] {
                ui.add_space(8.0);
                let (field, choose) = directory(ui, target, self.path_mut(target));
                if due == Some(Field::Path(target)) {
                    field.request_focus();
                }
                is_changed |= field.changed();
                is_entered |= field.has_focus() && is_enter;
                if choose.clicked() {
                    answer = Some(NewProjectAnswer::Choose(target));
                }
            }
            if is_changed {
                self.refusal = None;
            }
            if let Some(reason) = &self.refusal {
                ui.add_space(8.0);
                let reason = RichText::new(reason).color(ui.visuals().error_fg_color);
                ui.add(Label::new(reason).wrap());
            }
            ui.add_space(12.0);
            let missing = self.missing();
            ui.horizontal(|ui| {
                let create = ui.add_enabled(missing.is_none(), Button::new("Create"));
                let create = create.on_hover_text("Enter");
                let reason = missing.map_or("", |(_, reason)| reason);
                if create.on_disabled_hover_text(reason).clicked() {
                    answer = Some(NewProjectAnswer::Create);
                }
                if ui.button("Cancel").on_hover_text("Escape").clicked() {
                    answer = Some(NewProjectAnswer::Cancel);
                }
            });
            if is_entered {
                match missing {
                    None => answer = Some(NewProjectAnswer::Create),
                    Some((field, _)) => {
                        self.due = Some(field);
                        ui.ctx().request_repaint();
                    }
                }
            }
            answer
        });
        let closed = modal.should_close().then_some(NewProjectAnswer::Cancel);
        modal.inner.or(closed)
    }
}

/// Shows the field of a directory and the button for the dialog of the system.
fn directory(ui: &mut Ui, target: Target, text: &mut String) -> (Response, Response) {
    let label = ui.label(target.label());
    let shown = ui.horizontal_top(|ui| {
        // A field of one line hides the end of a long path.
        let edit = TextEdit::multiline(text)
            .desired_rows(1)
            .return_key(None)
            .desired_width(ui.available_width() - CHOOSE_WIDTH);
        let field = ui.add(edit).labelled_by(label.id);
        let choose = ui.button("Choose...").on_hover_text(target.choose());
        crate::bars::name(&choose, target.choose());
        (field, choose)
    });
    let (field, choose) = shown.inner;
    if field.changed() {
        // A pasted line has its end.
        text.retain(|c| !matches!(c, '\n' | '\r'));
    }
    ui.add(Label::new(target.hint()).wrap());
    (field, choose)
}

/// Returns the entry as a path that does not depend on the working directory.
fn absolute(text: &str, target: Target) -> Result<&Path, String> {
    let path = Path::new(text);
    if path.is_absolute() {
        return Ok(path);
    }
    let directory = match target {
        Target::Project => "project directory",
        Target::Catalog => "catalog directory",
    };
    let text = Shown(text);
    Err(format!(
        "[path error]: Invalid {directory} {text}, expected absolute path"
    ))
}
