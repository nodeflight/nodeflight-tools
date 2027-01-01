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

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{
    Atom, Button, Checkbox, Context, Id, Key, Label, Modal, RadioButton, Rect, RichText,
    ScrollArea, TextEdit, Ui, vec2,
};
use egui_phosphor::regular as icon;
use nf_app::{Addition, Additions, Site};
use nf_diagram::{Edit, Labelling};
use nf_mcp::http::{self, StartError};

use crate::bars::counted;
use crate::client::{self, ClientAccess, ClientError, Level};
use crate::device::DeployBarrier;
use crate::document::Document;
use crate::reason::Reason;
use crate::stages::{Choice, Fate, Removal};

/// Answer to the question about unsaved changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsavedAnswer {
    Save,
    Discard,
    Cancel,
}

/// What uses the saved files of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedUse {
    /// A build, into this directory if it is chosen.
    Build(Option<PathBuf>),
    Deployment,
}

/// Answer to the question about unsaved changes before a use of the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveFirstAnswer {
    Save,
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameAnswer {
    Create,
    Cancel,
    /// Goes to the item that has the refused name.
    Show(Site),
}

/// Field of a dialog for a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameField {
    pub text: String,
    /// Reason why the project has not taken the name.
    pub refusal: Option<Reason>,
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
    pub fn refuse(&mut self, reason: impl Into<Reason>) {
        self.refusal = Some(reason.into());
        self.is_due = true;
    }
}

pub const WIDTH: f32 = 440.0;
/// Largest height of the list of blocks with a warning.
const ADDITIONS_HEIGHT: f32 = 260.0;
/// Largest height of the list of inputs that lose their source.
const LOST_HEIGHT: f32 = 160.0;
/// Text of the button that takes the name of something new.
const CREATE: &str = "Create";

/// Shows a dialog with a button per answer, the default one first. Returns the
/// answer. `escape` is the one of the Escape key and of a click beside the dialog;
/// without it, both do nothing.
fn ask<T: Clone>(
    ctx: &Context,
    title: &str,
    text: impl FnOnce(&mut Ui),
    answers: &[(&str, &str, T)],
    escape: Option<T>,
) -> Option<T> {
    ask_at(ctx, title, text, answers, escape).0
}

/// Shows a dialog as [`ask`] does. Returns its place as well.
fn ask_at<T: Clone>(
    ctx: &Context,
    title: &str,
    text: impl FnOnce(&mut Ui),
    answers: &[(&str, &str, T)],
    escape: Option<T>,
) -> (Option<T>, Rect) {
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
                    chosen = Some(answer.clone());
                }
            }
        });
        chosen
    });
    let closed = if modal.should_close() { escape } else { None };
    (modal.inner.or(closed), modal.response.rect)
}

/// Reason why the program does not end without a word about the work on a board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndBarrier {
    /// The flash of the board is being changed.
    Writing,
    /// An update runs that can still be cancelled.
    Updating,
    Deployment(DeployBarrier),
    /// The memory of the program has the only description of a board that needs a repair.
    Repair,
}

/// Answer to the end of the program during work on a board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndAnswer {
    /// The program goes on.
    Stay,
    /// The program ends, and forgets the board.
    End,
}

