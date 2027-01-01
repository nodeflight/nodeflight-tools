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

//! Thread that owns the port of a device and does everything on it, one action after
//! another.

mod capture;
mod plot;

use std::collections::{BTreeSet, VecDeque};
use std::convert::Infallible;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use nf_core::catalog::read_board;
use nf_core::digest::Digest;
use nf_core::netlist::SourceFile;
use nf_device::build::Build;
use nf_device::cancel::{Cancel, Interruptible};
use nf_device::connect::{ConnectError, Connector, PortInfo, close};
use nf_device::deploy::{Changed, Event as DeployEvent};
use nf_device::failure::{Failure, is_silent};
use nf_device::live::{Event, LiveError, LiveValues};
use nf_device::parameters::{self, Parameters, PartialParameters, SetError, WriteError};
use nf_device::partial::{PartialFile, Progress};
use nf_device::port::PortIdentity;
use nf_device::restart::{Restarted, Unrestarted, restart_seen};
use nf_device::running::{PartialConfiguration, RunningConfiguration};
use nf_device::state::State;
use nfcp::client::{FileRead, Logged, UptimeSample};
use nfcp::file::{Close, DevicePath, Entry, EntryName, List};
use nfcp::monitor::Source;
use nfcp::param::{ParameterName, Value};
use nfcp::state::{ChipId, LoadStatus};
use nfcp::{Client, Clock, Error, Session, Transport};

use super::content::Content;
use super::deploy::{self, Errand, Fault, Looked, Seen, Unstarted};
use super::files::Folder;
use super::job::{Assignment, Kind};
use super::log::{self, Gap};
use super::update::{self, Aftermath};
use crate::host::Wake;
use capture::Capture;
use plot::Plot;

pub use capture::{Abort, Captured, Wanted as WantedCapture};
pub use plot::{News, Plotted};

/// Time between two readings of the state.
pub const INTERVAL: Duration = Duration::from_secs(1);
/// Time between two attempts to reach a device whose link is lost.
const RETRY: Duration = Duration::from_secs(1);
/// Longest wait on the port before the thread looks for requests and for its end.
const SLICE: Duration = Duration::from_millis(50);
/// Longest wait of the program for the end of the thread: the 300 ms in which an
/// [`Interruptible`] ends the session, with some time for the port. An operation of the system
/// that takes longer ends with the program.
const LAST_WAIT: Duration = Duration::from_millis(600);

/// Time between two messages about the progress of a file.
const PROGRESS: Duration = Duration::from_millis(100);
const READ_LOOK: &str = "[file error]: Read ended by look before deployment";
/// Largest file that the thread reads for the window, in bytes.
pub const LARGEST: u32 = 16 * 1024 * 1024;

/// Metadata of the board in the firmware image.
const BOARD: &str = "/int/board.nfboard";

/// Number of a request, which its answers have as well. The window can have asked for the same
/// thing again in the meantime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket(pub u64);

/// Work of the thread for the window. Each one except [`Request::Cancel`],
/// [`Request::Show`], [`Request::Plot`], [`Request::Capture`], [`Request::EndCapture`] and
/// [`Request::Job`] has its [`Answer`].
/// Only a [`Job::Set`], a job and an [`Errand::Restart`] change the device.
#[derive(Debug)]
pub enum Request {
    /// Reads a file of the device for its digest.
    Digest(DevicePath),
    /// Reads the name of the board.
    Name,
    List {
        ticket: Ticket,
        folder: Folder,
    },
    /// Reads a file for the window, in place of the one that is read now.
    Read {
        ticket: Ticket,
        path: DevicePath,
    },
    /// Ends the last [`Request::Read`], which has no further answer.
    Cancel,
    /// Reads the configuration that the device runs. `deployed` is the build that it has
    /// started with, if the window has it.
    Running {
        ticket: Ticket,
        deployed: Option<Arc<Build>>,
    },
    Values(Task),
    /// Reads the present values of these sources from now on, in place of the last ones. The
    /// thread sends [`Message::Live`].
    Show(Sought),
    /// Streams these signals from now on, in place of the last ones. `None` ends the stream. The
    /// thread sends [`Message::Plot`].
    Plot(Option<Plotted>),
    /// Reads samples for an AI client. The thread sends [`Message::Captured`]. The start of a
    /// plot ends the read.
    Capture(WantedCapture),
    /// Ends the read for a client, if it still runs.
    EndCapture,
    Errand(Errand),
    /// Gives up the port for a job, and looks for the device again after it. The job has its own
    /// way for reports. A deployment that comes while there is no session ends without a start.
    Job(Assignment),
}

/// Sources whose present values the window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sought {
    /// Any other run shows nothing: its sources can be other ones with the same names.
    pub run: Run,
    /// None ends the values.
    pub sources: Vec<Source>,
}

/// Start of a device, which its values belong to. The thread alone counts: it refuses the
/// work for any other run than its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// `None` on a target without a chip.
    pub chip: Option<ChipId>,
    /// Restarts since the connection.
    pub restarts: usize,
    /// Number of times that the link was lost or given to a job.
    pub losses: usize,
}

impl Run {
    /// Returns why a value that the user has seen in an earlier run says nothing about this
    /// one; `None` for the same run.
    pub fn change_since(&self, earlier: &Self) -> Option<&'static str> {
        Some(match self.change(earlier)? {
            Change::Chip => "[device error]: Other device since display of value",
            Change::Interrupted => "[device error]: Connection interrupted since display of value",
            Change::Restarted => "[device error]: Device restarted since display of value",
        })
    }

    /// Returns the difference from an earlier run; `None` for the same one.
    pub fn change(&self, earlier: &Self) -> Option<Change> {
        if self.chip != earlier.chip {
            Some(Change::Chip)
        } else if self.losses != earlier.losses {
            Some(Change::Interrupted)
        } else if self.restarts != earlier.restarts {
            Some(Change::Restarted)
        } else {
            None
        }
    }
}

/// First difference between two runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Chip,
    /// The link was lost, or a job had the port.
    Interrupted,
    Restarted,
}

impl Change {
    /// Returns why an errand of the earlier run is not done.
    fn since_request(self) -> &'static str {
        match self {
            Self::Chip => "[device error]: Other device since request",
            Self::Interrupted => "[device error]: Connection interrupted since request",
            Self::Restarted => "[device error]: Device restarted since request",
        }
    }
}

/// Work on the values of the params of a device. It fails on another start of the device.
#[derive(Debug)]
pub struct Task {
    pub ticket: Ticket,
    pub run: Run,
    pub job: Job,
}

#[derive(Debug)]
pub enum Job {
    /// Writes a value in place of the one that the user has seen.
    Set {
        name: ParameterName,
        seen: Value,
        new: Value,
    },
    /// Finds out whether the device still has the values that the user has seen.
    Check(VecDeque<(ParameterName, Value)>),
}

/// What is known of the params of a device.
#[derive(Debug, Clone, Default)]
pub enum DeviceParameters {
    /// The thread reads them, or waits for the end of the load.
    #[default]
    Unknown,
    /// The device does not give them.
    Refused(String),
    Known(Arc<Parameters>),
}

/// Reason why the configuration of a device is not known.
#[derive(Debug)]
pub enum Unread {
    /// The session has ended during the read.
    Interrupted,
    /// Lines with the reason.
    Failed(Vec<String>),
}

/// Result of a [`Request`], or a part of it.
#[derive(Debug)]
pub enum Answer {
    /// Entries of a directory in the order of their names.
    Listing {
        ticket: Ticket,
        folder: Folder,
        entries: Result<Vec<Entry>, String>,
    },
    /// Bytes of a file that the thread has so far, and its size.
    Progress {
        ticket: Ticket,
        read: u32,
        size: u32,
    },
    /// The last answer for a file.
    Content {
        ticket: Ticket,
        content: Result<Content, String>,
    },
    /// Digest of the content, or the refusal of the device.
    Digest {
        path: DevicePath,
        digest: Result<Digest, String>,
    },
    /// Name of the board; `None` without a valid file for it.
    Name(Option<String>),
    Running {
        ticket: Ticket,
        running: Result<Arc<RunningConfiguration>, Unread>,
    },
    /// End of a [`Task`]. The reason of a failure can have values of the device.
    Values {
        ticket: Ticket,
        result: Result<(), String>,
    },
    /// End of an [`Errand::Look`]. A failure has its lines.
    Looked {
        ticket: Ticket,
        result: Result<Looked, Vec<String>>,
    },
    /// End of an [`Errand::Restart`], with the one of the load.
    Restarted {
        ticket: Ticket,
        result: Result<LoadStatus, Fault>,
    },
}

