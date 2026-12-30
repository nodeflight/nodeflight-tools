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

//! Run of a scenario.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::{self, File};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};

use nf_core::Shown;
use nf_core::catalog::Location;
use nf_core::compile::OutputFile;
use nf_core::compile::bench::{Bench, build};
use nf_core::compile::scenario::{SignalLimits, resolve};
use nf_core::diagnostic::Diagnostic;
use nf_core::format::{FileKind, Format, unknown_suffix, unsupported_suffix};
use nf_core::model::{LoadedScenario, ProjectPath};
use nf_core::output::OutputDirectory;
use nf_record::Reader;
use nf_sim::{
    Clock, Configuration, ConfigurationError, RecordError, Recording, SimulatedTime, Stimulus,
    Stop, evaluate, evaluate_bool, signal,
};

use crate::cli::RunArgs;
use crate::firmware;
use crate::report::{CheckedLimit, LimitResult, Report, Verdict};
use crate::{Failure, Status};

const TEXT_REPORT: &str = "report.txt";
const JSON_REPORT: &str = "report.json";

/// Result of a run whose output is written.
pub struct Checked {
    pub verdict: Verdict,
    /// Text form of the report.
    pub text: String,
}

/// Runs the only scenario of the command line.
pub fn run(arguments: &RunArgs, scenario: &Path, stop: &Stop) -> Result<Status, Failure> {
    let output = OutputDirectory::check(&arguments.out).map_err(Failure::Run)?;
    let checked = simulate(arguments, scenario, &output, stop, &mut io::stderr())?;
    let written = io::stdout().write_all(checked.text.as_bytes());
    written.map_err(Failure::output)?;
    Ok(match checked.verdict {
        Verdict::Passed => Status::Success,
        Verdict::Failed => Status::Failed,
    })
}

/// Runs the scenario at `path`, and writes its reports and records. The warnings
/// and the log of a firmware that fails go to `log`.
pub fn simulate(
    arguments: &RunArgs,
    path: &Path,
    output: &OutputDirectory,
    stop: &Stop,
    log: &mut dyn Write,
) -> Result<Checked, Failure> {
    let loaded = load(path)?;
    let resolved = resolve(&loaded).map_err(Failure::Files)?;
    let bench = build(&loaded, &resolved).map_err(Failure::Files)?;
    let configuration = Configuration::compile(bench.project.clone());
    let configuration = configuration.map_err(|error| match error {
        ConfigurationError::Project(diagnostics) => Failure::Files(diagnostics),
        ConfigurationError::Image(error) => Failure::Run(error.to_string()),
    })?;
    print_diagnostics(&bench.warnings, log)?;
    print_diagnostics(&configuration.diagnostics, log)?;

    let scenario = loaded.scenario().content();
    let duration = SimulatedTime::from_seconds(scenario.duration.value.exact());
    let duration = duration.map_err(|error| {
        let place = loaded.scenario().location(scenario.duration.span);
        failure_at(&place, error)
    })?;
    let clocks = clocks(&bench)?;
    let directory = path.parent().unwrap_or(Path::new(""));
    let inputs = stimuli(&loaded, &bench, &clocks, duration, directory)?;

    let scratch = tempfile::Builder::new().prefix("nfsim-").tempdir();
    let scratch = scratch.map_err(|error| {
        Failure::Run(format!(
            "[io error]: Cannot create temporary directory: {error}"
        ))
    })?;
    let records = firmware::run(
        arguments,
        &configuration.image,
        duration,
        &inputs,
        scratch.path(),
        stop,
        log,
    )?;
    let checked = configuration.identity.check(&records);
    checked.map_err(|mut error| {
        // The temporary directory says nothing to the user.
        if let RecordError::Read { path, .. } | RecordError::Identity { path, .. } = &mut error {
            *path = PathBuf::from(file_name(path));
        }
        Failure::Run(error.to_string())
    })?;
    let recordings = read_records(&bench, &clocks, duration, &records)?;
    let checks = evaluate_checks(&loaded, &bench, &clocks, duration, &recordings)?;

    let report = Report {
        scenario: file_name(path),
        duration,
        identity: &configuration.identity,
        bench: &bench,
        checks,
    };
    let text = report.to_text();
    let mut files = vec![
        file(TEXT_REPORT, text.clone().into_bytes()),
        file(JSON_REPORT, report.to_json().into_bytes()),
    ];
    for path in &records {
        let bytes = fs::read(path).map_err(|error| unreadable(path, &error))?;
        files.push(file(&file_name(path), bytes));
    }
    if stop.is_requested() {
        return Err(Failure::Stopped);
    }
    output.write(&files).map_err(Failure::Run)?;
    Ok(Checked {
        verdict: report.verdict(),
        text,
    })
}

