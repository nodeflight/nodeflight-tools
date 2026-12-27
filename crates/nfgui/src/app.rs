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

//! State of the window.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Wake as TaskWake, Waker};
use std::time::Duration;

use eframe::egui::{CentralPanel, Context, FontDefinitions, Frame, Panel, Ui, ViewportCommand};
use nf_app::command::Command;
use nf_app::{Error, Recovery, Snapshot, Version};
use nf_diagram::{Act, Copied, Edit, ItemId, NewGraph, Point, Subsystem};

use crate::bars;
use crate::command::{ActiveGraph, ProjectState, Request, Situation, ViewCommand};
use crate::dialogs::{
    self, ConflictAnswer, LeftAnswer, NameAnswer, NameField, RemovalAnswer, RemovalQuestion,
    UnsavedAnswer,
};
use crate::dock::{Dock, PanelKind};
use crate::document::{Access, Document, Question, SaveError, ShownGraph};
use crate::host::{FileChoice, Host, Wake};
use crate::inspector::{Inspector, Outgoing};
use crate::kept::{Kept, LeftTexts};
use crate::panels::{self, OfferAnswer, Panels};
use crate::pins::PinPanel;
use crate::stages::{self, NewStage, Removal, RenamedStage, StageAct, StagePanel};
use crate::tabs::{TabId, Tabs};
use crate::toasts::Toasts;

/// Editor with one project.
pub struct App {
    host: Box<dyn Host>,
    wake: Wake,
    kept: Kept,
    recent: Vec<PathBuf>,
    /// Text in the search field of the catalog.
    search: String,
    inspector: Inspector,
    stages: StagePanel,
    pins: PinPanel,
    /// Reads of a later stage before a change of the stages, whose result of the
    /// compiler is not there yet.
    late_reads: Option<Vec<String>>,
    document: Option<Document>,
    tabs: Tabs,
    /// State of the project that the tabs follow; `None` before the first one.
    tabs_version: Option<Version>,
    dock: Dock,
    toasts: Toasts,
    /// Dialog of the system for a project file.
    choice: Option<FileChoice>,
    dialog: Option<Dialog>,
    had_focus: bool,
    /// The user has decided about unsaved changes, and the window closes.
    is_closing: bool,
    title: String,
}

/// Question that waits for an answer. The one about files that others have changed
/// follows from the document.
enum Dialog {
    /// Unsaved changes are in the way.
    Unsaved(Next),
    /// An earlier run has left unsaved texts.
    Left {
        texts: Recovery,
        /// Files that others have changed since.
        changed: Vec<String>,
    },
    /// Something new, or a stage with another name, waits for the name.
    Name { subject: Unnamed, name: NameField },
    /// A stage goes, and its blocks wait for a choice.
    Remove(RemovalQuestion),
}

/// What gets the name of a question.
enum Unnamed {
    Empty(NewGraph),
    Stage(NewStage),
    Renamed(RenamedStage),
    /// Takes blocks of the graph in a tab.
    Subsystem {
        tab: TabId,
        subsystem: Subsystem,
    },
}

/// What happens after the open project.
enum Next {
    Close,
    Open(PathBuf),
}

/// Asks for a frame when a dialog of the system has an answer.
struct FrameWaker(Wake);

impl TaskWake for FrameWaker {
    fn wake(self: Arc<Self>) {
        (self.0)();
    }
}

impl App {
    /// Builds the window, and opens `project` in it.
    pub fn new(ctx: &Context, host: Box<dyn Host>, project: Option<&Path>) -> Self {
        let mut fonts = FontDefinitions::default();
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        ctx.set_fonts(fonts);
        let frame = ctx.clone();
        let kept = Kept::new(host.state_directory());
        let mut app = Self {
            host,
            wake: Arc::new(move || frame.request_repaint()),
            recent: kept.recent(),
            kept,
            search: String::new(),
            inspector: Inspector::default(),
            stages: StagePanel::default(),
            pins: PinPanel::default(),
            late_reads: None,
            document: None,
            tabs: Tabs::default(),
            tabs_version: None,
            dock: Dock::default(),
            toasts: Toasts::default(),
            choice: None,
            dialog: None,
            had_focus: true,
            is_closing: false,
            title: String::new(),
        };
        if let Some(project) = project {
            app.open(project);
        }
        app
    }