/// Tells why the program does not end. Returns the answer and the place of the dialog, which AI
/// clients do not see.
pub fn ending(ctx: &Context, barrier: EndBarrier) -> (Option<EndAnswer>, Rect) {
    let stay = ("Back", "Escape", EndAnswer::Stay);
    let end = ("End program", "Forget the update", EndAnswer::End);
    let (title, text, answers) = match barrier {
        EndBarrier::Writing => (
            "Firmware is being written",
            "The program can end after the update. An end now would leave a board without firmware.",
            &[stay][..],
        ),
        EndBarrier::Updating => (
            "Firmware update runs",
            "Cancel the update in its window before the end of the program.",
            &[stay][..],
        ),
        EndBarrier::Deployment(DeployBarrier::Deploying) => (
            "Deployment runs",
            "Cancel the deployment before the end of the program.",
            &[stay][..],
        ),
        EndBarrier::Deployment(DeployBarrier::Replacing) => (
            "Files of the device are being replaced",
            "The program can end after the deployment. An end now could leave old and new files \
             together on the device.",
            &[stay][..],
        ),
        EndBarrier::Deployment(DeployBarrier::Restarting) => (
            "Device restarts",
            "The program can end when the device is back.",
            &[stay][..],
        ),
        EndBarrier::Repair => (
            "End with a board that needs repair?",
            "The program forgets the interrupted update. The board can then need nfdevice update \
             --dfu.",
            &[stay, end][..],
        ),
    };
    let text = |ui: &mut Ui| {
        ui.label(text);
    };
    ask_at(ctx, title, text, answers, Some(EndAnswer::Stay))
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

/// Answer to the question about the draft of a scenario.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftAnswer {
    Discard,
    Keep,
}

/// Asks before the draft of a scenario is lost. Returns the answer and the place of the dialog,
/// which AI clients do not see.
pub fn draft(ctx: &Context) -> (Option<DraftAnswer>, Rect) {
    let text = |ui: &mut Ui| {
        ui.label("The draft in the panel Simulation has changes that are in no file. They would be lost.");
    };
    let answers = [
        ("Discard draft", "Lose the draft", DraftAnswer::Discard),
        ("Keep draft", "Escape", DraftAnswer::Keep),
    ];
    let title = "Discard draft of scenario?";
    ask_at(ctx, title, text, &answers, Some(DraftAnswer::Keep))
}

/// Asks whether the project is saved before a use of its files.
pub fn save_first(
    ctx: &Context,
    project: &str,
    unsaved: &[String],
    of: &SavedUse,
) -> Option<SaveFirstAnswer> {
    let (verb, text, save, hint) = match of {
        SavedUse::Build(_) => (
            "build",
            "A build uses the saved files. These have unsaved changes:",
            "Save and build",
            "Write the files first",
        ),
        SavedUse::Deployment => (
            "deploy",
            "A deployment uses the saved files. These have unsaved changes:",
            "Save and continue",
            "Write the files. The question before the deployment comes next",
        ),
    };
    ask(
        ctx,
        &format!("Save changes of {project} to {verb}?"),
        |ui| {
            ui.label(text);
            files(ui, unsaved);
        },
        &[
            (save, hint, SaveFirstAnswer::Save),
            ("Cancel", "Escape", SaveFirstAnswer::Cancel),
        ],
        Some(SaveFirstAnswer::Cancel),
    )
}

/// Answer while the compiler checks the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopWaiting;

/// Tells that the question about a device waits for the compiler.
pub fn checking(ctx: &Context) -> (Option<StopWaiting>, Rect) {
    let text = |ui: &mut Ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("The question comes when the project is checked.");
        });
    };
    let answers = [("Cancel", "Escape", StopWaiting)];
    ask_at(ctx, "Checking project", text, &answers, Some(StopWaiting))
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
    name(ctx, "Create subsystem", &text, label, CREATE, field)
}

/// Asks for the name of a label.
pub fn label(ctx: &Context, labelling: &Labelling, field: &mut NameField) -> Option<NameAnswer> {
    let text = format!(
        "{} Inputs read the label by its name.",
        labelling.description()
    );
    let label = "Name of the label";
    name(ctx, labelling.title(), &text, label, CREATE, field)
}

/// Asks for the name of a stage. `text` tells what it takes.
pub fn new_stage(ctx: &Context, text: &str, field: &mut NameField) -> Option<NameAnswer> {
    name(ctx, "Add stage", text, "Name of the stage", CREATE, field)
}

/// Asks for another name of a stage.
pub fn rename_stage(ctx: &Context, stage: &str, field: &mut NameField) -> Option<NameAnswer> {
    let title = format!("Rename stage {stage}");
    let text = "The netlist file of the stage has the same name. After the next deployment, \
                the file with the old name stays on the device without use.";
    name(ctx, &title, text, "New name of the stage", "Rename", field)
}

