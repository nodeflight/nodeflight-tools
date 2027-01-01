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
    self, Align, AsIdSalt, Button, Context, Frame, Label, Layout, Rect, Response, RichText,
    ScrollArea, TextStyle, TextWrapMode, Ui, UiBuilder, WidgetInfo, WidgetText,
};
use egui_phosphor::regular as icon;
use nf_core::diagnostic::Severity;
use nf_diagram::{ARRANGE, Act};
use nf_watch::Status;

use crate::client::{self, ClientAccess};
use crate::command::{Action, Request, Situation, ViewCommand};
use crate::device;
use crate::dock::PanelKind;
use crate::document::{Access, Document, Problems};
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
            &[Action::Open, Action::Save][..],
            &[Action::Build, Action::Deploy, Action::Restart],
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
    let is_of_device = |action: &Action| {
        matches!(
            action,
            Action::Connect | Action::LiveValues | Action::Deploy | Action::Restart
        )
    };
    let is_inside =
        |action: &Action| is_arrangement(action) || is_panel(action) || is_of_device(action);
    let actions = Action::ALL.into_iter();
    for action in actions.filter(|action| !is_inside(action)) {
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
        if action == Action::ShowChanges {
            let title = format!("{}  Device", icon::PLUGS_CONNECTED);
            submenu(ui, title, is_of_device, situation, requests);
        }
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
        // The findings have their whole text at any width, so the other parts get the rest.
        let findings = Findings::of(&document.problems());
        let area = ui.available_rect_before_wrap();
        let edge = area.right() - findings.width(ui) - ui.spacing().item_spacing.x;
        let (rest, own) = area.split_left_right_at_x(edge.max(area.left()));
        let layout = Layout::left_to_right(Align::Center);
        let rest = UiBuilder::new().max_rect(rest).layout(layout);
        ui.scope_builder(rest, |ui| {
            ui.shrink_clip_rect(ui.max_rect());
            state(ui, document, access, requests);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self::device(ui, device, requests, private);
            });
        });
        let layout = Layout::right_to_left(Align::Center);
        let own = UiBuilder::new().id_salt("findings").max_rect(own);
        ui.scope_builder(own.layout(layout), |ui| findings.show(ui, requests));
    });
}

/// Shows the project with what is unusual about its files.
fn state(ui: &mut Ui, document: &Document, access: Option<Access>, requests: &mut Vec<Request>) {
    let path = document.path().display().to_string();
    ui.add(Label::new(document.name()).truncate())
        .on_hover_text(path);
    let unsaved = document.unsaved();
    if !unsaved.is_empty() {
        note(ui, icon::PENCIL_SIMPLE, "Unsaved changes", &lines(&unsaved));
    }
    let reason = match access {
        Some(Access::Library) => Some("The graph belongs to a library"),
        Some(Access::Outdated) => Some("The project has errors"),
        Some(Access::Edit) | None => None,
    };
    if let Some(reason) = reason {
        note(ui, icon::LOCK_SIMPLE, "Read-only", reason);
    }
    if document.is_put_off() {
        let caption = Caption::new(ui, icon::WARNING, "Files changed on disk");
        let button = ui.button(caption.text());
        let hint = "Choose what happens with them";
        let button = caption.explain(button, egui::Role::Button, hint);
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
        note(ui, icon::EYE_SLASH, "Watch incomplete", &lines(&texts));
    }
    client(ui, document, requests);
}

/// Name of a part of the bar with its icon.
struct Caption<'a> {
    icon: &'a str,
    name: &'a str,
    /// The rest of the bar has no room for more than the icon.
    is_short: bool,
}

impl<'a> Caption<'a> {
    /// Fits the name into the rest of the bar.
    fn new(ui: &Ui, icon: &'a str, name: &'a str) -> Self {
        let width = text_width(ui, &format!("{icon} {name}"));
        let padding = 2.0 * ui.spacing().button_padding.x;
        Self {
            icon,
            name,
            is_short: width + padding > ui.available_width(),
        }
    }

    fn whole(&self) -> String {
        format!("{} {}", self.icon, self.name)
    }