/// What the thread tells the window.
#[derive(Debug)]
pub enum Message {
    /// The device answers for the first time.
    Connected {
        run: Run,
        reading: Reading,
    },
    /// The same device again, also after a lost link and then possibly at another path.
    State {
        path: PathBuf,
        run: Run,
        reading: Reading,
    },
    /// The device answers, and refuses to give its state.
    Refused(String),
    Answer(Answer),
    /// Params of the device, in place of the last ones.
    Parameters(DeviceParameters),
    /// Log of the device since the last message of this kind, in the order of its arrival.
    Log(Vec<log::Entry>),
    /// News of the sources of a [`Request::Show`], or the reason for no values. The same
    /// reason comes once until there are values again.
    Live {
        run: Run,
        at: Instant,
        news: Result<Vec<Event>, String>,
    },
    /// News of the signals of a [`Request::Plot`], or the reason for no samples. The same reason
    /// comes once until there are samples again.
    Plot {
        ticket: Ticket,
        news: Result<News, String>,
    },
    /// End of a [`Request::Capture`].
    Captured {
        ticket: Ticket,
        result: Result<Captured, Abort>,
    },
    /// A job of this kind has the port. The thread looks for the device after it.
    Working(Kind),
    /// The device is out of reach. The thread tries again.
    Lost(String),
    /// The last message: the thread ends.
    Ended(End),
}

/// State of a device with the time at which it was read.
#[derive(Debug, Clone)]
pub struct Reading {
    pub state: Box<State>,
    pub at: Instant,
}

/// Reason why a connection ends by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The port does not open, or the device at it refuses the connection.
    Failed(String),
    /// Nothing answers at the port.
    Silent {
        error: String,
        /// Paths of the other ports of the same USB device.
        others: Vec<PathBuf>,
    },
    /// The port leads to another chip than before.
    OtherChip {
        path: PathBuf,
        expected: Option<ChipId>,
        found: Option<ChipId>,
    },
    /// An update has not brought the device back from its boot loader.
    BootLoader,
}

/// Access to the devices of the host. Every [`Connector`] that threads can share gives it.
pub trait DeviceAccess: Send + Sync {
    /// Returns the ports of the host. Opens none of them.
    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError>;

    /// Serves the device at a port until the connection ends. The device of a USB port with a
    /// serial number can come back at another path.
    fn serve(&self, port: &PortInfo, line: Line);

    /// Does a job of the window for updates without a connection.
    fn work(&self, assignment: update::Assignment);
}

impl<C: Connector + Send + Sync> DeviceAccess for C {
    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        Connector::ports(self)
    }

    fn serve(&self, port: &PortInfo, line: Line) {
        let Line {
            requests,
            outbox,
            cancel,
        } = line;
        let clock = self.clock();
        let mut server = Server {
            start: clock.now(),
            patience: Rc::new(Patience { clock, cancel }),
            port: port.clone(),
            requests,
            outbox,
            known: None,
            held: Some(Held::First),
            waiting: VecDeque::new(),
            sought: None,
            plotted: None,
            capture: None,
            restarts: 0,
            losses: 0,
        };
        if let Some(end) = server.run(self) {
            server.outbox.send(Message::Ended(end));
        }
    }

    fn work(&self, assignment: update::Assignment) {
        assignment.run(self);
    }
}

/// Does a job of the window for updates in a thread of its own, once the last thread has left
/// its port.
pub fn work(
    access: Arc<dyn DeviceAccess>,
    assignment: update::Assignment,
    last: Option<Leaving>,
) -> Leaving {
    let (done, end) = channel();
    let connections = last.as_ref().map(Leaving::connections).unwrap_or_default();
    thread::spawn(move || {
        let _done: Sender<Infallible> = done;
        last.into_iter().for_each(Leaving::wait);
        access.work(assignment);
    });
    Leaving { end, connections }
}

/// Side of the thread in a connection.
pub struct Line {
    requests: Receiver<Request>,
    outbox: Outbox,
    cancel: Cancel,
}

struct Outbox {
    messages: Sender<Message>,
    wake: Wake,
}

impl Outbox {
    fn send(&self, message: Message) {
        // The window can have ended the connection.
        if self.messages.send(message).is_ok() {
            (self.wake)();
        }
    }
}

/// Side of the window in a connection. The thread ends soon after this value.
pub struct Worker {
    requests: Sender<Request>,
    messages: Receiver<Message>,
    done: Leaving,
    hold: Hold,
}

/// Lets the connection go on for as long as it lives.
struct Hold(Cancel);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// Thread whose connection has ended, and which can still have the port.
pub struct Leaving {
    end: Receiver<Infallible>,
    /// Connections of the thread and of those that it waits for.
    connections: Vec<Cancel>,
}

impl Leaving {
    /// Waits for the end of the thread.
    fn wait(self) {
        // Fails once the thread has ended.
        let _ = self.end.recv();
    }

    /// Returns the connections that a deployment still needs to rename its files.
    fn connections(&self) -> Vec<Cancel> {
        let open = self.connections.iter().filter(|own| !own.is_ended());
        open.cloned().collect()
    }

    /// Waits a moment for the end of the thread, which ends its session on the device. Waits
    /// for the last rename of a deployment before that: the device would load old and new files
    /// together. A device that does not answer ends the renames after some seconds.
    pub fn finish(self) {
        let is_over = |ended| !matches!(ended, Err(RecvTimeoutError::Timeout));
        while !self.connections().is_empty() {
            if is_over(self.end.recv_timeout(SLICE)) {
                return;
            }
        }
        let _ = self.end.recv_timeout(LAST_WAIT);
    }
}

impl Worker {
    /// Starts a thread that opens the port. A port is exclusive, so the thread waits for the
    /// one that can still have it.
    pub fn start(
        access: Arc<dyn DeviceAccess>,
        port: PortInfo,
        last: Option<Leaving>,
        wake: Wake,
    ) -> Self {
        let (requests, waiting) = channel();
        let (sender, messages) = channel();
        let (done, end) = channel();
        let cancel = Cancel::new();
        let mut connections = last.as_ref().map(Leaving::connections).unwrap_or_default();
        connections.push(cancel.clone());
        let line = Line {
            requests: waiting,
            outbox: Outbox {
                messages: sender,
                wake,
            },
            cancel: cancel.clone(),
        };
        thread::spawn(move || {
            let _done: Sender<Infallible> = done;
            last.into_iter().for_each(Leaving::wait);
            access.serve(&port, line);
        });
        Self {
            requests,
            messages,
            done: Leaving { end, connections },
            hold: Hold(cancel),
        }
    }

    /// Asks for some work. The answer comes as a message, unless the link is lost before.
    pub fn ask(&self, request: Request) {
        // A thread that has ended has told so.
        let _ = self.requests.send(request);
    }

    /// Returns the state of the connection, for a job that the thread does in its place.
    pub fn cancel(&self) -> Cancel {
        self.hold.0.clone()
    }

    /// Returns the next message.
    pub fn next(&self) -> Option<Message> {
        self.messages.try_recv().ok()
    }

    /// Ends the connection. A request to the device that runs is given up, except for the
    /// renames of a deployment.
    pub fn end(self) -> Leaving {
        self.done
    }
}

/// Bounds the waits of the thread once the window has ended the connection.
struct Patience<K> {
    clock: K,
    cancel: Cancel,
}

impl<K: Clock> Patience<K> {
    fn is_ended(&self) -> bool {
        self.cancel.is_ended()
    }

