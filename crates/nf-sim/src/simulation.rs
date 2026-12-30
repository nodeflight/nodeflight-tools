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

//! Run of a scenario: from its loaded files to the results of its checks.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::{self, Display};
use std::fs::File;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;

use nf_core::Shown;
use nf_core::catalog::Location;
use nf_core::compile::bench::{Bench, build};
use nf_core::compile::scenario::{SignalLimits, resolve};
use nf_core::diagnostic::Diagnostic;
use nf_core::model::{BoolLimit, FloatLimit, LoadedScenario, ProjectPath, SignalReference};
use nf_record::Reader;
use tempfile::TempDir;

use crate::bool_limit::{BoolOutcome, evaluate_bool};
use crate::clock::Clock;
use crate::configuration::{Configuration, ConfigurationError};
use crate::identity::{IdentityValue, RecordError};
use crate::image::Image;
use crate::limit::{Outcome, evaluate};
#[cfg(target_os = "linux")]
use crate::process::Launcher;
use crate::recording::Recording;
use crate::stimulus::Stimulus;
use crate::stop::Stop;
use crate::value::SimulatedTime;
use crate::waveform::signal;

/// Native firmware that runs a scenario.
#[derive(Debug, Clone, Copy)]
pub struct Firmware<'a> {
    /// The program of the build that exported the catalog of the scenario.
    pub program: &'a Path,
    /// As in [`Batch`](crate::Batch).
    #[cfg(target_os = "linux")]
    pub launcher: Option<Launcher<'a>>,
    /// Wall-clock time after which the run is ended.
    pub limit: Duration,
}

/// Scenario with its test bench and the configuration for the firmware.
#[derive(Debug, Clone)]
pub struct Simulation<'s> {
    loaded: &'s LoadedScenario,
    bench: Bench<'s>,
    configuration: Configuration,
}

/// Completed run of a scenario.
#[derive(Debug)]
pub struct Simulated<'s> {
    pub duration: SimulatedTime,
    /// In the order of the scenario.
    pub checks: Vec<CheckedLimit<'s>>,
    pub records: Records,
}

/// Records of a run, one per schedule with recorded signals. Dropping them removes
/// the files.
#[derive(Debug)]
pub struct Records {
    /// Holds the files.
    _directory: TempDir,
    paths: Vec<PathBuf>,
}

impl Records {
    /// Returns the paths of the files, sorted.
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

/// Limit of a signal with its result.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckedLimit<'s> {
    pub signal: &'s SignalReference,
    pub result: LimitResult<'s>,
}

/// Limit with its result, by the type of the signal.
#[derive(Debug, Clone, PartialEq)]
pub enum LimitResult<'s> {
    Float {
        limit: &'s FloatLimit,
        outcome: Outcome,
    },
    Bool {
        limit: &'s BoolLimit,
        outcome: BoolOutcome,
    },
}

impl LimitResult<'_> {
    pub fn is_passed(&self) -> bool {
        match self {
            Self::Float { outcome, .. } => outcome.is_passed(),
            Self::Bool { outcome, .. } => outcome.is_passed(),
        }
    }

    /// Returns the node of the limit.
    pub fn limit(&self) -> &dyn Display {
        match self {
            Self::Float { limit, .. } => limit,
            Self::Bool { limit, .. } => limit,
        }
    }
}

/// Reason why a scenario has no results.
#[derive(Debug, Clone, PartialEq)]
pub enum SimulationError {
    /// The files of the scenario have errors: at least one, sorted.
    Files(Vec<Diagnostic>),
    /// An item of the scenario has an error that shows only in the run.
    At { place: Location, error: String },
    /// [`Stop`] ended the run.
    Stopped,
    /// The firmware did not complete the simulation.
    Firmware {
        error: String,
        /// Log of the firmware, which tells how far it came.
        log: String,
    },
    /// The firmware is of another build than the catalog of the scenario. The text has a line
    /// with its code per value that differs.
    OtherBuild(String),
    /// Text of any other error, with its code.
    Other(String),
}

impl Display for SimulationError {
    /// Writes one line per error, without the log of the firmware.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Files(diagnostics) => {
                let lines: Vec<_> = diagnostics.iter().map(Diagnostic::to_string).collect();
                f.write_str(&lines.join("\n"))
            }
            // The form of a diagnostic.
            Self::At { place, error } => {
                let Location { path, position } = place;
                let (line, column) = (position.line, position.column);
                write!(f, "{}:{line}:{column}: error: {error}", Shown(path))
            }
            Self::Stopped => f.write_str("[run error]: Stopped by request"),
            Self::Firmware { error, .. } | Self::OtherBuild(error) | Self::Other(error) => {
                f.write_str(error)
            }
        }
    }
}

impl Error for SimulationError {}

