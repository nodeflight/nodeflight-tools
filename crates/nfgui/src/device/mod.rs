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

mod chooser;
mod compare;
mod content;
mod files;
mod log;
mod panel;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        unused_imports,
        reason = "the connection does not use the window yet"
    )
)]
mod update;
mod worker;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use nf_core::digest::Digest;
use nf_device::connect::PortInfo;
use nf_device::port::PortIdentity;
use nf_device::state::State;
use nfcp::file::DevicePath;
use nfcp::state::ChipId;

use crate::document::Document;
use crate::host::Wake;
use content::{FileState, OpenFile, Progress};
use files::{Folder, Folders};
use worker::{Answer, End, Leaving, Message, Reading, Request, Ticket, Worker};

pub use chooser::{Choice, Chooser};
pub use compare::Verdict;
pub use content::{Content, show as show_file};
pub use log::LogPanel;
pub use panel::{View, show, status};
pub use worker::{DeviceAccess, Line};

/// Age from which the window tells that a state is not fresh.
const FRESH: Duration = Duration::from_secs(3);
/// Largest number of messages that the window takes in a frame.
const MESSAGES: usize = 256;

/// What the user does with the files and the log of the device. Nothing of it changes the
/// device.
#[derive(Debug, Clone, PartialEq, Eq)]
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
}

const LINK_LOST: &str = "[file error]: Read ended, link to device lost";
const CONNECTION_ENDED: &str = "[file error]: Read ended with connection";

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
    /// File in the window for it. It stays there after the end of the connection.
    file: Option<OpenFile>,
    last_ticket: u64,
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
        files: DeviceFiles,
        /// Reason of the device for no state since the one of the board.
        refusal: Option<String>,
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
    /// `None` on a target without a chip.
    chip: Option<ChipId>,
    reading: Reading,
    /// Restarts since the connection.
    restarts: usize,
}

/// Files of the device, as far as the window has asked for them since the last load.
#[derive(Default)]
struct DeviceFiles {
    /// Files by their paths, for the comparison with the project.
    digests: BTreeMap<String, DeviceFile>,
    folders: Folders,
}

/// What is known of the content of a file.
enum DeviceFile {
    Asked,
    Read(Digest),
    Unreadable(String),
}

/// Port at which the device of the connection answers.
pub enum Found {
    /// For the first time.
    First(PortInfo),
    /// At another path than before.
    Moved(PortInfo),
}

impl Device {
    pub fn new(access: Arc<dyn DeviceAccess>, wake: Wake) -> Self {
        Self {
            access,
            wake,
            link: Link::Disconnected(Cause::User),
            leaving: None,
            origins: compare::Origins::default(),
            log: log::Buffer::default(),
            file: None,
            last_ticket: 0,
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
        if let Link::Connected { files, .. } = &mut self.link
            && let Some(ticket) = ticket
        {
            files.folders.ask(asked, ticket);
        }
    }

    pub fn close_folder(&mut self, folder: &Folder) {
        if let Link::Connected { files, .. } = &mut self.link {
            files.folders.close(folder);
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

    /// Opens a port in place of the present one.
    pub fn connect(&mut self, port: PortInfo) {
        self.disconnect();
        let last = self.leaving.take();
        let (access, wake) = (self.access.clone(), self.wake.clone());
        let worker = Worker::start(access, port.clone(), last, wake);
        self.link = Link::Opening { port, worker };
    }

    /// Ends the connection. The thread ends the session on the device by itself.
    pub fn disconnect(&mut self) {
        self.stop_read(CONNECTION_ENDED);
        self.expire_file();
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
            | Link::Lost { worker, .. } => self.leaving = Some(worker.end()),
        }
    }

    /// Ends the connection with the program, and gives the thread a moment to end the session
    /// on the device.
    pub fn finish(&mut self) {
        self.disconnect();
        if let Some(leaving) = self.leaving.take() {
            leaving.finish();
        }
    }

    /// Takes the messages of the thread. Returns the ports at which the device has turned up.
    pub fn poll(&mut self) -> Vec<Found> {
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
                message => message,
            };
            if self.link.is_outdated_by(&message) {
                self.expire_file();
            }
            match message {
                Message::Lost(_) => self.stop_read(LINK_LOST),
                Message::Ended(_) => self.stop_read(CONNECTION_ENDED),
                _ => {}
            }
            let link = std::mem::replace(&mut self.link, Link::Disconnected(Cause::User));
            let last = link.path().map(Path::to_owned);
            let is_first = matches!(message, Message::Connected { .. });
            self.link = link.after(message);
            if let Link::Connected { port, .. } = &self.link {
                if is_first {
                    found.push(Found::First(port.clone()));
                } else if last.as_ref() != Some(&port.path) {
                    found.push(Found::Moved(port.clone()));
                }
            }
        }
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
        let Link::Connected {
            worker,
            board,
            files,
            ..
        } = &mut self.link
        else {
            return None;
        };
        let state = &*board.reading.state;
        if let Some(path) = compare::wanted_file(state, document)
            && !files.digests.contains_key(path)
        {
            let file = match DevicePath::new(path) {
                Ok(path) => {
                    worker.ask(Request::Digest(path));
                    DeviceFile::Asked
                }
                Err(error) => DeviceFile::Unreadable(error.to_string()),
            };
            files.digests.insert(path.to_owned(), file);
        }
        Some(Verdict::new(state, files, document, &mut self.origins))
    }
}

