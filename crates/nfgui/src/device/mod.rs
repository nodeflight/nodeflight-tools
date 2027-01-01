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

//! Device that the window is connected to.
//!
//! A thread owns the port. The window sends it requests, takes its messages between two
//! frames, and never waits for it, except for a moment at the end of the program.

mod capture;
mod chooser;
mod client;
mod compare;
mod content;
mod deploy;
mod files;
mod job;
mod live;
mod log;
mod note;
mod panel;
mod params;
mod plot;
mod update;
mod values;
mod worker;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use nf_core::digest::Digest;
use nf_device::connect::PortInfo;
use nf_device::port::PortIdentity;
use nf_device::state::{Comparison, State};
use nf_diagram::Edit;
use nf_mcp::DeviceError;
use nfcp::file::DevicePath;
use nfcp::param::Value;
use nfcp::state::LoadStatus;

use crate::document::{Compiled, Document};
use crate::host::Wake;
use crate::inspector::Entry;
use capture::Capture;
use content::{FileState, OpenFile, Progress};
use deploy::Deployments;
use files::{Folder, Folders};
use live::Barrier;
use update::{Connected, Demand, Updates};
use values::{Goal, Match, Pending, Source, Values};
use worker::{Answer, End, Job, Leaving, Message, Reading, Request, Sought, Task, Ticket, Worker};

pub use capture::Values as CapturedValues;
pub use chooser::{Choice, Chooser};
pub use compare::Verdict;
pub use content::{Content, show as show_file};
pub use deploy::{
    Act as DeployAct, Barrier as DeployBarrier, Confirmed, Present, Source as DeploySource,
    Wanted as DeployWanted,
};
pub use job::Kind as JobKind;
pub use live::{Live, Scene, measure_of, plotted, plotted_again, plotted_by_name, rates};
pub use log::LogPanel;
pub use panel::{View, show, status};
pub use plot::{Arrival, Plotting, Wanted};
pub use update::{Act as UpdateAct, Assignment, Choice as UpdateChoice};
pub use values::{Matched, Row, Seen, Write};
pub use worker::{DeviceAccess, Line, Run};

/// Age from which the window tells that a state is not fresh.
const FRESH: Duration = Duration::from_secs(3);
/// Largest number of messages that the window takes in a frame.
const MESSAGES: usize = 256;

/// What the user does with the device. Only [`Act::Revert`] and the start of an update change
/// it. The dialog for a deployment has acts of its own.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Opens a directory in the tree, or reads an open one again.
    OpenFolder(Folder),
    CloseFolder(Folder),
    /// Reads a file and shows it in its window.
    ReadFile(DevicePath),
    /// Ends the read. The window with the file stays.
    CancelRead,
    /// Forgets the file, whose window has closed.
    CloseFile,
    /// Asks for a place, and writes the file there.
    SaveCopy,
    /// Puts lines of the log on the clipboard.
    CopyLog(String),
    ClearLog,
    /// Takes values of the device into the project, as one step.
    Keep(Vec<Row>),
    /// Writes the values of the project to the device.
    Revert(Vec<Row>),
    /// Opens the window for updates of the firmware.
    OpenUpdate,
    /// Presses a button in that window.
    Update(UpdateAct),
    /// Asks before a deployment or a restart.
    Open(DeployWanted),
}

const VALUE_LINK_LOST: &str =
    "[device error]: Link to device lost before end of change, value on device not known";
const VALUE_CONNECTION_ENDED: &str =
    "[device error]: Connection ended before end of change, value on device not known";
const NO_DEVICE: &str = "No connected device";
const NOT_MATCHED: &str = "[device error]: No device with configuration of project";
const LINK_LOST: &str = "[file error]: Read ended, link to device lost";
const CONNECTION_ENDED: &str = "[file error]: Read ended with connection";
const CAPTURE_CONNECTION_ENDED: &str = "[device error]: Read ended with connection";

/// Condition for work after which a board starts. The editor cannot know whether a vehicle is
/// armed.
const SAFE_VEHICLE: &str = "Vehicle has to be safe to approach: no propellers, or no motor power";

/// Returns the warning before work that restarts a board. `next` is what the board starts with.
fn stop_warning(next: &str) -> String {
    format!("Everything on the board stops, then it starts again with {next}. {SAFE_VEHICLE}")
}

/// Returns the warning before work on a board that runs nothing until its end.
fn start_warning() -> String {
    format!("The board starts its firmware at the end. {SAFE_VEHICLE}")
}