    /// Waits. Returns whether the connection goes on.
    fn rest(&self, duration: Duration) -> bool {
        let end = self.clock.now() + duration;
        while !self.is_ended() {
            let rest = end.saturating_sub(self.clock.now());
            if rest.is_zero() {
                return true;
            }
            self.clock.sleep(rest.min(SLICE));
        }
        false
    }
}

/// Clock of every client of a connection. The uptimes of a device tell of a restart only with
/// the time of one clock.
impl<K: Clock> Clock for &Patience<K> {
    fn now(&self) -> Duration {
        self.clock.now()
    }

    fn sleep(&self, duration: Duration) {
        self.clock.sleep(duration);
    }
}

/// Clock of a [`Patience`] that a value can own.
struct SharedClock<K>(Rc<Patience<K>>);

impl<K> Clone for SharedClock<K> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<K: Clock> Clock for SharedClock<K> {
    fn now(&self) -> Duration {
        self.0.clock.now()
    }

    fn sleep(&self, duration: Duration) {
        self.0.clock.sleep(duration);
    }
}

/// Device of the connection.
struct Known {
    chip: Option<ChipId>,
    start: Start,
}

/// What tells whether the device has restarted since.
#[derive(Clone, Copy)]
enum Start {
    Sampled(UptimeSample),
    /// The device has started before this time. The log has its restart.
    Before(Duration),
}

impl Start {
    fn is_before_restart(&self, now: &Uptime) -> bool {
        match self {
            Self::Sampled(sample) => sample.is_before_restart(&now.sample),
            Self::Before(time) => now.least < now.at.saturating_sub(*time),
        }
    }
}

/// Uptime at a reading of the state.
struct Uptime {
    sample: UptimeSample,
    /// Time of the clock after the sample.
    at: Duration,
    /// Uptime at that time or a little later.
    least: Duration,
}

/// End of the work in a session.
enum Break {
    Error(Error),
    OtherChip(End),
    Job(Assignment),
}

/// Why the thread leaves a session on a chip.
enum Halt {
    Error(Error),
    /// The thread has restarted the device, and has told so.
    Restarted,
    /// A job needs the port.
    Job(Assignment),
}

impl From<Error> for Halt {
    fn from(error: Error) -> Self {
        Self::Error(error)
    }
}

/// What follows a session.
enum Next {
    /// The connection is over: the user has ended it, or for this reason.
    End(Option<End>),
    Reconnect,
    /// The port is closed, and this job comes before the next session.
    Job(Assignment),
}

/// Reason why an attempt has no session.
enum Miss {
    Failed(String),
    /// The port opens, and nothing answers there.
    Silent(String),
}

/// Why the thread holds the lines of a session back. The first state tells whether the device
/// is the same one, and whether it has restarted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// The session is the first one of the connection.
    First,
    /// The link was lost.
    Lost,
    /// The device has begun a new session on the same link.
    Renewed,
}

/// Requests of the window whose work takes several requests to the device. The thread does one
/// of these at a time, and what else is due between them.
#[derive(Default)]
struct Work {
    tasks: VecDeque<Task>,
    errands: VecDeque<Errand>,
    values: Values,
    listings: VecDeque<Listing>,
    /// File for the user, which waits for the end of a file of `background`.
    next: Option<(Ticket, DevicePath)>,
    transfer: Option<Transfer>,
    /// Goes on while there is no transfer.
    background: Option<Background>,
}

/// What the thread takes from a file for the window itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Digest,
    /// Name of the board, from [`BOARD`].
    Name,
}

/// Read for the window itself.
enum Background {
    File(PartialFile, Purpose),
    Running {
        ticket: Ticket,
        /// For another begin of the read.
        deployed: Option<Arc<Build>>,
        partial: PartialConfiguration<Arc<Build>>,
    },
}

impl Background {
    fn has_open_file(&self) -> bool {
        match self {
            Self::File(file, _) => file.is_open(),
            Self::Running { partial, .. } => partial.has_open_file(),
        }
    }

    /// Returns the read from its begin.
    fn again(self) -> Waiting {
        match self {
            Self::File(file, purpose) => Waiting::File(file.path().clone(), purpose),
            Self::Running {
                ticket, deployed, ..
            } => Waiting::Running { ticket, deployed },
        }
    }
}

/// Params of the device in a session.
#[derive(Default)]
struct Values {
    /// Last complete read, with the writes since.
    told: DeviceParameters,
    /// Read that takes the place of the last one.
    next: Option<PartialParameters>,
}

/// Live values in a session.
struct Live<K> {
    /// Reason for no values that the window has.
    told: Option<String>,
    stage: Stage<K>,
}

enum Stage<K> {
    /// No complete load of the session is known.
    Unloaded,
    Ready,
    Running(Box<LiveValues<SharedClock<K>>>),
    /// The device has refused a request. Another attempt follows the next state.
    Failed,
    /// The configuration has no monitor, which only another load changes.
    Impossible,
}

/// Read for the window itself that has not begun.
enum Waiting {
    File(DevicePath, Purpose),
    Running {
        ticket: Ticket,
        deployed: Option<Arc<Build>>,
    },
}

/// Why a [`Task`] has ended without success.
struct Rejection {
    text: String,
    /// Error when it ends the session.
    end: Option<Error>,
}

/// Directory whose entries arrive one by one.
struct Listing {
    ticket: Ticket,
    folder: Folder,
    entries: Vec<Entry>,
}

/// File that is open on the device.
struct Transfer {
    ticket: Ticket,
    file: FileRead,
    data: Vec<u8>,
    /// Time of the last message about the progress.
    told: Duration,
}

/// The thread in its connection.
struct Server<K> {
    /// Time of the clock from which the times of the log count.
    start: Duration,
    patience: Rc<Patience<K>>,
    /// Port at which the device was last.
    port: PortInfo,
    requests: Receiver<Request>,
    outbox: Outbox,
    /// `None` until the first state.
    known: Option<Known>,
    /// `None` while the window gets each line of the log.
    held: Option<Held>,
    /// Reads that wait for the end of another one. A new session interrupts a read.
    waiting: VecDeque<Waiting>,
    /// Sources of the window, never empty. They outlive a session.
    sought: Option<Sought>,
    /// Signals of the plot of the window. They outlive a session.
    plotted: Option<Plotted>,
    /// Read for an AI client, which ends with the session.
    capture: Option<Capture<K>>,
    /// Restarts of the device since the connection.
    restarts: usize,
    losses: usize,
}

impl<K: Clock> Server<K> {
    /// Works until the connection ends. Returns the reason, unless the user has ended it.
    fn run<C: Connector<Clock = K>>(&mut self, connector: &C) -> Option<End> {
        if self.patience.is_ended() {
            return None;
        }
        let chosen = self.port.path.clone();
        let mut next = match self.attempt(connector, chosen) {
            Ok(next) => next,
            Err(_) if self.patience.is_ended() => return None,
            Err(Miss::Failed(error)) => return Some(End::Failed(error)),
            Err(Miss::Silent(error)) => {
                let others = self.others(connector);
                return Some(End::Silent { error, others });
            }
        };
        // The same text comes again with each attempt.
        let mut last: Option<String> = None;
        loop {
            let found = match next {
                Next::End(end) => return end,
                Next::Reconnect => {
                    if !self.patience.rest(RETRY) {
                        return None;
                    }
                    match self.next_job() {
                        Some(assignment) => Ok(Next::Job(assignment)),
                        None => self.search(connector),
                    }
                }
                Next::Job(assignment) => {
                    last = None;
                    let answered = match self.work(connector, assignment) {
                        Ok(answered) => answered,
                        Err(end) => return Some(end),
                    };
                    // Another firmware can give the device another path.
                    match answered.map(|path| self.attempt(connector, path)) {
                        Some(Ok(next)) => Ok(next),
                        _ if self.patience.is_ended() => return None,
                        None | Some(Err(_)) => self.search(connector),
                    }
                }
            };
            next = match found {
                Ok(next) => {
                    last = None;
                    next
                }
                Err(_) if self.patience.is_ended() => return None,
                Err(error) => {
                    if last.as_ref() != Some(&error) {
                        self.outbox.send(Message::Lost(error.clone()));
                        last = Some(error);
                    }
                    Next::Reconnect
                }
            };
        }
    }