impl<'s> Simulation<'s> {
    /// Builds the test bench of a scenario and compiles it.
    pub fn new(loaded: &'s LoadedScenario) -> Result<Self, SimulationError> {
        let resolved = resolve(loaded).map_err(SimulationError::Files)?;
        let bench = build(loaded, &resolved).map_err(SimulationError::Files)?;
        let configuration = Configuration::compile(bench.project.clone());
        let configuration = configuration.map_err(|error| match error {
            ConfigurationError::Project(diagnostics) => SimulationError::Files(diagnostics),
            ConfigurationError::Image(error) => SimulationError::Other(error.to_string()),
        })?;
        Ok(Self {
            loaded,
            bench,
            configuration,
        })
    }

    pub fn bench(&self) -> &Bench<'s> {
        &self.bench
    }

    pub fn configuration(&self) -> &Configuration {
        &self.configuration
    }

    /// Returns the warnings of the test bench, then those of the compiler.
    pub fn warnings(&self) -> impl Iterator<Item = &Diagnostic> {
        let compiler = &self.configuration.diagnostics;
        self.bench.warnings.iter().chain(compiler)
    }

    /// Runs the scenario, and checks the recorded signals against their limits.
    ///
    /// The paths of the records that the scenario plays start at `directory`, the
    /// one of the scenario.
    pub fn run(
        &self,
        firmware: Firmware<'_>,
        directory: &Path,
        stop: &Stop,
    ) -> Result<Simulated<'s>, SimulationError> {
        let (loaded, bench) = (self.loaded, &self.bench);
        let duration = &loaded.scenario().content().duration;
        let span = duration.span;
        let duration = SimulatedTime::from_seconds(duration.value.exact());
        let duration =
            duration.map_err(|error| failure_at(&loaded.scenario().location(span), error))?;
        let clocks = clocks(bench)?;
        let inputs = stimuli(loaded, bench, &clocks, duration, directory)?;

        let records = tempfile::Builder::new().prefix("nf-sim-records-").tempdir();
        let records = records.map_err(|error| {
            SimulationError::Other(format!(
                "[io error]: Cannot create temporary directory: {error}"
            ))
        })?;
        let image = &self.configuration.image;
        let paths = run_firmware(firmware, image, duration, &inputs, records.path(), stop)?;
        let checked = self.configuration.identity.check(&paths);
        checked.map_err(|mut error| {
            // The temporary directory says nothing to the user.
            if let RecordError::Read { path, .. } | RecordError::Identity { path, .. } = &mut error
            {
                *path = PathBuf::from(file_name(path));
            }
            let text = error.to_string();
            match error {
                RecordError::Identity { mismatches, .. }
                    if mismatches.iter().any(|m| m.value == IdentityValue::BuildId) =>
                {
                    SimulationError::OtherBuild(text)
                }
                _ => SimulationError::Other(text),
            }
        })?;
        let recordings = read_records(bench, &clocks, duration, &paths)?;
        Ok(Simulated {
            duration,
            checks: evaluate_checks(loaded, bench, &clocks, duration, &recordings)?,
            records: Records {
                _directory: records,
                paths,
            },
        })
    }
}

/// Runs the firmware. Returns the paths of the records, which are in the empty
/// directory `output`.
#[cfg(target_os = "linux")]
fn run_firmware(
    firmware: Firmware<'_>,
    image: &Image,
    duration: SimulatedTime,
    inputs: &[Stimulus],
    output: &Path,
    stop: &Stop,
) -> Result<Vec<PathBuf>, SimulationError> {
    use crate::process::{Batch, End, RunError};

    let batch = Batch {
        program: firmware.program,
        launcher: firmware.launcher,
        image,
        duration,
        inputs,
        output,
        limit: firmware.limit,
        stop,
    };
    let report = batch.start().and_then(|running| running.wait());
    let report = report.map_err(|error| match error {
        RunError::Stopped => SimulationError::Stopped,
        error => SimulationError::Other(error.to_string()),
    })?;
    match report.end {
        End::Finished { records } => Ok(records),
        end => Err(SimulationError::Firmware {
            error: end.to_string(),
            log: report.log.text,
        }),
    }
}

/// Reports that the platform cannot run the firmware.
#[cfg(not(target_os = "linux"))]
fn run_firmware(
    _firmware: Firmware<'_>,
    _image: &Image,
    _duration: SimulatedTime,
    _inputs: &[Stimulus],
    _output: &Path,
    _stop: &Stop,
) -> Result<Vec<PathBuf>, SimulationError> {
    let error = "[platform error]: Unsupported platform, expected Linux";
    Err(SimulationError::Other(error.to_owned()))
}

/// Returns the last part of a path.
fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Returns an error of the simulation at a place of the scenario.
fn failure_at(place: &Location, error: impl Display) -> SimulationError {
    SimulationError::At {
        place: place.clone(),
        error: error.to_string(),
    }
}

fn unreadable(path: &Path, error: &io::Error) -> SimulationError {
    let name = file_name(path);
    SimulationError::Other(format!("[io error]: Cannot read {}: {error}", Shown(&name)))
}

/// Returns the clocks of the schedules by name.
fn clocks<'b>(bench: &'b Bench<'_>) -> Result<BTreeMap<&'b str, Clock>, SimulationError> {
    let clocks = bench.schedules.iter().map(|schedule| {
        let name = schedule.name.as_str();
        let clock = Clock::of_schedule(&schedule.clock);
        let clock =
            clock.map_err(|error| SimulationError::Other(format!("{error}, schedule {name}")))?;
        Ok((name, clock))
    });
    clocks.collect()
}