/// Connection of the window. One device at a time.
pub struct Device {
    access: Arc<dyn DeviceAccess>,
    wake: Wake,
    link: Link,
    /// Thread of the last connection, which can still have its port.
    leaving: Option<Leaving>,
    origins: compare::Origins,
    /// Log of every connection of the window.
    log: log::Buffer,
    live: Live,
    plotting: Plotting,
    /// File in the window for it. It stays there after the end of the connection.
    file: Option<OpenFile>,
    /// Changes of values that wait for the thread, in their order.
    pending: Vec<Pending>,
    /// Reasons for the last changes of the panel that were refused. They can have values of
    /// the device.
    refusals: Vec<String>,
    /// A job can go on without a connection.
    updates: Updates,
    deployments: Deployments,
    last_ticket: u64,
    /// Number of runs that the window has seen, for AI clients: it tells two runs apart
    /// without the ID of the chip.
    runs: u64,
    /// Read of live values for an AI client.
    capture: Option<Capture>,
}

/// State of the connection.
enum Link {
    Disconnected(Cause),
    /// The port opens, or the device has not answered yet.
    Opening {
        port: PortInfo,
        worker: Worker,
    },
    Connected {
        port: PortInfo,
        worker: Worker,
        board: Board,
        contents: Box<Contents>,
        /// Reason of the device for no state since the one of the board.
        refusal: Option<String>,
    },
    /// A job has the port of the device in place of a session.
    Working {
        kind: JobKind,
        port: PortInfo,
        worker: Worker,
        board: Board,
    },
    /// The device was there, and the thread tries to reach it again.
    Lost {
        port: PortInfo,
        worker: Worker,
        board: Board,
        error: String,
    },
}

/// Why there is no connection.
enum Cause {
    /// The user has not asked for one, or has ended it.
    User,
    Ended(End),
}

/// Device with its last state.
struct Board {
    run: Run,
    reading: Reading,
}

/// What the window knows of the files and the params of the device since the last load.
#[derive(Default)]
struct Contents {
    /// Files by their paths, for the comparison with the project.
    digests: BTreeMap<String, DeviceFile>,
    folders: Folders,
    values: Values,
    name: BoardName,
}

/// What is known of the name of the board.
#[derive(Default)]
enum BoardName {
    #[default]
    Unknown,
    Asked,
    /// `None` without a valid file for it.
    Read(Option<String>),
}

/// What is known of the content of a file.
enum DeviceFile {
    Asked,
    Read(Digest),
    Unreadable(String),
}

/// What the window has to follow after messages of the thread.
pub enum Event {
    /// The device answers for the first time at this port.
    First(PortInfo),
    /// The device answers at another path than before.
    Moved(PortInfo),
    /// The device has the values of an edit that takes them into the project.
    Confirmed(Box<Edit>),
    /// The device has refused the entry of a field. The reason can have values of the device.
    Refused { entry: Entry, reason: String },
    /// A change of the panel was refused. The panel has the reason.
    NotDone(NotDone),
}

/// What the owner of the window does for a button of the window for updates.
#[derive(Debug)]
pub enum UpdateStep {
    /// Asks for a path with a dialog of the system, which starts in the directory.
    Choose(UpdateChoice, Option<PathBuf>),
    /// Hides the window.
    Close,
}

/// Change of the panel that was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotDone {
    Keep,
    Revert,
}

impl Device {
    /// `backups` is the directory for the backups of an update.
    pub fn new(access: Arc<dyn DeviceAccess>, backups: PathBuf, wake: Wake) -> Self {
        Self {
            updates: Updates::new(backups, wake.clone()),
            deployments: Deployments::default(),
            access,
            wake,
            link: Link::Disconnected(Cause::User),
            leaving: None,
            origins: compare::Origins::default(),
            log: log::Buffer::default(),
            live: Live::default(),
            plotting: Plotting::default(),
            file: None,
            pending: Vec::new(),
            refusals: Vec::new(),
            last_ticket: 0,
            runs: 0,
            capture: None,
        }
    }

    /// Returns whether the window has a device, or tries to reach one.
    pub fn is_on(&self) -> bool {
        !matches!(self.link, Link::Disconnected(_))
    }

    /// Returns whether the panel and the status bar show something of a device, which AI
    /// clients do not see.
    pub fn is_private(&self) -> bool {
        !matches!(self.link, Link::Disconnected(Cause::User))
            || !self.updates.is_idle()
            || !self.deployments.is_idle()
    }