    /// Takes the update that the window has given while there is no session. The window asks for
    /// everything else again when the device is back. A deployment ends here: it must not start
    /// at a later time, at which nobody expects it.
    fn next_job(&self) -> Option<Assignment> {
        self.requests.try_iter().find_map(|request| match request {
            Request::Job(update @ Assignment::Update(_)) => Some(update),
            other => {
                self.refuse(other);
                None
            }
        })
    }

    /// Ends a request that no session gets. The window learns of the ends that it cannot tell by
    /// itself: whether a restart was requested, and that a job has not begun.
    fn refuse(&self, request: Request) {
        match request {
            Request::Errand(errand) => {
                let answer = errand.refuse(Change::Interrupted.since_request());
                self.outbox.send(Message::Answer(answer));
            }
            Request::Capture(wanted) => self.refuse_capture(&wanted, Abort::LinkLost),
            // An assignment reports its end by itself.
            request => drop(request),
        }
    }

    /// Does a job while the port is closed. Returns the port at which the device has answered
    /// after it, or the end of the connection.
    fn work<C: Connector>(
        &mut self,
        connector: &C,
        assignment: Assignment,
    ) -> Result<Option<PathBuf>, End> {
        let kind = assignment.kind();
        self.lose(Gap::Job(kind));
        self.outbox.send(Message::Working(kind));
        let aftermath = match assignment {
            Assignment::Update(assignment) => assignment.run(connector),
            Assignment::Deployment(assignment) => {
                let path = self.port.path.clone();
                let clock = SharedClock(self.patience.clone());
                assignment.run(connector, &path, clock, |event| {
                    if let DeployEvent::RestartLog(lines) = event {
                        self.note_restart(lines.clone());
                    }
                });
                Aftermath::Search
            }
        };
        match aftermath {
            Aftermath::Search => Ok(None),
            Aftermath::Answered(path) => Ok(Some(path)),
            Aftermath::BootLoader => Err(End::BootLoader),
        }
    }

    /// Forgets the session, whose requests the window makes again when the device is back.
    fn lose(&mut self, gap: Gap) {
        self.waiting.clear();
        self.sought = None;
        self.plotted = None;
        self.requests
            .try_iter()
            .for_each(|request| self.refuse(request));
        // A session that ends before its first state was no return of the device.
        if self.held.replace(Held::Lost).is_none() || matches!(gap, Gap::Job(_)) {
            self.tell_log(&[gap], Vec::new());
        }
        self.losses += 1;
    }

    /// Returns the paths of the other ports of the USB device.
    fn others<C: Connector>(&self, connector: &C) -> Vec<PathBuf> {
        if self.port.usb_serial().is_none() {
            return Vec::new();
        }
        // Without a list, the error of the port stands alone.
        let ports = connector.ports().unwrap_or_default().into_iter();
        let others = ports.filter(|port| port.is_sibling(&self.port));
        others.map(|port| port.path).collect()
    }

    /// Looks once for the device whose link is lost. Returns the error of its first port when no
    /// port has a session.
    fn search<C: Connector<Clock = K>>(&mut self, connector: &C) -> Result<Next, String> {
        // The system gives a device that comes back any free path, and its old one to another
        // device.
        let paths = PortIdentity::of(&self.port).paths(connector);
        let paths = paths.map_err(|error| error.to_string())?;
        let mut errors = Vec::new();
        for path in paths {
            match self.attempt(connector, path) {
                Ok(next) => return Ok(next),
                Err(Miss::Failed(error) | Miss::Silent(error)) => errors.push(error),
            }
            if self.patience.is_ended() {
                break;
            }
        }
        Err(errors.swap_remove(0))
    }

    /// Opens a port and works in a session there. Fails without a session.
    ///
    /// The port is closed on return: the system gives the path of a port that is still open to
    /// no device that comes back.
    fn attempt<C: Connector<Clock = K>>(
        &mut self,
        connector: &C,
        path: PathBuf,
    ) -> Result<Next, Miss> {
        let port = connector.open(&path);
        let port = port.map_err(|error| Miss::Failed(error.to_string()))?;
        let clock = SharedClock(self.patience.clone());
        let port = Interruptible::new(port, clock, self.patience.cancel.clone());
        let patience = self.patience.clone();
        let mut client = Client::new(port, &*patience);
        let session = client.open().map_err(|error| match error {
            Error::NoReply { .. } => Miss::Silent(error.to_string()),
            error => Miss::Failed(error.to_string()),
        })?;
        self.port.path = path;
        Ok(self.talk(session))
    }

    /// Works in a session until it breaks, and ends it on a device that answers.
    fn talk<T: Transport, C: Clock>(&mut self, mut session: Session<'_, T, C>) -> Next {
        let Err(reason) = self.converse(&mut session);
        if self.patience.is_ended() {
            // The port has given up a request for the end of the connection, and gives the
            // farewell a short time.
            let _ = session.close();
            return Next::End(None);
        }
        match reason {
            Break::Error(error) => {
                self.pass_log(&mut session);
                let next = self.broken(&error);
                close(session, Some(&error));
                next
            }
            Break::OtherChip(end) => {
                close(session, None);
                Next::End(Some(end))
            }
            Break::Job(assignment) => {
                self.pass_log(&mut session);
                close(session, None);
                Next::Job(assignment)
            }
        }
    }

    /// Tells about an error that ends a session.
    fn broken(&mut self, error: &Error) -> Next {
        if self.patience.is_ended() {
            return Next::End(None);
        }
        let text = error.to_string();
        if self.known.is_none() {
            return Next::End(Some(End::Failed(text)));
        }
        self.lose(Gap::Lost);
        self.outbox.send(Message::Lost(text));
        Next::Reconnect
    }

    /// Reads the state again and again, and does what the window asks for.
    fn converse<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<Infallible, Break> {
        loop {
            // The device behind the port can be another one after each start of a session.
            let chip = match session.chip_id() {
                Err(Error::SessionRestarted) => {
                    self.renewed(session);
                    continue;
                }
                chip => chip.map_err(Break::Error)?,
            };
            if let Some(known) = &self.known
                && known.chip != chip
            {
                return Err(Break::OtherChip(End::OtherChip {
                    path: self.port.path.clone(),
                    expected: known.chip.clone(),
                    found: chip,
                }));
            }
            match self.watch(session, &chip) {
                Err(Halt::Error(Error::SessionRestarted)) => self.renewed(session),
                Err(Halt::Error(error)) => return Err(Break::Error(error)),
                Err(Halt::Restarted) => {}
                Err(Halt::Job(assignment)) => return Err(Break::Job(assignment)),
            }
        }
    }

    /// Takes note that the device has begun a new session.
    fn renewed<T: Transport, C: Clock>(&mut self, session: &mut Session<'_, T, C>) {
        if self.held.is_none() {
            let lines = session.take_ended_logs();
            self.tell_log(&[], lines);
            self.held = Some(Held::Renewed);
        }
    }

