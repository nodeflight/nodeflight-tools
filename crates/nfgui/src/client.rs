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

//! Access of AI clients to the open project.
//!
//! The project belongs to the thread of the window, and the calls of the clients run in
//! those of the server. Both share a state of the project that nobody changes:
//!
//! - The window puts its present state on the [`Desk`] after each change. A call that reads
//!   works on that state and does not need the window, so it also works while the window is
//!   hidden and shows no frames.
//! - A call that edits changes a copy, with everything that an edit computes, and sends it to
//!   the window as a [`Proposal`]. The window takes the copy in place of its state when that is
//!   still the one that the copy was made from. Otherwise the call starts again with the new
//!   state.
//! - The desk also has what the window shows. A call that changes this goes to the window with
//!   the version of the state that its names are from.
//! - An edit that needs the consent of the user goes to the window as a question, and the call
//!   ends. The window has one at a time, which ends with the access.
//! - A call for a picture gets the pixels some frames later. It has its own channel for them,
//!   so a picture never reaches another call.
//!
//! The lock of the desk is held for the exchange of a pointer only, so the window never waits
//! for a call.

use std::convert::Infallible;
use std::fmt;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

pub use nf_app::Access as Level;
use nf_app::Workspace;
use nf_core::netlist::Directory;
use nf_mcp::Server;
use nf_mcp::http::{HttpServer, StartError};
use nf_mcp::{
    Busy, DeviceAnswer, DeviceError, DeviceQuestion, EditError, Editor, Held, Panel, PendingValues,
    Picture, PictureError, Question, Sight, Target, Unavailable, ValuesQuestion, ViewError,
};
use serde_json::json;

use crate::command::ViewCommand;
use crate::consent::Consent;
use crate::device::CapturedValues;
use crate::host::Wake;
use crate::kept::{KeepError, Kept};
use crate::picture::{self, DueShot, Shot};
use crate::sight;

/// Time for the window to answer a call that edits.
const PATIENCE: Duration = Duration::from_secs(5);
/// Copies that a call makes at most because the project changes in the meantime.
const ATTEMPTS: usize = 5;
/// Unit of the time that has passed since the last call.
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);

/// Levels that the user can allow AI clients, the lowest one first.
pub const LEVELS: [Level; 2] = [Level::Read, Level::Edit];

/// Returns the name of a level for the user.
pub fn name(level: Level) -> &'static str {
    match level {
        Level::Read => "Read",
        Level::Edit => "Edit",
    }
}

/// Returns why the project itself lets AI clients change nothing; `None` when the levels of
/// its files let them.
pub fn limit(project: &Project) -> Option<String> {
    let error = project.check_ai_edits().err()?;
    Some(format!(
        "The project lets AI clients read everything and change nothing. A change gets this \
         error:\n{error}\n\
         The node ai of the project file has the levels of the files."
    ))
}

/// Project of the window.
pub type Project = Workspace<Directory>;

/// Server for AI clients.
#[derive(Default)]
pub enum ClientAccess {
    #[default]
    Off,
    Starting {
        link: Link,
        started: Receiver<Result<SocketAddr, StartError>>,
    },
    Running {
        link: Link,
        address: SocketAddr,
    },
    Failed {
        error: ClientError,
        /// Level of the attempt, for another one.
        level: Level,
    },
}

/// Reason why there is no server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// No token can be kept.
    Token(KeepError),
    Start(StartError),
    /// The threads have ended without a result.
    Lost,
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Token(error) => error.fmt(f),
            Self::Start(error) => error.fmt(f),
            Self::Lost => f.write_str("[io error]: Cannot start server, thread ended early"),
        }
    }
}

