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

//! Button bar with the menu, and status bar.

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align, AsIdSalt, Button, Context, Frame, Layout, Rect, Response, RichText, ScrollArea,
    Ui, UiBuilder, WidgetInfo,
};
use egui_phosphor::regular as icon;
use nf_core::diagnostic::Severity;
use nf_diagram::{ARRANGE, Act};
use nf_watch::Status;

use crate::client::{self, ClientAccess};
use crate::command::{Action, Request, Situation, ViewCommand};
use crate::device;
use crate::dock::PanelKind;
use crate::document::{Access, Document};
use crate::focus;

/// Accessible name of the menu button.
pub const MENU: &str = "Menu";
/// Height of an icon in the button bar.
const ICON: f32 = 18.0;

/// Gives a widget that shows an icon its accessible name.
pub fn name(response: &Response, name: &str) {
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, response.enabled(), name));
}

/// Shows widgets whose identity depends on `key` alone. egui counts the widgets of a
/// window part otherwise, so one that appears between the press and the release of the
/// button makes the click one on another widget.
pub fn keyed<R>(ui: &mut Ui, key: impl AsIdSalt, add: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.scope_id().with(key);
    ui.scope_builder(UiBuilder::new().scope_id(id), add).inner
}

/// Returns the texts of `items` below each other.
fn lines(items: &[String]) -> String {
    items.join("\n")
}

/// Shows the menu and the buttons.
pub fn top(ui: &mut Ui, situation: &Situation, recent: &[PathBuf], requests: &mut Vec<Request>) {
    ui.horizontal_centered(|ui| {
        let menu =
            ui.add(Button::new(RichText::new(icon::LIST).size(ICON)).frame_when_inactive(false));
        name(&menu, MENU);
        let list = egui::Popup::default_response_id(&menu);
        let was_open = egui::Popup::is_id_open(ui.ctx(), list);
        egui::Popup::menu(&menu).show(|ui| {
            let height = ui.ctx().content_rect().bottom() - menu.rect.bottom();
            let count = requests.len();
            scrolled(ui, height, |ui| self::menu(ui, situation, recent, requests));
            if requests.len() > count {
                // egui closes a menu only at a click of the pointer.
                ui.close();
            }
        });
        focus::leave_menu(&menu, list, was_open);
        for group in [
            &[Action::Open, Action::Save, Action::Build][..],
            &[Action::Undo, Action::Redo],
            &[Action::Up, Action::Fit],
        ] {
            ui.separator();
            for action in group {
                button(ui, *action, situation, requests);
            }
        }
    });
}

fn button(ui: &mut Ui, action: Action, situation: &Situation, requests: &mut Vec<Request>) {
    let request = action.request(situation);
    let button = Button::new(RichText::new(action.icon()).size(ICON)).frame_when_inactive(false);
    let response = ui.add_enabled(request.is_ok(), button);
    response.widget_info(|| {
        WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled() && request.is_ok(),
            action.label(),
        )
    });
    let mut text = action.description(situation);
    if let Some(shortcut) = action.shortcuts().first() {
        let shortcut = ui.ctx().format_shortcut(shortcut);
        text = format!("{text} ({shortcut})");
    }
    match request {
        Ok(request) => {
            if response.on_hover_text(text).clicked() {
                requests.push(request);
            }
        }
        Err(reason) => {
            response.on_disabled_hover_text(format!("{text}\n{reason}"));
        }
    }
}

/// Shows the lines of a menu, which scroll when they need more than `height` with the frame.
fn scrolled(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    let frame = Frame::menu(ui.style()).total_margin().sum().y;
    // The popup keeps this distance to its button.
    let gap = ui.spacing().item_spacing.y;
    let height = height - frame - gap;
    // The bar would cover the shortcuts.
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating_allocated_width = scroll.bar_width;
    // A popup offers less than the height of a large window.
    let lines = ScrollArea::vertical().max_height(height);
    lines.min_scrolled_height(height).show(ui, |ui| {
        ui.set_min_width(220.0);
        add(ui);
    });
}

/// Shows a line that opens a menu, which can have the height of the window.
fn group(ui: &mut Ui, title: String, add: impl FnOnce(&mut Ui)) {
    let line = ui.menu_button(title, |ui| {
        let height = ui.ctx().content_rect().height();
        scrolled(ui, height, add);
    });
    reveal(&line.response);
}

/// Scrolls to a line of a menu that gets the focus of the keyboard.
fn reveal(line: &Response) {
    if line.gained_focus() {
        line.scroll_to_me(None);
    }
}