    /// Serves a chip until the session restarts or fails.
    fn watch<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        chip: &Option<ChipId>,
    ) -> Result<Infallible, Halt> {
        let mut work = Work::default();
        let mut live = Live {
            told: None,
            stage: Stage::Unloaded,
        };
        let mut plot = Plot::default();
        let mut result = self.serve(session, chip, &mut work, &mut live, &mut plot);
        if let Err(halt) = &result {
            self.lose_capture(match halt {
                Halt::Error(Error::SessionRestarted) | Halt::Restarted => Abort::Restart,
                Halt::Error(_) => Abort::LinkLost,
                // The session closes before the job, which ends the stream as well.
                Halt::Job(assignment) => Abort::Job(assignment.kind()),
            });
        }
        if let Err(Halt::Job(assignment)) = result {
            let ended = end_streams(session, &mut live, &mut plot);
            result = Err(match (assignment, ended) {
                // The device that comes back can be in another state.
                (Assignment::Deployment(assignment), Err(error)) => {
                    assignment.refuse(match error {
                        Error::SessionRestarted => Unstarted::Restarted,
                        _ => Unstarted::Link,
                    });
                    Halt::Error(error)
                }
                // The end of the session ends the streams as well.
                (assignment, _) => Halt::Job(assignment),
            });
        }
        if let Err(halt) = &result {
            // The open file is gone with the session.
            match work.background.take() {
                Some(Background::File(file, purpose)) => {
                    let path = file.path().clone();
                    self.waiting.push_front(Waiting::File(path, purpose));
                }
                Some(Background::Running { ticket, .. }) => {
                    let running = Err(Unread::Interrupted);
                    let answer = Answer::Running { ticket, running };
                    self.outbox.send(Message::Answer(answer));
                }
                None => {}
            }
            work.fail(
                &self.outbox,
                &match halt {
                    Halt::Error(error) => error.to_string(),
                    Halt::Restarted => "[device error]: Request ended by restart".to_owned(),
                    Halt::Job(assignment) => {
                        let job = assignment.kind().name();
                        format!("[device error]: Request ended by {job}")
                    }
                },
            );
        }
        result
    }

    /// Reads the state again and again, and does the work of the window in between.
    fn serve<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        chip: &Option<ChipId>,
        work: &mut Work,
        live: &mut Live<K>,
        plot: &mut Plot<K>,
    ) -> Result<Infallible, Halt> {
        let mut last_refusal = None;
        loop {
            match read(session, &self.patience) {
                Ok((uptime, reading)) => {
                    last_refusal = None;
                    let known = self.known.replace(Known {
                        chip: chip.clone(),
                        start: Start::Sampled(uptime.sample),
                    });
                    let has_restarted = known
                        .as_ref()
                        .is_some_and(|known| known.start.is_before_restart(&uptime));
                    self.restarts += usize::from(has_restarted);
                    self.release_log(session, has_restarted);
                    let is_loading = reading.state.load == LoadStatus::Loading;
                    let is_complete = reading.state.load == LoadStatus::Complete;
                    let run = self.run_of(chip);
                    self.outbox.send(match known {
                        None => Message::Connected { run, reading },
                        Some(_) => Message::State {
                            path: self.port.path.clone(),
                            run,
                            reading,
                        },
                    });
                    self.follow_values(session, &mut work.values, is_loading)?;
                    if has_restarted {
                        // The stream has ended with the start.
                        *live = Live {
                            told: None,
                            stage: Stage::Unloaded,
                        };
                        *plot = Plot::default();
                        self.lose_capture(Abort::Restart);
                    } else if !is_complete {
                        self.end_capture(session, Abort::Load)?;
                    }
                    live.follow_load(session, is_complete)?;
                    plot.follow_load(session, is_complete)?;
                }
                Err(error) if self.known.is_none() || ends_session(&error) => {
                    return Err(error.into());
                }
                Err(error) => {
                    self.release_log(session, false);
                    let refusal = error.to_string();
                    if last_refusal.as_ref() != Some(&refusal) {
                        self.outbox.send(Message::Refused(refusal.clone()));
                        last_refusal = Some(refusal);
                    }
                }
            }
            self.pause(session, chip, work, live, plot)?;
        }
    }

    /// Returns the present run of a chip.
    fn run_of(&self, chip: &Option<ChipId>) -> Run {
        Run {
            chip: chip.clone(),
            restarts: self.restarts,
            losses: self.losses,
        }
    }

    /// Works until the next reading is due, and keeps the session alive.
    fn pause<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        chip: &Option<ChipId>,
        work: &mut Work,
        live: &mut Live<K>,
        plot: &mut Plot<K>,
    ) -> Result<(), Halt> {
        let end = self.patience.clock.now() + INTERVAL;
        loop {
            self.accept(session, work)?;
            // A look has to see the writes of the user from before it.
            if work.tasks.is_empty()
                && let Some(errand) = work.errands.pop_front()
            {
                self.run_errand(session, chip, errand, work, live, plot)?;
            }
            let is_busy = self.step(session, work)?;
            self.pass_log(session);
            let rest = end.saturating_sub(self.patience.clock.now());
            if rest.is_zero() {
                return Ok(());
            }
            let wait = if is_busy {
                Duration::ZERO
            } else {
                rest.min(SLICE)
            };
            // A start of a stream takes several requests, which would delay the next write.
            let has_waited =
                work.tasks.is_empty() && self.show_streams(session, chip, live, plot, wait)?;
            if !has_waited && !is_busy {
                session.pause(wait)?;
            }
            self.pass_log(session);
        }
    }

    /// Reads the samples of the plot and of a client and the present values until `timeout`, or
    /// ends them. Returns `false` without a complete wait when there is nothing to read.
    fn show_streams<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        chip: &Option<ChipId>,
        live: &mut Live<K>,
        plot: &mut Plot<K>,
        timeout: Duration,
    ) -> Result<bool, Error> {
        // The session keeps the samples that arrive during the wait for the values.
        let wait = |is_last| if is_last { timeout } else { Duration::ZERO };
        let has_sources = self.sought.is_some();
        let is_last = !has_sources && self.capture.is_none();
        let has_plot = self.show_plot(session, chip, plot, live.monitor(), wait(is_last))?;
        let has_capture = self.show_capture(session, plot, live.monitor(), wait(!has_sources))?;
        let claimed = plot.monitor().into_iter().chain(self.capture_monitor());
        let has_live = self.show_live(session, chip, live, claimed.collect(), timeout)?;
        Ok(has_live || (has_capture && !has_sources) || (has_plot && is_last))
    }

    /// Reads present values for the window until `timeout`, or ends them. Returns `false`
    /// without any wait when there is nothing to read. `claimed` has the monitors of the plot and
    /// of a client.
    fn show_live<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
        chip: &Option<ChipId>,
        live: &mut Live<K>,
        claimed: BTreeSet<u8>,
        timeout: Duration,
    ) -> Result<bool, Error> {
        let run = self.run_of(chip);
        let Some(sought) = self.sought.as_ref().filter(|own| own.run == run) else {
            live.end(session)?;
            return Ok(false);
        };
        let result = match &mut live.stage {
            Stage::Unloaded | Stage::Failed | Stage::Impossible => return Ok(false),
            Stage::Ready => match LiveValues::new(session, SharedClock(self.patience.clone())) {
                Ok(values) => {
                    live.stage = Stage::Running(Box::new(values));
                    return Ok(true);
                }
                Err(LiveError::Device(error)) => Err(error),
                Err(error) => {
                    live.stage = match error {
                        LiveError::MissingMonitor => Stage::Impossible,
                        _ => Stage::Failed,
                    };
                    self.tell_failure(live, run, error.to_string());
                    return Ok(false);
                }
            },
            Stage::Running(values) => {
                values.show(sought.sources.iter().cloned());
                values.advance(session, &claimed, timeout)
            }
        };
        match result {
            Ok(events) => {
                if events
                    .iter()
                    .any(|own| matches!(own, Event::Reading { .. }))
                {
                    live.told = None;
                }
                if !events.is_empty() {
                    let (at, news) = (Instant::now(), Ok(events));
                    self.outbox.send(Message::Live { run, at, news });
                }
                Ok(true)
            }
            Err(error) if ends_session(&error) => Err(error),
            Err(error) => {
                live.stop(session)?;
                live.stage = Stage::Failed;
                self.tell_failure(live, run, error.to_string());
                Ok(false)
            }
        }
    }

    /// Tells the window why there are no live values, unless it knows.
    fn tell_failure(&self, live: &mut Live<K>, run: Run, reason: String) {
        if live.told.as_ref() != Some(&reason) {
            live.told = Some(reason.clone());
            let (at, news) = (Instant::now(), Err(reason));
            self.outbox.send(Message::Live { run, at, news });
        }
    }

    /// Takes the requests of the window.
    fn accept<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        work: &mut Work,
    ) -> Result<(), Halt> {
        while let Ok(request) = self.requests.try_recv() {
            match request {
                Request::Digest(path) => {
                    let read = Waiting::File(path, Purpose::Digest);
                    self.waiting.push_back(read);
                }
                Request::Name => match DevicePath::new(BOARD) {
                    Ok(path) => self.waiting.push_back(Waiting::File(path, Purpose::Name)),
                    Err(_) => self.outbox.send(Message::Answer(Answer::Name(None))),
                },
                Request::Job(Assignment::Deployment(assignment)) => {
                    if let Some(assignment) = self.admit(*assignment) {
                        let assignment = Assignment::Deployment(Box::new(assignment));
                        return Err(Halt::Job(assignment));
                    }
                }
                Request::Job(assignment) => return Err(Halt::Job(assignment)),
                Request::Errand(errand) => work.errands.push_back(errand),
                Request::Running { ticket, deployed } => {
                    let read = Waiting::Running { ticket, deployed };
                    self.waiting.push_back(read);
                }
                Request::Values(task) => work.tasks.push_back(task),
                Request::Show(sought) => {
                    self.sought = Some(sought).filter(|own| !own.sources.is_empty());
                }
                Request::Plot(plotted) => {
                    self.plotted = plotted;
                    if self.plotted.is_some() {
                        self.end_capture(session, Abort::Plot)?;
                    }
                }
                Request::Capture(wanted) => self.begin_capture(wanted),
                Request::EndCapture => self.cancel_capture(session)?,
                Request::List { ticket, folder } => work.listings.push_back(Listing {
                    ticket,
                    folder,
                    entries: Vec::new(),
                }),
                Request::Read { ticket, path } => {
                    // Its answer follows also when the close fails.
                    work.next = Some((ticket, path));
                    work.cancel(session)?;
                }
                Request::Cancel => {
                    work.next = None;
                    work.cancel(session)?;
                }
            }
        }
        Ok(())
    }

    /// Returns a deployment for the present run. One that has waited over the end of a session
    /// ends here.
    fn admit(&self, assignment: deploy::Assignment) -> Option<deploy::Assignment> {
        match &self.known {
            Some(known) => assignment.admit(&self.run_of(&known.chip)),
            None => None,
        }
    }

    /// Does an errand to its end, and answers it.
    fn run_errand<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        chip: &Option<ChipId>,
        errand: Errand,
        work: &mut Work,
        live: &mut Live<K>,
        plot: &mut Plot<K>,
    ) -> Result<(), Halt> {
        if let Some(change) = self.run_of(chip).change(errand.run()) {
            let answer = errand.refuse(change.since_request());
            self.outbox.send(Message::Answer(answer));
            return Ok(());
        }
        let (answer, halt) = match errand {
            Errand::Look {
                ticket, purpose, ..
            } => {
                let (result, end) = match self.look(session, purpose, work) {
                    Ok(looked) => (Ok(looked), None),
                    Err(failure) => (Err(failure.messages()), end_of(failure)),
                };
                (Answer::Looked { ticket, result }, end.map(Halt::Error))
            }
            Errand::Restart { ticket, seen, .. } => {
                let (result, halt) = self.restart(session, &seen, live, plot);
                (Answer::Restarted { ticket, result }, halt)
            }
        };
        self.outbox.send(Message::Answer(answer));
        halt.map_or(Ok(()), Err)
    }

    /// Looks at the device. The one for a deployment opens files, and the device has one open
    /// file: the read of the user ends, and the other one begins again after the look.
    fn look<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        purpose: deploy::Purpose,
        work: &mut Work,
    ) -> Result<Looked, Failure> {
        if let deploy::Purpose::Deployment(_) = purpose {
            if let Some(ticket) = work.transfer.as_ref().map(|own| own.ticket) {
                let content = Err(READ_LOOK.to_owned());
                let answer = Answer::Content { ticket, content };
                self.outbox.send(Message::Answer(answer));
                work.cancel(session)?;
            }
            if let Some(background) = work.background.take_if(|own| own.has_open_file()) {
                self.waiting.push_front(background.again());
                match session.call(&Close) {
                    Err(error) if ends_session(&error) => return Err(error.into()),
                    // A file that was open for a read has nothing to lose.
                    _ => {}
                }
            }
        }
        deploy::look(session, purpose)
    }

    /// Restarts the device. Returns the end of the session as well: another one follows a
    /// restart, also one that is only possible.
    fn restart<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        seen: &Seen,
        live: &mut Live<K>,
        plot: &mut Plot<K>,
    ) -> (Result<LoadStatus, Fault>, Option<Halt>) {
        // The restart drops the lines from before.
        self.pass_log(session);
        let ended = self.end_capture(session, Abort::Restart);
        if let Err(error) = ended.and_then(|()| end_streams(session, live, plot)) {
            let fault = Fault::Failed(vec![error.to_string()]);
            return (Err(fault), Some(Halt::Error(error)));
        }
        match restart_seen(session, seen.chip.as_ref(), &seen.parameters) {
            Ok(Restarted { load, logs }) => {
                self.note_restart(logs);
                (Ok(load), Some(Halt::Restarted))
            }
            Err(unrestarted) => {
                let fault = Fault::of_restart(&unrestarted);
                (Err(fault), end_of_restart(unrestarted).map(Halt::Error))
            }
        }
    }

    /// Takes note of a restart that the thread has asked for. `lines` are those of the device
    /// since then. The next state is no sign of another one.
    fn note_restart(&mut self, lines: Vec<Logged>) {
        self.tell_log(&[Gap::Restarted], lines);
        self.restarts += 1;
        if let Some(known) = &mut self.known {
            known.start = Start::Before(self.patience.clock.now());
        }
    }

    /// Does the next part of a read for the window itself.
    fn advance<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        background: Background,
        work: &mut Work,
    ) -> Result<(), Error> {
        let (answer, end) = match background {
            Background::File(file, purpose) => {
                let path = file.path().clone();
                let content = match file.advance(session) {
                    Ok(Progress::Partial(file)) => {
                        work.background = Some(Background::File(file, purpose));
                        return Ok(());
                    }
                    Ok(Progress::Complete(content)) => Ok(content),
                    Err(error) if ends_session(&error) => {
                        self.waiting.push_front(Waiting::File(path, purpose));
                        return Err(error);
                    }
                    Err(error) => Err(error.to_string()),
                };
                let answer = match purpose {
                    Purpose::Digest => Answer::Digest {
                        path,
                        digest: content.map(Digest::of),
                    },
                    Purpose::Name => Answer::Name(content.ok().and_then(board_name)),
                };
                (answer, None)
            }
            Background::Running {
                ticket,
                deployed,
                partial,
            } => {
                let (running, end) = match partial.advance(session) {
                    Ok(Progress::Partial(partial)) => {
                        work.background = Some(Background::Running {
                            ticket,
                            deployed,
                            partial,
                        });
                        return Ok(());
                    }
                    Ok(Progress::Complete(running)) => (Ok(Arc::new(running)), None),
                    Err(Failure::Device(error)) if ends_session(&error) => {
                        (Err(Unread::Interrupted), Some(error))
                    }
                    Err(failure) => (Err(Unread::Failed(failure.messages())), None),
                };
                (Answer::Running { ticket, running }, end)
            }
        };
        self.outbox.send(Message::Answer(answer));
        end.map_or(Ok(()), Err)
    }

    /// Prepares the next read for the window itself; `None` when there is none.
    fn next_background(&mut self) -> Option<Background> {
        loop {
            match self.waiting.pop_front()? {
                Waiting::File(path, purpose) => {
                    return Some(Background::File(PartialFile::new(path), purpose));
                }
                Waiting::Running { ticket, deployed } => {
                    match PartialConfiguration::new(deployed.clone()) {
                        Ok(partial) => {
                            return Some(Background::Running {
                                ticket,
                                deployed,
                                partial,
                            });
                        }
                        Err(failure) => {
                            let running = Err(Unread::Failed(failure.messages()));
                            let answer = Answer::Running { ticket, running };
                            self.outbox.send(Message::Answer(answer));
                        }
                    }
                }
            }
        }
    }

    /// Opens the file that the window has asked for.
    fn open<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
        ticket: Ticket,
        path: &DevicePath,
        work: &mut Work,
    ) -> Result<(), Error> {
        let (answer, end) = match open(session, path) {
            Ok(file) => {
                let size = file.size();
                work.transfer = Some(Transfer {
                    ticket,
                    file,
                    data: Vec::new(),
                    told: self.patience.clock.now(),
                });
                let read = 0;
                (Answer::Progress { ticket, read, size }, None)
            }
            Err(refusal) => {
                let (text, end) = refusal.into_parts();
                let content = Err(text);
                (Answer::Content { ticket, content }, end)
            }
        };
        self.outbox.send(Message::Answer(answer));
        end.map_or(Ok(()), Err)
    }

    /// Tells the window what is known of the params.
    fn tell_values(&self, values: &mut Values, new: DeviceParameters) {
        values.told = new.clone();
        self.outbox.send(Message::Parameters(new));
    }

    /// Begins to read the params when they are not known, or not those of the device any
    /// more. Sends one request at most.
    fn follow_values<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
        values: &mut Values,
        is_loading: bool,
    ) -> Result<(), Error> {
        if is_loading {
            values.next = None;
            if !matches!(values.told, DeviceParameters::Unknown) {
                self.tell_values(values, DeviceParameters::Unknown);
            }
            return Ok(());
        }
        if values.next.is_some() {
            return Ok(());
        }
        let begun = match &values.told {
            DeviceParameters::Known(known) => known
                .is_current(session)
                .map(|is_current| (!is_current).then(|| PartialParameters::begin(session)))
                .and_then(Option::transpose),
            DeviceParameters::Unknown | DeviceParameters::Refused(_) => {
                PartialParameters::begin(session).map(Some)
            }
        };
        match begun {
            Ok(next) => values.next = next,
            Err(error) => self.refuse_values(values, error)?,
        }
        Ok(())
    }

    /// Takes note that the device does not give its params. Fails when the session has ended.
    fn refuse_values(&self, values: &mut Values, error: Error) -> Result<(), Error> {
        if ends_session(&error) {
            return Err(error);
        }
        let reason = error.to_string();
        let is_told = matches!(&values.told, DeviceParameters::Refused(own) if *own == reason);
        if !is_told {
            self.tell_values(values, DeviceParameters::Refused(reason));
        }
        Ok(())
    }

    /// Takes over a value that the device has reported.
    fn update_value(&self, values: &mut Values, name: &ParameterName, value: Value) {
        if let Some(next) = &mut values.next {
            next.update(name, value);
        }
        if let DeviceParameters::Known(known) = &values.told {
            let mut known = Parameters::clone(known);
            known.update(name, value);
            self.tell_values(values, DeviceParameters::Known(Arc::new(known)));
        }
    }

    /// Does a part of a task. The answer follows its last part.
    fn work_on<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
        task: Task,
        work: &mut Work,
    ) -> Result<(), Error> {
        let Task { ticket, run, job } = task;
        let (result, end) = match self.do_job(session, &run, job, &mut work.values) {
            Ok(Some(job)) => {
                work.tasks.push_front(Task { ticket, run, job });
                return Ok(());
            }
            Ok(None) => (Ok(()), None),
            Err(Rejection { text, end }) => (Err(text), end),
        };
        let answer = Answer::Values { ticket, result };
        self.outbox.send(Message::Answer(answer));
        end.map_or(Ok(()), Err)
    }

    /// Returns the rest of the job; `None` after its end.
    fn do_job<T: Transport, C: Clock>(
        &self,
        session: &mut Session<'_, T, C>,
        run: &Run,
        job: Job,
        values: &mut Values,
    ) -> Result<Option<Job>, Rejection> {
        // The values can be the same ones after a restart with something else. The window has
        // given up a request from before a loss of the link.
        let present = self.run_of(&run.chip);
        if let Some(reason) = present.change_since(run) {
            return Err(Rejection {
                text: reason.to_owned(),
                end: None,
            });
        }
        let chip = run.chip.as_ref();
        let (name, result, rest) = match job {
            Job::Set { name, seen, new } => {
                let result = parameters::set(session, chip, &name, seen, new);
                let result = result.map(|value| self.update_value(values, &name, value));
                (name, result, None)
            }
            Job::Check(mut seen) => {
                let Some((name, value)) = seen.pop_front() else {
                    return Ok(None);
                };
                let result = parameters::check(session, chip, &name, value);
                let rest = (!seen.is_empty()).then_some(Job::Check(seen));
                (name, result, rest)
            }
        };
        let Err(error) = result else {
            return Ok(rest);
        };
        let mut text = error.to_string();
        let mut end = None;
        match error {
            SetError::OtherValue { found, .. } => {
                // The message of the error has the values in SI units, the window in others.
                text = "[device error]: Value on device changed since display".to_owned();
                self.update_value(values, &name, found);
            }
            SetError::Device(error) => end = Some(error).filter(ends_session),
            SetError::Write(WriteError::Device(error)) => {
                text += "\nDevice can have the new value";
                end = Some(error).filter(ends_session);
                if end.is_none() {
                    match session.parameter(&name) {
                        Ok(value) => self.update_value(values, &name, value),
                        Err(error) => end = Some(error).filter(ends_session),
                    }
                }
            }
            SetError::Write(WriteError::Refused { .. })
            | SetError::OtherChip { .. }
            | SetError::UnknownParameter(_) => {}
        }
        Err(Rejection { text, end })
    }

    /// Sends one request to the device for the work. Returns whether there was any.
    fn step<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        work: &mut Work,
    ) -> Result<bool, Error> {
        // The user waits for the effect of a write.
        if let Some(task) = work.tasks.pop_front() {
            self.work_on(session, task, work)?;
            return Ok(true);
        }
        // A listing is short, and does not disturb the open file.
        if let Some(listing) = work.listings.front_mut() {
            let end = match listing.next(session) {
                Ok(true) => return Ok(true),
                Ok(false) => Ok(()),
                Err(error) if ends_session(&error) => return Err(error),
                Err(error) => Err(error.to_string()),
            };
            if let Some(listing) = work.listings.pop_front() {
                self.outbox.send(Message::Answer(listing.answer(end)));
            }
            return Ok(true);
        }
        if let Some(next) = work.values.next.take() {
            match next.advance(session) {
                Ok(Progress::Partial(next)) => work.values.next = Some(next),
                Ok(Progress::Complete(all)) => {
                    let known = DeviceParameters::Known(Arc::new(all));
                    self.tell_values(&mut work.values, known);
                }
                Err(error) => self.refuse_values(&mut work.values, error)?,
            }
            return Ok(true);
        }
        // The device has one open file, so the reads take turns. The one of the user comes
        // first.
        let is_free = !work
            .background
            .as_ref()
            .is_some_and(Background::has_open_file);
        if let Some((ticket, path)) = work.next.take_if(|_| is_free) {
            self.open(session, ticket, &path, work)?;
            return Ok(true);
        }
        let Some(transfer) = &mut work.transfer else {
            let background = work.background.take().or_else(|| self.next_background());
            let Some(background) = background else {
                return Ok(false);
            };
            self.advance(session, background, work)?;
            return Ok(true);
        };
        let ticket = transfer.ticket;
        let content = match session.read_part(&mut transfer.file) {
            Ok(part) => {
                transfer.data.extend(part);
                if !transfer.file.is_complete() {
                    let now = self.patience.clock.now();
                    if now >= transfer.told + PROGRESS {
                        transfer.told = now;
                        self.outbox.send(Message::Answer(Answer::Progress {
                            ticket,
                            read: transfer.file.position(),
                            size: transfer.file.size(),
                        }));
                    }
                    return Ok(true);
                }
                Ok(Content::new(std::mem::take(&mut transfer.data)))
            }
            Err(error) if ends_session(&error) => return Err(error),
            Err(error) => Err(error.to_string()),
        };
        let answer = Answer::Content { ticket, content };
        self.outbox.send(Message::Answer(answer));
        work.cancel(session)?;
        Ok(true)
    }

    /// Gives the window the lines that have arrived, unless they are held back.
    fn pass_log<T: Transport, C: Clock>(&self, session: &mut Session<'_, T, C>) {
        if self.held.is_none() {
            self.tell_log(&[], session.take_timed_logs());
        }
    }

    /// Gives the window the lines behind the gap that has held them back.
    fn release_log<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        has_restarted: bool,
    ) {
        let gaps: &[Gap] = match (self.held.take(), has_restarted) {
            (Some(Held::First), _) => &[Gap::Connected],
            (Some(Held::Lost), false) | (Some(Held::Renewed), false) => &[Gap::Reconnected],
            (Some(Held::Lost), true) => &[Gap::Reconnected, Gap::Restarted],
            (Some(Held::Renewed) | None, true) => &[Gap::Restarted],
            (None, false) => &[],
        };
        self.tell_log(gaps, session.take_timed_logs());
    }

    fn tell_log(&self, gaps: &[Gap], lines: Vec<Logged>) {
        if gaps.is_empty() && lines.is_empty() {
            return;
        }
        let since = |at: Duration| at.saturating_sub(self.start);
        // The gap is before its lines, also in time.
        let now = lines.first().map(|line| line.at);
        let now = since(now.unwrap_or_else(|| self.patience.clock.now()));
        let gaps = gaps.iter().map(|gap| log::Entry::gap(now, *gap));
        let lines = lines.iter();
        let lines = lines.map(|line| log::Entry::line(since(line.at), &line.message));
        self.outbox.send(Message::Log(gaps.chain(lines).collect()));
    }
}