    fn text(&self) -> String {
        if self.is_short {
            self.icon.to_owned()
        } else {
            self.whole()
        }
    }

    /// Gives the widget its whole name, and shows `details` under the pointer.
    fn explain(&self, response: Response, role: egui::Role, details: &str) -> Response {
        response.widget_info(|| WidgetInfo::labeled(role, response.enabled(), self.whole()));
        if self.is_short {
            response.on_hover_text(format!("{}\n{details}", self.name))
        } else {
            response.on_hover_text(details)
        }
    }
}

/// Returns the width of a text on a button.
fn text_width(ui: &Ui, text: &str) -> f32 {
    let text = WidgetText::from(text);
    let mode = Some(TextWrapMode::Extend);
    let galley = text.into_galley(ui, mode, f32::INFINITY, TextStyle::Button);
    galley.size().x
}

/// Shows a text of the bar, with details under the pointer.
fn note(ui: &mut Ui, icon: &str, name: &str, details: &str) {
    let caption = Caption::new(ui, icon, name);
    let label = ui.label(caption.text());
    caption.explain(label, egui::Role::Label, details);
}

/// What the compiler has found, as the status bar tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Findings {
    /// The compiler runs, and the last state that it knows has no error.
    Checking,
    Nothing,
    Warnings(usize),
    /// The project has no output.
    Errors {
        errors: usize,
        warnings: usize,
        /// The compiler runs, and these are the numbers of an earlier state.
        is_checking: bool,
    },
}

impl Findings {
    fn of(problems: &Problems<'_>) -> Self {
        let count = |severity| {
            let list = problems.list.iter();
            let found = list.filter(|found| found.diagnostic.severity == severity);
            found.count()
        };
        match (count(Severity::Error), count(Severity::Warning)) {
            (0, _) if !problems.is_current => Self::Checking,
            (0, 0) => Self::Nothing,
            (0, warnings) => Self::Warnings(warnings),
            (errors, warnings) => Self::Errors {
                errors,
                warnings,
                is_checking: !problems.is_current,
            },
        }
    }

    fn text(self) -> String {
        match self {
            Self::Checking => format!("{} Checking", icon::HOURGLASS),
            Self::Nothing => format!("{} No problems", icon::CHECK_CIRCLE),
            Self::Warnings(warnings) => {
                let warnings = counted(warnings, "warning");
                format!("{} 0 errors, {warnings}", icon::WARNING_CIRCLE)
            }
            Self::Errors {
                errors, warnings, ..
            } => {
                let errors = counted(errors, "error");
                let warnings = match warnings {
                    0 => String::new(),
                    count => format!(", {}", counted(count, "warning")),
                };
                format!("{} Does not build: {errors}{warnings}", icon::X_CIRCLE)
            }
        }
    }

    /// Returns the width of the button.
    fn width(self, ui: &Ui) -> f32 {
        text_width(ui, &self.text()) + 2.0 * ui.spacing().button_padding.x
    }

    /// Shows a button that opens the panel Problems.
    fn show(self, ui: &mut Ui, requests: &mut Vec<Request>) {
        let mut text = RichText::new(self.text());
        if matches!(self, Self::Errors { .. }) {
            text = text.color(ui.visuals().error_fg_color);
        }
        let button = Button::new(text).wrap_mode(TextWrapMode::Extend);
        let button = ui.add(button.frame_when_inactive(false));
        if let Self::Errors {
            is_checking: true, ..
        } = self
        {
            ui.ctx()
                .accesskit_node_builder(button.id, |node| node.set_busy());
        }
        if button.clicked() {
            let command = ViewCommand::OpenPanel(PanelKind::Problems);
            requests.push(Request::View(command));
        }
    }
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
            let level = match document.is_device_shared() {
                true => format!("{level}, device"),
                false => level.to_owned(),
            };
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
    let name = format!("AI client: {text}");
    let caption = Caption::new(ui, icon::ROBOT, &name);
    let mut text = RichText::new(caption.text());
    if let Some(color) = color {
        text = text.color(color);
    }
    let button = ui.add(Button::new(text).frame_when_inactive(false));
    let button = caption.explain(button, egui::Role::Button, &hint);
    if button.clicked() {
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