impl ClientAccess {
    /// Starts a server for `project`, which has the consent of the user for `level`. `wake`
    /// runs when there is something for the window to do. What the window shows follows with
    /// [`Link::show`].
    pub fn start(
        project: &Arc<Project>,
        level: Level,
        port: u16,
        kept: &Kept,
        wake: &Wake,
    ) -> Self {
        // The server takes the token from the file for each request, so that a new one counts
        // in every editor.
        if let Err(error) = kept.token_or_new() {
            let error = ClientError::Token(error);
            return Self::Failed { error, level };
        }
        let desk = Arc::new(Desk(Mutex::new(Some(Sheet {
            project: project.clone(),
            sight: Sight::default(),
            last_call: None,
        }))));
        let (calls, waiting) = channel();
        let host = Served {
            desk: desk.clone(),
            calls,
            wake: wake.clone(),
        };
        let (sender, started) = channel();
        let (kept, wake) = (kept.clone(), wake.clone());
        let tell = move |result| {
            // The user can have ended the access already.
            let _ = sender.send(result);
            wake();
        };
        match HttpServer::start(Server::of_editor(host), port, move || kept.token(), tell) {
            Ok(server) => Self::Starting {
                link: Link {
                    desk,
                    waiting,
                    consent: None,
                    shots: Vec::new(),
                    reads_device: false,
                    _server: server,
                },
                started,
            },
            Err(error) => Self::Failed {
                error: ClientError::Start(error),
                level,
            },
        }
    }

    /// Takes the result of a start. `level` is the present one.
    pub fn poll(&mut self, level: Level) {
        let Self::Starting { started, .. } = self else {
            return;
        };
        let result = match started.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(ClientError::Lost),
            Ok(result) => result.map_err(ClientError::Start),
        };
        *self = match (std::mem::take(self), result) {
            (Self::Starting { link, .. }, Ok(address)) => Self::Running { link, address },
            (_, Ok(_)) => Self::Off,
            (_, Err(error)) => Self::Failed { error, level },
        };
    }

    /// Returns the connection to the server, also while it starts.
    pub fn link(&self) -> Option<&Link> {
        match self {
            Self::Starting { link, .. } | Self::Running { link, .. } => Some(link),
            Self::Off | Self::Failed { .. } => None,
        }
    }

    pub fn link_mut(&mut self) -> Option<&mut Link> {
        match self {
            Self::Starting { link, .. } | Self::Running { link, .. } => Some(link),
            Self::Off | Self::Failed { .. } => None,
        }
    }
}

/// Side of the window. The access ends with the value: from then on, no call gets the
/// project, and none changes it.
pub struct Link {
    desk: Arc<Desk>,
    waiting: Receiver<Call>,
    /// Edit that the user has not decided about.
    pub consent: Option<Consent>,
    /// Pictures that calls wait for.
    pub shots: Vec<DueShot>,
    /// The user lets clients read the connected device. Ends with the access.
    pub reads_device: bool,
    /// Ends the sessions, a moment later.
    _server: HttpServer,
}

impl Drop for Link {
    fn drop(&mut self) {
        let sheet = self.desk.sheet().take();
        // The lock is free while the state goes.
        drop(sheet);
    }
}

impl Link {
    /// Shows the present state of the project and of the window to the calls that come from
    /// now on.
    pub fn show(&self, project: &Arc<Project>, sight: Sight) {
        let last = match &mut *self.desk.sheet() {
            Some(sheet) => {
                sheet.sight = sight;
                let is_new = !Arc::ptr_eq(&sheet.project, project);
                is_new.then(|| std::mem::replace(&mut sheet.project, project.clone()))
            }
            None => None,
        };
        drop(last);
    }

    /// Returns the next call that still waits for its answer.
    pub fn call(&self) -> Option<Call> {
        self.waiting.try_iter().find(|call| match call {
            Call::Edit(proposal) => proposal.claim(),
            Call::View(request) => request.claim(),
            Call::Ask(inquiry) => inquiry.claim(),
            Call::Picture(request) => request.claim(),
            Call::Device(request) => request.claim(),
            Call::Values(request) => request.claim(),
        })
    }

    /// Returns the time since the last call; `None` before the first one.
    pub fn last_call(&self) -> Option<Duration> {
        let sheet = self.desk.sheet();
        Some(sheet.as_ref()?.last_call?.elapsed())
    }
}

/// Call that waits for the window.
pub enum Call {
    Edit(Waiting<Proposal, EditAnswer>),
    View(Waiting<ViewCommand, ViewAnswer>),
    Ask(Waiting<Inquiry, EditAnswer>),
    /// The answer is where the picture arrives.
    Picture(Waiting<(), Receiver<Shot>>),
    Device(Waiting<DeviceQuestion, Result<DeviceAnswer, DeviceError>>),
    /// The answer is where the values arrive.
    Values(Waiting<ValuesQuestion, Result<Receiver<CapturedValues>, DeviceError>>),
}