    /// Carries out a view command.
    ///
    /// Fails without a change when the command names something that is not there.
    pub fn view(&mut self, command: ViewCommand) -> Result<(), String> {
        let error = |headline: String| Err(format!("[view error]: {headline}"));
        let shown = self.document.as_ref().and_then(Document::shown);
        let is_done = match command {
            ViewCommand::OpenGraph(path) => {
                if shown.and_then(|project| project.graph(&path)).is_none() {
                    return error(format!("Unknown graph {path}"));
                }
                self.tabs.open(&path);
                true
            }
            ViewCommand::Enter { tab, from, block } => {
                let entered = shown.is_some_and(|p| self.tabs.enter(p, tab, &from, &block));
                if !entered {
                    return error(format!("Unknown instance {block} in {from}"));
                }
                true
            }
            ViewCommand::ShowHardware { block } => {
                let top = shown.map(|project| project.project().top());
                let top = top.filter(|top| top.content().blocks.get(&block).is_some());
                let Some(top) = top else {
                    return error(format!("Unknown block {block}"));
                };
                self.tabs.open(top.path());
                if let Some(tab) = self.tabs.active_mut() {
                    tab.canvas().select(ItemId::Block(block.into()));
                }
                true
            }
            ViewCommand::Ascend { tab, depth } => self.tabs.ascend(tab, depth),
            ViewCommand::SelectTab(tab) => self.tabs.select(tab),
            ViewCommand::CloseTab(tab) => self.tabs.close(tab),
            ViewCommand::Fit => match self.tabs.active_mut() {
                Some(tab) => {
                    tab.canvas().fit();
                    true
                }
                None => false,
            },
            ViewCommand::OpenPanel(kind) => {
                self.dock.open(kind);
                true
            }
            ViewCommand::ClosePanel(kind) => {
                self.dock.close(kind);
                true
            }
        };
        if is_done {
            Ok(())
        } else {
            error("Unknown tab".to_owned())
        }
    }

    /// Applies commands that no widget is behind, as one step.
    pub fn apply(&mut self, label: &str, commands: &[Command], now: f64) -> Result<(), String> {
        let Some(document) = &mut self.document else {
            return Err("[view error]: Missing open project".to_owned());
        };
        let applied = document.apply(label, commands, now);
        applied.map_err(|error| error.to_string())
    }

    /// Opens a project in place of the present one, whose unsaved changes the user
    /// has decided about.
    fn open(&mut self, path: &Path) {
        let opened = Document::open(&*self.host, &self.kept, path, self.wake.clone());
        let (document, left) = match opened {
            Ok(opened) => opened,
            Err(error) => return self.toasts.error(error),
        };
        self.end_document();
        if let Err(error) = self.kept.add_recent(document.path()) {
            self.toasts.error(error);
        }
        self.recent = self.kept.recent();
        self.tabs = Tabs::default();
        self.tabs_version = None;
        self.stages = StagePanel::default();
        self.pins = PinPanel::default();
        self.late_reads = None;
        self.dialog = match left {
            LeftTexts::None => None,
            LeftTexts::Found(texts) => Some(Dialog::Left {
                changed: document.changed_since(&texts),
                texts,
            }),
            LeftTexts::Damaged(path) => {
                let path = path.display();
                self.toasts.error(format!(
                    "[state error]: Invalid recovery file, kept as {path}"
                ));
                None
            }
        };
        self.document = Some(document);
        self.follow();
    }

    /// Drops the open project and its recovery file.
    fn end_document(&mut self) {
        if let Some(document) = self.document.take()
            && let Err(error) = document.discard(&self.kept)
        {
            self.toasts.error(error);
        }
    }