impl<K: Clock> Live<K> {
    /// Adapts the values to the load of a state. Another load has other sources.
    fn follow_load<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
        is_complete: bool,
    ) -> Result<(), Error> {
        match &self.stage {
            Stage::Unloaded | Stage::Failed if is_complete => self.stage = Stage::Ready,
            _ if is_complete => {}
            _ => {
                self.stop(session)?;
                self.told = None;
                self.stage = Stage::Unloaded;
            }
        }
        Ok(())
    }

    /// Ends the values that the window does not want any more. The next ones ask the device
    /// anew.
    fn end<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<(), Error> {
        self.stop(session)?;
        self.told = None;
        if !matches!(self.stage, Stage::Unloaded) {
            self.stage = Stage::Ready;
        }
        Ok(())
    }

    /// Returns the index of the monitor in use.
    fn monitor(&self) -> Option<u8> {
        match &self.stage {
            Stage::Running(values) => values.monitor(),
            Stage::Unloaded | Stage::Ready | Stage::Failed | Stage::Impossible => None,
        }
    }

    /// Stops the stream on the device, if there is one.
    fn stop<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<(), Error> {
        if let Stage::Running(values) = &mut self.stage {
            match values.stop(session) {
                Err(error) if ends_session(&error) => return Err(error),
                // The device has refused it, so nothing is left to stop.
                _ => {}
            }
        }
        Ok(())
    }
}