    /// Returns the kind of the job that runs, with or without a connection.
    pub fn job(&self) -> Option<JobKind> {
        if self.updates.is_working() {
            Some(JobKind::Update)
        } else {
            let has_port = self.deployments.has_port();
            has_port.then_some(JobKind::Deployment)
        }
    }

    pub fn updates(&self) -> &Updates {
        &self.updates
    }

    pub fn updates_mut(&mut self) -> &mut Updates {
        &mut self.updates
    }

    /// Reads the name of the board for the window for updates and the dialog for a deployment.
    /// Nothing is read before the user opens one of them.
    pub fn read_name(&mut self) {
        if let Link::Connected {
            worker, contents, ..
        } = &mut self.link
            && let BoardName::Unknown = contents.name
        {
            worker.ask(Request::Name);
            contents.name = BoardName::Asked;
        }
    }

    /// Carries out a button of the window for updates. Returns what is left to do, and the
    /// same as [`disconnect`](Self::disconnect). Begins no job during a deployment or a restart.
    pub fn update(&mut self, act: UpdateAct) -> (Option<UpdateStep>, Vec<Event>) {
        if act.begins_job() && self.deployments.is_working() {
            return (None, Vec::new());
        }
        match self.updates.act(act) {
            None => (None, Vec::new()),
            Some(Demand::Choose(choice, start)) => {
                (Some(UpdateStep::Choose(choice, start)), Vec::new())
            }
            Some(Demand::Close) => (Some(UpdateStep::Close), Vec::new()),
            Some(Demand::Run(assignment)) => (None, self.work(assignment)),
        }
    }

    /// Gives a job to the thread that has the port, or to a new one.
    fn work(&mut self, assignment: Assignment) -> Vec<Event> {
        match &self.link {
            Link::Connected { worker, .. }
            | Link::Working { worker, .. }
            | Link::Lost { worker, .. } => {
                worker.ask(Request::Job(job::Assignment::Update(Box::new(assignment))));
                Vec::new()
            }
            // A thread without a device can end at any time.
            Link::Opening { .. } | Link::Disconnected(_) => {
                let ended = match self.link {
                    Link::Opening { .. } => self.end_link(),
                    _ => Vec::new(),
                };
                let last = self.leaving.take();
                self.leaving = Some(worker::work(self.access.clone(), assignment, last));
                ended
            }
        }
    }

    /// Returns the device for the window for updates, once everything of it is known.
    fn connected(&self) -> Option<Connected> {
        let Link::Connected {
            port,
            board,
            contents,
            ..
        } = &self.link
        else {
            return None;
        };
        let BoardName::Read(name) = &contents.name else {
            return None;
        };
        let (chip, path) = (board.run.chip.clone(), port.path.clone());
        Some(Connected::new(board.state(), name.clone(), chip, path))
    }

    /// Returns whether the panel with the log shows something of a device. The lines stay
    /// after the end of the connection.
    pub fn is_log_private(&self) -> bool {
        self.is_private() || !self.log.is_empty()
    }

    /// Returns the file in the window for it.
    pub fn file(&self) -> Option<&OpenFile> {
        self.file.as_ref()
    }

    /// Returns the content for a copy, and the name of the file.
    pub fn copy(&self) -> Option<(Arc<Content>, String)> {
        let file = self.file.as_ref()?;
        let name = file.path.as_str().rsplit('/').next().unwrap_or_default();
        let name = name.replace(char::is_control, "_");
        Some((file.content()?.clone(), name))
    }

    /// Returns the values at the wires.
    pub fn live(&self) -> &Live {
        &self.live
    }

    /// Switches the values at the wires.
    pub fn show_live(&mut self, is_on: bool) {
        let sought = self.live.switch(is_on);
        self.seek(sought);
    }

    /// Lets the values at the wires follow the device, the project and the graph on the
    /// screen. The caller has let the comparison follow the project.
    pub fn follow_live(&mut self, document: Option<&Document>, scene: Option<Scene>) {
        let run = self.run_of_project(document);
        let sought = self
            .live
            .follow(document, scene, run.as_ref().map_err(|own| *own));
        self.seek(sought);
    }

    /// Returns the state of the samples for the plot.
    pub fn plotting(&self) -> &Plotting {
        &self.plotting
    }

    /// Lets the samples follow the panel for the plot, the device and the project. The caller has
    /// let the comparison follow the project. Returns the samples since the last call.
    pub fn follow_plot(
        &mut self,
        document: Option<&Document>,
        wanted: Option<Wanted>,
    ) -> Vec<Arrival> {
        let run = self.run_of_project(document);
        let run = run.as_ref().map_err(|own| *own);
        let last = &mut self.last_ticket;
        let asked = self.plotting.follow(document, wanted, run, || {
            *last += 1;
            Ticket(*last)
        });
        if let (Some(plotted), Some(worker)) = (asked, self.link.worker()) {
            worker.ask(Request::Plot(plotted));
        }
        self.plotting.take_arrivals()
    }