/// Shows every action and the recent projects.
fn menu(ui: &mut Ui, situation: &Situation, recent: &[PathBuf], requests: &mut Vec<Request>) {
    let is_arrangement =
        |action: &Action| matches!(action, Action::Act(act) if act.is_arrangement());
    let is_panel = |action: &Action| {
        matches!(
            action,
            Action::NextPanel | Action::PreviousPanel | Action::Panel(_)
        )
    };
    let actions = Action::ALL.into_iter();
    for action in actions.filter(|action| !is_arrangement(action) && !is_panel(action)) {
        if matches!(
            action,
            Action::Undo | Action::Act(Act::Cut) | Action::Up | Action::Settings
        ) {
            ui.separator();
        }
        if action == Action::Act(Act::Subsystem) {
            let title = format!("{}  {ARRANGE}", icon::ALIGN_LEFT);
            submenu(ui, title, is_arrangement, situation, requests);
        }
        if action == Action::Settings {
            let title = format!("{}  Panels", icon::LAYOUT);
            submenu(ui, title, is_panel, situation, requests);
        }
        entry(ui, action, situation, requests);
        if action == Action::Open {
            let title = format!("{}  Recent projects", icon::CLOCK_COUNTER_CLOCKWISE);
            ui.add_enabled_ui(!recent.is_empty(), |ui| {
                group(ui, title, |ui| self::recent(ui, recent, requests));
            });
        }
    }
}

/// Shows a line that opens a menu with some of the actions.
fn submenu(
    ui: &mut Ui,
    title: String,
    is_inside: impl Fn(&Action) -> bool,
    situation: &Situation,
    requests: &mut Vec<Request>,
) {
    group(ui, title, |ui| {
        for action in Action::ALL.into_iter().filter(is_inside) {
            entry(ui, action, situation, requests);
        }
    });
}

/// Shows an action as a line of a menu.
fn entry(ui: &mut Ui, action: Action, situation: &Situation, requests: &mut Vec<Request>) {
    let request = action.request(situation);
    let mark = if action.is_on(situation) {
        icon::CHECK
    } else {
        action.icon()
    };
    let mut button = Button::new(format!("{mark}  {}", action.label()));
    if let Some(shortcut) = action.shortcuts().first() {
        button = button.shortcut_text(ui.ctx().format_shortcut(shortcut));
    }
    let response = ui.add_enabled(request.is_ok(), button);
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, action.label()));
    reveal(&response);
    match request {
        Ok(request) => {
            if response.clicked() {
                requests.push(request);
            }
        }
        Err(reason) => {
            response.on_disabled_hover_text(reason);
        }
    }
}

/// Shows a button per recent project.
pub fn recent(ui: &mut Ui, recent: &[PathBuf], requests: &mut Vec<Request>) {
    for path in recent {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy();
        let button = ui.button(&*name).on_hover_text(path.display().to_string());
        if button.clicked() {
            requests.push(Request::OpenProject(path.clone()));
        }
    }
}

/// Collects the actions whose shortcut the user has pressed. The keys that edit a
/// text belong to the text field that has the focus.
pub fn shortcuts(ctx: &Context, situation: &Situation, requests: &mut Vec<Request>) {
    // The longest combination of an action first: Ctrl+Z is a part of
    // Ctrl+Shift+Z.
    let is_typing = ctx.text_edit_focused();
    let is_of_text = |action: &Action| {
        matches!(
            action,
            Action::Undo | Action::Redo | Action::Up | Action::Fit
        )
    };
    // The graph takes its own keys.
    let actions = Action::ALL.into_iter().rev();
    let actions = actions.filter(|action| !action.is_of_graph());
    for action in actions.filter(|action| !is_typing || !is_of_text(action)) {
        for shortcut in action.shortcuts() {
            if ctx.input_mut(|input| input.consume_shortcut(&shortcut)) {
                requests.extend(action.request(situation));
            }
        }
    }
}