/// Returns the clock of a schedule that a signal of the bench is on.
fn clock_of<'c>(clocks: &'c BTreeMap<&str, Clock>, schedule: &str) -> &'c Clock {
    // The schedules of the signals are those of the bench.
    clocks.get(schedule).expect("bench has the schedule")
}

/// Returns the values of the inputs. The paths of records start at the directory
/// of the scenario.
fn stimuli(
    loaded: &LoadedScenario,
    bench: &Bench<'_>,
    clocks: &BTreeMap<&str, Clock>,
    duration: SimulatedTime,
    directory: &Path,
) -> Result<Vec<Stimulus>, SimulationError> {
    let stimuli = bench.inputs.iter().map(|input| {
        let place = loaded.scenario().location(input.signal.span);
        let open =
            |path: &ProjectPath| File::open(directory.join(path.as_str())).map(BufReader::new);
        let signal = signal(&input.values, duration, open);
        let signal = signal.map_err(|error| failure_at(&place, error))?;
        let channel = nf_record::Name::new(input.channel.as_str());
        let channel = channel.expect("bench has names of channels");
        let clock = clock_of(clocks, &input.schedule);
        Stimulus::new(channel, clock.clone(), signal).map_err(|error| failure_at(&place, error))
    });
    stimuli.collect()
}

/// Reads the records of the run by schedule, and checks that they have every
/// recorded signal.
fn read_records(
    bench: &Bench<'_>,
    clocks: &BTreeMap<&str, Clock>,
    duration: SimulatedTime,
    records: &[PathBuf],
) -> Result<BTreeMap<String, Recording>, SimulationError> {
    let mut recordings = BTreeMap::new();
    for path in records {
        let schedule = path.file_stem().unwrap_or_default().to_string_lossy();
        let name = file_name(path);
        let Some(clock) = clocks.get(&*schedule) else {
            let error = format!("[record error]: Unknown schedule of {}", Shown(&name));
            return Err(SimulationError::Other(error));
        };
        let failed =
            |error: &dyn Display| SimulationError::Other(format!("{error} in {}", Shown(&name)));
        let file = File::open(path).map_err(|error| unreadable(path, &error))?;
        let reader = Reader::new(BufReader::new(file)).map_err(|error| failed(&error))?;
        let outputs = bench.outputs.iter();
        let outputs = outputs.filter(|output| *output.schedule == *schedule);
        let channels = outputs.map(|output| (output.channel.as_str(), output.limits.signal_type()));
        let recording = Recording::read(reader, clock, duration, channels, |channel| {
            let mut outputs = bench.outputs.iter();
            outputs.any(|output| output.channel == channel && !output.limits.is_empty())
        });
        let recording = recording.map_err(|error| failed(&error))?;
        recordings.insert(schedule.into_owned(), recording);
    }
    let mut outputs = bench.outputs.iter();
    match outputs.find(|output| !recordings.contains_key(output.schedule.as_str())) {
        Some(output) => Err(SimulationError::Other(format!(
            "[record error]: Missing record {}.nfrec",
            output.schedule
        ))),
        None => Ok(recordings),
    }
}

/// Evaluates every limit, in the order of the scenario.
fn evaluate_checks<'s>(
    loaded: &'s LoadedScenario,
    bench: &Bench<'s>,
    clocks: &BTreeMap<&str, Clock>,
    duration: SimulatedTime,
    recordings: &BTreeMap<String, Recording>,
) -> Result<Vec<CheckedLimit<'s>>, SimulationError> {
    let checks = &loaded.scenario().content().checks;
    let mut checked = Vec::new();
    for check in checks {
        let mut outputs = bench.outputs.iter();
        let output = outputs.find(|output| *output.signal == check.signal.value);
        let output = output.expect("bench records every checked signal");
        let signal = output.signal;
        let failed = |limit: &dyn Display, error: &dyn Display| {
            let place = loaded.scenario().location(check.signal.span);
            failure_at(&place, format!("{error}: {limit}"))
        };
        let recording = &recordings[output.schedule.as_str()];
        let runs = || clock_of(clocks, &output.schedule).runs(duration);
        match &output.limits {
            SignalLimits::Float(limits) => {
                let values = recording.floats(&output.channel);
                for &limit in limits {
                    let outcome = evaluate(limit, runs().zip(values.iter().copied()));
                    let outcome = outcome.map_err(|error| failed(limit, &error))?;
                    let result = LimitResult::Float { limit, outcome };
                    checked.push(CheckedLimit { signal, result });
                }
            }
            SignalLimits::Bool(limits) => {
                let values = recording.bools(&output.channel);
                for &limit in limits {
                    let outcome = evaluate_bool(limit, runs().zip(values.iter().copied()));
                    let outcome = outcome.map_err(|error| failed(limit, &error))?;
                    let result = LimitResult::Bool { limit, outcome };
                    checked.push(CheckedLimit { signal, result });
                }
            }
        }
    }
    Ok(checked)
}
