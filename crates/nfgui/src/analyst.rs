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

use std::cell::OnceCell;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use nf_app::{Analysis, Snapshot};
use nf_core::compile::{Compiled, Signals, signals};
use nf_device::build::Build;

use crate::host::Wake;

/// Result of the compiler for a state of the project.
pub struct Analysed {
    pub findings: Analysis,
    /// `None` for a project with errors.
    output: Option<Output>,
}

/// Output of the compiler.
struct Output {
    compiled: Compiled,
    project: Snapshot,
    /// Follows from the output. Only a connected device needs it, and then in each frame.
    build: OnceCell<Result<Arc<Build>, Vec<String>>>,
    /// Only the values of a device need them.
    signals: OnceCell<Signals>,
}

impl Analysed {
    /// Runs the compiler once.
    fn new(snapshot: &Snapshot) -> Self {
        let (findings, compiled) = snapshot.compile();
        let output = compiled.map(|compiled| Output {
            compiled,
            project: snapshot.clone(),
            build: OnceCell::new(),
            signals: OnceCell::new(),
        });
        Self { findings, output }
    }

    /// Returns the sources of the wires; `None` for a project with errors.
    pub fn signals(&self) -> Option<&Signals> {
        let Output {
            project, signals, ..
        } = self.output.as_ref()?;
        Some(signals.get_or_init(|| self::signals(project.project())))
    }

    /// Returns the output as a build, or the reasons why its files do not belong together.
    /// `None` for a project with errors. `project` is the path of the project in messages.
    pub fn build(&self, project: &Path) -> Option<Result<&Arc<Build>, &[String]>> {
        let Output {
            compiled, build, ..
        } = self.output.as_ref()?;
        let build = build.get_or_init(|| {
            let build = Build::of_project(project, compiled);
            build.map(Arc::new).map_err(|failure| failure.messages())
        });
        Some(build.as_ref().map_err(Vec::as_slice))
    }
}

/// Thread that runs the compiler on snapshots of a project.
///
/// A snapshot that arrives while the compiler runs replaces those that wait, so
/// a fast series of edits leaves no backlog. The thread ends with this value.
pub struct Analyst {
    snapshots: Sender<Snapshot>,
    results: Receiver<Analysed>,
}

impl Analyst {
    /// Starts the thread. `wake` runs after each result.
    pub fn new(wake: Wake) -> Self {
        let (snapshots, waiting) = channel::<Snapshot>();
        let (finished, results) = channel();
        thread::spawn(move || {
            while let Ok(first) = waiting.recv() {
                let last = waiting.try_iter().last().unwrap_or(first);
                if finished.send(Analysed::new(&last)).is_err() {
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
    pub fn poll(&self) -> Option<Analysed> {
        self.results.try_iter().last()
    }
}