    /// Returns the run of a device that has the signals of the project.
    fn run_of_project(&self, document: Option<&Document>) -> Result<Run, Barrier> {
        match (self.live_barrier(document), &self.link) {
            (None, Link::Connected { board, .. }) => Ok(board.run.clone()),
            (barrier, _) => Err(barrier.unwrap_or(Barrier::Other(NO_DEVICE))),
        }
    }

    /// Returns why the device has no values for the wires of the project, if there is a
    /// reason. Only the present texts can have them: those of a changed project can name
    /// other sources.
    fn live_barrier(&self, document: Option<&Document>) -> Option<Barrier> {
        let Link::Connected {
            board, contents, ..
        } = &self.link
        else {
            let reason = self.link.barrier();
            return Some(Barrier::Other(reason.unwrap_or(NO_DEVICE)));
        };
        let reason = match (document.map(Document::compiled), &board.state().load) {
            (None, _) => "No open project",
            (_, LoadStatus::Loading) => "The device loads its configuration",
            (_, load) if *load != LoadStatus::Complete => "The device runs no configuration",
            (Some(Compiled::Errors | Compiled::Invalid(_)), _) => "The project has errors",
            (Some(Compiled::Checking(_)), _) => return Some(Barrier::Checking),
            (Some(Compiled::Built(_)), _) => match contents.values.state() {
                Match::Same(_) => return None,
                Match::Unknown => "Reading the configuration of the device",
                Match::None(_) => "The device has another configuration than the project",
            },
        };
        Some(Barrier::Other(reason))
    }

    fn seek(&self, sought: Option<Sought>) {
        if let (Some(sought), Some(worker)) = (sought, self.link.worker()) {
            worker.ask(Request::Show(sought));
        }
    }

    pub fn clear_log(&mut self) {
        self.log.clear();
    }

    /// Returns a number for a request, and asks for it. `None` without a device that answers.
    fn ask(&mut self, request: impl FnOnce(Ticket) -> Request) -> Option<Ticket> {
        let Link::Connected { worker, .. } = &self.link else {
            return None;
        };
        self.last_ticket += 1;
        let ticket = Ticket(self.last_ticket);
        worker.ask(request(ticket));
        Some(ticket)
    }

    /// Opens a directory in the tree, and reads it.
    pub fn open_folder(&mut self, folder: Folder) {
        let asked = folder.clone();
        let ticket = self.ask(|ticket| Request::List { ticket, folder });
        if let Link::Connected { contents, .. } = &mut self.link
            && let Some(ticket) = ticket
        {
            contents.folders.ask(asked, ticket);
        }
    }

    pub fn close_folder(&mut self, folder: &Folder) {
        if let Link::Connected { contents, .. } = &mut self.link {
            contents.folders.close(folder);
        }
    }

    /// Reads a file in place of the present one. Returns whether there is a device to ask.
    pub fn read_file(&mut self, path: DevicePath) -> bool {
        let asked = path.clone();
        let Some(ticket) = self.ask(|ticket| Request::Read { ticket, path }) else {
            return false;
        };
        let progress = Progress::Waiting;
        self.file = Some(OpenFile {
            path: asked,
            state: FileState::Reading { ticket, progress },
        });
        true
    }

    /// Ends the read of the file, for this reason.
    fn stop_read(&mut self, reason: &str) {
        if let Some(file) = &mut self.file
            && let FileState::Reading { .. } = file.state
        {
            file.state = FileState::Failed(reason.to_owned());
            if let Some(worker) = self.link.worker() {
                worker.ask(Request::Cancel);
            }
        }
    }

    pub fn cancel_read(&mut self) {
        self.stop_read("[file error]: Read cancelled by user");
    }

    pub fn close_file(&mut self) {
        self.cancel_read();
        self.file = None;
    }

    /// Returns the question for the port. It lists the ports, and opens none.
    pub fn chooser(&self, last: Option<PortIdentity>) -> Chooser {
        Chooser::new(self.access.clone(), self.wake.clone(), last)
    }

