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

//! `nfsim`: runs scenarios with the native firmware.

mod cli;
mod firmware;
mod report;
mod run;
mod several;
#[cfg(target_os = "linux")]
mod signals;
mod summary;

use std::fmt::{Display, Formatter, Result as FmtResult};
use std::io::{self, Write};
use std::process::ExitCode;

use clap::Parser;
use nf_core::diagnostic::Diagnostic;
use nf_sim::Stop;

use cli::{Cli, Command, RunArgs};

/// Result of the command whose output is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Success,
    /// A signal is beyond a limit.
    Failed,
    /// One of several scenarios has an error, which is printed.
    Error,
}

/// Reason why a scenario has no report.
#[derive(Debug)]
enum Failure {
    /// The files of the scenario have errors: at least one, sorted.
    Files(Vec<Diagnostic>),
    /// A signal ended the program.
    Stopped,
    /// Text of any other error, with its code.
    Run(String),
}

impl Failure {
    fn output(error: io::Error) -> Self {
        Self::Run(format!("[io error]: Cannot write output: {error}"))
    }
}

impl Display for Failure {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Files(diagnostics) => {
                let lines: Vec<_> = diagnostics.iter().map(Diagnostic::to_string).collect();
                f.write_str(&lines.join("\n"))
            }
            Self::Stopped => f.write_str("[run error]: Stopped by signal"),
            Self::Run(error) => f.write_str(error),
        }
    }
}

fn main() -> ExitCode {
    let command = match Cli::try_parse() {
        Ok(cli) => cli.command,
        Err(error) => return cli::report(&error),
    };
    match &command {
        Command::Run(arguments) => run(arguments),
        #[cfg(target_os = "linux")]
        Command::Launch { parent, firmware } => exit_code(Err(Failure::Run(
            nf_sim::become_firmware(*parent, firmware).to_string(),
        ))),
    }
}

fn run(arguments: &RunArgs) -> ExitCode {
    let stop = Stop::default();
    #[cfg(target_os = "linux")]
    let signals = match signals::Signals::watch(&stop) {
        Ok(signals) => signals,
        Err(error) => {
            let error = format!("[io error]: Cannot watch signals: {error}");
            return exit_code(Err(Failure::Run(error)));
        }
    };
    let result = match arguments.scenarios.as_slice() {
        [scenario] => run::run(arguments, scenario, &stop),
        _ => several::run(arguments, &stop),
    };
    #[cfg(target_os = "linux")]
    if matches!(result, Err(Failure::Stopped)) {
        let _ = exit_code(result);
        return signals.exit_code();
    }
    exit_code(result)
}

/// Prints an error, and returns the exit code.
fn exit_code(result: Result<Status, Failure>) -> ExitCode {
    match result {
        Ok(Status::Success) => ExitCode::SUCCESS,
        Ok(Status::Failed) => ExitCode::from(1),
        Ok(Status::Error) => ExitCode::from(2),
        Err(failure) => {
            // Without a working stderr, the exit code is all that is left.
            let _ = writeln!(io::stderr(), "{failure}");
            ExitCode::from(2)
        }
    }
}