fn file(name: &str, bytes: Vec<u8>) -> OutputFile {
    OutputFile {
        name: name.to_owned(),
        bytes,
    }
}

/// Returns the last part of a path.
pub fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn load(path: &Path) -> Result<LoadedScenario, Failure> {
    let name = path.display().to_string();
    match FileKind::of_path(&name) {
        // A missing file has its error whatever its name is.
        Some(FileKind::Kdl(Format::Scenario)) => LoadedScenario::open(path).map_err(Failure::Files),
        _ if !path.is_file() => LoadedScenario::open(path).map_err(Failure::Files),
        Some(_) => Err(Failure::Files(vec![unsupported_suffix(&name)])),
        None => Err(Failure::Files(vec![unknown_suffix(&name)])),
    }
}

/// Prints diagnostics, one per line.
fn print_diagnostics(diagnostics: &[Diagnostic], log: &mut dyn Write) -> Result<(), Failure> {
    let text: String = diagnostics.iter().map(|d| format!("{d}\n")).collect();
    let written = log.write_all(text.as_bytes());
    written.map_err(Failure::output)
}

/// Returns an error of the simulation at a place of the scenario, in the form of
/// a diagnostic.
fn failure_at(place: &Location, error: impl Display) -> Failure {
    let Location { path, position } = place;
    let (line, column) = (position.line, position.column);
    let path = Shown(path);
    Failure::Run(format!("{path}:{line}:{column}: error: {error}"))
}

fn unreadable(path: &Path, error: &io::Error) -> Failure {
    let name = file_name(path);
    Failure::Run(format!("[io error]: Cannot read {}: {error}", Shown(&name)))
}

/// Returns the clocks of the schedules by name.
fn clocks<'b>(bench: &'b Bench<'_>) -> Result<BTreeMap<&'b str, Clock>, Failure> {
    let clocks = bench.schedules.iter().map(|schedule| {
        let name = schedule.name.as_str();
        let clock = Clock::of_schedule(&schedule.clock);
        let clock = clock.map_err(|error| Failure::Run(format!("{error}, schedule {name}")))?;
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
) -> Result<Vec<Stimulus>, Failure> {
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
) -> Result<BTreeMap<String, Recording>, Failure> {
    let mut recordings = BTreeMap::new();
    for path in records {
        let schedule = path.file_stem().unwrap_or_default().to_string_lossy();
        let name = file_name(path);
        let Some(clock) = clocks.get(&*schedule) else {
            let error = format!("[record error]: Unknown schedule of {}", Shown(&name));
            return Err(Failure::Run(error));
        };
        let failed = |error: &dyn Display| Failure::Run(format!("{error} in {}", Shown(&name)));
        let file = File::open(path).map_err(|error| unreadable(path, &error))?;
        let reader = Reader::new(BufReader::new(file)).map_err(|error| failed(&error))?;
        let outputs = bench.outputs.iter();
        let outputs = outputs.filter(|output| *output.schedule == *schedule);
        let channels = outputs.map(|output| (output.channel.as_str(), output.limits.signal_type()));
        let recording = Recording::read(reader, clock, duration, channels);
        let recording = recording.map_err(|error| failed(&error))?;
        recordings.insert(schedule.into_owned(), recording);
    }
    let mut outputs = bench.outputs.iter();
    match outputs.find(|output| !recordings.contains_key(output.schedule.as_str())) {
        Some(output) => Err(Failure::Run(format!(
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
) -> Result<Vec<CheckedLimit<'s>>, Failure> {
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