    /// Opens a port in place of the present one. Returns the same as
    /// [`disconnect`](Self::disconnect), and does nothing in the same case.
    pub fn connect(&mut self, port: PortInfo) -> Vec<Event> {
        if !self.updates.stop() {
            return Vec::new();
        }
        let ended = self.end_link();
        self.log.begin_connection();
        self.refusals.clear();
        let last = self.leaving.take();
        let (access, wake) = (self.access.clone(), self.wake.clone());
        let worker = Worker::start(access, port.clone(), last, wake);
        self.link = Link::Opening { port, worker };
        ended
    }

    /// Ends the connection. The thread ends the session on the device by itself. Returns the
    /// changes of values whose ends the window does not learn any more. A deployment that renames
    /// its files goes on to the last one. Does nothing while an update changes the flash.
    pub fn disconnect(&mut self) -> Vec<Event> {
        if !self.updates.stop() {
            return Vec::new();
        }
        self.end_link()
    }

    fn end_link(&mut self) -> Vec<Event> {
        self.stop_read(CONNECTION_ENDED);
        self.end_capture(DeviceError::Failed(CAPTURE_CONNECTION_ENDED.to_owned()));
        let ended = self.end_tasks(VALUE_CONNECTION_ENDED);
        self.expire_file();
        self.live.interrupt();
        self.plotting.interrupt();
        self.deployments.end_connection();
        // The last lines can have arrived since the last frame.
        for _ in 0..MESSAGES {
            match self.link.worker().and_then(Worker::next) {
                Some(Message::Log(entries)) => self.log.extend(entries),
                Some(_) => {}
                None => break,
            }
        }
        match std::mem::replace(&mut self.link, Link::Disconnected(Cause::User)) {
            Link::Disconnected(_) => {}
            Link::Opening { worker, .. }
            | Link::Connected { worker, .. }
            | Link::Working { worker, .. }
            | Link::Lost { worker, .. } => self.leaving = Some(worker.end()),
        }
        ended
    }

    /// Ends the connection with the program, and gives the thread a moment to end the session
    /// on the device.
    pub fn finish(&mut self) {
        self.disconnect();
        if let Some(leaving) = self.leaving.take() {
            leaving.finish();
        }
    }

