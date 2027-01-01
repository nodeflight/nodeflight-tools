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

mod deploying;
mod plotting;

use std::path::{Path, PathBuf};
use std::slice;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::task::{Context as TaskContext, Poll, Wake as TaskWake, Waker};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    CentralPanel, Context, Event, FontDefinitions, Frame, Order, Panel, Popup, Rect, Ui,
    UserAttentionType, ViewportCommand,
};
use nf_app::command::Command;
use nf_app::{
    BatchError, Confirmation, LeftWire, LostStage, Recovery, Revisions, Snapshot, StepId, Version,
};
use nf_core::Shown;
use nf_core::diagnostic::Severity;
use nf_core::model::SignalReference;
use nf_core::output::BuildDirectory;
use nf_device::connect::PortInfo;
use nf_device::local;
use nf_device::port::PortIdentity;
use nf_diagram::{Act, Copied, Edit, ItemId, Labelling, NewGraph, Pasted, Point, Subsystem};
use nf_mcp::{Busy, DeviceError};

use crate::arrangement::Arrangement;
use crate::bars;
use crate::build::{self, Build, BuildAnswer, BuildError, BuildQuestion, Subject};
use crate::catalog::CatalogPanel;
use crate::channel::{Answer, Visit};
use crate::claim::{self, Attempt, Elsewhere, Lease};
use crate::client::{self, Call, EditAnswer, Link, ViewAnswer};
use crate::command::{ActiveGraph, ProjectState, Request, Situation, ViewCommand};
use crate::consent::{Consent, ConsentAnswer};
use crate::device::{self, Chooser, DeployWanted, Device, NotDone, Present, UpdateStep, Verdict};
use crate::dialogs::{
    self, AdditionAnswer, AdditionQuestion, ClientAnswer, ClientDialog, ConflictAnswer,
    DraftAnswer, EndAnswer, EndBarrier, LeftAnswer, LossAnswer, LossQuestion, NameAnswer,
    NameField, RemovalAnswer, RemovalQuestion, SaveFirstAnswer, SavedUse, UnsavedAnswer,
};
use crate::dock::{Dock, PanelKind};
use crate::document::{Access, Document, Question, SaveError, ShownGraph};
use crate::focus::{self, Focus, Part};
use crate::guard::{self, Guards, Scope};
use crate::host::{DirectoryUse, FileChoice, Host, Wake};
use crate::inspector::{self, Area, Change, Entry, Inspector, Outgoing, VariablePanel};
use crate::jump::{self, Parts};
use crate::kept::{Kept, LeftTexts, ProjectKey};
use crate::new_project::{NewProjectAnswer, NewProjectDialog, Target};
use crate::panels::{self, OfferAnswer, Panels};
use crate::picture::DueShot;
use crate::pins::PinPanel;
use crate::plot::Excerpt;
use crate::plotter::{Plotter, Saves};
use crate::raise::{self, Move, Raise, WindowState};
use crate::reason::Reason;
use crate::sight;
use crate::simulation::{Beginning, SimulationPanel};
use crate::space::Space;
use crate::stages::{self, NewStage, Removal, RenamedStage, StageAct, StagePanel};
use crate::start::{Destination, Start};
use crate::tabs::{Tab, TabId, Tabs};
use crate::theme;
use crate::toasts::{self, Toasts};
use crate::windows::{self, SideWindow, SideWindows};

/// Editor with one project.
pub struct App {
    host: Box<dyn Host>,
    wake: Wake,
    kept: Kept,
    recent: Vec<PathBuf>,
    catalog: CatalogPanel,
    inspector: Inspector,
    stages: StagePanel,
    pins: PinPanel,
    variables: VariablePanel,
    /// Uses of another stage against the order before a change of the stages, whose result of the
    /// compiler is not there yet.
    late_reads: Option<Vec<String>>,
    /// Belongs to the window, whatever project is open.
    device: Device,
    log: device::LogPanel,
    /// Belongs to the open project.
    plotter: Plotter,
    simulation: SimulationPanel,
    /// Output directory of the firmware.
    firmware_builds: Option<PathBuf>,
    saves: Saves,
    /// Places in the last frame that show the device or can name the native firmware. Pictures
    /// for AI clients leave them out.
    private: Vec<Rect>,
    /// Whether the tooltip of a wire has a value of the device in the last frame.
    describes_value: bool,
    /// Changes by AI clients that the user can have missed.
    guards: Guards,
    document: Option<Document>,
    /// What a start of the program asks to see of the document. It waits for the answers
    /// of open questions.
    sought: Option<Destination>,
    tabs: Tabs,
    /// State of the project that the tabs follow; `None` before the first one.
    tabs_version: Option<Version>,
    dock: Dock,
    toasts: Toasts,
    /// Dialog of the system, one at a time.
    choice: Option<Choice>,
    /// Build that runs, which can be for a project that is no longer open.
    build: Option<Build>,
    /// Project that another editor has open.
    asking: Option<Asking>,
    /// Requests of other editors come from every lease of this one.
    inbox: Sender<Visit>,
    visits: Receiver<Visit>,
    raise: Raise,
    /// The window has come up on request, and the user does not know why yet.
    has_arrived: bool,
    dialog: Option<Dialog>,
    windows: SideWindows,
    /// Focus of the keyboard.
    focus: Focus,
    had_focus: bool,
    /// The user has decided about unsaved changes, and the window closes.
    is_closing: bool,
    title: String,
}

/// What the keys for the graph act on.
#[derive(Debug, PartialEq)]
struct Aim {
    tab: TabId,
    graph: String,
    instances: Vec<String>,
    selection: Vec<nf_mcp::Item>,
}

/// Dialog of the system.
struct Choice {
    purpose: Purpose,
    answer: FileChoice,
}

/// What a dialog of the system is for.
enum Purpose {
    Project,
    /// Another directory than `last` for the build of a project.
    Build {
        project: ProjectKey,
        last: PathBuf,
    },
    /// Place for a copy of a file of the device.
    Copy(Arc<device::Content>),
    /// Place for samples of the plot.
    Record(Excerpt),
    /// Record for the plot.
    OpenRecord,
    /// Native firmware for simulations.
    Firmware,
    /// Output directory of the firmware.
    FirmwareBuilds,
    /// Catalog for the draft of a scenario.
    NativeCatalog,
    /// Record for an input of the draft of a scenario.
    Curve(SignalReference),
    /// File for the draft of a scenario.
    Scenario,
    /// Path for the window for updates.
    Update(device::UpdateChoice),
    /// Directory for the entries of a new project.
    NewProject {
        dialog: NewProjectDialog,
        target: Target,
    },
}

/// Project that this editor may open.
pub(crate) struct Opening {
    pub start: Start,
    pub lease: Lease,
}

/// Request to the editor that has a project open.
struct Asking {
    start: Start,
    result: Receiver<Result<Lease, Elsewhere>>,
}

/// Question that waits for an answer. The one about files that others have changed
/// follows from the document.
enum Dialog {
    /// Unsaved changes are in the way.
    Unsaved(Next),
    /// Unsaved changes are in the way of a use of the files.
    SaveFirst(SavedUse),
    /// A build waits for its directory.
    Build(BuildQuestion),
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
    /// An edit adds blocks of modules with a warning.
    Add(Box<Proposal>),
    /// An edit removes labels or tags that inputs read.
    Lose(Box<Loss>),
    /// A new project waits for its entries.
    NewProject(NewProjectDialog),
    /// The user decides about the access of AI clients.
    Client(ClientDialog),
    /// The user chooses the port of a device.
    Connect(Chooser),
    /// A deployment or a restart waits for the compiler, before its question.
    Checking(DeployWanted),
    /// Deployment or restart, from the look at the device to the end. The device has its state.
    Deploy,
    /// Work on a board is in the way of the end of the program.
    End,
    /// The draft of a scenario is in the way.
    Draft(DraftEnd),
}

/// What ends the draft of a scenario.
enum DraftEnd {
    Discard,
    Replace(Beginning),
    /// The project closes.
    Project(Next),
}

/// Edit that waits for the user to confirm which inputs lose their source.
struct Loss {
    question: LossQuestion,
    edit: Edit,
    sequel: Sequel,
}

/// Edit that waits for the user to confirm what it adds.
struct Proposal {
    question: AdditionQuestion,
    edit: Edit,
    sequel: Sequel,
}

/// What an edit is for, which decides what the window does once it applies, and where
/// the reason appears when it is refused.
enum Sequel {
    /// The panel shows the result by itself.
    Panel,
    /// The user changed a drawing.
    Drawn(Place),
    /// The copied items go to the clipboard.
    Cut { place: Place, copied: Copied },
    Pasted {
        place: Place,
        pasted: Box<Pasted>,
        /// Wires of the cut that do not come back.
        left: Vec<LeftWire>,
        /// Stages of the cut that the blocks do not come back to.
        lost: Vec<LostStage>,
    },
    /// The user changed a field of the inspector.
    Field(Entry),
    /// Something gets the name from a dialog.
    Named { subject: Unnamed, name: NameField },
    /// A stage goes.
    Removal(RemovalQuestion),
    /// The project takes values of the device.
    Kept,
}

/// Place of an action in the graph of a tab.
struct Place {
    tab: TabId,
    graph: String,
    at: Point,
}

/// Edit that has applied.
struct Committed {
    /// State before it.
    before: Version,
    /// `None` when the edit changes no file.
    step: Option<StepId>,
}

/// State of an edit after it was sent to the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sent {
    Applied,
    /// The user is asked, or knows the reason of a refusal.
    Open,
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
    /// Goes into the graph in a tab.
    Label {
        tab: TabId,
        labelling: Labelling,
    },
}

impl Unnamed {
    /// Returns the edit that gives the name.
    fn edit(&self, name: &str) -> Result<Edit, String> {
        match self {
            Self::Empty(graph) => graph.edit(name).map_err(|refusal| refusal.to_string()),
            Self::Stage(stage) => stage.edit(name),
            Self::Renamed(renamed) => renamed.edit(name),
            Self::Subsystem { subsystem, .. } => {
                subsystem.edit(name).map_err(|refusal| refusal.to_string())
            }
            Self::Label { labelling, .. } => match labelling.edit(name) {
                Ok(Some(edit)) => Ok(edit),
                Ok(None) => Err("[edit error]: Unknown source of label".to_owned()),
                Err(refusal) => Err(refusal.to_string()),
            },
        }
    }
}

/// What happens after the open project.
enum Next {
    Close,
    Open(Opening),
}

/// Asks for a frame when a dialog of the system has an answer.
struct FrameWaker(Wake);

impl TaskWake for FrameWaker {
    fn wake(self: Arc<Self>) {
        (self.0)();
    }
}

impl App {
    /// Builds the window, and opens a project in it unless another editor has it.
    pub fn new(ctx: &Context, host: Box<dyn Host>, start: Option<Start>) -> Self {
        let mut app = Self::start(ctx, host, None);
        if let Some(start) = start {
            app.choose(ctx, start, 0.0);
        }
        app
    }