/// Request of a call to the window, with the way back.
pub struct Waiting<T, A> {
    request: T,
    /// Either the window has the request, or the call has given up.
    is_claimed: Arc<AtomicBool>,
    answer: Sender<A>,
}

/// Edit of a client.
pub struct Proposal {
    /// State that the edit was made from.
    base: Arc<Project>,
    /// State with the edit.
    edited: Arc<Project>,
}

/// Edit of a client that needs the consent of the user.
pub struct Inquiry {
    /// State that the edit was tried on.
    base: Arc<Project>,
    question: Question,
}

/// What the window does with a proposal or an inquiry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditAnswer {
    Taken,
    /// The project has another state by now.
    Outdated,
    Held(Held),
}

/// What the window does with a command for the view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewAnswer {
    Done,
    /// The project has another state by now.
    Outdated,
    Busy(Busy),
    /// Error of the window.
    Failed(String),
}

/// Answer that the call has not got yet. It comes after the window has shown its new state,
/// so that the next call finds that.
#[must_use]
pub struct Reply<A> {
    answer: A,
    sender: Sender<A>,
}

impl<T, A> Waiting<T, A> {
    /// Takes the request unless the call has given up.
    fn claim(&self) -> bool {
        !self.is_claimed.swap(true, Ordering::AcqRel)
    }

    /// Lets `decide` carry out the request.
    pub fn answer(self, decide: impl FnOnce(T) -> A) -> Reply<A> {
        Reply {
            answer: decide(self.request),
            sender: self.answer,
        }
    }
}

impl<A> Reply<A> {
    pub fn answer(&self) -> &A {
        &self.answer
    }

    pub fn send(self) {
        // The access can have ended.
        let _ = self.sender.send(self.answer);
    }
}

impl Proposal {
    /// Puts the edited state in place of `project`, if that is the one of the edit.
    pub fn apply(self, project: &mut Arc<Project>) -> EditAnswer {
        // The base keeps its place in the memory, so no other state can have it.
        if Arc::ptr_eq(&self.base, project) {
            *project = self.edited;
            EditAnswer::Taken
        } else {
            EditAnswer::Outdated
        }
    }
}

impl Inquiry {
    /// Returns the question, if `project` is the state that it is about.
    pub fn question(self, project: &Arc<Project>) -> Option<Question> {
        Arc::ptr_eq(&self.base, project).then_some(self.question)
    }
}

/// Where the window and the calls meet; nothing once the access has ended.
struct Desk(Mutex<Option<Sheet>>);

struct Sheet {
    project: Arc<Project>,
    /// What the window shows of the project.
    sight: Sight,
    last_call: Option<Instant>,
}

impl Desk {
    fn sheet(&self) -> MutexGuard<'_, Option<Sheet>> {
        // Nothing panics while it has the lock.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn project(&self) -> Result<Arc<Project>, Unavailable> {
        let sheet = self.sheet();
        let project = sheet.as_ref().map(|sheet| sheet.project.clone());
        project.ok_or(Unavailable::Ended)
    }
}

/// Side of the server.
struct Served {
    desk: Arc<Desk>,
    calls: Sender<Call>,
    wake: Wake,
}

impl Served {
    /// Takes note of a call.
    fn enter(&self) -> Result<(), Unavailable> {
        let last = match &mut *self.desk.sheet() {
            Some(sheet) => sheet.last_call.replace(Instant::now()),
            None => return Err(Unavailable::Ended),
        };
        // Only when the window has another text to show: frames for each call would be too
        // many.
        if last.is_none_or(|last| last.elapsed() >= MINUTE) {
            (self.wake)();
        }
        Ok(())
    }

    fn project(&self) -> Result<Arc<Project>, Unavailable> {
        self.desk.project()
    }