    /// Takes the messages of the thread.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut found = Vec::new();
        for count in 0.. {
            if count == MESSAGES {
                // The rest has to wait for a frame of the window.
                (self.wake)();
                break;
            }
            let Some(message) = self.link.worker().and_then(Worker::next) else {
                break;
            };
            let message = match message {
                Message::Log(entries) => {
                    self.log.extend(entries);
                    continue;
                }
                Message::Answer(Answer::Progress { ticket, read, size }) => {
                    let progress = Progress::Partial { read, size };
                    self.update_file(ticket, FileState::Reading { ticket, progress });
                    continue;
                }
                Message::Answer(Answer::Content { ticket, content }) => {
                    let state = match content {
                        Ok(content) => FileState::Read {
                            content: Arc::new(content),
                            is_old: false,
                        },
                        Err(error) => FileState::Failed(error),
                    };
                    self.update_file(ticket, state);
                    continue;
                }
                Message::Answer(Answer::Values { ticket, result }) => {
                    found.extend(self.end_task(ticket, result));
                    continue;
                }
                Message::Answer(Answer::Looked { ticket, result }) => {
                    self.deployments.take_look(ticket, result);
                    continue;
                }
                Message::Answer(Answer::Restarted { ticket, result }) => {
                    let changed = self.deployments.take_restart(ticket, result);
                    if let Some((purpose, cause)) = changed {
                        self.return_to_question(purpose, cause);
                    }
                    continue;
                }
                Message::Live { run, at, news } => {
                    self.live.take(&run, at, news);
                    continue;
                }
                Message::Plot { ticket, news } => {
                    if let Link::Connected { board, .. } = &self.link {
                        let identity = &board.state().identity;
                        self.plotting.take(ticket, news, identity);
                    }
                    continue;
                }
                Message::Captured { ticket, result } => {
                    self.take_capture(ticket, result);
                    continue;
                }
                message => message,
            };
            if self.link.is_outdated_by(&message) {
                self.expire_file();
            }
            match message {
                Message::Working(kind) => {
                    self.deployments.interrupt(kind.title());
                    self.live.interrupt();
                    self.plotting.interrupt();
                    self.stop_read(&format!("[file error]: Read ended by {}", kind.name()));
                    found.extend(self.end_tasks(&format!(
                        "[device error]: {} before end of change, value on device not known",
                        kind.title()
                    )));
                }
                Message::Lost(_) => {
                    self.deployments.interrupt("Link to device lost");
                    self.live.interrupt();
                    self.plotting.interrupt();
                    self.stop_read(LINK_LOST);
                    found.extend(self.end_tasks(VALUE_LINK_LOST));
                }
                Message::Ended(_) => {
                    self.deployments.end_connection();
                    self.live.interrupt();
                    self.plotting.interrupt();
                    self.stop_read(CONNECTION_ENDED);
                    self.end_capture(DeviceError::Failed(CAPTURE_CONNECTION_ENDED.to_owned()));
                    found.extend(self.end_tasks(VALUE_CONNECTION_ENDED));
                }
                _ => {}
            }
            let link = std::mem::replace(&mut self.link, Link::Disconnected(Cause::User));
            let last = link.path().map(Path::to_owned);
            let is_first = matches!(message, Message::Connected { .. });
            if let Message::State { run, .. } | Message::Connected { run, .. } = &message
                && (is_first || self.link.board().is_none_or(|board| board.run != *run))
            {
                self.runs += 1;
            }
            self.link = link.after(message);
            if let Link::Connected { port, .. } = &self.link {
                if is_first {
                    found.push(Event::First(port.clone()));
                } else if last.as_ref() != Some(&port.path) {
                    found.push(Event::Moved(port.clone()));
                }
            }
        }
        self.follow_deployment();
        let connected = self.connected();
        self.updates.poll(connected.as_ref());
        found
    }

    /// Changes the state of the file that the window waits for.
    fn update_file(&mut self, ticket: Ticket, state: FileState) {
        if let Some(file) = &mut self.file
            && file.is_awaited(ticket)
        {
            file.state = state;
        }
    }

    fn expire_file(&mut self) {
        if let Some(file) = &mut self.file {
            file.expire();
        }
    }

    /// Compares the device with the open project, and asks it for what that needs. `None`
    /// without a present state.
    pub fn verdict(&mut self, document: Option<&Document>) -> Option<Verdict> {
        self.follow(document);
        let Link::Connected {
            board, contents, ..
        } = &self.link
        else {
            return None;
        };
        let state = board.state();
        Some(Verdict::new(state, contents, document, &mut self.origins))
    }

    /// Lets the comparison follow the open project, also after a change within a frame.
    pub fn follow(&mut self, document: Option<&Document>) {
        let Link::Connected {
            worker,
            board,
            contents,
            ..
        } = &mut self.link
        else {
            return;
        };
        let state = &*board.reading.state;
        if let Some(path) = compare::wanted_file(state, document)
            && !contents.digests.contains_key(path)
        {
            let file = match DevicePath::new(path) {
                Ok(path) => {
                    worker.ask(Request::Digest(path));
                    DeviceFile::Asked
                }
                Err(error) => DeviceFile::Unreadable(error.to_string()),
            };
            contents.digests.insert(path.to_owned(), file);
        }
        let values = &mut contents.values;
        let build = document.and_then(compare::last_build);
        if state.load == LoadStatus::Complete
            && let Some(build) = build
        {
            let compared = Comparison::new(&build.manifest, &state.identity).configuration;
            if let Some(source) = values.wanted(compared.config.is_equal()) {
                self.last_ticket += 1;
                let ticket = Ticket(self.last_ticket);
                let deployed = (source == Source::Project).then(|| build.clone());
                worker.ask(Request::Running { ticket, deployed });
                values.ask(ticket, source);
            }
        }
        let is_current = document.is_some_and(|own| matches!(own.compiled(), Compiled::Built(_)));
        values.compare(build, is_current);
    }

    /// Returns the values of a device that has the configuration of the project apart from
    /// them.
    pub fn matched(&self) -> Option<Matched<'_>> {
        let Link::Connected {
            board, contents, ..
        } = &self.link
        else {
            return None;
        };
        contents.values.matched(&board.run, &self.pending)
    }

    /// Writes the entry of a field to the device. Returns [`Event::Refused`] when nothing is
    /// sent.
    pub fn write(&mut self, write: Write, entry: Entry) -> Option<Event> {
        let barrier = match self.matched() {
            Some(matched) => matched.barrier(&write.seen),
            None => Some(NOT_MATCHED),
        };
        if let Some(reason) = barrier {
            let reason = reason.to_owned();
            return Some(Event::Refused { entry, reason });
        }
        let Write { seen, new } = write;
        let name = seen.name.clone();
        self.set(seen, new, Goal::Field { name, entry });
        None
    }

    /// Returns why the values of the device are not those that the user has seen beside the
    /// project, if they are not.
    pub fn barrier(&self, rows: &[Row]) -> Option<&'static str> {
        match self.matched() {
            Some(matched) => matched.barrier_of(rows),
            None => Some(NOT_MATCHED),
        }
    }

    /// Writes the values of the project to the device. The caller has checked the rows with
    /// [`barrier`](Self::barrier).
    pub fn revert(&mut self, rows: Vec<Row>) {
        self.refusals.clear();
        for Row { seen, project, .. } in rows {
            let goal = Goal::Revert {
                name: seen.name.clone(),
            };
            self.set(seen, project, goal);
        }
    }

    /// Asks the device whether it still has the values that an edit takes into the project.
    /// [`Event::Confirmed`] gives the edit back. The caller has checked the rows with
    /// [`barrier`](Self::barrier).
    pub fn keep(&mut self, rows: Vec<Row>, edit: Edit) {
        self.refusals.clear();
        let Some(run) = rows.first().map(|row| row.seen.run.clone()) else {
            return;
        };
        let names = rows.iter().map(|row| row.seen.name.clone()).collect();
        let seen = rows.into_iter().map(|row| (row.seen.name, row.seen.value));
        let job = Job::Check(seen.collect());
        let edit = Box::new(edit);
        self.start(run, job, Goal::Keep { names, edit });
    }

    /// Shows a reason in the panel, which AI clients do not see.
    pub fn refuse(&mut self, reason: String) {
        self.refusals.push(reason);
    }

    /// Forgets the edits that wait for the device, since their project closes.
    pub fn end_project(&mut self) {
        self.pending
            .retain(|own| !matches!(own.goal, Goal::Keep { .. }));
    }

    fn set(&mut self, seen: Seen, new: Value, goal: Goal) {
        let Seen { run, name, value } = seen;
        let job = Job::Set {
            name,
            seen: value,
            new,
        };
        self.start(run, job, goal);
    }

    fn start(&mut self, run: Run, job: Job, goal: Goal) {
        let ticket = self.ask(|ticket| Request::Values(Task { ticket, run, job }));
        if let Some(ticket) = ticket {
            self.pending.push(Pending { ticket, goal });
        }
    }

    /// Takes the end of a change. `None` for one that the window has forgotten, or that shows
    /// by itself.
    fn end_task(&mut self, ticket: Ticket, result: Result<(), String>) -> Option<Event> {
        let index = self.pending.iter().position(|own| own.ticket == ticket)?;
        let Pending { goal, .. } = self.pending.remove(index);
        let reason = match (result, goal) {
            (Ok(()), Goal::Keep { edit, .. }) => return Some(Event::Confirmed(edit)),
            (Ok(()), Goal::Field { .. } | Goal::Revert { .. }) => return None,
            (Err(reason), Goal::Field { entry, .. }) => {
                return Some(Event::Refused { entry, reason });
            }
            (Err(reason), Goal::Keep { .. }) => (NotDone::Keep, reason),
            (Err(reason), Goal::Revert { name, .. }) => {
                (NotDone::Revert, format!("{reason}\nNot reverted: {name}"))
            }
        };
        let (what, reason) = reason;
        self.refuse(reason);
        Some(Event::NotDone(what))
    }

    /// Ends every change with the same reason. The thread sends no further answer.
    fn end_tasks(&mut self, reason: &str) -> Vec<Event> {
        let tickets: Vec<Ticket> = self.pending.iter().map(|own| own.ticket).collect();
        let tickets = tickets.into_iter();
        tickets
            .filter_map(|ticket| self.end_task(ticket, Err(reason.to_owned())))
            .collect()
    }
}