    /// Builds the window, and opens a project in it that is there for this editor.
    pub(crate) fn start(ctx: &Context, host: Box<dyn Host>, opening: Option<Opening>) -> Self {
        let mut fonts = FontDefinitions::default();
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        ctx.set_fonts(fonts);
        theme::install(ctx);
        let frame = ctx.clone();
        let kept = Kept::new(host.state_directory());
        // egui has the theme of an earlier run in its own state.
        ctx.set_theme(kept.theme());
        let (inbox, visits) = mpsc::channel();
        let wake: Wake = Arc::new(move || frame.request_repaint());
        let backups = kept.backups().or_else(|| host.backup_directory());
        let backups = backups.unwrap_or_default();
        let mut app = Self {
            device: Device::new(host.devices(), backups, wake.clone()),
            log: device::LogPanel::default(),
            plotter: Plotter::new(Vec::new()),
            saves: Saves::default(),
            simulation: SimulationPanel::new(kept.firmware(), host.firmware_start(), wake.clone()),
            firmware_builds: kept.firmware_builds(),
            private: Vec::new(),
            describes_value: false,
            host,
            wake,
            recent: kept.recent(),
            catalog: CatalogPanel::new(kept.catalog_view()),
            dock: Dock::new(kept.panels()),
            kept,
            inspector: Inspector::default(),
            stages: StagePanel::default(),
            pins: PinPanel::default(),
            variables: VariablePanel::default(),
            late_reads: None,
            guards: Guards::default(),
            document: None,
            sought: None,
            tabs: Tabs::default(),
            tabs_version: None,
            toasts: Toasts::default(),
            choice: None,
            build: None,
            asking: None,
            inbox,
            visits,
            raise: Raise::Rest,
            has_arrived: false,
            dialog: None,
            windows: SideWindows::default(),
            focus: Focus::default(),
            had_focus: true,
            is_closing: false,
            title: String::new(),
        };
        if let Some(mut opening) = opening {
            app.listen(&mut opening.lease);
            app.open(opening);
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
            ViewCommand::ShowParam(param) => {
                return self.jump(|parts, document| parts.show_param(document, &param));
            }
            ViewCommand::ShowSite { version, site } => {
                return self.jump(|parts, document| {
                    jump::check_version(document, version)?;
                    parts.show(document, &site)
                });
            }
            ViewCommand::ShowItems {
                version,
                graph,
                items,
            } => {
                return self.jump(|parts, document| {
                    jump::check_version(document, version)?;
                    parts.show_items(document, &graph, &items)
                });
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
            ViewCommand::SelectAll { tab, graph } => {
                let tab = self.tabs.showing(tab, &graph);
                let shown = self.document.as_mut().and_then(|own| own.graph(&graph));
                if let Some((tab, shown)) = tab.zip(shown) {
                    tab.canvas().select_all(&shown.picture);
                    true
                } else {
                    false
                }
            }
            ViewCommand::SelectNone { tab, graph } => match self.tabs.showing(tab, &graph) {
                Some(tab) => {
                    tab.canvas().deselect();
                    true
                }
                None => false,
            },
            ViewCommand::ShowShortcuts => {
                self.windows.open(SideWindow::Shortcuts, &mut self.focus);
                true
            }
            ViewCommand::ShowSettings => {
                self.windows.open(SideWindow::Settings, &mut self.focus);
                true
            }
            ViewCommand::ShowLiveValues(is_on) => {
                self.device.show_live(is_on);
                true
            }
            ViewCommand::ShowCatalog(view) => {
                if view != self.catalog.view() {
                    self.catalog.set_view(view);
                    if let Err(error) = self.kept.write_catalog_view(view) {
                        self.toasts.error(error);
                    }
                }
                true
            }
        };
        if is_done {
            Ok(())
        } else {
            error("Unknown tab".to_owned())
        }
    }

    /// Shows an item with the parts of the window that can have it.
    fn jump(
        &mut self,
        show: impl FnOnce(&mut Parts<'_>, &mut Document) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(document) = &mut self.document else {
            return Err("[view error]: No open project".to_owned());
        };
        let mut parts = Parts {
            tabs: &mut self.tabs,
            dock: &mut self.dock,
            inspector: &mut self.inspector,
            pins: &mut self.pins,
        };
        show(&mut parts, document)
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
    fn open(&mut self, opening: Opening) {
        let Opening { start, lease } = opening;
        let wake = self.wake.clone();
        let opened = Document::open(&*self.host, &self.kept, &start.project, lease, wake);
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
        self.variables = VariablePanel::default();
        self.plotter = Plotter::new(self.kept.plotted(document.key()));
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
        self.look_for_build();
        self.sought = start.destination;
        self.follow();
    }

    /// Looks for a firmware build that is newer than the catalog of the project.
    fn look_for_build(&mut self) {
        if let Some(document) = &mut self.document {
            document.look_for_build(self.firmware_builds.as_deref());
        }
    }

    /// Shows what a start of the program asks for, as far as the project has it, and tells
    /// what is missing.
    fn show_sought(&mut self, destination: &Destination) {
        // An answer to a question can have changed the project in this frame. The tab of the
        // top graph does not come in front later.
        self.follow();
        let file = Shown(destination.graph());
        let Some(project) = self.document.as_ref().and_then(Document::shown) else {
            let error = format!("[view error]: Cannot show {file}, project has errors");
            return self.toasts.error(error);
        };
        let graphs = project.graphs_of(destination.graph());
        let Some(first) = graphs.first() else {
            let error = format!("[view error]: Unknown graph {file}");
            return self.toasts.error(error);
        };
        let instances = destination.instance().and_then(|instance| {
            let instances = project.instances_to(instance)?;
            let (_, path) = instances.last()?;
            graphs.contains(path).then_some(instances)
        });
        let path = match (&instances, destination.instance()) {
            (Some(instances), _) => {
                let top = project.project().top().path();
                self.tabs.open_instance(top, instances);
                instances.last().map_or(top, |(_, path)| path)
            }
            (None, instance) => {
                self.tabs.open(first);
                if let Some(instance) = instance {
                    let error = format!("[view error]: Unknown instance {instance} of {file}");
                    self.toasts.error(error);
                }
                first
            }
        };
        let Some(block) = destination.block() else {
            return;
        };
        let content = project.graph(path).map(|(_, graph)| graph);
        if content.is_none_or(|graph| graph.blocks.get(block).is_none()) {
            let error = format!("[view error]: Unknown block {block} in {file}");
            self.toasts.error(error);
        } else if let Some(tab) = self.tabs.active_mut() {
            tab.canvas().select(ItemId::Block(block.into()));
        }
    }

    /// Drops the open project and its recovery file.
    fn end_document(&mut self) {
        self.device.end_project();
        self.simulation.end_project();
        self.toasts.end_project();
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

    /// Opens the project that the user has chosen, unless it is the open one. When
    /// another editor has it, that one gets the request to come to the front.
    fn choose(&mut self, ctx: &Context, start: Start, now: f64) {
        self.asking = None;
        if self
            .document
            .as_ref()
            .is_some_and(|document| document.is_at(&start.project))
        {
            self.toasts.result("Project is already open", now);
            return;
        }
        match claim::attempt(&self.kept, &start.project) {
            Attempt::Leased(lease) => self.take_lease(ctx, start, lease),
            Attempt::Elsewhere(holder) => {
                let (sender, result) = mpsc::channel();
                let wake = self.wake.clone();
                let destination = start.destination.clone();
                thread::spawn(move || {
                    // The user can have chosen another project in the meantime.
                    let _ = sender.send(holder.ask(destination.as_ref()));
                    wake();
                });
                self.asking = Some(Asking { start, result });
            }
        }
    }

    fn take_lease(&mut self, ctx: &Context, start: Start, mut lease: Lease) {
        self.listen(&mut lease);
        self.proceed(ctx, Next::Open(Opening { start, lease }));
    }

    fn listen(&mut self, lease: &mut Lease) {
        if let Err(error) = lease.listen(self.inbox.clone(), self.wake.clone()) {
            self.toasts.error(error);
        }
    }

    /// Takes the answer of the editor that has the chosen project open.
    fn poll_asking(&mut self, ctx: &Context, now: f64) {
        // The result can lead to a question, which waits for its turn.
        if self.dialog.is_some() {
            return;
        }
        let Some(asking) = self.asking.take() else {
            return;
        };
        match asking.result.try_recv() {
            Err(TryRecvError::Empty) => self.asking = Some(asking),
            Err(TryRecvError::Disconnected) | Ok(Err(Elsewhere::InFront)) => {}
            Ok(Ok(lease)) => self.take_lease(ctx, asking.start, lease),
            Ok(Err(behind @ (Elsewhere::Behind { .. } | Elsewhere::Unasked { .. }))) => {
                self.toasts.result(behind.to_string(), now);
            }
            Ok(Err(silent @ Elsewhere::Silent { .. })) => self.toasts.error(silent),
        }
    }

    /// Lets the window come to the front when another editor asks for it.
    fn answer_visits(&mut self, ctx: &Context) {
        let document = self.document.as_ref().map(Document::key);
        // The project behind the question about unsaved changes is one of this editor too.
        let (next, mut next_sought) = match &mut self.dialog {
            Some(Dialog::Unsaved(Next::Open(Opening { start, lease }))) => {
                (Some(lease.key()), Some(&mut start.destination))
            }
            _ => (None, None),
        };
        let is_next = |visit: &Visit| next.is_some_and(|key| visit.is_about(key));
        let is_here =
            |visit: &Visit| document.is_some_and(|key| visit.is_about(key)) || is_next(visit);
        // The time of the window stands still while it is hidden.
        let now = Instant::now();
        for visit in self.visits.try_iter() {
            if !is_here(&visit) {
                visit.answer(Answer::Gone);
                continue;
            }
            if let Some(destination) = visit.destination().cloned() {
                match &mut next_sought {
                    Some(sought) if is_next(&visit) => **sought = Some(destination),
                    _ => self.sought = Some(destination),
                }
            }
            self.raise.ask(visit, now);
        }
        self.raise.retain(is_here);
        let window = ctx.input(|input| WindowState {
            has_focus: input.raw.focused,
            is_minimized: input.viewport().minimized == Some(true),
        });
        match self.raise.advance(window, now) {
            Move::None => {}
            Move::Command(command) => ctx.send_viewport_cmd(command),
            Move::Arrived => {
                self.has_arrived = true;
                let reset = UserAttentionType::Reset;
                ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(reset));
            }
        }
        if self.raise.is_rising() {
            ctx.request_repaint_after(raise::INTERVAL);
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

    /// Goes on when no draft of a scenario is in the way, else asks about it.
    fn go_on(&mut self, ctx: &Context, next: Next) {
        self.end_draft(ctx, DraftEnd::Project(next));
    }

    /// Ends the draft of a scenario, after a question when it has work of the user.
    fn end_draft(&mut self, ctx: &Context, end: DraftEnd) {
        if self.simulation.has_draft_changes() {
            self.dialog = Some(Dialog::Draft(end));
        } else {
            self.finish_draft(ctx, end);
        }
    }

    fn finish_draft(&mut self, ctx: &Context, end: DraftEnd) {
        self.simulation.drop_draft();
        match end {
            DraftEnd::Discard => {}
            DraftEnd::Replace(beginning) => {
                self.simulation.begin(beginning);
                self.dock.open(PanelKind::Simulation);
            }
            DraftEnd::Project(next) => self.leave(ctx, next),
        }
    }

    fn ask_draft(&mut self, ctx: &Context, end: DraftEnd) {
        let (answer, place) = dialogs::draft(ctx);
        self.private.push(place);
        match answer {
            None => self.dialog = Some(Dialog::Draft(end)),
            Some(DraftAnswer::Keep) => {}
            Some(DraftAnswer::Discard) => self.finish_draft(ctx, end),
        }
    }

    /// Tells about the file of a draft; `None` without a project.
    fn tell_saved(&mut self, saved: Option<Result<String, String>>, now: f64) {
        match saved {
            None => {}
            Some(Ok(path)) => self.toasts.result(format!("Saved scenario {path}"), now),
            Some(Err(error)) => self.toasts.error(error),
        }
    }

    fn leave(&mut self, ctx: &Context, next: Next) {
        match next {
            Next::Open(opening) => self.open(opening),
            Next::Close => {
                if let Some(build) = self.build.take() {
                    build.finish();
                }
                self.end_document();
                self.simulation.finish();
                self.device.finish();
                self.is_closing = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    /// Holds the window open while unsaved changes wait for a decision.
    fn check_close(&mut self, ctx: &Context, now: f64) {
        if ctx.input(|input| input.viewport().close_requested()) && !self.is_closing {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // The answers about unsaved changes would end the program.
            if self.end_barrier().is_some() {
                self.dialog = Some(Dialog::End);
                return;
            }
            // The user has to see why a text is not taken before the window is gone.
            if self.finish_entry(ctx, now, &mut []) {
                self.proceed(ctx, Next::Close);
            }
        }
    }

    /// Returns why the program does not end because of work on a board.
    fn end_barrier(&self) -> Option<EndBarrier> {
        let updates = self.device.updates();
        if updates.is_writing() {
            Some(EndBarrier::Writing)
        } else if updates.is_working() {
            Some(EndBarrier::Updating)
        } else if let Some(barrier) = self.device.deployments().barrier() {
            Some(EndBarrier::Deployment(barrier))
        } else {
            updates.has_repair().then_some(EndBarrier::Repair)
        }
    }

    /// Tells why the program does not end. The reason follows the work.
    fn ask_about_end(&mut self, ctx: &Context) {
        let Some(barrier) = self.end_barrier() else {
            return;
        };
        let (answer, place) = dialogs::ending(ctx, barrier);
        self.private.push(place);
        match answer {
            None => self.dialog = Some(Dialog::End),
            Some(EndAnswer::Stay) => {}
            Some(EndAnswer::End) => self.proceed(ctx, Next::Close),
        }
    }

    /// Takes what other threads and programs have done since the last frame.
    fn poll(&mut self, ctx: &Context, now: f64) {
        self.poll_asking(ctx, now);
        if std::mem::take(&mut self.has_arrived) {
            self.toasts.result("Project is already open here", now);
        }
        if let Some(document) = &mut self.document {
            if document.poll() {
                document.look_for_build(self.firmware_builds.as_deref());
            }
            for renamed in document.renamed() {
                self.toasts.renamed(&renamed);
            }
            let document = &*document;
            self.toasts.update(
                |step| document.undo_steps().any(|undoable| undoable == step),
                || {
                    let problems = document.problems();
                    let is_known = problems.is_current && document.is_editable();
                    is_known.then(|| stages::late_reads(problems.list))
                },
            );
        }
        self.report_late_reads();
        let has_focus = ctx.input(|input| input.focused);
        if has_focus
            && !self.had_focus
            && let Some(document) = &mut self.document
        {
            document.compare_with_disk();
            document.look_for_build(self.firmware_builds.as_deref());
            self.simulation.outdate();
        }
        self.had_focus = has_focus;
        self.poll_build();
        let ended = self.simulation.poll();
        self.follow_simulation(ended);
        self.poll_choice(ctx, now);
    }

    /// Takes the answer of a dialog of the system.
    fn poll_choice(&mut self, ctx: &Context, now: f64) {
        // A question of the window that comes back waits for its turn.
        let is_question = |choice: &mut Choice| !matches!(choice.purpose, Purpose::Project);
        if self.choice.as_mut().is_some_and(is_question) && self.has_dialog() {
            return;
        }
        let Some(mut choice) = self.choice.take() else {
            return;
        };
        let waker = Waker::from(Arc::new(FrameWaker(self.wake.clone())));
        let mut context = TaskContext::from_waker(&waker);
        let Poll::Ready(path) = choice.answer.as_mut().poll(&mut context) else {
            self.choice = Some(choice);
            return;
        };
        match (choice.purpose, path) {
            (Purpose::Project, None) => {}
            (Purpose::Project, Some(path)) => self.choose(ctx, Start::of(path), now),
            (Purpose::Build { project, last }, path) => {
                let document = self.document.as_ref();
                if document.is_some_and(|document| *document.key() == project) {
                    self.ask_directory(Some(path.unwrap_or(last)));
                }
            }
            (Purpose::Copy(_), None) => {}
            // The messages name no file: AI clients see them, and nothing of the device.
            (Purpose::Copy(content), Some(path)) => match local::write(&path, content.bytes()) {
                Ok(()) => self.toasts.result("Saved copy", now),
                Err(error) => {
                    let error = format!("[io error]: Cannot write copy, {}", error.kind());
                    self.toasts.error(error);
                }
            },
            (
                Purpose::Record(_)
                | Purpose::OpenRecord
                | Purpose::Firmware
                | Purpose::FirmwareBuilds
                | Purpose::NativeCatalog
                | Purpose::Curve(_)
                | Purpose::Scenario,
                None,
            ) => {}
            (Purpose::NativeCatalog, Some(directory)) => {
                if let Some(document) = &self.document
                    && let Err(error) = self.simulation.choose_catalog(document, &directory)
                {
                    self.toasts.error(error);
                }
            }
            (Purpose::Scenario, Some(path)) => {
                let saved = self
                    .document
                    .as_ref()
                    .map(|own| self.simulation.save_as(own, &path));
                self.tell_saved(saved, now);
            }
            (Purpose::Curve(signal), Some(record)) => {
                if let Some(document) = &self.document
                    && let Err(error) = self.simulation.choose_record(document, &signal, &record)
                {
                    self.toasts.error(error);
                }
            }
            (Purpose::Record(excerpt), Some(path)) => {
                self.saves.start(excerpt, path, self.wake.clone());
            }
            (Purpose::OpenRecord, Some(path)) => self.plotter.open(&path, self.wake.clone()),
            (Purpose::Firmware, Some(program)) => {
                if let Err(error) = self.kept.write_firmware(&program) {
                    self.toasts.error(error);
                }
                self.simulation.set_program(program);
            }
            (Purpose::FirmwareBuilds, Some(directory)) => {
                if let Err(error) = self.kept.write_firmware_builds(&directory) {
                    self.toasts.error(error);
                }
                self.firmware_builds = Some(directory);
                self.look_for_build();
            }
            (Purpose::Update(choice), path) => self.device.updates_mut().chosen(choice, path),
            (Purpose::NewProject { mut dialog, target }, path) => {
                dialog.chosen(target, path);
                self.dialog = Some(Dialog::NewProject(dialog));
            }
        }
    }

    /// Compares the files on the disk with those of the window. Returns whether a build of
    /// them is one of the state that the user sees, and leads the user to the obstacle
    /// otherwise.
    fn is_saved(&mut self, of: SavedUse) -> bool {
        let Some(document) = &mut self.document else {
            return false;
        };
        document.compare_with_disk();
        if document.question().is_some() {
            document.ask_again();
            let error = match of {
                SavedUse::Build(_) => "[build error]: Cannot build, files changed on disk",
                SavedUse::Deployment => {
                    // The question about these files waits for the end of every other one.
                    self.device.close_deployment();
                    "[deploy error]: Cannot deploy, files changed on disk"
                }
            };
            self.toasts.error(error);
            return false;
        }
        if !document.unsaved().is_empty() {
            self.dialog = Some(Dialog::SaveFirst(of));
            return false;
        }
        true
    }

    /// Asks where the output of a build goes. Without `directory`, the one of the last
    /// build is offered.
    fn ask_directory(&mut self, directory: Option<PathBuf>) {
        if self.dialog.is_some() || !self.is_saved(SavedUse::Build(directory.clone())) {
            return;
        }
        let Some(document) = &self.document else {
            return;
        };
        let directory = directory.or_else(|| self.kept.build_directory(document.key()));
        let directory = directory.unwrap_or_else(|| build::default_directory(document.path()));
        let question = BuildQuestion::new(document.name(), directory);
        self.dialog = Some(Dialog::Build(question));
    }

    /// Tells how a build has ended.
    fn poll_build(&mut self) {
        let Some(result) = self.build.as_ref().and_then(Build::poll) else {
            return;
        };
        let Some(build) = self.build.take() else {
            return;
        };
        let document = self.document.as_ref();
        let document = document.filter(|document| *document.key() == build.key);
        match result {
            Ok(built) => {
                let kept = &self.kept;
                if let Err(error) = kept.write_build_directory(&build.key, &build.directory) {
                    self.toasts.error(error);
                }
                let files = bars::counted(built.files, "file");
                let (name, directory) = (&build.name, build.directory.display());
                let mut text = format!("Built {name}: {files} in {directory}");
                let shown = document.map(|document| document.shown().map(Snapshot::version));
                if shown.is_some_and(|version| version != Some(build.version)) {
                    text += "\nThe project has changed since the build began";
                }
                self.toasts.digest(&text, built.digest);
            }
            Err(error) => {
                if document.is_some() && matches!(error, BuildError::Project(_)) {
                    self.dock.open(PanelKind::Problems);
                }
                self.toasts.error(error.text(&build.name));
            }
        }
    }

    /// Leads the user to the uses of another stage that a change of the stages has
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
            self.toasts.late_reads(found);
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

    /// Lets the values at the wires follow the device, the project and the graph on the screen.
    fn follow_live(&mut self) {
        if !self.device.live().is_on() {
            return;
        }
        let tab = self.tabs.active();
        let scene = tab.zip(self.document.as_mut()).and_then(|(tab, document)| {
            let place = tab.place();
            let ShownGraph { picture, .. } = document.graph_at(tab.graph(), &place)?;
            Some(device::Scene { picture, place })
        });
        self.device.follow_live(self.document.as_ref(), scene);
    }

    fn situation(&mut self) -> Situation {
        let graph = self.active_graph();
        let document = self.document.as_ref();
        let has_errors = document.is_some_and(|document| {
            let problems = document.problems();
            let mut severities = problems.list.iter().map(|found| found.diagnostic.severity);
            problems.is_current && severities.any(|severity| severity == Severity::Error)
        });
        let kinds = PanelKind::ALL.into_iter();
        let tab = self.tabs.active();
        Situation {
            project: match document {
                None => ProjectState::Closed,
                Some(document) if document.is_editable() => ProjectState::Editable,
                Some(_) => ProjectState::ReadOnly,
            },
            has_device: self.device.is_on(),
            job: self.device.job(),
            has_live_values: self.device.live().is_on(),
            // A save takes the text of a field along.
            has_unsaved: self.inspector.is_typing()
                || document.is_some_and(|document| !document.unsaved().is_empty()),
            build_barrier: if self.build.is_some() {
                Some("Build is running")
            } else {
                has_errors.then_some("The project has errors")
            },
            deployment_barrier: self.device.deployment_barrier(document),
            restart_barrier: self.device.restart_barrier(),
            undo: document.and_then(Document::undo_step),
            redo: document.and_then(Document::redo_step),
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
                    self.choice = Some(Choice {
                        purpose: Purpose::Project,
                        answer: self.host.choose_project(directory.as_deref()),
                    });
                }
            }
            Request::NewProject => {
                // The dialog of the system can come back to an earlier one.
                if self.dialog.is_none() && self.choice.is_none() {
                    self.dialog = Some(Dialog::NewProject(NewProjectDialog::default()));
                }
            }
            Request::OpenProject(path) => self.choose(ctx, Start::of(path), now),
            Request::Save => {
                self.save(now);
            }
            Request::Build => self.ask_directory(None),
            Request::View(command) => {
                if let Err(error) = self.view(command) {
                    self.toasts.error(error);
                }
            }
            Request::Plot { tab, graph, start } => self.plot(tab, &graph, &start),
            Request::Record { tab, graph, start } => self.record(tab, &graph, &start),
            Request::Inspect => {
                self.dock.open(PanelKind::Inspector);
                self.focus.go(Part::Panel(PanelKind::Inspector));
            }
            Request::Step(step) => {
                // An open menu would stay over the part that gets the focus.
                Popup::close_all(ctx);
                if let Some(tab) = self.tabs.active_mut() {
                    tab.canvas().close_menu();
                }
                self.focus.step(step);
            }
            Request::AskAgain => {
                if let Some(document) = &mut self.document {
                    document.ask_again();
                }
            }
            Request::ShowClient => {
                if self.dialog.is_none() {
                    let dialog = ClientDialog::new(self.kept.client_port());
                    self.dialog = Some(Dialog::Client(dialog));
                }
            }
            Request::ChooseDevice => {
                if self.dialog.is_none() {
                    let document = self.document.as_ref();
                    let last = document.and_then(|own| self.kept.last_board(own.key()));
                    self.dialog = Some(Dialog::Connect(self.device.chooser(last)));
                }
            }
            Request::Disconnect => {
                let ended = self.device.disconnect();
                self.follow_device(ctx, ended, now);
            }
            Request::Device(act) => self.act_on_device(ctx, act, now),
            Request::BeginDraft(beginning) => {
                if self.dialog.is_none() {
                    self.end_draft(ctx, DraftEnd::Replace(beginning));
                }
            }
            Request::DiscardDraft => {
                if self.dialog.is_none() {
                    self.end_draft(ctx, DraftEnd::Discard);
                }
            }
            Request::SaveDraft => {
                let saved = self.document.as_ref().map(|own| self.simulation.save(own));
                self.tell_saved(saved, now);
            }
            Request::SaveDraftAs => {
                if let (None, Some(document)) = (&self.choice, &self.document) {
                    self.choice = Some(Choice {
                        purpose: Purpose::Scenario,
                        answer: self.host.choose_scenario(document.directory()),
                    });
                }
            }
            Request::ChooseNativeCatalog => {
                // One dialog of the system at a time.
                if self.choice.is_none() {
                    let directory = self.document.as_ref().map(Document::directory);
                    let purpose = DirectoryUse::NativeCatalog;
                    self.choice = Some(Choice {
                        purpose: Purpose::NativeCatalog,
                        answer: self.host.choose_directory(purpose, directory),
                    });
                }
            }
            Request::ChooseCurve(signal) => {
                if self.choice.is_none() {
                    self.choice = Some(Choice {
                        purpose: Purpose::Curve(signal),
                        answer: self.host.choose_record(),
                    });
                }
            }
            Request::Simulate(choice) => {
                if let Some(document) = &self.document {
                    let ended = self.simulation.run(document, &choice);
                    self.follow_simulation(ended);
                }
            }
            Request::StopSimulation => self.simulation.stop(),
            Request::PlotSimulation => {
                self.plotter.show_simulation();
                self.dock.open(PanelKind::Plot);
            }
            Request::ChooseFirmware => {
                // One dialog of the system at a time.
                if self.choice.is_none() {
                    let directory = self.simulation.program().and_then(Path::parent);
                    self.choice = Some(Choice {
                        purpose: Purpose::Firmware,
                        answer: self.host.choose_firmware(directory),
                    });
                }
            }
            Request::ChooseFirmwareBuilds => {
                if self.choice.is_none() {
                    let purpose = DirectoryUse::FirmwareBuilds;
                    let directory = self.firmware_builds.as_deref();
                    self.choice = Some(Choice {
                        purpose: Purpose::FirmwareBuilds,
                        answer: self.host.choose_directory(purpose, directory),
                    });
                }
            }
            Request::ChooseTheme(theme) => {
                ctx.set_theme(theme);
                if let Err(error) = self.kept.write_theme(theme) {
                    self.toasts.error(error);
                }
            }
            Request::RestorePanels => {
                let panels = self.dock.restore();
                self.write_panels(&panels);
            }
            Request::Undo(step) => self.change(|document| document.undo(step, now)),
            Request::Redo(step) => self.change(|document| document.redo(step, now)),
            Request::Edit {
                tab,
                graph,
                at,
                edit,
            } => {
                let place = Place { tab, graph, at };
                self.send(ctx, edit, Sequel::Drawn(place), now);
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
                let place = Place { tab, graph, at };
                self.send(ctx, edit, Sequel::Cut { place, copied }, now);
            }
            Request::Paste {
                tab,
                graph,
                at,
                mut edit,
                pasted,
            } => {
                let cut = pasted.cut.as_ref().zip(self.document.as_ref());
                let restored = cut.map(|(cut, document)| document.restore_cut(cut));
                let restored = restored.unwrap_or_default();
                edit.commands.extend(restored.commands);
                for (path, revision) in restored.revisions {
                    // The picture can be older than the document.
                    edit.revisions.entry(path).or_insert(revision);
                }
                let sequel = Sequel::Pasted {
                    place: Place { tab, graph, at },
                    pasted,
                    left: restored.wires,
                    lost: restored.stages,
                };
                self.send(ctx, edit, sequel, now);
            }
            Request::Subsystem { tab, subsystem } => {
                self.dialog = Some(Dialog::Name {
                    name: NameField::new(subsystem.free_name()),
                    subject: Unnamed::Subsystem { tab, subsystem },
                });
            }
            Request::Label { tab, labelling } => {
                self.dialog = Some(Dialog::Name {
                    name: NameField::new(labelling.free_name()),
                    subject: Unnamed::Label { tab, labelling },
                });
            }
            Request::Rename {
                tab,
                graph,
                item,
                at,
            } => {
                let tab = self.tabs.showing(tab, &graph);
                let shown = self.document.as_mut().and_then(|own| own.graph(&graph));
                if let Some((tab, ShownGraph { picture, access })) = tab.zip(shown)
                    && let Some(event) = tab.canvas().rename(&picture, access.mode(), item, at)
                    && let Some(request) = panels::request(tab, &picture, access, event)
                {
                    self.perform(ctx, request, now);
                }
            }
            Request::Stage { project, act } => self.act_on_stage(ctx, project, act, now),
            Request::Hardware(edit) => {
                self.send(ctx, edit, Sequel::Panel, now);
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

    /// Applies an edit of the user, asks about what it adds or takes away, or shows why it
    /// is refused. Every edit of a widget comes here.
    fn send(&mut self, ctx: &Context, edit: Edit, sequel: Sequel, now: f64) -> Sent {
        // One question at a time. With another one, the user has not seen this loss.
        if !edit.lost.is_empty() {
            if self.dialog.is_some() {
                self.refuse(sequel, "[view error]: Unanswered question".to_owned());
            } else {
                self.dialog = Some(Dialog::Lose(Box::new(Loss {
                    question: LossQuestion::default(),
                    edit,
                    sequel,
                })));
            }
            return Sent::Open;
        }
        self.send_with(ctx, edit, sequel, None, now)
    }

    fn send_with(
        &mut self,
        ctx: &Context,
        edit: Edit,
        sequel: Sequel,
        confirmation: Option<&Confirmation>,
        now: f64,
    ) -> Sent {
        let Some(result) = self.commit(&edit, confirmation, now) else {
            self.refuse(sequel, "[view error]: Missing open project".to_owned());
            return Sent::Open;
        };
        match result {
            Ok(committed) => {
                self.conclude(ctx, &edit, sequel, committed, now);
                return Sent::Applied;
            }
            // One question at a time.
            Err(BatchError::Unconfirmed(additions)) if self.dialog.is_none() => {
                self.dialog = Some(Dialog::Add(Box::new(Proposal {
                    question: AdditionQuestion::new(additions),
                    edit,
                    sequel,
                })));
            }
            // The user made one change, so the error does not name one of its commands.
            Err(error) => self.refuse(sequel, error.into_error()),
        }
        Sent::Open
    }

    /// Lets the window follow an edit that has applied.
    fn conclude(
        &mut self,
        ctx: &Context,
        edit: &Edit,
        sequel: Sequel,
        committed: Committed,
        now: f64,
    ) {
        let Committed { before, step } = committed;
        match sequel {
            Sequel::Panel | Sequel::Removal(_) | Sequel::Kept => {}
            Sequel::Drawn(place) => {
                self.show_result(place.tab, &place.graph, edit);
                self.toasts.edited(edit, step, now);
            }
            Sequel::Cut { place, copied } => {
                self.show_result(place.tab, &place.graph, edit);
                self.copy(ctx, "Cut", copied, now);
            }
            Sequel::Pasted {
                place,
                pasted,
                left,
                lost,
            } => {
                self.show_result(place.tab, &place.graph, edit);
                self.toasts.pasted(&pasted, edit, step, &left, &lost, now);
            }
            Sequel::Field(entry) => {
                let area = &entry.key.area;
                let drawing = match area {
                    Area::Inspector { tab, graph, .. } => Some((*tab, graph.clone())),
                    // A press on the drawing can end the entry.
                    Area::Variables => {
                        let tab = self.tabs.active();
                        tab.map(|tab| (tab.id(), tab.graph().to_owned()))
                    }
                };
                if let Some((tab, graph)) = drawing {
                    self.show_result(tab, &graph, edit);
                }
                if let Some(document) = &mut self.document {
                    self.inspector.applied(area, edit, before, document);
                    if let Some(shown) = document.shown() {
                        self.stages.applied(before, shown);
                        self.pins.applied(before, shown);
                    }
                }
                self.toasts.edited(edit, step, now);
            }
            Sequel::Named { subject, name } => match subject {
                Unnamed::Stage(_) | Unnamed::Renamed(_) => {}
                Unnamed::Empty(_) => {
                    let shown = self.document.as_ref().and_then(Document::shown);
                    let project = shown.map(Snapshot::project);
                    if let Some(file) = project.and_then(|project| project.graph(&name.text)) {
                        self.tabs.open(file.path());
                    }
                }
                Unnamed::Subsystem { tab, subsystem } => {
                    self.show_result(tab, subsystem.graph(), edit);
                }
                Unnamed::Label { tab, labelling } => {
                    self.show_result(tab, labelling.graph(), edit);
                }
            },
        }
    }

    /// Lets the canvas that shows a graph select what an edit names.
    fn show_result(&mut self, tab: TabId, graph: &str, edit: &Edit) {
        if let Some(canvas) = self.tabs.canvas_of(tab, graph)
            && let Some(document) = &mut self.document
            && let Some(shown) = document.graph(graph)
        {
            canvas.applied(edit, &shown.picture);
        }
    }

    /// Shows why an edit does not apply, where the user made it.
    fn refuse(&mut self, sequel: Sequel, reason: impl Into<Reason>) {
        let reason = reason.into();
        match sequel {
            Sequel::Panel => self.toasts.error(reason),
            Sequel::Kept => {
                self.device.refuse(reason.to_string());
                self.not_done(NotDone::Keep);
            }
            Sequel::Drawn(place) | Sequel::Cut { place, .. } | Sequel::Pasted { place, .. } => {
                // The place has no meaning in another graph.
                match self.tabs.canvas_of(place.tab, &place.graph) {
                    Some(canvas) => match reason {
                        Reason::Project(error) => canvas.report_error(&error, place.at),
                        Reason::Text(text) => canvas.report(text, place.at),
                    },
                    None => self.toasts.error(reason),
                }
            }
            Sequel::Field(entry) => {
                if let Some(refusal) = self.inspector.refuse(entry.refused(reason)) {
                    self.toasts.error(refusal);
                }
            }
            Sequel::Named { subject, mut name } => {
                name.refuse(reason);
                self.dialog = Some(Dialog::Name { subject, name });
            }
            Sequel::Removal(mut question) => {
                question.refusal = Some(reason.to_string());
                self.dialog = Some(Dialog::Remove(question));
            }
        }
    }

    fn version(&self) -> Option<Version> {
        let shown = self.document.as_ref().and_then(Document::shown);
        shown.map(Snapshot::version)
    }

    /// Applies an edit, and tells what it does to the stages beside its purpose. Returns
    /// `None` without a project.
    fn commit(
        &mut self,
        edit: &Edit,
        confirmation: Option<&Confirmation>,
        now: f64,
    ) -> Option<Result<Committed, BatchError>> {
        let document = self.document.as_mut()?;
        let before = document.shown()?.clone();
        let known = stages::late_reads(document.problems().list);
        let step = match document.edit(edit, confirmation, now) {
            Ok(step) => step,
            Err(error) => return Some(Err(error)),
        };
        if let Some(after) = document.shown() {
            for stage in stages::gone(&before, after, &edit.commands) {
                let text = format!("Stage {stage} removed with its last block");
                self.toasts.loss(text, step);
            }
        }
        if stages::changes_order(&edit.commands) {
            self.late_reads.get_or_insert(known);
        }
        let before = before.version();
        Some(Ok(Committed { before, step }))
    }

    /// Carries out an action of the panel Stages in the project that the user saw, or
    /// asks for what it needs.
    fn act_on_stage(&mut self, ctx: &Context, project: Snapshot, act: StageAct, now: f64) {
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
        if let Some(edit) = edit {
            self.send(ctx, edit, Sequel::Panel, now);
        }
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
    fn finish_entry(&mut self, ctx: &Context, now: f64, requests: &mut [Request]) -> bool {
        self.inspector.flush();
        self.apply_fields(ctx, now, requests)
    }

    /// Applies the changes of the inspector. An edit among `requests` that was made in
    /// the same frame, for the state before, belongs to the state after them.
    fn apply_fields(&mut self, ctx: &Context, now: f64, requests: &mut [Request]) -> bool {
        let mut is_taken = true;
        let mut changes = self.inspector.take();
        changes.reverse();
        while let Some(Outgoing { entry, change }) = changes.pop() {
            let before = self.version();
            let sent = match change {
                // The project does not depend on it.
                Ok(Change::Device(write)) => {
                    let refused = self.device.write(write, entry);
                    self.follow_device(ctx, refused, now);
                    continue;
                }
                Ok(Change::Edit(edit)) => {
                    let sequel = Sequel::Field(entry);
                    let old = edit.revisions.clone();
                    let sent = self.send(ctx, *edit, sequel, now);
                    if sent == Sent::Applied {
                        let others = changes.iter_mut().filter_map(|own| match &mut own.change {
                            Ok(Change::Edit(edit)) => Some(&mut **edit),
                            Ok(Change::Device(_)) | Err(_) => None,
                        });
                        self.advance(before, &old, others, requests);
                    }
                    sent
                }
                Err(reason) => {
                    let is_of_project = entry.is_of_project();
                    self.refuse(Sequel::Field(entry), reason);
                    if !is_of_project {
                        continue;
                    }
                    Sent::Open
                }
            };
            is_taken &= sent == Sent::Applied;
        }
        is_taken
    }

    /// Lets what waits for the state `before`, with the files `old`, be for the present
    /// one, which a change of the inspector has made from it.
    fn advance<'a>(
        &self,
        before: Option<Version>,
        old: &Revisions,
        changes: impl Iterator<Item = &'a mut Edit>,
        requests: &mut [Request],
    ) {
        let Some(shown) = self.document.as_ref().and_then(Document::shown) else {
            return;
        };
        let advance = |edit: &mut Edit| {
            for (path, revision) in &mut edit.revisions {
                if old.get(path) == Some(revision)
                    && let Some(new) = shown.revision(path)
                {
                    *revision = new;
                }
            }
        };
        changes.for_each(advance);
        for request in requests {
            match request {
                Request::Edit { edit, .. } | Request::Hardware(edit) => advance(edit),
                Request::Stage { project, .. } if Some(project.version()) == before => {
                    *project = shown.clone();
                }
                Request::Act { version, .. }
                | Request::View(ViewCommand::ShowSite { version, .. })
                    if Some(*version) == before =>
                {
                    *version = shown.version();
                }
                _ => {}
            }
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
            Some(Dialog::SaveFirst(of)) => self.ask_save_first(ctx, of, now),
            Some(Dialog::Build(question)) => self.ask_build(ctx, question),
            Some(Dialog::Left { texts, changed }) => self.ask_left(ctx, texts, changed, now),
            Some(Dialog::Name { subject, name }) => self.ask_name(ctx, subject, name, now),
            Some(Dialog::Remove(question)) => self.ask_removal(ctx, question, now),
            Some(Dialog::Add(proposal)) => self.ask_addition(ctx, proposal, now),
            Some(Dialog::Lose(loss)) => self.ask_loss(ctx, loss, now),
            Some(Dialog::NewProject(dialog)) => self.ask_new_project(ctx, dialog, now),
            Some(Dialog::Client(dialog)) => self.ask_client(ctx, dialog, now),
            Some(Dialog::Connect(chooser)) => self.ask_port(ctx, chooser, now),
            Some(Dialog::Checking(wanted)) => self.wait_for_build(ctx, wanted),
            Some(Dialog::Deploy) => self.ask_deployment(ctx),
            Some(Dialog::Draft(end)) => self.ask_draft(ctx, end),
            Some(Dialog::End) => self.ask_about_end(ctx),
            None if self.has_own_dialog() => self.ask_conflict(ctx, now),
            None => self.ask_consent(ctx, now),
        }
        self.return_to_deployment();
    }

    /// Opens the port that the user confirms.
    fn ask_port(&mut self, ctx: &Context, mut chooser: Chooser, now: f64) {
        let (choice, place) = chooser.ask(ctx);
        self.private.push(place);
        match choice {
            None => self.dialog = Some(Dialog::Connect(chooser)),
            Some(device::Choice::Cancel) => {}
            Some(device::Choice::Connect(port)) => {
                let ended = self.device.connect(port);
                self.follow_device(ctx, ended, now);
                self.dock.open(PanelKind::Device);
                // The panels have the frame of the state before.
                ctx.request_repaint();
            }
        }
    }

    fn act_on_device(&mut self, ctx: &Context, act: device::Act, now: f64) {
        match act {
            device::Act::OpenFolder(folder) => self.device.open_folder(folder),
            device::Act::CloseFolder(folder) => self.device.close_folder(&folder),
            device::Act::ReadFile(path) => {
                if self.device.read_file(path) {
                    self.windows.open(SideWindow::File, &mut self.focus);
                }
            }
            device::Act::CancelRead => self.device.cancel_read(),
            device::Act::CloseFile => self.device.close_file(),
            device::Act::SaveCopy => {
                if let (None, Some((content, name))) = (&self.choice, self.device.copy()) {
                    self.choice = Some(Choice {
                        purpose: Purpose::Copy(content),
                        answer: self.host.choose_copy(&name),
                    });
                }
            }
            device::Act::CopyLog(lines) => {
                ctx.copy_text(lines);
                self.toasts.result("Copied log", now);
            }
            device::Act::ClearLog => self.device.clear_log(),
            device::Act::OpenUpdate => {
                if !self.windows.is_open(SideWindow::Firmware) {
                    self.device.updates_mut().open();
                }
                self.windows.open(SideWindow::Firmware, &mut self.focus);
            }
            device::Act::Update(act) => self.act_on_update(ctx, act, now),
            device::Act::Revert(rows) => {
                if self.is_seen(&rows, NotDone::Revert) {
                    self.device.revert(rows);
                }
            }
            device::Act::Keep(rows) => {
                if self.is_seen(&rows, NotDone::Keep) {
                    self.keep(rows);
                }
            }
            device::Act::Open(wanted) => {
                if self.dialog.is_none() {
                    self.ask_device(wanted);
                }
            }
        }
    }

    /// Takes values of the device into the project, once the device has confirmed them.
    fn keep(&mut self, rows: Vec<device::Row>) {
        let edit = self.document.as_mut().and_then(|document| {
            let top = document.shown()?.project().top().path().to_owned();
            let picture = document.graph(&top)?.picture;
            Some(inspector::keep(&picture, &rows))
        });
        match edit {
            Some(Ok(edit)) => self.device.keep(rows, edit),
            Some(Err(reason)) => self.refuse(Sequel::Kept, reason),
            None => {}
        }
    }

    fn act_on_update(&mut self, ctx: &Context, act: device::UpdateAct, now: f64) {
        // One dialog of the system at a time.
        if matches!(act, device::UpdateAct::Choose(_)) && self.choice.is_some() {
            return;
        }
        let (step, ended) = self.device.update(act);
        self.follow_device(ctx, ended, now);
        if matches!(act, device::UpdateAct::Start | device::UpdateAct::Close) {
            self.keep_backups();
        }
        match step {
            None => {}
            Some(UpdateStep::Close) => self.windows.close(ctx, SideWindow::Firmware),
            Some(UpdateStep::Choose(choice, start)) => {
                let start = start.as_deref();
                let answer = match choice {
                    device::UpdateChoice::Deployment => {
                        self.host.choose_directory(DirectoryUse::Firmware, start)
                    }
                    device::UpdateChoice::Backup => self.host.choose_backup(start),
                    device::UpdateChoice::Backups => {
                        self.host.choose_directory(DirectoryUse::Backups, start)
                    }
                };
                let purpose = Purpose::Update(choice);
                self.choice = Some(Choice { purpose, answer });
            }
        }
    }

    /// Writes the directory for backups after a change.
    fn keep_backups(&mut self) {
        let backups = self.device.updates().backups();
        let last = self.kept.backups().or_else(|| self.host.backup_directory());
        if backups.is_absolute()
            && last.as_deref() != Some(backups)
            && let Err(error) = self.kept.write_backups(backups)
        {
            self.toasts.error(error);
        }
    }

    /// Returns whether rows with values of the device and of the project are the present ones,
    /// or tells why nothing is done with them.
    fn is_seen(&mut self, rows: &[device::Row], what: NotDone) -> bool {
        self.device.follow(self.document.as_ref());
        let barrier = self.device.barrier(rows);
        if let Some(reason) = barrier {
            // The reason has no value.
            let what = not_done(what);
            self.toasts.error(format!("{reason}\nNot applied: {what}"));
        }
        barrier.is_none()
    }

    /// Tells that the device has refused an action. The reason can have its values, which AI
    /// clients do not see, so it is in the panel.
    fn not_done(&mut self, what: NotDone) {
        let what = not_done(what);
        let text = format!("[device error]: Not confirmed: {what}, reason in panel Device");
        self.toasts.error(text);
    }

    fn poll_device(&mut self, ctx: &Context, now: f64) {
        if self.windows.is_open(SideWindow::Firmware) || !self.device.deployments().is_idle() {
            self.device.read_name();
        }
        let events = self.device.poll();
        self.follow_device(ctx, events, now);
        let present = Present::of(self.document.as_ref()).build().cloned();
        self.device.follow_project(present.as_ref());
    }

    /// Lets the window follow what the device has answered. The open project remembers the board
    /// that answers, and the new path of its board.
    fn follow_device(
        &mut self,
        ctx: &Context,
        events: impl IntoIterator<Item = device::Event>,
        now: f64,
    ) {
        for event in events {
            match event {
                device::Event::First(port) => self.remember(&port),
                device::Event::Moved(port) => {
                    let document = self.document.as_ref();
                    let last = document.and_then(|own| self.kept.last_board(own.key()));
                    // The board can be the one of a project that was open before.
                    if last.is_some_and(|last| !last.candidates(slice::from_ref(&port)).is_empty())
                    {
                        self.remember(&port);
                    }
                }
                device::Event::Confirmed(edit) => {
                    self.send(ctx, *edit, Sequel::Kept, now);
                }
                device::Event::Refused { entry, reason } => {
                    self.refuse(Sequel::Field(entry), reason)
                }
                device::Event::NotDone(what) => self.not_done(what),
            }
        }
    }

    fn remember(&mut self, port: &PortInfo) {
        let Some(document) = &self.document else {
            return;
        };
        let board = PortIdentity::of(port);
        if let Err(error) = self.kept.write_last_board(document.key(), board) {
            self.toasts.error(error);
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

    fn ask_save_first(&mut self, ctx: &Context, of: SavedUse, now: f64) {
        let Some(document) = &self.document else {
            return;
        };
        match dialogs::save_first(ctx, &document.name(), &document.unsaved(), &of) {
            None => self.dialog = Some(Dialog::SaveFirst(of)),
            Some(SaveFirstAnswer::Cancel) => {}
            Some(SaveFirstAnswer::Save) => match (self.save(now), of) {
                (true, SavedUse::Build(directory)) => self.ask_directory(directory),
                (true, SavedUse::Deployment) => self.ask_device(DeployWanted::Deployment),
                // The question about changed files waits for the end of every other one.
                (false, SavedUse::Deployment) => self.device.close_deployment(),
                (false, SavedUse::Build(_)) => {}
            },
        }
    }

    fn ask_build(&mut self, ctx: &Context, mut question: BuildQuestion) {
        match question.ask(ctx) {
            None => {}
            Some(BuildAnswer::Cancel) => return,
            Some(BuildAnswer::Choose) => {
                if let (None, Some(document)) = (&self.choice, &self.document) {
                    // The dialog cannot start in a directory that a build has yet to make.
                    let mut existing = question.path.ancestors();
                    let start = existing.find(|path| path.is_dir());
                    self.choice = Some(Choice {
                        answer: self.host.choose_directory(DirectoryUse::Output, start),
                        purpose: Purpose::Build {
                            project: document.key().clone(),
                            last: question.path,
                        },
                    });
                    return;
                }
            }
            Some(BuildAnswer::Build) => {
                if !self.is_saved(SavedUse::Build(Some(question.path.clone()))) {
                    return;
                }
                // The user agrees to what the question shows, which can be old by now.
                if question.refresh() {
                    if let Ok(directory) = question.directory {
                        self.start_build(directory);
                    }
                    return;
                }
            }
        }
        self.dialog = Some(Dialog::Build(question));
    }

    fn ask_new_project(&mut self, ctx: &Context, mut dialog: NewProjectDialog, now: f64) {
        match dialog.ask(ctx) {
            None => {}
            Some(NewProjectAnswer::Cancel) => return,
            Some(NewProjectAnswer::Choose(target)) => {
                if self.choice.is_none() {
                    let start = dialog.start(target);
                    let start = start
                        .or_else(|| bars::start_directory(self.document.as_ref(), &self.recent));
                    let purpose = target.directory_use();
                    self.choice = Some(Choice {
                        answer: self.host.choose_directory(purpose, start.as_deref()),
                        purpose: Purpose::NewProject { dialog, target },
                    });
                    return;
                }
            }
            Some(NewProjectAnswer::Create) => {
                if let Some(path) = dialog.create() {
                    self.choose(ctx, Start::of(path.clone()), now);
                    // Unsaved changes of the open project can keep it in the window.
                    let document = self.document.as_ref();
                    if !document.is_some_and(|document| document.is_at(&path)) {
                        let path = path.display();
                        self.toasts.lasting(format!("Created project {path}"));
                    }
                    return;
                }
            }
        }
        self.dialog = Some(Dialog::NewProject(dialog));
    }

    fn start_build(&mut self, directory: BuildDirectory) {
        let Some(document) = &self.document else {
            return;
        };
        let Some(shown) = document.shown() else {
            return;
        };
        let subject = Subject {
            key: document.key().clone(),
            path: document.path().to_owned(),
            name: document.name(),
            shown: shown.clone(),
        };
        self.build = Some(Build::start(subject, directory, self.wake.clone()));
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
            Unnamed::Label { labelling, .. } => dialogs::label(ctx, labelling, &mut name),
        };
        match answer {
            Some(NameAnswer::Cancel) => return,
            Some(NameAnswer::Create) => match subject.edit(&name.text) {
                Ok(edit) => {
                    self.send(ctx, edit, Sequel::Named { subject, name }, now);
                    return;
                }
                Err(reason) => name.refuse(reason),
            },
            // The dialog would cover the item.
            Some(NameAnswer::Show(site)) => {
                match self.jump(|parts, document| parts.show(document, &site)) {
                    Ok(()) => return,
                    Err(reason) => name.refuse(reason),
                }
            }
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
                question.refusal = None;
                self.send(ctx, edit, Sequel::Removal(question), now);
                return;
            }
            None => {}
        }
        self.dialog = Some(Dialog::Remove(question));
    }

    fn ask_addition(&mut self, ctx: &Context, mut proposal: Box<Proposal>, now: f64) {
        match proposal.question.ask(ctx) {
            None => self.dialog = Some(Dialog::Add(proposal)),
            Some(AdditionAnswer::Cancel) => self.withdraw(&proposal.sequel),
            Some(AdditionAnswer::Add) => {
                let Proposal {
                    question,
                    edit,
                    sequel,
                } = *proposal;
                let confirmation = question.additions.confirm();
                self.send_with(ctx, edit, sequel, Some(&confirmation), now);
            }
        }
    }

    fn ask_loss(&mut self, ctx: &Context, mut loss: Box<Loss>, now: f64) {
        let shown = self.document.as_ref().and_then(Document::shown);
        let is_current = shown.is_some_and(|shown| {
            let mut revisions = loss.edit.revisions.iter();
            revisions.all(|(path, revision)| shown.revision(path).as_ref() == Some(revision))
        });
        let verb = match loss.sequel {
            Sequel::Cut { .. } => "Cut",
            _ => "Delete",
        };
        match loss.question.ask(ctx, &loss.edit, verb, is_current) {
            None => self.dialog = Some(Dialog::Lose(loss)),
            Some(LossAnswer::Cancel) => self.withdraw(&loss.sequel),
            Some(LossAnswer::Apply) => {
                let Loss { edit, sequel, .. } = *loss;
                self.send_with(ctx, edit, sequel, None, now);
            }
        }
    }

    /// Ends an edit that the user has not confirmed.
    fn withdraw(&mut self, sequel: &Sequel) {
        if let Sequel::Drawn(place) | Sequel::Cut { place, .. } | Sequel::Pasted { place, .. } =
            sequel
            && let Some(canvas) = self.tabs.canvas_of(place.tab, &place.graph)
        {
            canvas.withdrawn();
        }
    }

    /// Shows the access of AI clients, and carries out what the user chooses.
    fn ask_client(&mut self, ctx: &Context, mut dialog: ClientDialog, now: f64) {
        let Some(document) = &mut self.document else {
            return;
        };
        match dialog.ask(ctx, document) {
            Some(ClientAnswer::Close) => return,
            None => {}
            Some(ClientAnswer::End) => document.dismiss_client(),
            Some(ClientAnswer::Admit { level, port }) => {
                if port != self.kept.client_port()
                    && let Err(error) = self.kept.write_client_port(port)
                {
                    self.toasts.error(error);
                }
                document.admit_client(level, port, &self.kept);
            }
            Some(ClientAnswer::ShareDevice(is_shared)) => document.share_device(is_shared),
            // The system chooses one.
            Some(ClientAnswer::FreePort(level)) => document.admit_client(level, 0, &self.kept),
            Some(ClientAnswer::Copy(address)) => match self.kept.token_or_new() {
                Ok(token) => {
                    ctx.copy_text(client::configuration(address, &token));
                    self.toasts.result("Copied configuration", now);
                }
                Err(error) => self.toasts.error(error),
            },
            Some(ClientAnswer::NewToken) => match self.kept.renew_token() {
                Ok(()) => {
                    document.restart_client(&self.kept);
                    self.toasts.result("New token, all sessions ended", now);
                }
                Err(error) => self.toasts.error(error),
            },
        }
        self.dialog = Some(Dialog::Client(dialog));
        // A window that is covered next has no frame for it.
        self.restrict_client();
    }

    /// Ends a read of the device that the user does not allow any more, such as with the access.
    fn restrict_client(&mut self) {
        let document = self.document.as_ref();
        let is_allowed = document.is_some_and(Document::is_device_shared);
        self.device.restrict_capture(is_allowed);
    }

    /// Carries out what AI clients ask of the window.
    fn answer_clients(&mut self, ctx: &Context) {
        let Some(document) = &mut self.document else {
            return;
        };
        document.poll_client();
        if document.client().link().is_none() {
            return;
        }
        // A question about files on the disk comes before another edit.
        document.poll();
        while let Some(document) = &self.document
            && let Some(call) = document.client().link().and_then(Link::call)
        {
            match call {
                Call::Edit(edit) => {
                    let before = self.aim();
                    let is_asked = self.asks_to_save();
                    let Some(document) = &mut self.document else {
                        return;
                    };
                    let now = ctx.input(|input| input.time);
                    let reply = edit.answer(|edit| document.take_client_edit(edit, is_asked, now));
                    if *reply.answer() == EditAnswer::Taken {
                        self.follow_client_edit(ctx, before.as_ref());
                    }
                    self.show_to_client();
                    reply.send();
                }
                Call::Picture(request) => {
                    let (due, picture) = DueShot::new();
                    if let Some(shots) = self.document.as_mut().and_then(Document::shots_mut) {
                        shots.push(due);
                    }
                    request.answer(|()| picture).send();
                    ctx.request_repaint();
                }
                Call::Ask(inquiry) => {
                    let is_asked = self.asks_to_save();
                    let Some(document) = &mut self.document else {
                        return;
                    };
                    inquiry
                        .answer(|inquiry| document.take_inquiry(inquiry, is_asked))
                        .send();
                    // The window can have a frame for the call only.
                    ctx.request_repaint();
                }
                Call::Device(question) => {
                    let is_shared = document.is_device_shared();
                    let read = |question| match is_shared {
                        true => self.device.read(question, self.document.as_ref()),
                        false => Err(DeviceError::Denied),
                    };
                    question.answer(read).send();
                }
                Call::Values(question) => {
                    let is_shared = document.is_device_shared();
                    let begin = |question| match is_shared {
                        true => self.device.begin_capture(question, self.document.as_ref()),
                        false => Err(DeviceError::Denied),
                    };
                    question.answer(begin).send();
                    // The window tells of the read.
                    ctx.request_repaint();
                }
                Call::View(command) => {
                    let reply = command.answer(|command| self.view_for_client(ctx, command));
                    self.show_to_client();
                    reply.send();
                }
            }
        }
    }

    /// Refuses the pictures that calls wait for. A hidden window has no frames.
    fn refuse_shots(&mut self) {
        if let Some(shots) = self.document.as_mut().and_then(Document::shots_mut) {
            shots.drain(..).for_each(DueShot::refuse);
        }
    }

    /// Lets the renderer read the frames that calls wait for.
    fn take_shots(&mut self, ctx: &Context, now: f64) {
        let Some(document) = &mut self.document else {
            return;
        };
        let is_told = self.describes_value || document.has_marks();
        let Some(shots) = document.shots_mut() else {
            return;
        };
        let mut private = self.private.clone();
        private.extend(private_tooltips(ctx, &self.private, is_told));
        let due = std::mem::take(shots).into_iter();
        *shots = due
            .filter_map(|shot| shot.follow(ctx, now, &private))
            .collect();
        if !shots.is_empty() {
            ctx.request_repaint();
        }
    }

    /// Returns whether the user is asked what happens with the present changes.
    fn asks_to_save(&self) -> bool {
        matches!(self.dialog, Some(Dialog::Unsaved(_) | Dialog::SaveFirst(_)))
    }

    /// Opens the question of an AI client once the user is free for it, and puts it back
    /// when something else comes first. `is_back` tells that the user has just come to the
    /// window, and can have opened it with a key or click that is not for the question.
    fn begin_consent(&mut self, ctx: &Context, now: f64, is_back: bool) {
        let has_dialog = self.has_own_dialog();
        let Some(document) = &mut self.document else {
            return;
        };
        // The files on the disk decide what an edit applies to.
        let is_overtaken = has_dialog || document.question().is_some();
        let Some(consent) = document.consent_mut() else {
            return;
        };
        if is_hidden(ctx) || is_overtaken {
            consent.put_back();
            return;
        }
        let is_open = consent.is_open();
        if !is_open && self.busy(ctx).is_some() {
            return;
        }
        let consent = self.document.as_mut().and_then(Document::consent_mut);
        if let Some(consent) = consent {
            if !is_open || is_back {
                consent.open();
            }
            consent.begin(now);
        }
        if !is_open {
            self.focus.cover(ctx, true);
        }
        // Enter would press the button of a panel, or one of the dialog later.
        if !is_open && let Some(focus) = ctx.memory(|memory| memory.focused()) {
            ctx.memory_mut(|memory| memory.surrender_focus(focus));
        }
    }

    /// Shows the question of an AI client, and carries out the answer.
    fn ask_consent(&mut self, ctx: &Context, now: f64) {
        let Some(document) = &mut self.document else {
            return;
        };
        let is_current = document.is_consent_current();
        let answer = document
            .consent()
            .and_then(|consent| consent.ask(ctx, is_current));
        match answer {
            None => {}
            Some(ConsentAnswer::Refuse) => document.end_consent(),
            Some(ConsentAnswer::Apply) => match document.apply_consent(now) {
                Ok(()) if document.consent().is_none() => {
                    self.toasts.result("Applied edit of AI client", now);
                }
                Ok(()) => {}
                Err(error) => self.toasts.error(error),
            },
        }
        // The panels behind the dialog have the frame of the state before.
        if answer.is_some() {
            ctx.request_repaint();
        }
    }

    /// Ends the frame of the question of an AI client, and asks for the next one that
    /// matters to it.
    fn end_consent(&mut self, ctx: &Context, now: f64) {
        let consent = self.document.as_mut().and_then(Document::consent_mut);
        let Some(consent) = consent else {
            return;
        };
        if consent.is_open() {
            let is_held =
                ctx.input(|input| input.pointer.any_down() || !input.keys_down.is_empty());
            consent.end(is_held);
            if let Some(rest) = consent.rest(now) {
                ctx.request_repaint_after(Duration::from_secs_f64(rest));
            }
        } else if !is_hidden(ctx) && self.engaged(ctx).is_none() {
            let document = self.document.as_ref();
            if document.is_some_and(|document| document.question().is_none()) {
                // The user has ended an action, and no other event may follow.
                ctx.request_repaint();
            }
        }
    }

    /// Returns what the keys for the graph act on.
    fn aim(&mut self) -> Option<Aim> {
        let selection = sight::selection(self.document.as_mut()?, &mut self.tabs);
        let tab = self.tabs.active()?;
        Some(Aim {
            tab: tab.id(),
            graph: tab.graph().to_owned(),
            instances: tab.instances().map(str::to_owned).collect(),
            selection,
        })
    }

    /// Follows an edit of an AI client. The active graph or a selected item can be gone
    /// with it.
    fn follow_client_edit(&mut self, ctx: &Context, before: Option<&Aim>) {
        self.guards.change(Scope::Project);
        self.follow();
        if self.aim().as_ref() != before {
            self.guards.change(Scope::Selection);
        }
        self.release_button(ctx);
        if is_hidden(ctx)
            && let Some(document) = &mut self.document
        {
            // The time of a hidden window stands still, so the delay would not end.
            if let Err(error) = document.write_backup(&self.kept, f64::INFINITY) {
                self.toasts.error(error);
            }
        }
    }

    /// Takes the focus from a button of the panels after a change that a click there would
    /// miss. The key for the button would press the one that takes its place. The graph keeps
    /// the focus, since the guards refuse its keys.
    fn release_button(&self, ctx: &Context) {
        if self.guards.against_click().is_some()
            && !self.focus.is_on_graph(ctx)
            && !self.has_dialog()
            && !ctx.text_edit_focused()
            && !Popup::is_any_open(ctx)
            && let Some(focus) = ctx.memory(|memory| memory.focused())
        {
            ctx.memory_mut(|memory| memory.surrender_focus(focus));
        }
    }

    /// Changes the view for an AI client, unless the user is in the middle of something.
    fn view_for_client(&mut self, ctx: &Context, command: ViewCommand) -> ViewAnswer {
        if let Some(busy) = self.busy(ctx) {
            return ViewAnswer::Busy(busy);
        }
        let present = self.version();
        if matches!(command, ViewCommand::ShowItems { version, .. } if Some(version) != present) {
            return ViewAnswer::Outdated;
        }
        // The tabs of a graph that is gone would close after the command.
        self.follow();
        let (before, arrangement) = (self.aim(), self.dock.arrangement());
        // The inspector goes to the row of a param, also without another selection.
        let is_shown = matches!(command, ViewCommand::ShowItems { .. });
        let result = self.view(command);
        let is_other = self.aim() != before;
        if is_other {
            self.guards.change(Scope::Selection);
        }
        if self.dock.arrangement() != arrangement || (is_shown && !is_other && result.is_ok()) {
            self.guards.change(Scope::Panels);
        }
        // A hidden window has no frame that would do it.
        self.keep_panels();
        self.release_button(ctx);
        // The window can have a frame for the call only.
        ctx.request_repaint();
        match result {
            Ok(()) => ViewAnswer::Done,
            Err(error) => ViewAnswer::Failed(error),
        }
    }

    /// Returns what the user is in the middle of, also with an input of this frame, which
    /// belongs to what the window showed before it.
    fn busy(&mut self, ctx: &Context) -> Option<Busy> {
        let has_input = ctx.input(|input| {
            // Moves and scrolls choose nothing.
            input.events.iter().any(|event| {
                matches!(
                    event,
                    Event::Copy
                        | Event::Cut
                        | Event::Paste(_)
                        | Event::Text(_)
                        | Event::Ime(_)
                        | Event::Key { .. }
                        | Event::PointerButton { .. }
                        | Event::Touch { .. }
                        | Event::AccessKitActionRequest(_)
                )
            })
        });
        let action = has_input.then_some(Busy::Action);
        self.engaged(ctx).or(action)
    }

    /// Returns what the user is in the middle of, apart from the inputs of this frame.
    fn engaged(&mut self, ctx: &Context) -> Option<Busy> {
        if self.has_dialog() || self.choice.is_some() {
            return Some(Busy::Dialog);
        }
        if ctx.text_edit_focused() || self.inspector.has_text() {
            return Some(Busy::Text);
        }
        if Popup::is_any_open(ctx) {
            return Some(Busy::Menu);
        }
        let is_acting = ctx.input(|input| input.pointer.any_down() || !input.keys_down.is_empty());
        let canvas = self.tabs.active_mut().map(Tab::canvas);
        let is_in_use = canvas.is_some_and(|canvas| canvas.is_in_use());
        (is_acting || is_in_use).then_some(Busy::Action)
    }

    /// Lets AI clients see the present state of the project and the window.
    fn show_to_client(&mut self) {
        self.follow();
        if let Some(document) = &mut self.document
            && document.client().link().is_some()
        {
            let sight = sight::of(document, &mut self.tabs, &self.dock);
            document.show_to_client(sight);
        }
    }

    /// Refuses the actions on the present state that the user can have chosen for the state
    /// before a change of an AI client. An undo would take back the step of the client
    /// otherwise, a save would write it before the user has seen it, and a key for the graph
    /// would act on another item.
    fn refuse_overtaken(&mut self, requests: &mut Vec<Request>) {
        requests.retain(|request| {
            let Some((scope, action)) = self.guards.against(request) else {
                return true;
            };
            self.toasts.error(guard::refusal(scope, action));
            if let Request::Edit { tab, graph, .. }
            | Request::Cut { tab, graph, .. }
            | Request::Paste { tab, graph, .. } = request
                && let Some(canvas) = self.tabs.canvas_of(*tab, graph)
            {
                canvas.withdrawn();
            }
            false
        });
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
                self.look_for_build();
            }
            Some(ConflictAnswer::KeepMine) => {
                self.change(|document| document.keep_mine(&changes, now));
            }
        }
    }

    fn has_dialog(&self) -> bool {
        let consent = self.document.as_ref().and_then(Document::consent);
        self.has_own_dialog() || consent.is_some_and(Consent::is_open)
    }

    /// Returns whether a dialog is open that is not about an edit of an AI client.
    fn has_own_dialog(&self) -> bool {
        let document = self.document.as_ref();
        let has_conflict = document.is_some_and(|document| {
            matches!(document.question(), Some(Question::Conflict(_))) && !document.is_put_off()
        });
        self.dialog.is_some() || has_conflict
    }

    /// Writes the arrangement of the panels after a change.
    fn keep_panels(&mut self) {
        if let Some(panels) = self.dock.take_change() {
            self.write_panels(&panels);
        }
    }

    fn write_panels(&mut self, panels: &Arrangement) {
        if let Err(error) = self.kept.write_panels(panels) {
            self.toasts.error(error);
        }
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

/// Returns whether the user sees no frame of the window.
pub(crate) fn is_hidden(ctx: &Context) -> bool {
    ctx.input(|input| input.viewport().visible() == Some(false))
}

/// Returns the name of an action on values of the device.
fn not_done(what: NotDone) -> &'static str {
    match what {
        NotDone::Keep => "Keep in project",
        NotDone::Revert => "Revert device",
    }
}

/// Returns the places of the tooltips of private places. They can lie outside of these.
/// `is_told` tells that a tooltip of the graph can be about the device.
fn private_tooltips(ctx: &Context, private: &[Rect], is_told: bool) -> Vec<Rect> {
    let pointer = ctx.pointer_hover_pos();
    let is_there = |pointer| private.iter().any(|place| place.contains(pointer));
    if !is_told && !pointer.is_some_and(is_there) {
        return Vec::new();
    }
    ctx.memory(|memory| {
        let layers = memory.areas().visible_layer_ids().into_iter();
        let tooltips =
            layers.filter(|layer| layer.order == Order::Tooltip && *layer != toasts::layer());
        tooltips
            .filter_map(|layer| memory.area_rect(layer.id))
            .collect()
    })
}

impl eframe::App for App {
    /// Runs also while the window is hidden.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.answer_visits(ctx);
        let now = ctx.input(|input| input.time);
        self.poll_device(ctx, now);
        self.answer_clients(ctx);
        self.restrict_client();
        if is_hidden(ctx) {
            self.refuse_shots();
            if let Some(consent) = self.document.as_mut().and_then(Document::consent_mut) {
                consent.put_back();
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|input| input.time);
        if !is_hidden(&ctx) {
            self.guards.begin(now);
        }
        let is_back = ctx.input(|input| input.focused) && !self.had_focus;
        self.poll(&ctx, now);
        self.check_close(&ctx, now);
        self.follow();
        self.begin_consent(&ctx, now, is_back);

        let verdict = self.device.verdict(self.document.as_ref());
        if let Some(document) = &mut self.document {
            document.set_marks(verdict.as_ref().map(Verdict::marks).unwrap_or_default());
        }

        self.follow_live();
        self.follow_plot();

        // Everything that the user can click names the state from here on, and the
        // requests are carried out after the last widget.
        let situation = self.situation();
        let device = device::View {
            device: &self.device,
            verdict: verdict.as_ref(),
        };
        self.private.clear();
        self.describes_value = false;
        let mut requests = Vec::new();
        let mut answer = None;
        self.focus.begin();
        // A menu closes with the key Escape before the windows see it.
        let had_menu = Popup::is_any_open(&ctx);
        if !self.has_dialog() {
            bars::shortcuts(&ctx, &situation, &mut requests);
        }
        Panel::top("buttons").exact_size(36.0).show(ui, |ui| {
            self.focus.framed(ui, Part::Bar, ui.max_rect());
            bars::top(ui, &situation, &self.recent, &mut requests);
        });
        let shown = self.tabs.active().map(|tab| tab.graph().to_owned());
        let access = shown.zip(self.document.as_mut());
        let access = access.and_then(|(path, document)| Some(document.graph(&path)?.access));
        Panel::bottom("status").exact_size(26.0).show(ui, |ui| {
            let document = self.document.as_ref();
            bars::status(
                ui,
                document,
                access,
                device,
                &mut requests,
                &mut self.private,
            );
        });
        self.focus.end_part(&ctx, Part::Bar);
        let mut space = Space::default();
        let messages = self.toasts.place(&ctx);
        let mut panels = Panels {
            document: self.document.as_mut(),
            tabs: &mut self.tabs,
            recent: &self.recent,
            catalog: &mut self.catalog,
            inspector: &mut self.inspector,
            stages: &mut self.stages,
            pins: &mut self.pins,
            variables: &mut self.variables,
            device,
            log: &mut self.log,
            plotter: &mut self.plotter,
            simulation: &mut self.simulation,
            private: &mut self.private,
            describes_value: &mut self.describes_value,
            focus: &mut self.focus,
            requests: &mut requests,
            space: &mut space,
            answer: &mut answer,
        };
        let background = Frame::new().fill(ui.visuals().panel_fill);
        CentralPanel::default().frame(background).show(ui, |ui| {
            self.dock.show(ui, &mut panels);
            panels.refusal(ui, messages);
            if let Some(scope) = self.guards.against_click()
                && self.dock.shield(ui)
            {
                self.toasts.error(guard::refusal(scope, "Click"));
            }
        });
        let has_dialog = self.has_dialog();
        let shown = windows::Shown {
            catalog: self.catalog.view(),
            device: &mut self.device,
            firmware: self.simulation.program(),
            firmware_builds: self.firmware_builds.as_deref(),
            private: &mut self.private,
        };
        let is_covered = has_dialog || had_menu;
        let focus = &mut self.focus;
        self.windows
            .show(&ctx, is_covered, shown, focus, &mut requests);
        self.focus.end();
        self.focus.cover(&ctx, has_dialog);
        self.show_dialog(&ctx, now);

        for refusal in self.inspector.finish() {
            self.toasts.error(refusal);
        }
        self.refuse_overtaken(&mut requests);
        // A click ends in the frame of the release, and a menu closes with it. A movement of
        // items with the arrow keys ends with their release.
        let is_moving = self.focus.is_on_graph(&ctx) && ctx.input(focus::is_arrow_down);
        let is_held = ctx.input(|input| input.pointer.any_down()) || Popup::is_any_open(&ctx);
        let is_held = is_held || is_moving;
        self.guards.end(is_held);
        if let Some(rest) = self.guards.rest(now) {
            // The next click has to find the panels without the shield.
            ctx.request_repaint_after(Duration::from_secs_f64(rest));
        }
        self.end_consent(&ctx, now);
        let has_requests = !requests.is_empty() || answer.is_some();
        // The text of a field comes before what the user did next.
        let has_changes = self.inspector.has_outgoing();
        let is_taken = if has_requests {
            self.finish_entry(&ctx, now, &mut requests)
        } else {
            self.apply_fields(&ctx, now, &mut requests)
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
                    | Request::Build
                    | Request::Simulate(_)
                    | Request::OpenProject(_)
                    | Request::ChooseProject
                    | Request::NewProject
                    | Request::Act { .. }
                    | Request::NewGraph
                    | Request::Stage { .. }
                    | Request::Device(
                        device::Act::Keep(_) | device::Act::Revert(_) | device::Act::Open(_)
                    )
            );
            if is_taken || !needs_text {
                self.perform(&ctx, request, now);
            }
        }
        match answer {
            None => {}
            Some(OfferAnswer::Reload(seen)) => {
                self.change(|document| document.reload(&seen, now));
                self.look_for_build();
            }
            Some(OfferAnswer::Later(seen)) => {
                if let Some(document) = &mut self.document {
                    document.put_off(seen);
                }
            }
        }
        if self.sought.is_some() && !self.has_dialog() {
            // The text of a field belongs to the selection that ends, and can lead to a
            // question.
            self.finish_entry(&ctx, now, &mut []);
            if !self.has_dialog()
                && let Some(destination) = self.sought.take()
            {
                self.show_sought(&destination);
            }
            ctx.request_repaint();
        }
        if has_requests || has_changes {
            ctx.request_repaint();
        }
        self.finish_plot(now);
        self.show_to_client();
        // A drag changes the panels in every frame until the release.
        if !ctx.input(|input| input.pointer.any_down()) {
            self.keep_panels();
        }
        self.write_backup(&ctx, now);
        self.toasts.show(&ctx, now, &space);
        self.take_shots(&ctx, now);
        let title = bars::title(self.document.as_ref(), crate::TITLE);
        if self.title != title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}