impl Work {
    /// Ends the read of a file, and closes the file on the device.
    fn cancel<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<(), Error> {
        let Some(transfer) = self.transfer.take() else {
            return Ok(());
        };
        match session.close_file(transfer.file) {
            Err(error) if ends_session(&error) => Err(error),
            // A file that was open for a read has nothing to lose.
            _ => Ok(()),
        }
    }

    /// Answers what the end of the session leaves undone.
    fn fail(self, outbox: &Outbox, error: &str) {
        for Task { ticket, .. } in self.tasks {
            let result = Err(error.to_owned());
            outbox.send(Message::Answer(Answer::Values { ticket, result }));
        }
        for errand in self.errands {
            outbox.send(Message::Answer(errand.refuse(error)));
        }
        for listing in self.listings {
            let answer = listing.answer(Err(error.to_owned()));
            outbox.send(Message::Answer(answer));
        }
        let transfer = self.transfer.map(|own| own.ticket);
        let next = self.next.map(|(ticket, _)| ticket);
        for ticket in transfer.into_iter().chain(next) {
            let content = Err(error.to_owned());
            let answer = Answer::Content { ticket, content };
            outbox.send(Message::Answer(answer));
        }
    }
}

impl Listing {
    /// Requests the next entry. Returns whether there was one.
    fn next<T: Transport, C: Clock>(
        &mut self,
        session: &mut Session<'_, T, C>,
    ) -> Result<bool, Error> {
        let index = u16::try_from(self.entries.len()).map_err(|_| Error::DirectoryTooLong)?;
        let directory = self.folder.directory();
        let entry = session.call(&List { index, directory })?;
        let is_entry = entry.is_some();
        self.entries.extend(entry);
        Ok(is_entry)
    }