impl Link {
    /// Returns why no device answers; `None` for one that does.
    fn barrier(&self) -> Option<&'static str> {
        match self {
            Self::Disconnected(_) => Some(NO_DEVICE),
            Self::Opening { .. } => Some("Connecting to the device"),
            Self::Working { kind, .. } => Some(kind.barrier()),
            Self::Lost { .. } => Some("Link to the device lost"),
            Self::Connected { .. } => None,
        }
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Disconnected(_) => None,
            Self::Opening { port, .. }
            | Self::Connected { port, .. }
            | Self::Working { port, .. }
            | Self::Lost { port, .. } => Some(&port.path),
        }
    }

    fn board(&self) -> Option<&Board> {
        match self {
            Self::Disconnected(_) | Self::Opening { .. } => None,
            Self::Connected { board, .. }
            | Self::Working { board, .. }
            | Self::Lost { board, .. } => Some(board),
        }
    }

    fn worker(&self) -> Option<&Worker> {
        match self {
            Self::Disconnected(_) => None,
            Self::Opening { worker, .. }
            | Self::Connected { worker, .. }
            | Self::Working { worker, .. }
            | Self::Lost { worker, .. } => Some(worker),
        }
    }

    /// Returns whether the files of the device can be others after a message.
    fn is_outdated_by(&self, message: &Message) -> bool {
        match (self, message) {
            (Self::Connected { board, .. }, Message::State { run, reading, .. }) => {
                board.run != *run || board.state().load != reading.state.load
            }
            (_, Message::Working(_) | Message::Lost(_) | Message::Ended(_)) => true,
            _ => false,
        }
    }

    /// Returns the state after a message of the thread.
    fn after(self, message: Message) -> Self {
        let is_outdated = self.is_outdated_by(&message);
        match (self, message) {
            (
                Self::Opening { port, worker }
                | Self::Connected { port, worker, .. }
                | Self::Working { port, worker, .. }
                | Self::Lost { port, worker, .. },
                Message::Connected { run, reading },
            ) => Self::Connected {
                port,
                worker,
                board: Board { run, reading },
                contents: Box::default(),
                refusal: None,
            },
            (
                Self::Opening { .. }
                | Self::Connected { .. }
                | Self::Working { .. }
                | Self::Lost { .. },
                Message::Ended(end),
            ) => Self::Disconnected(Cause::Ended(end)),
            (
                Self::Connected {
                    port,
                    worker,
                    mut contents,
                    ..
                },
                Message::State { path, run, reading },
            ) => {
                // Another load can be one of other files.
                if is_outdated {
                    *contents = Contents::default();
                }
                Self::Connected {
                    port: PortInfo { path, ..port },
                    worker,
                    board: Board { run, reading },
                    contents,
                    refusal: None,
                }
            }
            (
                Self::Working { port, worker, .. } | Self::Lost { port, worker, .. },
                Message::State { path, run, reading },
            ) => Self::Connected {
                port: PortInfo { path, ..port },
                worker,
                board: Board { run, reading },
                contents: Box::default(),
                refusal: None,
            },
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    ..
                }
                | Self::Lost {
                    port,
                    worker,
                    board,
                    ..
                },
                Message::Working(kind),
            ) => Self::Working {
                kind,
                port,
                worker,
                board,
            },
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    mut contents,
                    refusal,
                },
                Message::Answer(Answer::Name(name)),
            ) => {
                contents.name = BoardName::Read(name);
                Self::Connected {
                    port,
                    worker,
                    board,
                    contents,
                    refusal,
                }
            }
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    contents,
                    ..
                },
                Message::Refused(reason),
            ) => Self::Connected {
                port,
                worker,
                board,
                contents,
                refusal: Some(reason),
            },
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    mut contents,
                    refusal,
                },
                Message::Answer(Answer::Digest { path, digest }),
            ) => {
                let file = digest.map_or_else(DeviceFile::Unreadable, DeviceFile::Read);
                contents.digests.insert(path.to_string(), file);
                Self::Connected {
                    port,
                    worker,
                    board,
                    contents,
                    refusal,
                }
            }
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    ..
                }
                | Self::Working {
                    port,
                    worker,
                    board,
                    ..
                }
                | Self::Lost {
                    port,
                    worker,
                    board,
                    ..
                },
                Message::Lost(error),
            ) => Self::Lost {
                port,
                worker,
                board,
                error,
            },
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    mut contents,
                    refusal,
                },
                Message::Answer(Answer::Listing {
                    ticket,
                    folder,
                    entries,
                }),
            ) => {
                contents.folders.take(&folder, ticket, entries);
                Self::Connected {
                    port,
                    worker,
                    board,
                    contents,
                    refusal,
                }
            }
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    mut contents,
                    refusal,
                },
                Message::Parameters(parameters),
            ) => {
                contents.values.parameters = parameters;
                Self::Connected {
                    port,
                    worker,
                    board,
                    contents,
                    refusal,
                }
            }
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    mut contents,
                    refusal,
                },
                Message::Answer(Answer::Running { ticket, running }),
            ) => {
                contents.values.take(ticket, running);
                Self::Connected {
                    port,
                    worker,
                    board,
                    contents,
                    refusal,
                }
            }
            // The thread sends no state, answer or loss before the device is known, and no
            // answer or refusal while it is lost.
            (link, _) => link,
        }
    }
}

impl Board {
    fn state(&self) -> &State {
        &self.reading.state
    }

    /// Returns the age of the state when it is not fresh.
    fn age(&self) -> Option<Duration> {
        Some(self.reading.at.elapsed()).filter(|age| *age >= FRESH)
    }
}
