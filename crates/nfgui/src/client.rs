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
//!
//! The lock of the desk is held for the exchange of a pointer only, so the window never waits
//! for a call.

use std::fmt;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

pub use nf_app::Access as Level;
use nf_app::Workspace;
use nf_core::netlist::Directory;
use nf_mcp::http::{HttpServer, StartError};
use nf_mcp::{EditError, Held, HostKind, Unavailable};
use serde_json::json;

use crate::host::Wake;
use crate::kept::{KeepError, Kept};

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
    /// runs when there is something for the window to do.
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
            last_call: None,
        }))));
        let (edits, proposals) = channel();
        let host = Served {
            desk: desk.clone(),
            edits,
            wake: wake.clone(),
        };
        let (sender, started) = channel();
        let (kept, wake) = (kept.clone(), wake.clone());
        let tell = move |result| {
            // The user can have ended the access already.
            let _ = sender.send(result);
            wake();
        };
        match HttpServer::start(host, port, move || kept.token(), tell) {
            Ok(server) => Self::Starting {
                link: Link {
                    desk,
                    proposals,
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
}

/// Side of the window. The access ends with the value: from then on, no call gets the
/// project, and none changes it.
pub struct Link {
    desk: Arc<Desk>,
    proposals: Receiver<Proposal>,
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
    /// Shows the present state of the project to the calls that come from now on.
    pub fn show(&self, project: &Arc<Project>) {
        let last = match &mut *self.desk.sheet() {
            Some(sheet) if !Arc::ptr_eq(&sheet.project, project) => {
                Some(std::mem::replace(&mut sheet.project, project.clone()))
            }
            _ => None,
        };
        drop(last);
    }

    /// Returns the next edit of a client that still waits for its answer.
    pub fn proposal(&self) -> Option<Proposal> {
        self.proposals.try_iter().find(Proposal::claim)
    }

    /// Returns the time since the last call; `None` before the first one.
    pub fn last_call(&self) -> Option<Duration> {
        let sheet = self.desk.sheet();
        Some(sheet.as_ref()?.last_call?.elapsed())
    }
}

/// Edit of a client that waits for the window.
pub struct Proposal {
    /// State that the edit was made from.
    base: Arc<Project>,
    /// State with the edit.
    edited: Arc<Project>,
    /// Either the window has the edit, or the call has given up.
    is_claimed: Arc<AtomicBool>,
    answer: Sender<Answer>,
}

/// What the window does with a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Taken,
    /// The project has another state by now.
    Outdated,
    Held(Held),
}

impl Proposal {
    /// Takes the proposal unless the call has given up.
    fn claim(&self) -> bool {
        !self.is_claimed.swap(true, Ordering::AcqRel)
    }

    /// Puts the edited state in place of `project`. Returns whether that was possible.
    pub fn apply(self, project: &mut Arc<Project>, link: &Link) -> bool {
        // The base keeps its place in the memory, so no other state can have it.
        let is_current = Arc::ptr_eq(&self.base, project);
        let answer = if is_current {
            *project = self.edited;
            // Before the answer, so that the next call finds the edit.
            link.show(project);
            Answer::Taken
        } else {
            Answer::Outdated
        };
        let _ = self.answer.send(answer);
        is_current
    }

    pub fn refuse(self, reason: Held) {
        let _ = self.answer.send(Answer::Held(reason));
    }
}

/// Where the window and the calls meet; nothing once the access has ended.
struct Desk(Mutex<Option<Sheet>>);

struct Sheet {
    project: Arc<Project>,
    last_call: Option<Instant>,
}

impl Desk {
    fn sheet(&self) -> MutexGuard<'_, Option<Sheet>> {
        // Nothing panics while it has the lock.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Side of the server.
struct Served {
    desk: Arc<Desk>,
    edits: Sender<Proposal>,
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
        let sheet = self.desk.sheet();
        let project = sheet.as_ref().map(|sheet| sheet.project.clone());
        project.ok_or(Unavailable::Ended)
    }

    /// Lets the window decide about an edit until `end`.
    fn propose(
        &self,
        base: Arc<Project>,
        edited: Project,
        end: Instant,
    ) -> Result<Answer, Unavailable> {
        let (answer, answers) = channel();
        let is_claimed = Arc::new(AtomicBool::new(false));
        let proposal = Proposal {
            base,
            edited: Arc::new(edited),
            is_claimed: is_claimed.clone(),
            answer,
        };
        let ended = |_| Unavailable::Ended;
        self.edits.send(proposal).map_err(|_| Unavailable::Ended)?;
        (self.wake)();
        match answers.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(answer) => Ok(answer),
            Err(RecvTimeoutError::Disconnected) => Err(Unavailable::Ended),
            Err(RecvTimeoutError::Timeout) if is_claimed.swap(true, Ordering::AcqRel) => {
                // The window has it in its hands.
                answers.recv().map_err(ended)
            }
            Err(RecvTimeoutError::Timeout) => Ok(Answer::Held(Held::Silent)),
        }
    }
}

impl nf_mcp::Host for Served {
    const KIND: HostKind = HostKind::Editor;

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
            let answer = self.propose(base, edited, end);
            match answer.map_err(EditError::Unavailable)? {
                Answer::Taken => return Ok(value),
                Answer::Outdated => {}
                Answer::Held(reason) => return Err(EditError::Held(reason)),
            }
        }
        Err(EditError::Held(Held::Restless))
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