    fn answer(mut self, end: Result<(), String>) -> Answer {
        self.entries.sort_by(|a, b| name(a).cmp(name(b)));
        Answer::Listing {
            ticket: self.ticket,
            folder: self.folder,
            entries: end.map(|()| self.entries),
        }
    }
}

fn name(entry: &Entry) -> &str {
    let (EntryName::Whole(name) | EntryName::Cut(name)) = &entry.name;
    name
}

/// Why a file is not open.
enum Refusal {
    Device(Error),
    /// Size of the file.
    TooLarge(u32),
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        Self::Device(error)
    }
}

impl Refusal {
    /// Returns the text, and the error when it ends the session.
    fn into_parts(self) -> (String, Option<Error>) {
        match self {
            Self::Device(error) => (error.to_string(), Some(error).filter(ends_session)),
            Self::TooLarge(size) => {
                let limit = LARGEST / (1024 * 1024);
                let text = format!("[file error]: File too large, {size} bytes, limit {limit} MiB");
                (text, None)
            }
        }
    }
}

/// Opens a file, unless it is too large for the window.
fn open<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    path: &DevicePath,
) -> Result<FileRead, Refusal> {
    let file = session.open_file(path)?;
    let size = file.size();
    if size > LARGEST {
        session.close_file(file)?;
        return Err(Refusal::TooLarge(size));
    }
    Ok(file)
}

/// Returns the name in the metadata of a board; `None` when they are not valid.
fn board_name(bytes: Vec<u8>) -> Option<String> {
    let name = BOARD.to_owned();
    let board = read_board(&SourceFile { name, bytes });
    board.ok().map(|board| board.name)
}

/// Ends every stream of a session on the device, before the session closes for a job and before
/// a restart. The session goes on after a restart that is refused, and the signals of the window
/// start again there. A stream that the device refuses to end is no error, so an error is the end
/// of the session.
fn end_streams<T: Transport, C: Clock, K: Clock>(
    session: &mut Session<'_, T, C>,
    live: &mut Live<K>,
    plot: &mut Plot<K>,
) -> Result<(), Error> {
    live.end(session)?;
    plot.end(session)
}

/// Returns whether nothing more can be asked in the session as it was.
fn ends_session(error: &Error) -> bool {
    is_silent(error) || matches!(error, Error::SessionRestarted)
}

/// Returns the error of a look when it ends the session. A load without an end is an answer of
/// the device.
fn end_of(failure: Failure) -> Option<Error> {
    match failure {
        Failure::Device(Error::LoadTimeout) => None,
        Failure::Device(error) if ends_session(&error) => Some(error),
        _ => None,
    }
}

/// Returns the error for the session after a restart that has failed; `None` when the device
/// goes on as before. Another chip can answer after any other failure, which the thread finds
/// out as after the start of a session.
fn end_of_restart(unrestarted: Unrestarted) -> Option<Error> {
    match unrestarted {
        Unrestarted::Refused(Failure::Changed(changed))
            if matches!(*changed, Changed::Chip { .. }) =>
        {
            Some(Error::SessionRestarted)
        }
        Unrestarted::Refused(failure) => end_of(failure),
        Unrestarted::Unknown(failure) => end_of(failure).or(Some(Error::SessionRestarted)),
    }
}

/// Reads the state. `clock` is the one of the log.
fn read<T: Transport, C: Clock, K: Clock>(
    session: &mut Session<'_, T, C>,
    clock: &Patience<K>,
) -> Result<(Uptime, Reading), Error> {
    let sample = session.sample_uptime()?;
    let at = clock.clock.now();
    let state = Box::new(State::read(session)?);
    let uptime = Uptime {
        sample,
        at,
        least: state.health.uptime,
    };
    let at = Instant::now();
    Ok((uptime, Reading { state, at }))
}

#[cfg(test)]
mod tests;
