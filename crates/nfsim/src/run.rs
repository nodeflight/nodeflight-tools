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

use std::io::{self, Write};
use std::path::Path;

use nf_core::compile::OutputFile;
use nf_core::diagnostic::Diagnostic;
use nf_core::format::{FileKind, Format, unknown_suffix, unsupported_suffix};
use nf_core::model::LoadedScenario;
use nf_core::output::OutputDirectory;
use nf_sim::{Firmware, Simulation, SimulationError, Stop};

use crate::cli::RunArgs;
use crate::report::{Report, Verdict};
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
    let simulation = Simulation::new(&loaded).map_err(|error| failure(error, log))?;
    print_diagnostics(simulation.warnings(), log)?;
    let directory = path.parent().unwrap_or(Path::new(""));
    let simulated = simulation.run(firmware(arguments), directory, stop);
    let simulated = simulated.map_err(|error| failure(error, log))?;

    let report = Report {
        scenario: file_name(path),
        duration: simulated.duration,
        identity: &simulation.configuration().identity,
        bench: simulation.bench(),
        checks: simulated.checks,
    };
    let text = report.to_text();
    let files = [
        file(TEXT_REPORT, text.clone().into_bytes()),
        file(JSON_REPORT, report.to_json().into_bytes()),
    ];
    if stop.is_requested() {
        return Err(Failure::Stopped);
    }
    output
        .write_with(&files, simulated.records.paths())
        .map_err(Failure::Run)?;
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

/// Returns the firmware of the command line.
fn firmware(arguments: &RunArgs) -> Firmware<'_> {
    #[cfg(target_os = "linux")]
    use nf_sim::Launcher;

    Firmware {
        program: &arguments.firmware,
        // This program, also after its file is replaced.
        #[cfg(target_os = "linux")]
        launcher: Some(Launcher {
            program: Path::new("/proc/self/exe"),
            arguments: &[crate::cli::LAUNCH],
        }),
        limit: arguments.time_limit,
    }
}

/// Returns the reason why the scenario has no report. The log of a firmware that
/// fails goes to `log`.
fn failure(error: SimulationError, log: &mut dyn Write) -> Failure {
    match error {
        SimulationError::Files(diagnostics) => Failure::Files(diagnostics),
        SimulationError::Stopped => Failure::Stopped,
        SimulationError::Firmware { error, log: text } => {
            // Without a working stderr, the exit code is all that is left.
            let _ = log.write_all(text.as_bytes());
            Failure::Run(error)
        }
        error @ (SimulationError::At { .. }
        | SimulationError::OtherBuild(_)
        | SimulationError::Other(_)) => Failure::Run(error.to_string()),
    }
}

/// Prints diagnostics, one per line.
fn print_diagnostics<'d>(
    diagnostics: impl Iterator<Item = &'d Diagnostic>,
    log: &mut dyn Write,
) -> Result<(), Failure> {
    let text: String = diagnostics.map(|d| format!("{d}\n")).collect();
    let written = log.write_all(text.as_bytes());
    written.map_err(Failure::output)
}