    /// Adapts the tabs to the project.
    fn follow(&mut self) {
        let Some(project) = self.document.as_ref().and_then(Document::shown) else {
            return;
        };
        let version = Some(project.version());
        if self.tabs_version == version {
            return;
        }
        if self.tabs_version.is_none() {
            self.tabs.open(project.project().top().path());
        }
        self.tabs.follow(project);
        self.tabs_version = version;
    }

    /// Opens the project that the user has chosen, unless it is the open one.
    fn choose(&mut self, ctx: &Context, path: PathBuf, now: f64) {
        if self
            .document
            .as_ref()
            .is_some_and(|document| document.is_at(&path))
        {
            self.toasts.result("Project is already open", now);
        } else {
            self.proceed(ctx, Next::Open(path));
        }
    }

    /// Goes on when no unsaved changes are in the way, else asks about them.
    fn proceed(&mut self, ctx: &Context, next: Next) {
        let has_unsaved = |document: &Document| !document.unsaved().is_empty();
        if self.document.as_ref().is_some_and(has_unsaved) {
            self.dialog = Some(Dialog::Unsaved(next));
        } else {
            self.go_on(ctx, next);
        }
    }

    fn go_on(&mut self, ctx: &Context, next: Next) {
        match next {
            Next::Open(path) => self.open(&path),
            Next::Close => {
                self.end_document();
                self.is_closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    /// Holds the window open while unsaved changes wait for a decision.
    fn check_close(&mut self, ctx: &Context, now: f64) {
        if ctx.input(|input| input.viewport().close_requested()) && !self.is_closing {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // The user has to see why a text is not taken before the window is gone.
            if self.finish_entry(now, &mut []) {
                self.proceed(ctx, Next::Close);
            }
        }
    }

    /// Takes what other threads and programs have done since the last frame.
    fn poll(&mut self, ctx: &Context, now: f64) {
        if let Some(document) = &mut self.document {
            document.poll();
        }
        self.report_late_reads();
        let has_focus = ctx.input(|input| input.focused);
        if has_focus
            && !self.had_focus
            && let Some(document) = &mut self.document
        {
            document.compare_with_disk();
        }
        self.had_focus = has_focus;
        if let Some(choice) = &mut self.choice {
            let waker = Waker::from(Arc::new(FrameWaker(self.wake.clone())));
            let answer = choice.as_mut().poll(&mut TaskContext::from_waker(&waker));
            if let Poll::Ready(path) = answer {
                self.choice = None;
                if let Some(path) = path {
                    self.choose(ctx, path, now);
                }
            }
        }
    }

    /// Leads the user to the reads of a later stage that a change of the stages has
    /// caused, once the compiler has found them.
    fn report_late_reads(&mut self) {
        let problems = self.document.as_ref().map(Document::problems);
        let Some(problems) = problems.filter(|problems| problems.is_current) else {
            return;
        };
        let Some(known) = self.late_reads.take() else {
            return;
        };
        let mut found = stages::late_reads(problems.list);
        found.retain(|read| !known.contains(read));
        if !found.is_empty() {
            self.dock.open(PanelKind::Problems);
            let count = bars::counted(found.len(), "read");
            self.toasts.error(format!(
                "[stage error]: Invalid order of stages, {count} of a later stage, see Problems"
            ));
        }
    }

    fn active_graph(&mut self) -> Option<ActiveGraph> {
        let (tab, document) = (self.tabs.active_mut()?, self.document.as_mut()?);
        let path = tab.graph().to_owned();
        let ShownGraph { picture, access } = document.graph(&path)?;
        Some(ActiveGraph {
            path,
            version: picture.project().version(),
            selected: tab.canvas().selected().into_iter().cloned().collect(),
            is_editable: access == Access::Edit,
        })
    }

    fn situation(&mut self) -> Situation {
        let graph = self.active_graph();
        let document = self.document.as_ref();
        let owned = |(step, label): (_, &str)| (step, label.to_owned());
        let kinds = PanelKind::ALL.into_iter();
        let tab = self.tabs.active();
        Situation {
            project: match document {
                None => ProjectState::Closed,
                Some(document) if document.is_editable() => ProjectState::Editable,
                Some(_) => ProjectState::ReadOnly,
            },
            // A save takes the text of a field along.
            has_unsaved: self.inspector.is_typing()
                || document.is_some_and(|document| !document.unsaved().is_empty()),
            undo: document.and_then(Document::undo_step).map(owned),
            redo: document.and_then(Document::redo_step).map(owned),
            tab: tab.map(|tab| (tab.id(), tab.instances().len())),
            graph,
            open_panels: kinds.filter(|kind| self.dock.is_open(*kind)).collect(),
        }
    }

    fn perform(&mut self, ctx: &Context, request: Request, now: f64) {
        match request {
            Request::ChooseProject => {
                // One dialog of the system at a time.
                if self.choice.is_none() {
                    let directory = bars::start_directory(self.document.as_ref(), &self.recent);
                    self.choice = Some(self.host.choose_project(directory.as_deref()));
                }
            }
            Request::OpenProject(path) => self.choose(ctx, path, now),
            Request::Save => {
                self.save(now);
            }
            Request::View(command) => {
                if let Err(error) = self.view(command) {
                    self.toasts.error(error);
                }
            }
            Request::AskAgain => {
                if let Some(document) = &mut self.document {
                    document.ask_again();
                }
            }
            Request::Undo(step) => self.change(|document| document.undo(step, now)),
            Request::Redo(step) => self.change(|document| document.redo(step, now)),
            Request::Edit {
                tab,
                graph,
                at,
                edit,
            } => {
                if self.edit(tab, &graph, at, &edit, now) {
                    self.toasts.edited(&edit, now);
                }
            }
            Request::Act {
                tab,
                graph,
                version,
                act,
            } => {
                if let Some(request) = self.act(ctx, tab, &graph, version, act) {
                    self.perform(ctx, request, now);
                }
            }
            Request::Copy(copied) => self.copy(ctx, "Copied", copied, now),
            Request::Cut {
                tab,
                graph,
                at,
                edit,
                copied,
            } => {
                // A refused cut leaves the clipboard as it is.
                if self.edit(tab, &graph, at, &edit, now) {
                    self.copy(ctx, "Cut", copied, now);
                }
            }
            Request::Paste {
                tab,
                graph,
                at,
                mut edit,
                pasted,
            } => {
                let cut = pasted.cut.as_ref().zip(self.document.as_ref());
                let wires = cut.map(|(cut, document)| document.restore_wires(cut));
                let wires = wires.unwrap_or_default();
                edit.commands.extend(wires.commands);
                if self.edit(tab, &graph, at, &edit, now) {
                    self.toasts.pasted(&pasted, &edit, &wires.left, now);
                }
            }
            Request::Subsystem { tab, subsystem } => {
                self.dialog = Some(Dialog::Name {
                    name: NameField::new(subsystem.free_name()),
                    subject: Unnamed::Subsystem { tab, subsystem },
                });
            }
            Request::Stage { project, act } => self.act_on_stage(project, act, now),
            Request::Hardware(edit) => {
                if let Err(error) = self.commit(&edit, now) {
                    self.toasts.error(error);
                }
            }
            Request::NewGraph => {
                let shown = self.document.as_ref().and_then(Document::shown);
                if let Some(project) = shown {
                    let graph = NewGraph::new(project.clone());
                    self.dialog = Some(Dialog::Name {
                        name: NameField::new(graph.free_name()),
                        subject: Unnamed::Empty(graph),
                    });
                }
            }
        }
    }

    /// Applies an edit, and tells what it does to the stages beside its purpose.
    fn commit(&mut self, edit: &Edit, now: f64) -> Result<(), String> {
        let Some(document) = &mut self.document else {
            return Err("[view error]: Missing open project".to_owned());
        };
        let before = document.shown().cloned();
        let known = stages::late_reads(document.problems().list);
        document
            .edit(edit, now)
            .map_err(|error: Error| error.to_string())?;
        if let Some((before, after)) = before.as_ref().zip(document.shown()) {
            for stage in stages::gone(before, after, &edit.commands) {
                self.toasts
                    .loss(format!("Stage {stage} removed with its last block"));
            }
        }
        if stages::changes_order(&edit.commands) {
            self.late_reads.get_or_insert(known);
        }
        Ok(())
    }

    /// Carries out an action of the panel Stages in the project that the user saw, or
    /// asks for what it needs.
    fn act_on_stage(&mut self, project: Snapshot, act: StageAct, now: f64) {
        let shown = self.document.as_ref().and_then(Document::shown);
        if shown.is_none_or(|shown| shown.stage_revisions() != project.stage_revisions()) {
            let label = act.label();
            self.toasts.error(format!(
                "[conflict error]: Changed project, not applied: {label}"
            ));
            return;
        }
        let edit = match act {
            StageAct::Add(blocks) => {
                let stage = NewStage { project, blocks };
                self.dialog = Some(Dialog::Name {
                    name: NameField::new(stage.free_name()),
                    subject: Unnamed::Stage(stage),
                });
                return;
            }
            StageAct::Rename(stage) => {
                self.dialog = Some(Dialog::Name {
                    name: NameField::new(stage.to_string()),
                    subject: Unnamed::Renamed(RenamedStage { project, stage }),
                });
                return;
            }
            StageAct::Move(stage, direction) => stages::moved(&project, &stage, direction),
            StageAct::Remove(stage) => {
                let removal = Removal::new(project, stage);
                let edit = removal.without_blocks();
                if edit.is_none() {
                    self.dialog = Some(Dialog::Remove(RemovalQuestion::new(removal)));
                }
                edit
            }
        };
        if let Some(edit) = edit
            && let Err(error) = self.commit(&edit, now)
        {
            self.toasts.error(error);
        }
    }

    /// Applies an edit of the graph in a tab, or shows the reason at its place.
    /// Returns whether it applies.
    fn edit(&mut self, tab: TabId, graph: &str, at: Point, edit: &Edit, now: f64) -> bool {
        let Err(error) = self.commit(edit, now) else {
            return true;
        };
        // The place has no meaning in another graph.
        match self.tabs.canvas_of(tab, graph) {
            Some(canvas) => canvas.report(error, at),
            None => self.toasts.error(error),
        }
        false
    }

    /// Begins an action of the menu on the selection of a graph. Returns what it asks
    /// for.
    fn act(
        &mut self,
        ctx: &Context,
        tab: TabId,
        graph: &str,
        version: Version,
        act: Act,
    ) -> Option<Request> {
        let tab = self.tabs.showing(tab, graph);
        let shown = tab.zip(self.document.as_mut());
        let shown = shown.and_then(|(tab, document)| Some((tab, document.graph(graph)?)));
        let shown = shown.filter(|(_, shown)| shown.picture.project().version() == version);
        let Some((tab, ShownGraph { picture, access })) = shown else {
            let label = act.label();
            self.toasts.error(format!(
                "[conflict error]: Changed project, not applied: {label}"
            ));
            return None;
        };
        let event = tab.canvas().act(ctx, &picture, access.mode(), act)?;
        panels::request(tab, &picture, access, event)
    }

    fn copy(&mut self, ctx: &Context, verb: &str, copied: Copied, now: f64) {
        self.toasts.copied(verb, &copied, now);
        ctx.copy_text(copied.text);
    }

    /// Ends the entry in a field and applies its text. Returns whether the project has
    /// taken every change.
    fn finish_entry(&mut self, now: f64, requests: &mut [Request]) -> bool {
        self.inspector.flush();
        self.apply_fields(now, requests)
    }

    /// Applies the changes of the inspector. An edit among `requests` that was made in
    /// the same frame, for the state before, belongs to the state after them.
    fn apply_fields(&mut self, now: f64, requests: &mut [Request]) -> bool {
        let mut is_taken = true;
        let version = |document: &Option<Document>| {
            let shown = document.as_ref().and_then(Document::shown);
            shown.map(Snapshot::version)
        };
        let mut changes = self.inspector.take();
        changes.reverse();
        while let Some(mut change) = changes.pop() {
            let applied = match &change.edit {
                Ok(edit) => {
                    let before = version(&self.document);
                    self.commit(edit, now).map(|()| before)
                }
                Err(reason) => Err(reason.clone()),
            };
            match applied {
                Ok(before) => {
                    let others = changes.iter_mut().filter_map(|c| c.edit.as_mut().ok());
                    let drawn = requests.iter_mut().filter_map(|request| match request {
                        Request::Edit { edit, .. } | Request::Hardware(edit) => Some(edit),
                        _ => None,
                    });
                    self.follow_field(&mut change, before, others.chain(drawn));
                    if let Ok(edit) = &change.edit {
                        self.toasts.edited(edit, now);
                    }
                    let after = version(&self.document);
                    let shown = self.document.as_ref().and_then(Document::shown);
                    if let Some((before, shown)) = before.zip(shown) {
                        self.stages.applied(before, shown);
                        self.pins.applied(before, shown);
                        for request in requests.iter_mut() {
                            if let Request::Stage { project, .. } = request
                                && project.version() == before
                            {
                                *project = shown.clone();
                            }
                        }
                    }
                    for request in requests.iter_mut() {
                        if let Request::Act { version, .. } = request
                            && Some(*version) == before
                            && let Some(after) = after
                        {
                            *version = after;
                        }
                    }
                }
                Err(reason) => {
                    is_taken = false;
                    if let Some(refusal) = self.inspector.refuse(change.refused(reason)) {
                        self.toasts.error(refusal);
                    }
                }
            }
        }
        is_taken
    }

    /// Lets the window follow an applied change of the inspector.
    fn follow_field<'a>(
        &mut self,
        change: &mut Outgoing,
        before: Option<Version>,
        later: impl Iterator<Item = &'a mut Edit>,
    ) {
        let (Ok(edit), Some(document)) = (&change.edit, &mut self.document) else {
            return;
        };
        if let Some(project) = document.shown() {
            for other in later {
                for (path, revision) in &mut other.revisions {
                    if edit.revisions.get(path) == Some(revision)
                        && let Some(new) = project.revision(path)
                    {
                        *revision = new;
                    }
                }
            }
        }
        let (tab, graph) = (change.key.tab, &change.key.graph);
        let Some(shown) = document.graph(graph) else {
            return;
        };
        if let Some(canvas) = self.tabs.canvas_of(tab, graph) {
            canvas.applied(edit, &shown.picture);
        }
        if let Some(before) = before {
            self.inspector.applied(edit, before, &shown.picture);
        }
    }

    /// Changes the project, or shows why it stays as it is.
    fn change<E: ToString>(&mut self, change: impl FnOnce(&mut Document) -> Result<(), E>) {
        let Some(document) = &mut self.document else {
            return;
        };
        if let Err(error) = change(document) {
            self.toasts.error(error);
        }
    }

    /// Saves the project. Returns whether everything is saved.
    fn save(&mut self, now: f64) -> bool {
        let Some(document) = &mut self.document else {
            return false;
        };
        match document.save(now) {
            Ok(count) => {
                let files = bars::counted(count, "file");
                self.toasts.result(format!("Saved {files}"), now);
                true
            }
            // The question appears in the next frame.
            Err(SaveError::Conflict) => false,
            Err(SaveError::Failed(error)) => {
                self.toasts.error(error);
                false
            }
        }
    }

    /// Shows the question that waits, and carries out the answer.
    fn show_dialog(&mut self, ctx: &Context, now: f64) {
        match self.dialog.take() {
            Some(Dialog::Unsaved(next)) => self.ask_unsaved(ctx, next, now),
            Some(Dialog::Left { texts, changed }) => self.ask_left(ctx, texts, changed, now),
            Some(Dialog::Name { subject, name }) => self.ask_name(ctx, subject, name, now),
            Some(Dialog::Remove(question)) => self.ask_removal(ctx, question, now),
            None => self.ask_conflict(ctx, now),
        }
    }

    fn ask_unsaved(&mut self, ctx: &Context, next: Next, now: f64) {
        let Some(document) = &self.document else {
            return;
        };
        match dialogs::unsaved(ctx, &document.name(), &document.unsaved()) {
            None => self.dialog = Some(Dialog::Unsaved(next)),
            Some(UnsavedAnswer::Cancel) => {}
            Some(UnsavedAnswer::Discard) => self.go_on(ctx, next),
            Some(UnsavedAnswer::Save) => {
                if self.save(now) {
                    self.go_on(ctx, next);
                }
            }
        }
    }

    fn ask_left(&mut self, ctx: &Context, texts: Recovery, changed: Vec<String>, now: f64) {
        let paths: Vec<String> = texts.paths().map(str::to_owned).collect();
        match dialogs::left(ctx, &paths, &changed) {
            None => self.dialog = Some(Dialog::Left { texts, changed }),
            Some(LeftAnswer::Restore) => self.change(|document| document.restore(&texts, now)),
            Some(LeftAnswer::Discard) => {
                if let Some(document) = &mut self.document {
                    document.discard_left(now);
                }
            }
        }
    }

    fn ask_name(&mut self, ctx: &Context, subject: Unnamed, mut name: NameField, now: f64) {
        let answer = match &subject {
            Unnamed::Empty(_) => dialogs::new_graph(ctx, &mut name),
            Unnamed::Stage(stage) => dialogs::new_stage(ctx, &stage.description(), &mut name),
            Unnamed::Renamed(renamed) => dialogs::rename_stage(ctx, &renamed.stage, &mut name),
            Unnamed::Subsystem { subsystem, .. } => {
                dialogs::subsystem(ctx, subsystem.blocks().len(), &mut name)
            }
        };
        match answer {
            Some(NameAnswer::Cancel) => return,
            Some(NameAnswer::Create) => match self.create(&subject, &name.text, now) {
                Ok(()) => return,
                Err(reason) => name.refuse(reason),
            },
            None => {}
        }
        self.dialog = Some(Dialog::Name { subject, name });
    }

    fn ask_removal(&mut self, ctx: &Context, mut question: RemovalQuestion, now: f64) {
        let shown = self.document.as_ref().and_then(Document::shown);
        let is_current = shown.is_some_and(|shown| question.removal.is_about(shown));
        match question.ask(ctx, is_current) {
            Some(RemovalAnswer::Cancel) => return,
            Some(RemovalAnswer::Take(fate)) => {
                let Some(edit) = question.removal.edit(fate) else {
                    return;
                };
                match self.commit(&edit, now) {
                    Ok(()) => return,
                    Err(reason) => question.refusal = Some(reason),
                }
            }
            None => {}
        }
        self.dialog = Some(Dialog::Remove(question));
    }

    /// Gives something its name. The window then shows a new graph, or selects its
    /// instance.
    fn create(&mut self, subject: &Unnamed, name: &str, now: f64) -> Result<(), String> {
        let edit = match subject {
            Unnamed::Empty(graph) => graph.edit(name).map_err(|refusal| refusal.to_string()),
            Unnamed::Stage(stage) => stage.edit(name),
            Unnamed::Renamed(renamed) => renamed.edit(name),
            Unnamed::Subsystem { subsystem, .. } => {
                subsystem.edit(name).map_err(|refusal| refusal.to_string())
            }
        }?;
        self.commit(&edit, now)?;
        let Some(document) = &mut self.document else {
            return Ok(());
        };
        match subject {
            Unnamed::Stage(_) | Unnamed::Renamed(_) => {}
            Unnamed::Empty(_) => {
                let project = document.shown().map(Snapshot::project);
                if let Some(file) = project.and_then(|project| project.graph(name)) {
                    self.tabs.open(file.path());
                }
            }
            Unnamed::Subsystem { tab, subsystem } => {
                let graph = subsystem.graph();
                if let Some(canvas) = self.tabs.canvas_of(*tab, graph)
                    && let Some(shown) = document.graph(graph)
                {
                    canvas.applied(&edit, &shown.picture);
                }
            }
        }
        Ok(())
    }

    fn ask_conflict(&mut self, ctx: &Context, now: f64) {
        let Some(document) = &mut self.document else {
            return;
        };
        let changes = match document.question() {
            Some(Question::Conflict(changes)) if !document.is_put_off() => changes.clone(),
            _ => return,
        };
        match dialogs::conflict(ctx, &changes.paths()) {
            None => {}
            Some(ConflictAnswer::Later) => document.put_off(changes),
            Some(ConflictAnswer::Reload) => {
                self.change(|document| document.reload(&changes, now));
            }
            Some(ConflictAnswer::KeepMine) => {
                self.change(|document| document.keep_mine(&changes, now));
            }
        }
    }

    fn has_dialog(&self) -> bool {
        let document = self.document.as_ref();
        let has_conflict = document.is_some_and(|document| {
            matches!(document.question(), Some(Question::Conflict(_))) && !document.is_put_off()
        });
        self.dialog.is_some() || has_conflict
    }

    fn write_backup(&mut self, ctx: &Context, now: f64) {
        let Some(document) = &mut self.document else {
            return;
        };
        if let Err(error) = document.write_backup(&self.kept, now) {
            self.toasts.error(error);
        }
        if let Some(time) = document.backup_time() {
            ctx.request_repaint_after(Duration::from_secs_f64((time - now).max(0.0)));
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|input| input.time);
        self.poll(&ctx, now);
        self.check_close(&ctx, now);
        self.follow();

        // Everything that the user can click names the state from here on, and the
        // requests are carried out after the last widget.
        let situation = self.situation();
        let mut requests = Vec::new();
        let mut answer = None;
        if !self.has_dialog() {
            bars::shortcuts(&ctx, &situation, &mut requests);
        }
        Panel::top("buttons").exact_size(36.0).show(ui, |ui| {
            bars::top(ui, &situation, &self.recent, &mut requests);
        });
        let shown = self.tabs.active().map(|tab| tab.graph().to_owned());
        let access = shown.zip(self.document.as_mut());
        let access = access.and_then(|(path, document)| Some(document.graph(&path)?.access));
        Panel::bottom("status").exact_size(26.0).show(ui, |ui| {
            bars::status(ui, self.document.as_ref(), access, &mut requests);
        });
        let mut panels = Panels {
            document: self.document.as_mut(),
            tabs: &mut self.tabs,
            recent: &self.recent,
            search: &mut self.search,
            inspector: &mut self.inspector,
            stages: &mut self.stages,
            pins: &mut self.pins,
            requests: &mut requests,
            answer: &mut answer,
        };
        let background = Frame::new().fill(ui.visuals().panel_fill);
        CentralPanel::default()
            .frame(background)
            .show(ui, |ui| self.dock.show(ui, &mut panels));
        self.show_dialog(&ctx, now);

        for refusal in self.inspector.finish() {
            self.toasts.error(refusal);
        }
        let has_requests = !requests.is_empty() || answer.is_some();
        // The text of a field comes before what the user did next.
        let has_changes = self.inspector.has_outgoing();
        let is_taken = if has_requests {
            self.finish_entry(now, &mut requests)
        } else {
            self.apply_fields(now, &mut requests)
        };
        if let Some(field) = self.inspector.take_focus()
            && ctx.memory(|memory| memory.focused().is_none())
        {
            ctx.memory_mut(|memory| memory.request_focus(field));
        }
        for request in requests {
            let needs_text = matches!(
                request,
                Request::Save
                    | Request::OpenProject(_)
                    | Request::ChooseProject
                    | Request::Act { .. }
                    | Request::NewGraph
                    | Request::Stage { .. }
            );
            if is_taken || !needs_text {
                self.perform(&ctx, request, now);
            }
        }
        match answer {
            None => {}
            Some(OfferAnswer::Reload(seen)) => self.change(|document| document.reload(&seen, now)),
            Some(OfferAnswer::Later(seen)) => {
                if let Some(document) = &mut self.document {
                    document.put_off(seen);
                }
            }
        }
        if has_requests || has_changes {
            ctx.request_repaint();
        }
        self.follow();
        self.write_backup(&ctx, now);
        self.toasts.show(&ctx, now);
        let title = bars::title(self.document.as_ref(), crate::TITLE);
        if self.title != title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}