impl Link {
    fn path(&self) -> Option<&Path> {
        match self {
            Self::Disconnected(_) => None,
            Self::Opening { port, .. } | Self::Connected { port, .. } | Self::Lost { port, .. } => {
                Some(&port.path)
            }
        }
    }

    fn worker(&self) -> Option<&Worker> {
        match self {
            Self::Disconnected(_) => None,
            Self::Opening { worker, .. }
            | Self::Connected { worker, .. }
            | Self::Lost { worker, .. } => Some(worker),
        }
    }

    /// Returns whether the files of the device can be others after a message.
    fn is_outdated_by(&self, message: &Message) -> bool {
        match (self, message) {
            (
                Self::Connected { board, .. },
                Message::State {
                    reading,
                    has_restarted,
                    ..
                },
            ) => *has_restarted || board.state().load != reading.state.load,
            (_, Message::Lost(_) | Message::Ended(_)) => true,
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
                | Self::Lost { port, worker, .. },
                Message::Connected { chip, reading },
            ) => Self::Connected {
                port,
                worker,
                board: Board {
                    chip,
                    reading,
                    restarts: 0,
                },
                files: DeviceFiles::default(),
                refusal: None,
            },
            (
                Self::Opening { .. } | Self::Connected { .. } | Self::Lost { .. },
                Message::Ended(end),
            ) => Self::Disconnected(Cause::Ended(end)),
            (
                Self::Connected {
                    port,
                    worker,
                    mut board,
                    mut files,
                    ..
                },
                Message::State {
                    path,
                    reading,
                    has_restarted,
                },
            ) => {
                // Another load can be one of other files.
                if is_outdated {
                    files = DeviceFiles::default();
                }
                board.take(reading, has_restarted);
                Self::Connected {
                    port: PortInfo { path, ..port },
                    worker,
                    board,
                    files,
                    refusal: None,
                }
            }
            (
                Self::Lost {
                    port,
                    worker,
                    mut board,
                    ..
                },
                Message::State {
                    path,
                    reading,
                    has_restarted,
                },
            ) => {
                board.take(reading, has_restarted);
                Self::Connected {
                    port: PortInfo { path, ..port },
                    worker,
                    board,
                    files: DeviceFiles::default(),
                    refusal: None,
                }
            }
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    files,
                    ..
                },
                Message::Refused(reason),
            ) => Self::Connected {
                port,
                worker,
                board,
                files,
                refusal: Some(reason),
            },
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    mut files,
                    refusal,
                },
                Message::Answer(Answer::Digest { path, digest }),
            ) => {
                let file = digest.map_or_else(DeviceFile::Unreadable, DeviceFile::Read);
                files.digests.insert(path.to_string(), file);
                Self::Connected {
                    port,
                    worker,
                    board,
                    files,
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
                    mut files,
                    refusal,
                },
                Message::Answer(Answer::Listing {
                    ticket,
                    folder,
                    entries,
                }),
            ) => {
                files.folders.take(&folder, ticket, entries);
                Self::Connected {
                    port,
                    worker,
                    board,
                    files,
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

    fn take(&mut self, reading: Reading, has_restarted: bool) {
        self.reading = reading;
        self.restarts += usize::from(has_restarted);
    }

    /// Returns the age of the state when it is not fresh.
    fn age(&self) -> Option<Duration> {
        Some(self.reading.at.elapsed()).filter(|age| *age >= FRESH)
    }
}