    /// Lets the window answer a request until `end`; `None` when it does not.
    fn request<T, A>(
        &self,
        request: T,
        call: impl FnOnce(Waiting<T, A>) -> Call,
        end: Instant,
    ) -> Result<Option<A>, Unavailable> {
        let (answer, answers) = channel();
        let is_claimed = Arc::new(AtomicBool::new(false));
        let call = call(Waiting {
            request,
            is_claimed: is_claimed.clone(),
            answer,
        });
        self.calls.send(call).map_err(|_| Unavailable::Ended)?;
        (self.wake)();
        match answers.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(answer) => Ok(Some(answer)),
            Err(RecvTimeoutError::Disconnected) => Err(Unavailable::Ended),
            Err(RecvTimeoutError::Timeout) if is_claimed.swap(true, Ordering::AcqRel) => {
                // The window has it in its hands.
                answers.recv().map(Some).map_err(|_| Unavailable::Ended)
            }
            Err(RecvTimeoutError::Timeout) => Ok(None),
        }
    }

    /// Lets the window carry out a command that `make` builds for the present project.
    fn command<E>(
        &self,
        make: impl Fn(&Project) -> Result<ViewCommand, ViewError<E>>,
    ) -> Result<(), ViewError<E>> {
        self.enter().map_err(ViewError::Unavailable)?;
        let end = Instant::now() + PATIENCE;
        for _ in 0..ATTEMPTS {
            let project = self.project().map_err(ViewError::Unavailable)?;
            let answer = self.request(make(&project)?, Call::View, end);
            match answer.map_err(ViewError::Unavailable)? {
                Some(ViewAnswer::Done) => return Ok(()),
                Some(ViewAnswer::Outdated) => {}
                Some(ViewAnswer::Busy(busy)) => return Err(ViewError::Busy(busy)),
                Some(ViewAnswer::Failed(error)) => return Err(ViewError::Unknown(error)),
                None => return Err(ViewError::Silent),
            }
        }
        Err(ViewError::Restless)
    }
}

impl nf_mcp::Host for Served {
    type Storage = Directory;

    fn read<T>(&mut self, visit: impl FnOnce(&Project) -> T) -> Result<T, Unavailable> {
        self.enter()?;
        let value = visit(&*self.project()?);
        // The access can have ended in the meantime.
        self.project()?;
        Ok(value)
    }

    fn edit<T, E>(
        &mut self,
        edit: impl Fn(&mut Project) -> Result<T, E>,
    ) -> Result<T, EditError<E>> {
        self.enter().map_err(EditError::Unavailable)?;
        let end = Instant::now() + PATIENCE;
        for _ in 0..ATTEMPTS {
            let base = self.project().map_err(EditError::Unavailable)?;
            let mut edited = Project::clone(&base);
            let value = edit(&mut edited).map_err(EditError::Refused)?;
            if edited.version() == base.version() {
                return Ok(value);
            }
            let edited = Arc::new(edited);
            let answer = self.request(Proposal { base, edited }, Call::Edit, end);
            match answer.map_err(EditError::Unavailable)? {
                Some(EditAnswer::Taken) => return Ok(value),
                Some(EditAnswer::Outdated) => {}
                Some(EditAnswer::Held(reason)) => return Err(EditError::Held(reason)),
                None => return Err(EditError::Held(Held::Silent)),
            }
        }
        Err(EditError::Held(Held::Restless))
    }
}

impl Editor for Served {
    fn sight<T>(&mut self, visit: impl FnOnce(&Project, &Sight) -> T) -> Result<T, Unavailable> {
        self.enter()?;
        let sheet = self.desk.sheet();
        let present = sheet
            .as_ref()
            .map(|sheet| (sheet.project.clone(), sheet.sight.clone()));
        // The lock is free while the call works.
        drop(sheet);
        let (project, sight) = present.ok_or(Unavailable::Ended)?;
        let value = visit(&project, &sight);
        // The access can have ended in the meantime.
        self.project()?;
        Ok(value)
    }

    fn show<E>(
        &mut self,
        find: impl Fn(&Project) -> Result<Target, E>,
    ) -> Result<(), ViewError<E>> {
        self.command(|project| {
            let target = find(project).map_err(ViewError::Refused)?;
            sight::command(project, target).map_err(ViewError::Unknown)
        })
    }

    fn set_panel(&mut self, panel: Panel, is_open: bool) -> Result<(), ViewError<Infallible>> {
        self.command(|_| {
            Ok(if is_open {
                ViewCommand::OpenPanel(panel.into())
            } else {
                ViewCommand::ClosePanel(panel.into())
            })
        })
    }

