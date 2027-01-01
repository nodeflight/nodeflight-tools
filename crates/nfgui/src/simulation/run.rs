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

//! Run of a scenario in a thread beside the window.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use nf_app::{ProjectScenarios, Version};
use nf_core::diagnostic::Diagnostic;
use nf_core::model::SourceFile;
use nf_core::netlist::Directory;
use nf_sim::{Firmware, SimulatedTime, Simulation, SimulationError, Stop};

use super::curves::{self, Curves, Tested};
use crate::host::{FirmwareStart, Wake};
use crate::plotter::MAX_SAMPLES;

/// What a run is of.
#[derive(Debug, Clone)]
pub struct Subject {
    pub origin: Origin,
    /// Scenario, with its path relative to the directory of the project.
    pub file: SourceFile,
    /// State of the project.
    pub version: Version,
}

/// Where a scenario comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    File,
    /// Draft with this title.
    Draft(String),
}

impl Subject {
    /// Returns the name for the user.
    pub fn name(&self) -> &str {
        match &self.origin {
            Origin::File => &self.file.name,
            Origin::Draft(title) => title,
        }
    }
}

/// Run that has ended.
pub struct Finished {
    pub subject: Subject,
    pub outcome: Result<Results, Failure>,
}

/// Results of a completed run.
pub struct Results {
    pub duration: SimulatedTime,
    /// In the order of the scenario.
    pub checks: Vec<Check>,
    pub warnings: Vec<Diagnostic>,
}

/// Limit of a signal with its result, as texts.
pub struct Check {
    pub signal: String,
    pub limit: String,
    pub is_passed: bool,
    /// Values that decide the result, with their times.
    pub details: Option<String>,
}

/// Reason why a run has no results.
pub enum Failure {
    Simulation(SimulationError),
    /// The thread has ended without a result.
    Lost,
}

/// Scenario that runs.
pub struct Run {
    pub subject: Subject,
    stop: Stop,
    result: Receiver<Result<(Results, Curves), SimulationError>>,
}

impl Run {
    /// Starts the run. `directory` is the one of the project, and `wake` runs at the end.
    pub fn start(
        subject: Subject,
        scenarios: ProjectScenarios,
        directory: PathBuf,
        program: PathBuf,
        start: FirmwareStart,
        wake: Wake,
    ) -> Self {
        let (sender, result) = channel();
        let stop = Stop::default();
        let (own, request) = (subject.clone(), stop.clone());
        thread::spawn(move || {
            let results = simulate(&scenarios, directory, own, &program, &start, &request);
            // The window can be closed by now.
            let _ = sender.send(results);
            wake();
        });
        Self {
            subject,
            stop,
            result,
        }
    }

    pub fn stop(&self) {
        self.stop.request();
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.is_requested()
    }

    /// Returns the result, and the recorded signals of a completed run; `None` while the
    /// scenario runs.
    pub fn poll(&self) -> Option<(Finished, Option<Curves>)> {
        let mut curves = None;
        let outcome = match self.result.try_recv() {
            Ok(Ok((results, own))) => {
                curves = Some(own);
                Ok(results)
            }
            Ok(Err(error)) => Err(Failure::Simulation(error)),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(Failure::Lost),
        };
        let subject = self.subject.clone();
        Some((Finished { subject, outcome }, curves))
    }

    /// Waits for the end.
    pub fn finish(self) {
        let _ = self.result.recv();
    }
}

fn simulate(
    scenarios: &ProjectScenarios,
    directory: PathBuf,
    subject: Subject,
    program: &Path,
    start: &FirmwareStart,
    stop: &Stop,
) -> Result<(Results, Curves), SimulationError> {
    let name = subject.name().to_owned();
    let scenario = directory.join(&subject.file.name);
    let loaded = scenarios.load(&Directory(directory), subject.file);
    let loaded = loaded.map_err(SimulationError::Files)?;
    let simulation = Simulation::new(&loaded)?;
    // The checks of the files do not look at the request.
    if stop.is_requested() {
        return Err(SimulationError::Stopped);
    }
    let firmware = Firmware {
        program,
        // The firmware ends with the editor, however that one ends.
        #[cfg(target_os = "linux")]
        launcher: Some(nf_sim::Launcher {
            program: &start.launcher,
            arguments: &[crate::LAUNCH],
        }),
        limit: start.limit,
    };
    // A path of a file has a directory.
    let directory = scenario.parent().unwrap_or(Path::new(""));
    let simulated = simulation.run(firmware, directory, stop)?;
    let tested = Tested::of(&loaded);
    let paths = simulated.records.paths();
    let (bench, duration) = (simulation.bench(), simulated.duration);
    let curves = curves::read(name, bench, paths, tested, duration, MAX_SAMPLES)?;
    let checks = simulated.checks.iter().map(|check| Check {
        signal: check.signal.to_string(),
        limit: check.result.limit().to_string(),
        is_passed: check.result.is_passed(),
        details: check.result.details(),
    });
    let results = Results {
        duration: simulated.duration,
        checks: checks.collect(),
        warnings: simulation.warnings().cloned().collect(),
    };
    Ok((results, curves))
}