/// Answer to the question about the blocks of a removed stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalAnswer {
    Cancel,
    Take(Fate),
}

/// Question about the blocks of a removed stage.
#[derive(Debug, Clone)]
pub struct RemovalQuestion {
    pub removal: Removal,
    /// Reason why the project has not taken the last choice.
    pub refusal: Option<String>,
    /// `Cancel` gets the focus in the next frame.
    is_new: bool,
}

impl RemovalQuestion {
    pub fn new(removal: Removal) -> Self {
        Self {
            removal,
            refusal: None,
            is_new: true,
        }
    }

    /// Asks what happens to the blocks. Without `is_current`, the project has other
    /// files than the question shows, and only `Cancel` is possible.
    pub fn ask(&mut self, ctx: &Context, is_current: bool) -> Option<RemovalAnswer> {
        let Self {
            removal, refusal, ..
        } = self;
        let is_new = std::mem::take(&mut self.is_new);
        let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.heading(format!("Remove stage {}?", removal.stage()));
            ui.add_space(8.0);
            let blocks = removal.blocks();
            let names: Vec<&str> = blocks.iter().map(|block| block.as_str()).collect();
            let count = counted(blocks.len(), "block");
            let text = format!("The stage has {count}: {}.", names.join(", "));
            let area = ScrollArea::vertical().max_height(120.0);
            area.show(ui, |ui| ui.add(Label::new(text).wrap()));
            if !is_current {
                ui.add_space(8.0);
                let text = "The project has changed since this question. Cancel, and remove \
                            the stage again to see the present state.";
                let text = RichText::new(text).color(ui.visuals().warn_fg_color);
                ui.add(Label::new(text).wrap());
            }
            let mut answer = None;
            for fate in Fate::ALL {
                ui.add_space(10.0);
                if choice(ui, removal, fate, is_current) {
                    answer = Some(RemovalAnswer::Take(fate));
                }
            }
            if let Some(reason) = refusal {
                ui.add_space(8.0);
                let reason = RichText::new(reason.as_str()).color(ui.visuals().error_fg_color);
                ui.add(Label::new(reason).wrap());
            }
            ui.add_space(12.0);
            let cancel = ui.button("Cancel").on_hover_text("Escape");
            if is_new {
                cancel.request_focus();
            }
            if cancel.clicked() {
                answer = Some(RemovalAnswer::Cancel);
            }
            answer
        });
        let closed = modal.should_close().then_some(RemovalAnswer::Cancel);
        modal.inner.or(closed)
    }
}

/// Answer to the question about readers that lose their source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LossAnswer {
    Cancel,
    Apply,
}

/// Question whether labels and tags go with the wires of their readers.
#[derive(Debug, Clone)]
pub struct LossQuestion {
    /// `Cancel` gets the focus in the next frame.
    is_new: bool,
}

impl Default for LossQuestion {
    fn default() -> Self {
        Self { is_new: true }
    }
}

impl LossQuestion {
    /// Asks whether `edit` applies. `verb` is what it does to the items. Without
    /// `is_current`, the project has other files than the user saw, and only `Cancel` is
    /// possible.
    pub fn ask(
        &mut self,
        ctx: &Context,
        edit: &Edit,
        verb: &str,
        is_current: bool,
    ) -> Option<LossAnswer> {
        let is_new = std::mem::take(&mut self.is_new);
        let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.heading(format!("{}?", edit.label));
            ui.add_space(8.0);
            let readers = counted(edit.lost.len(), "reader");
            ui.label(format!("Without a source afterwards: {readers}"));
            let area = ScrollArea::vertical().max_height(LOST_HEIGHT);
            area.show(ui, |ui| {
                ui.take_available_width();
                files(ui, &edit.lost);
            });
            if !is_current {
                ui.add_space(8.0);
                let text = "The project has changed since this question. Cancel, and repeat \
                            the action to see the present state.";
                let text = RichText::new(text).color(ui.visuals().warn_fg_color);
                ui.add(Label::new(text).wrap());
            }
            ui.add_space(12.0);
            let mut answer = None;
            ui.horizontal(|ui| {
                let cancel = ui.button("Cancel").on_hover_text("Escape");
                if is_new {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    answer = Some(LossAnswer::Cancel);
                }
                let apply = ui.add_enabled(is_current, Button::new(verb));
                let apply = apply.on_hover_text("Undo brings the wires back");
                let apply = apply.on_disabled_hover_text("The project has changed");
                if apply.clicked() {
                    answer = Some(LossAnswer::Apply);
                }
            });
            answer
        });
        let closed = modal.should_close().then_some(LossAnswer::Cancel);
        modal.inner.or(closed)
    }
}

