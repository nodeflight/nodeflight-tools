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
mod summary;

use std::fmt::{Display, Formatter, Result as FmtResult};
use std::io::{self, Write};
use std::process::ExitCode;

use clap::Parser;
use nf_core::diagnostic::Diagnostic;

use cli::{Cli, Command};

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
            Self::Run(error) => f.write_str(error),
        }
    }
}

fn main() -> ExitCode {
    let command = match Cli::try_parse() {
        Ok(cli) => cli.command,
        Err(error) => return cli::report(&error),
    };
    let result = match &command {
        Command::Run(arguments) => match arguments.scenarios.as_slice() {
            [scenario] => run::run(arguments, scenario),
            _ => several::run(arguments),
        },
    };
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