    fn ask<E>(
        &mut self,
        find: impl Fn(&Project) -> Result<Question, E>,
    ) -> Result<(), EditError<E>> {
        self.enter().map_err(EditError::Unavailable)?;
        let end = Instant::now() + PATIENCE;
        for _ in 0..ATTEMPTS {
            let base = self.project().map_err(EditError::Unavailable)?;
            let question = find(&base).map_err(EditError::Refused)?;
            let answer = self.request(Inquiry { base, question }, Call::Ask, end);
            match answer.map_err(EditError::Unavailable)? {
                Some(EditAnswer::Taken) => return Ok(()),
                Some(EditAnswer::Outdated) => {}
                Some(EditAnswer::Held(reason)) => return Err(EditError::Held(reason)),
                None => return Err(EditError::Held(Held::Silent)),
            }
        }
        Err(EditError::Held(Held::Restless))
    }

    fn screenshot(&mut self) -> Result<Picture, PictureError> {
        self.enter().map_err(PictureError::Unavailable)?;
        let end = Instant::now() + PATIENCE;
        let coming = self.request((), Call::Picture, end);
        let coming = coming.map_err(PictureError::Unavailable)?;
        let coming = coming.ok_or(PictureError::Silent)?;
        let shot = coming.recv_timeout(end.saturating_duration_since(Instant::now()));
        // The access can have ended in the meantime, also as the reason for no picture.
        self.project().map_err(PictureError::Unavailable)?;
        match shot {
            Ok(Shot::Taken(image)) => picture::encode(&image).ok_or(PictureError::Silent),
            Ok(Shot::Hidden) => Err(PictureError::Hidden),
            Err(_) => Err(PictureError::Silent),
        }
    }

    fn read_device(&mut self, question: DeviceQuestion) -> Result<DeviceAnswer, DeviceError> {
        self.enter().map_err(DeviceError::Unavailable)?;
        let end = Instant::now() + PATIENCE;
        let answer = self.request(question, Call::Device, end);
        let answer = answer.map_err(DeviceError::Unavailable)?;
        // The access can have ended in the meantime.
        self.project().map_err(DeviceError::Unavailable)?;
        answer.ok_or(DeviceError::Silent)?
    }

    fn begin_values(&mut self, question: ValuesQuestion) -> Result<PendingValues, DeviceError> {
        self.enter().map_err(DeviceError::Unavailable)?;
        let patience = question.duration + PATIENCE;
        let answer = self.request(question, Call::Values, Instant::now() + PATIENCE);
        let answer = answer.map_err(DeviceError::Unavailable)?;
        let values = answer.ok_or(DeviceError::Silent)??;
        let desk = self.desk.clone();
        Ok(Box::new(move || {
            let result = values.recv_timeout(patience);
            // The access can have ended in the meantime, also as the reason for no values.
            desk.project().map_err(DeviceError::Unavailable)?;
            result.map_err(|_| DeviceError::Silent)?
        }))
    }
}

/// Returns the configuration of a client, which has the token.
pub fn configuration(address: SocketAddr, token: &nf_mcp::http::Token) -> String {
    let server = json!({
        "type": "http",
        "url": nf_mcp::http::url(address),
        "headers": {"Authorization": format!("Bearer {}", token.reveal())},
    });
    let configuration = json!({"mcpServers": {"nodeflight-editor": server}});
    format!("{configuration:#}")
}

/// Returns the text for the time since the last call, and the time after which it is
/// another one.
pub fn since(last_call: Option<Duration>) -> (String, Option<Duration>) {
    let Some(passed) = last_call else {
        return ("no call yet".to_owned(), None);
    };
    let (text, unit) = if passed < MINUTE {
        ("call just now".to_owned(), MINUTE)
    } else if passed < HOUR {
        let minutes = passed.as_secs() / MINUTE.as_secs();
        (format!("last call {minutes} min ago"), MINUTE)
    } else {
        let hours = passed.as_secs() / HOUR.as_secs();
        (format!("last call {hours} h ago"), HOUR)
    };
    let into = Duration::from_nanos((passed.as_nanos() % unit.as_nanos()) as u64);
    (text, Some(unit - into))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_changes_rarely() {
        let seconds = Duration::from_secs;
        let texts = |passed| since(Some(seconds(passed)));
        assert_eq!(since(None), ("no call yet".to_owned(), None));
        for (passed, text, next) in [
            (0, "call just now", 60),
            (59, "call just now", 1),
            (60, "last call 1 min ago", 60),
            (150, "last call 2 min ago", 30),
            (3600, "last call 1 h ago", 3600),
            (9000, "last call 2 h ago", 1800),
        ] {
            assert_eq!(texts(passed), (text.to_owned(), Some(seconds(next))));
        }
    }
}