/// Answer to the question about blocks of modules with a warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdditionAnswer {
    Cancel,
    Add,
}

/// Question whether blocks of modules with a warning are added.
#[derive(Debug, Clone)]
pub struct AdditionQuestion {
    pub additions: Additions,
    /// `Cancel` gets the focus in the next frame.
    is_new: bool,
}

impl AdditionQuestion {
    pub fn new(additions: Additions) -> Self {
        Self {
            additions,
            is_new: true,
        }
    }

    pub fn ask(&mut self, ctx: &Context) -> Option<AdditionAnswer> {
        let is_new = std::mem::take(&mut self.is_new);
        let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.heading(format!("{}  Add blocks with a warning?", icon::WARNING));
            ui.add_space(8.0);
            let area = ScrollArea::vertical().max_height(ADDITIONS_HEIGHT);
            area.show(ui, |ui| {
                ui.take_available_width();
                warnings(ui, &self.additions);
            });
            ui.add_space(12.0);
            let mut answer = None;
            ui.horizontal(|ui| {
                let cancel = ui.button("Cancel").on_hover_text("Escape");
                if is_new {
                    cancel.request_focus();
                }
                if cancel.clicked() {
                    answer = Some(AdditionAnswer::Cancel);
                }
                if ui.button("Add").on_hover_text("Apply the edit").clicked() {
                    answer = Some(AdditionAnswer::Add);
                }
            });
            answer
        });
        let closed = modal.should_close().then_some(AdditionAnswer::Cancel);
        modal.inner.or(closed)
    }
}

/// Shows additions with their warnings.
pub fn warnings(ui: &mut Ui, list: &Additions) {
    for (index, group) in by_warning(list).into_iter().enumerate() {
        if index > 0 {
            ui.add_space(10.0);
        }
        additions(ui, &group);
    }
}

/// Returns the additions of each module, whose blocks share the warning.
fn by_warning(additions: &Additions) -> Vec<Vec<&Addition>> {
    let mut groups: Vec<Vec<&Addition>> = Vec::new();
    for addition in additions.iter() {
        let own = |group: &&mut Vec<&Addition>| group[0].module == addition.module;
        match groups.iter_mut().find(own) {
            Some(group) => group.push(addition),
            None => groups.push(vec![addition]),
        }
    }
    groups
}

/// Shows the additions of one module.
fn additions(ui: &mut Ui, group: &[&Addition]) {
    ui.strong(format!("Module {}", group[0].module));
    let warning = RichText::new(&group[0].warning).color(ui.visuals().warn_fg_color);
    ui.add(Label::new(warning).wrap());
    for addition in group {
        let path: Vec<&str> = addition.path.iter().map(|name| name.as_str()).collect();
        let text = format!("- {} in {}", path.join("/"), addition.graph);
        ui.add(Label::new(text).wrap());
    }
}