/// Shows the state of the project and of the device, with details under the pointer. The place
/// of the latter goes to `private`.
pub fn status(
    ui: &mut Ui,
    document: Option<&Document>,
    access: Option<Access>,
    device: device::View<'_>,
    requests: &mut Vec<Request>,
    private: &mut Vec<Rect>,
) {
    ui.horizontal_centered(|ui| {
        let Some(document) = document else {
            ui.weak("No open project");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self::device(ui, device, requests, private);
            });
            return;
        };
        let path = document.path().display().to_string();
        ui.label(document.name()).on_hover_text(path);
        let unsaved = document.unsaved();
        if !unsaved.is_empty() {
            let text = format!("{} Unsaved changes", icon::PENCIL_SIMPLE);
            ui.label(text).on_hover_text(lines(&unsaved));
        }
        let reason = match access {
            Some(Access::Library) => Some("The graph belongs to a library"),
            Some(Access::Outdated) => Some("The project has errors"),
            Some(Access::Edit) | None => None,
        };
        if let Some(reason) = reason {
            let text = format!("{} Read-only", icon::LOCK_SIMPLE);
            ui.label(text).on_hover_text(reason);
        }
        if document.is_put_off() {
            let text = format!("{} Files changed on disk", icon::WARNING);
            let button = ui
                .button(text)
                .on_hover_text("Choose what happens with them");
            if button.clicked() {
                requests.push(Request::AskAgain);
            }
        }
        let problems = match document.watch_status() {
            Status::Watching => Vec::new(),
            Status::Partial(problems) => problems,
            Status::Off(problem) => vec![problem],
        };
        if !problems.is_empty() {
            let mut texts: Vec<String> = problems.iter().map(ToString::to_string).collect();
            texts.push("Files are compared when the window gets the focus".to_owned());
            let text = format!("{} Watch incomplete", icon::EYE_SLASH);
            ui.label(text).on_hover_text(lines(&texts));
        }
        client(ui, document, requests);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let problems = document.problems();
            let count = |severity| {
                let found = problems
                    .list
                    .iter()
                    .filter(|found| found.diagnostic.severity == severity);
                found.count()
            };
            let (errors, warnings) = (count(Severity::Error), count(Severity::Warning));
            let text = if !problems.is_current {
                format!("{} Checking", icon::HOURGLASS)
            } else if errors + warnings == 0 {
                format!("{} No problems", icon::CHECK_CIRCLE)
            } else {
                let (errors, warnings) = (counted(errors, "error"), counted(warnings, "warning"));
                format!("{} {errors}, {warnings}", icon::WARNING_CIRCLE)
            };
            if ui
                .add(Button::new(text).frame_when_inactive(false))
                .clicked()
            {
                let command = ViewCommand::OpenPanel(PanelKind::Problems);
                requests.push(Request::View(command));
            }
            self::device(ui, device, requests, private);
        });
    });
}

/// Shows the connection with the device.
fn device(
    ui: &mut Ui,
    device: device::View<'_>,
    requests: &mut Vec<Request>,
    private: &mut Vec<Rect>,
) {
    let place = device::status(ui, device, requests);
    if device.device.is_private() {
        private.push(place);
    }
}

/// Shows the access of AI clients while there is one, or that it has failed.
fn client(ui: &mut Ui, document: &Document, requests: &mut Vec<Request>) {
    let mut hint = "Show the access of AI clients".to_owned();
    let mut color = None;
    let text = match document.client() {
        ClientAccess::Off => return,
        ClientAccess::Starting { .. } => "starting".to_owned(),
        ClientAccess::Running { link, .. } => {
            let level = document.client_level().map_or("", client::name);
            if document.consent().is_some_and(|consent| !consent.is_open()) {
                hint = "An edit of the client needs your consent. The question opens once no \
                        entry, dialog or choice about changed files is open."
                    .to_owned();
                color = Some(ui.visuals().warn_fg_color);
                format!("{level}, question waits")
            } else {
                let (since, next) = client::since(link.last_call());
                if let Some(next) = next {
                    ui.ctx().request_repaint_after(next);
                }
                format!("{level}, {since}")
            }
        }
        ClientAccess::Failed { error, .. } => {
            hint = error.to_string();
            color = Some(ui.visuals().error_fg_color);
            "failed".to_owned()
        }
    };
    let mut text = RichText::new(format!("{} AI client: {text}", icon::ROBOT));
    if let Some(color) = color {
        text = text.color(color);
    }
    let button = ui.add(Button::new(text).frame_when_inactive(false));
    if button.on_hover_text(hint).clicked() {
        requests.push(Request::ShowClient);
    }
}

/// Returns a number with its noun.
pub fn counted(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{plural}")
}

/// Returns the title of the window.
pub fn title(document: Option<&Document>, name: &str) -> String {
    match document {
        None => name.to_owned(),
        Some(document) => {
            let mark = if document.unsaved().is_empty() {
                ""
            } else {
                "*"
            };
            format!("{}{mark} - {name}", document.name())
        }
    }
}

/// Returns the directory in which a dialog for another project starts.
pub fn start_directory(document: Option<&Document>, recent: &[PathBuf]) -> Option<PathBuf> {
    let open = document.map(Document::path);
    let last = open.or(recent.first().map(PathBuf::as_path));
    last.and_then(Path::parent).map(Path::to_owned)
}
