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

//! Panel with the scenarios of the project, which runs one at a time with the native firmware.

mod curves;
mod run;
mod view;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use nf_app::ScenarioList;
use nf_core::Shown;
use nf_core::model::SourceFile;
use nf_core::netlist::Directory;
use nf_sim::SimulationError;

use crate::document::Document;
use crate::host::{FirmwareStart, Wake};
use run::{Failure, Finished, Run, Subject};

#[cfg(test)]
pub use curves::ScheduleCurves;
pub use curves::{Curves, Recorded, is_type};
pub use view::show;

/// Scenarios of the open project, and the last result of one.
pub struct SimulationPanel {
    /// Native firmware that the user has chosen on this computer.
    program: Option<PathBuf>,
    start: FirmwareStart,
    wake: Wake,
    /// Scenarios as of the last search, by path relative to the directory of the project.
    scenarios: ScenarioList,
    search: Search,
    /// Path of the selected scenario.
    chosen: Option<String>,
    activity: Activity,
    /// Last run that has ended, unless another one runs.
    last: Option<Finished>,
}

/// End of a run.
pub enum Ended {
    Completed(Curves),
    /// The run has no results.
    Failed,
}

/// State of the list.
enum Search {
    /// The files can be others by now. The search begins when the panel shows the list.
    Due,
    Running(Receiver<ScenarioList>),
    Done,
}

/// What the thread beside the window does.
enum Activity {
    Idle,
    Running(Run),
    /// The project of the run is closed, and the firmware can still be there.
    Leaving(Run),
}

impl SimulationPanel {
    /// `wake` runs after each result of a thread.
    pub fn new(program: Option<PathBuf>, start: FirmwareStart, wake: Wake) -> Self {
        Self {
            program,
            start,
            wake,
            scenarios: ScenarioList::default(),
            search: Search::Due,
            chosen: None,
            activity: Activity::Idle,
            last: None,
        }
    }

    pub fn program(&self) -> Option<&Path> {
        self.program.as_deref()
    }

    pub fn set_program(&mut self, program: PathBuf) {
        self.program = Some(program);
    }

    /// Searches again when the panel shows the list for the next time.
    pub fn outdate(&mut self) {
        self.search = Search::Due;
    }

    /// Ends the run and forgets everything about the project.
    pub fn end_project(&mut self) {
        self.stop();
        self.activity = match std::mem::replace(&mut self.activity, Activity::Idle) {
            Activity::Idle => Activity::Idle,
            Activity::Running(run) | Activity::Leaving(run) => Activity::Leaving(run),
        };
        self.scenarios = ScenarioList::default();
        self.search = Search::Due;
        self.chosen = None;
        self.last = None;
    }

    /// Ends the run and waits for that, so that the program leaves no temporary directory.
    pub fn finish(&mut self) {
        self.stop();
        match std::mem::replace(&mut self.activity, Activity::Idle) {
            Activity::Idle => {}
            Activity::Running(run) | Activity::Leaving(run) => run.finish(),
        }
    }

    /// Asks the run to end.
    pub fn stop(&self) {
        if let Activity::Running(run) = &self.activity {
            run.stop();
        }
    }

    /// Takes what the threads have done. Returns the end of a run of the open project.
    pub fn poll(&mut self) -> Option<Ended> {
        let mut ended = None;
        match &self.activity {
            Activity::Idle => {}
            Activity::Running(run) => {
                if let Some((finished, curves)) = run.poll() {
                    ended = Some(curves.map_or(Ended::Failed, Ended::Completed));
                    self.last = Some(finished);
                    self.activity = Activity::Idle;
                }
            }
            Activity::Leaving(run) => {
                if run.poll().is_some() {
                    self.activity = Activity::Idle;
                }
            }
        }
        if let Search::Running(result) = &self.search {
            match result.try_recv() {
                Ok(scenarios) => {
                    self.scenarios = scenarios;
                    self.search = Search::Done;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.search = Search::Done,
            }
        }
        ended
    }

    /// Returns whether the last result is of the present project and scenario.
    pub fn is_current(&self, document: &Document) -> bool {
        let last = self.last.as_ref();
        last.is_some_and(|last| !self.is_outdated(document, &last.subject))
    }

    /// Runs a scenario with the present texts of the project, unless another one runs. Returns
    /// the end of a run that does not start.
    pub fn run(&mut self, document: &Document, path: &str) -> Option<Ended> {
        let (Activity::Idle, Some(program)) = (&self.activity, &self.program) else {
            return None;
        };
        let scenarios = document.scenarios();
        let version = scenarios.version();
        let read = fs::read(document.directory().join(path));
        let bytes = read.as_ref().map_or_else(|_| Vec::new(), Clone::clone);
        let name = path.to_owned();
        let file = SourceFile { name, bytes };
        let subject = Subject { file, version };
        if let Err(error) = read {
            let error = format!("[io error]: Cannot read {}: {error}", Shown(path));
            let outcome = Err(Failure::Simulation(SimulationError::Other(error)));
            self.last = Some(Finished { subject, outcome });
            return Some(Ended::Failed);
        }
        // The list has the text that runs. A search that is under way can have read an older one.
        let mut listed = self.scenarios.iter_mut();
        if let Some(listed) = listed.find(|listed| listed.name == path) {
            listed.bytes.clone_from(&subject.file.bytes);
        }
        if matches!(self.search, Search::Running(_)) {
            self.search = Search::Due;
        }
        self.last = None;
        self.activity = Activity::Running(Run::start(
            subject,
            scenarios,
            document.directory().to_owned(),
            program.clone(),
            self.start.clone(),
            self.wake.clone(),
        ));
        None
    }

    /// Begins a search that is due.
    fn search(&mut self, document: &Document) {
        if !matches!(self.search, Search::Due) {
            return;
        }
        let scenarios = document.scenarios();
        let storage = Directory(document.directory().to_owned());
        let wake = self.wake.clone();
        let (sender, result) = channel();
        thread::spawn(move || {
            // The project can be closed in the meantime.
            let _ = sender.send(scenarios.list(&storage));
            wake();
        });
        self.search = Search::Running(result);
    }

    /// Returns whether the project or the scenario is another one since a run.
    fn is_outdated(&self, document: &Document, subject: &Subject) -> bool {
        let mut listed = self.scenarios.iter();
        let listed = listed.find(|listed| listed.name == subject.file.name);
        let is_same_file = match listed {
            Some(listed) => listed.bytes == subject.file.bytes,
            None => !matches!(self.search, Search::Done),
        };
        subject.version != document.version() || !is_same_file
    }
}
