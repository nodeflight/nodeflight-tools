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

use std::sync::Arc;
use std::time::Duration;

use nf_device::connect::PortInfo;
use nf_device::state::State;
use nfcp::state::ChipId;

use crate::document::Document;
use crate::host::Wake;
use worker::{End, Leaving, Message, Reading, Worker};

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
    Ended {
        port: PortInfo,
        end: End,
    },
}

/// Device with its last state.
struct Board {
    /// `None` on a target without a chip.
    chip: Option<ChipId>,
    reading: Reading,
    /// Restarts since the connection.
    restarts: usize,
}

impl Device {
    pub fn new(access: Arc<dyn DeviceAccess>, wake: Wake) -> Self {
        Self {
            access,
            wake,
            link: Link::Disconnected(Cause::User),
            leaving: None,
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
        let worker = Worker::start(access, port.path.clone(), last, wake);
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

    /// Takes the messages of the thread. Returns the port of a device that has answered for
    /// the first time.
    pub fn poll(&mut self) -> Option<PortInfo> {
        let mut found = None;
        while let Some(message) = self.link.worker().and_then(Worker::next) {
            if let (Message::Connected { .. }, Link::Opening { port, .. }) = (&message, &self.link)
            {
                found = Some(port.clone());
            }
            let link = std::mem::replace(&mut self.link, Link::Disconnected(Cause::User));
            self.link = link.after(message);
        }
        found
    }

    /// Compares the device with the open project. `None` without a present state.
    pub fn verdict(&self, document: Option<&Document>) -> Option<Verdict> {
        match &self.link {
            Link::Connected { board, .. } => Some(Verdict::new(&board.reading.state, document)),
            Link::Disconnected(_) | Link::Opening { .. } | Link::Lost { .. } => None,
        }
    }
}

impl Link {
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
                refusal: None,
            },
            (
                Self::Opening { port, .. } | Self::Connected { port, .. } | Self::Lost { port, .. },
                Message::Ended(end),
            ) => Self::Disconnected(Cause::Ended { port, end }),
            (
                Self::Connected {
                    port,
                    worker,
                    mut board,
                    ..
                },
                Message::State {
                    reading,
                    has_restarted,
                },
            ) => {
                board.take(reading, has_restarted);
                Self::Connected {
                    port,
                    worker,
                    board,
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
                    reading,
                    has_restarted,
                },
            ) => {
                board.take(reading, has_restarted);
                Self::Connected {
                    port,
                    worker,
                    board,
                    refusal: None,
                }
            }
            (
                Self::Connected {
                    port,
                    worker,
                    board,
                    ..
                },
                Message::Refused(reason),
            ) => Self::Connected {
                port,
                worker,
                board,
                refusal: Some(reason),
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
                Message::Lost(error),
            ) => Self::Lost {
                port,
                worker,
                board,
                error,
            },
            // The thread sends no state or loss before the device is known, and no
            // refusal while it is lost.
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
