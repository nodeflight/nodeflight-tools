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
mod panel;
mod worker;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use nf_core::digest::Digest;
use nf_device::connect::PortInfo;
use nf_device::state::State;
use nfcp::file::DevicePath;
use nfcp::state::ChipId;

use crate::document::Document;
use crate::host::Wake;
use worker::{Answer, End, Leaving, Message, Reading, Request, Worker};

pub use chooser::{Choice, Chooser};
pub use compare::Verdict;
pub use panel::{View, show, status};
pub use worker::{DeviceAccess, Line};

/// Age from which the window tells that a state is not fresh.
const FRESH: Duration = Duration::from_secs(3);

/// Connection of the window. One device at a time.
pub struct Device {
    access: Arc<dyn DeviceAccess>,
    wake: Wake,
    link: Link,
    /// Thread of the last connection, which can still have its port.
    leaving: Option<Leaving>,
    origins: compare::Origins,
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

/// Files of the device by their paths, as far as the window has asked for them since the
/// last load.
type DeviceFiles = BTreeMap<String, DeviceFile>;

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
        }
    }

    /// Returns whether the window has a device, or tries to reach one.
    pub fn is_on(&self) -> bool {
        !matches!(self.link, Link::Disconnected(_))
    }

    /// Returns whether the window shows something of a device, which AI clients do not see.
    pub fn is_private(&self) -> bool {
        !matches!(self.link, Link::Disconnected(Cause::User))
    }

    /// Returns the question for the port. It lists the ports, and opens none.
    pub fn chooser(&self, last: Option<crate::kept::LastBoard>) -> Chooser {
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
        while let Some(message) = self.link.worker().and_then(Worker::next) {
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
            && !files.contains_key(path)
        {
            let file = match DevicePath::new(path) {
                Ok(path) => {
                    worker.ask(Request::Digest(path));
                    DeviceFile::Asked
                }
                Err(error) => DeviceFile::Unreadable(error.to_string()),
            };
            files.insert(path.to_owned(), file);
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

    /// Returns the state after a message of the thread.
    fn after(self, message: Message) -> Self {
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
                files: DeviceFiles::new(),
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
                if has_restarted || board.reading.state.load != reading.state.load {
                    files.clear();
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
                    files: DeviceFiles::new(),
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
                files.insert(path.to_string(), file);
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
