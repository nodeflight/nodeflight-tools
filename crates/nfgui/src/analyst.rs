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

//! Compiler beside the window.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use nf_app::{Analysis, Snapshot};

use crate::host::Wake;

/// Thread that runs the compiler on snapshots of a project.
///
/// A snapshot that arrives while the compiler runs replaces those that wait, so
/// a fast series of edits leaves no backlog. The thread ends with this value.
pub struct Analyst {
    snapshots: Sender<Snapshot>,
    results: Receiver<Analysis>,
}

impl Analyst {
    /// Starts the thread. `wake` runs after each result.
    pub fn new(wake: Wake) -> Self {
        let (snapshots, waiting) = channel::<Snapshot>();
        let (finished, results) = channel();
        thread::spawn(move || {
            while let Ok(first) = waiting.recv() {
                let last = waiting.try_iter().last().unwrap_or(first);
                if finished.send(last.analyse()).is_err() {
                    return;
                }
                wake();
            }
        });
        Self { snapshots, results }
    }

    /// Asks for the analysis of a snapshot.
    pub fn analyse(&self, snapshot: Snapshot) {
        // The thread ends early only by a panic, which has its message on standard
        // error. The state then stays unchecked.
        let _ = self.snapshots.send(snapshot);
    }

    /// Returns the last result since the last call.
    pub fn poll(&self) -> Option<Analysis> {
        self.results.try_iter().last()
    }
}