/// Shows a choice with its effect, or with the reason why it is not possible. Returns
/// whether the user takes it.
fn choice(ui: &mut Ui, removal: &Removal, fate: Fate, is_current: bool) -> bool {
    let Choice { label, effect } = removal.choice(fate);
    let effect = if is_current {
        effect
    } else {
        Err("the project has changed".to_owned())
    };
    let icon = match fate {
        Fate::Previous => icon::ARROW_UP,
        Fate::Next => icon::ARROW_DOWN,
        Fate::Delete => icon::TRASH,
    };
    let mut text = RichText::new(format!("{icon}  {label}"));
    if fate == Fate::Delete && effect.is_ok() {
        text = text.color(ui.visuals().error_fg_color);
    }
    let size = vec2(ui.available_width(), 0.0);
    let button = Button::new((text, Atom::grow())).min_size(size);
    let button = ui.add_enabled(effect.is_ok(), button);
    crate::bars::name(&button, &label);
    let text = match effect {
        Ok(effect) => effect,
        Err(reason) => format!("Not available: {reason}"),
    };
    ui.add(Label::new(text).wrap());
    button.clicked()
}

/// Asks for the name of an empty graph.
pub fn new_graph(ctx: &Context, field: &mut NameField) -> Option<NameAnswer> {
    let text = "The project gets an empty graph. Its file has the same name.";
    name(ctx, "New graph", text, "Name of the graph", CREATE, field)
}

fn name(
    ctx: &Context,
    title: &str,
    text: &str,
    label: &str,
    verb: &str,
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
            if let Some(site) = field.refusal.as_ref().and_then(|reason| reason.show(ui)) {
                entered = Some(NameAnswer::Show(site));
            }
        },
        &[
            (verb, "Enter", NameAnswer::Create),
            ("Cancel", "Escape", NameAnswer::Cancel),
        ],
        Some(NameAnswer::Cancel),
    );
    entered.or(answer)
}

/// What the user does in the dialog for AI clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientAnswer {
    Close,
    /// Ends the access.
    End,
    /// Gives access with a level. A server that starts takes the port.
    Admit {
        level: Level,
        port: u16,
    },
    /// Starts at any free port, until the access ends.
    FreePort(Level),
    /// Copies the configuration for this address.
    Copy(SocketAddr),
    NewToken,
    /// Lets clients read the connected device, or ends that.
    ShareDevice(bool),
}

/// Dialog for the access of AI clients.
#[derive(Debug, Clone)]
pub struct ClientDialog {
    /// Text of the field, which can be no port.
    port: String,
}

/// Lowest port that a program without special rights gets.
const FIRST_PORT: u16 = 1024;

impl ClientDialog {
    pub fn new(port: u16) -> Self {
        Self {
            port: port.to_string(),
        }
    }

    fn port(&self) -> Option<u16> {
        let port = self.port.trim().parse().ok();
        port.filter(|port| *port >= FIRST_PORT)
    }

