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

//! Panel with the unsaved changes.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use eframe::egui::{Button, Label, RichText, ScrollArea, TextStyle, TextWrapMode, Ui};
use nf_app::{
    ChangeSite, ChangedItem, ContentChanges, FileChanges, FileRole, ItemChange, Snapshot,
    UnsavedFiles, Version,
};
use nf_core::diff::ContentEdit;

use crate::bars::{counted, keyed};
use crate::command::{Request, ViewCommand};
use crate::dock::PanelKind;
use crate::document::Document;
use crate::focus::revealing;
use crate::host::Wake;
use crate::jump::description;

/// Differences between the saved files and the present texts, from a thread beside the
/// window. A state is compared once, and only when the window shows the list.
pub struct Comparison {
    state: State,
    wake: Wake,
}

enum State {
    /// The files are others by now than those of the last result.
    Outdated(Arc<[FileChanges]>),
    Running {
        last: Arc<[FileChanges]>,
        result: Receiver<Vec<FileChanges>>,
    },
    Done(Arc<[FileChanges]>),
}

/// Result of a [`Comparison`].
pub struct Changes {
    /// The files are those of the present state.
    pub is_current: bool,
    pub files: Arc<[FileChanges]>,
}

impl Comparison {
    /// `wake` runs after each result.
    pub fn new(wake: Wake) -> Self {
        let state = State::Outdated(Arc::default());
        Self { state, wake }
    }

    /// Takes note of another saved or present text.
    pub fn outdate(&mut self) {
        let (State::Outdated(last) | State::Running { last, .. } | State::Done(last)) = &self.state;
        self.state = State::Outdated(last.clone());
    }

    /// Returns the last result, and begins to compare `files` when it is of other ones.
    pub fn changes(&mut self, files: impl FnOnce() -> UnsavedFiles) -> Changes {
        match &self.state {
            State::Outdated(last) => {
                let last = last.clone();
                let (files, wake) = (files(), self.wake.clone());
                let (sender, result) = channel();
                thread::spawn(move || {
                    // The files can have changed in the meantime.
                    let _ = sender.send(files.changes());
                    wake();
                });
                self.state = State::Running { last, result };
            }
            State::Running { result, .. } => {
                if let Ok(files) = result.try_recv() {
                    self.state = State::Done(files.into());
                }
            }
            State::Done(_) => {}
        }
        match &self.state {
            State::Outdated(files) | State::Running { last: files, .. } => Changes {
                is_current: false,
                files: files.clone(),
            },
            State::Done(files) => Changes {
                is_current: true,
                files: files.clone(),
            },
        }
    }
}

/// Line of the list.
enum Line<'a> {
    File(&'a FileChanges),
    Item(&'a ItemChange),
    /// The items are not known, for this reason.
    Note(&'static str),
}

/// Shows the changes of each file.
pub fn show(ui: &mut Ui, document: &mut Document, requests: &mut Vec<Request>) {
    if document.unsaved().is_empty() {
        ui.weak("No unsaved changes");
        return;
    }
    let Changes { is_current, files } = document.changes();
    if !is_current {
        ui.weak("Checking");
    }
    let shown = document.shown().map(Snapshot::version);
    let mut lines = Vec::new();
    for file in files.iter() {
        lines.push(Line::File(file));
        match &file.content {
            ContentChanges::Items(items) => lines.extend(items.iter().map(Line::Item)),
            ContentChanges::Text => lines.push(Line::Note("Text changed, no item")),
            ContentChanges::Invalid => lines.push(Line::Note("Text changed, errors in file")),
        }
    }
    if is_current {
        let items = lines.iter().filter(|line| matches!(line, Line::Item(_)));
        let (items, files) = (items.count(), files.len());
        ui.weak(format!(
            "{} in {}",
            counted(items, "change"),
            counted(files, "file")
        ));
    }
    let height = ui.text_style_height(&TextStyle::Button);
    let height = height + 2.0 * ui.spacing().button_padding.y;
    let area = ScrollArea::both().auto_shrink(false);
    area.show_rows(ui, height, lines.len(), |ui, rows| {
        revealing(ui, |ui| {
            for index in rows {
                keyed(ui, ("change", index), |ui| {
                    ui.set_height(height);
                    ui.horizontal_centered(|ui| {
                        line(ui, &lines[index], shown, is_current, requests);
                    });
                });
            }
        });
    });
}

fn line(
    ui: &mut Ui,
    line: &Line<'_>,
    shown: Option<Version>,
    is_current: bool,
    requests: &mut Vec<Request>,
) {
    let item = match line {
        Line::File(file) => {
            ui.add(Label::new(RichText::new(title(file)).strong()).extend());
            return;
        }
        Line::Note(text) => {
            ui.add_space(INDENT);
            ui.add(Label::new(*text).extend());
            return;
        }
        Line::Item(item) => item,
    };
    ui.add_space(INDENT);
    let text = RichText::new(&item.text);
    let (text, reason) = match (&item.site, shown) {
        (ChangeSite::Present(target), Some(version)) => {
            let text = if is_current { text } else { text.weak() };
            let button = Button::new(text).wrap_mode(TextWrapMode::Extend);
            let button = ui.add(button.frame_when_inactive(false));
            let (command, hint) = match target {
                ChangedItem::Site(site) => {
                    let hint = description(site);
                    let site = site.clone();
                    (ViewCommand::ShowSite { version, site }, hint)
                }
                ChangedItem::Stages => (
                    ViewCommand::OpenPanel(PanelKind::Stages),
                    "Show panel Stages".to_owned(),
                ),
            };
            if button.on_hover_text(hint).clicked() {
                requests.push(Request::View(command));
            }
            return;
        }
        (ChangeSite::Present(_), None) => (text.weak(), "No state of the project to show"),
        (ChangeSite::Removed, _) => (text.weak(), "Removed, not in the present state"),
        (ChangeSite::Unplaced, _) => (text, "Not shown by a graph or a panel"),
    };
    // In line with the texts of the buttons.
    ui.add_space(ui.spacing().button_padding.x);
    ui.add(Label::new(text).extend()).on_hover_text(reason);
}

/// Space before the lines of a file.
const INDENT: f32 = 12.0;

/// Returns the role of a file, in the words of `nfutil diff`, with its path.
fn title(file: &FileChanges) -> String {
    let role = match &file.role {
        FileRole::Project => "project".to_owned(),
        FileRole::Top => "top".to_owned(),
        FileRole::Hardware => "hardware".to_owned(),
        FileRole::Variables => "variables".to_owned(),
        FileRole::Graph(name) => format!("graph {name}"),
    };
    let edit = match file.edit {
        ContentEdit::Added => ", new file",
        ContentEdit::Removed => ", removed file",
        ContentEdit::Changed => "",
    };
    format!("{role} ({}){edit}", file.path)
}