    /// Shows the access with the choices of the user.
    pub fn ask(&mut self, ctx: &Context, document: &Document) -> Option<ClientAnswer> {
        let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
            ui.set_width(WIDTH);
            ui.heading("AI client");
            ui.add_space(8.0);
            let text = "An AI client on this computer can work on the open project beside you. \
                        The access ends with the project.";
            ui.add(Label::new(text).wrap());
            let mut answer = self.levels(ui, document);
            answer = Self::device(ui, document).or(answer);
            answer = self.server(ui, document).or(answer);
            if let Some(text) = document.client_limit() {
                ui.add_space(8.0);
                let text = RichText::new(text).color(ui.visuals().warn_fg_color);
                ui.add(Label::new(text).wrap());
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let address = self.address(document);
                let copy = Button::new("Copy configuration");
                let copy = ui.add_enabled(address.is_some(), copy);
                let copy = copy.on_hover_text(
                    "Entry for the configuration of the client, with the token. Whoever has the \
                     token gets in.",
                );
                if copy.clicked() {
                    answer = address.map(ClientAnswer::Copy);
                }
                let renew = ui.button("New token").on_hover_text(
                    "Ends all sessions. Each client needs the new configuration afterwards.",
                );
                if renew.clicked() {
                    answer = Some(ClientAnswer::NewToken);
                }
                if ui.button("Close").on_hover_text("Escape").clicked() {
                    answer = Some(ClientAnswer::Close);
                }
            });
            answer
        });
        let closed = modal.should_close().then_some(ClientAnswer::Close);
        modal.inner.or(closed)
    }

    /// Shows the choice of the level, or of no access.
    fn levels(&self, ui: &mut Ui, document: &Document) -> Option<ClientAnswer> {
        let present = document.client_level();
        let mut answer = None;
        ui.add_space(8.0);
        if ui.radio(present.is_none(), "Off").clicked() && present.is_some() {
            answer = Some(ClientAnswer::End);
        }
        ui.indent("Off", |ui| ui.label("No access"));
        for level in client::LEVELS {
            ui.add_space(8.0);
            let port = self.port();
            let radio = RadioButton::new(present == Some(level), client::name(level));
            let radio = ui.add_enabled(port.is_some(), radio);
            if radio.clicked()
                && present != Some(level)
                && let Some(port) = port
            {
                answer = Some(ClientAnswer::Admit { level, port });
            }
            let effect = match level {
                Level::Read => {
                    "Reads the project as you see it, with unsaved changes, and can take pictures of \
                     this window. Can show you items and panels"
                }
                Level::Edit => {
                    "Changes the files that the project allows as well. An edit is a step to undo, \
                     and stays unsaved until you save"
                }
            };
            ui.indent(client::name(level), |ui| ui.add(Label::new(effect).wrap()));
        }
        answer
    }

    /// Shows the switch for the device, which needs the access.
    fn device(ui: &mut Ui, document: &Document) -> Option<ClientAnswer> {
        ui.add_space(12.0);
        let mut is_shared = document.is_device_shared();
        let switch = Checkbox::new(&mut is_shared, "Read connected device");
        let switch = ui.add_enabled(document.client().link().is_some(), switch);
        let is_changed = switch.changed();
        switch.on_disabled_hover_text("Choose Read or Edit first");
        let effect = "State, schedules, params, log and live values of any device that you connect. \
                      Live values load its processor while they are read. No chip ID and no port, \
                      but the log goes to the client as it is. Off again when the access ends";
        ui.indent("device", |ui| ui.add(Label::new(effect).wrap()));
        is_changed.then_some(ClientAnswer::ShareDevice(is_shared))
    }

    /// Shows the address, the port, and why there is no server.
    fn server(&mut self, ui: &mut Ui, document: &Document) -> Option<ClientAnswer> {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label("Address");
            let address = self.address(document).map(http::url);
            ui.add(Label::new(address.unwrap_or_default()).selectable(true));
        });
        ui.horizontal(|ui| {
            let label = ui.label("Port");
            let is_on = document.client().link().is_some();
            let field = TextEdit::singleline(&mut self.port).desired_width(60.0);
            let field = ui.add_enabled(!is_on, field).labelled_by(label.id);
            field.on_disabled_hover_text("Switch the access off to change the port");
            if self.port().is_none() {
                let text = format!("[port error]: Invalid port, range {FIRST_PORT} to 65535");
                ui.colored_label(ui.visuals().error_fg_color, text);
            }
        });
        let ClientAccess::Failed { error, level } = document.client() else {
            return None;
        };
        ui.add_space(8.0);
        let text = RichText::new(error.to_string()).color(ui.visuals().error_fg_color);
        ui.add(Label::new(text).wrap());
        if !matches!(error, ClientError::Start(StartError::PortInUse(_))) {
            return None;
        }
        let button = ui.button("Use free port").on_hover_text(
            "Another port until the access ends. The client needs the configuration with it.",
        );
        let is_chosen = button.clicked();
        is_chosen.then_some(ClientAnswer::FreePort(*level))
    }

    /// Returns the address of the server, or the one that it gets at the next start.
    fn address(&self, document: &Document) -> Option<SocketAddr> {
        match document.client() {
            ClientAccess::Running { address, .. } => Some(*address),
            _ => Some((Ipv4Addr::LOCALHOST, self.port()?).into()),
        }
    }
}
