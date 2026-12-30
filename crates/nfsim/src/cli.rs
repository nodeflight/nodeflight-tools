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

//! Command line, and its errors in the form of the other messages.

use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Args, CommandFactory, Parser, Subcommand};

/// Runs scenarios with the native firmware.
#[derive(Debug, Parser)]
#[command(name = "nfsim", version, disable_help_subcommand = true)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

/// Name of the command for `nfsim` itself.
#[cfg(target_os = "linux")]
pub const LAUNCH: &str = "launch-firmware";

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Runs scenarios in simulated time, and checks their signals against their
    /// limits.
    Run(RunArgs),
    /// Becomes the firmware. `run` starts it this way.
    #[cfg(target_os = "linux")]
    #[command(name = LAUNCH, hide = true)]
    Launch { parent: u32, firmware: PathBuf },
}

#[derive(Debug, Args)]
pub struct RunArgs {
    /// Scenarios to run, `.nfscen`.
    #[arg(value_name = "SCENARIO", required = true)]
    pub scenarios: Vec<PathBuf>,
    /// Native firmware, the program of the build that exported the catalog of
    /// the scenarios.
    #[arg(long, value_name = "PROGRAM")]
    pub firmware: PathBuf,
    /// Directory for the reports and records, missing or empty. Several
    /// scenarios have a directory each in it.
    #[arg(long, value_name = "DIR")]
    pub out: PathBuf,
    /// Scenarios that run at the same time; without it, the number of available
    /// processors.
    #[arg(long, value_name = "NUMBER", value_parser = parse_jobs)]
    jobs: Option<NonZeroUsize>,
    /// Wall-clock time after which the firmware is ended, for each scenario.
    #[arg(long, value_name = "SECONDS", default_value = "60", value_parser = parse_limit)]
    pub time_limit: Duration,
}

impl RunArgs {
    /// Returns the number of scenarios that run at the same time.
    pub fn jobs(&self) -> usize {
        let jobs = self.jobs.or_else(|| thread::available_parallelism().ok());
        jobs.map_or(1, NonZeroUsize::get)
    }
}

fn parse_jobs(text: &str) -> Result<NonZeroUsize, &'static str> {
    text.parse().map_err(|_| "expected integer above 0")
}

fn parse_limit(text: &str) -> Result<Duration, &'static str> {
    let seconds = text.parse().ok();
    let limit = seconds.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok());
    let limit = limit.filter(|limit| !limit.is_zero());
    limit.ok_or("expected finite number above 0")
}

/// Prints the help, the version or a usage error, and returns the exit code.
pub fn report(error: &clap::Error) -> ExitCode {
    if !error.use_stderr() {
        return match error.print() {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::from(2),
        };
    }
    let mut text = format!("[usage error]: {}\n", headline(error));
    if let Some(ContextValue::StyledStr(usage)) = error.get(ContextKind::Usage) {
        text.push_str(&format!("{usage}\n"));
    } else if error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand {
        // clap gives the whole help as the text of this error.
        text.push_str(&format!("{}\n", Cli::command().render_usage()));
    }
    // Without a working stderr, the exit code is all that is left.
    let _ = io::stderr().write_all(text.as_bytes());
    ExitCode::from(2)
}

fn headline(error: &clap::Error) -> String {
    let context = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => text.clone(),
        Some(ContextValue::Strings(texts)) => texts.join(" or "),
        _ => String::new(),
    };
    let argument = context(ContextKind::InvalidArg);
    let value = context(ContextKind::InvalidValue);
    match error.kind() {
        ErrorKind::UnknownArgument => format!("Unknown argument `{argument}`"),
        ErrorKind::InvalidSubcommand => {
            format!(
                "Unknown command `{}`",
                context(ContextKind::InvalidSubcommand)
            )
        }
        ErrorKind::MissingSubcommand | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            "Missing command".to_owned()
        }
        ErrorKind::MissingRequiredArgument => format!("Missing argument `{argument}`"),
        ErrorKind::ArgumentConflict => {
            let other = context(ContextKind::PriorArg);
            if other == argument {
                format!("Duplicate argument `{argument}`")
            } else {
                format!("Invalid argument `{argument}` with `{other}`")
            }
        }
        ErrorKind::InvalidValue if value.is_empty() => format!("Missing value of `{argument}`"),
        ErrorKind::InvalidValue => {
            let values = context(ContextKind::ValidValue);
            format!("Invalid value `{value}` of `{argument}`, expected {values}")
        }
        ErrorKind::ValueValidation => {
            let reason = std::error::Error::source(error);
            let reason = reason
                .map(|source| format!(", {source}"))
                .unwrap_or_default();
            format!("Invalid value `{value}` of `{argument}`{reason}")
        }
        _ => "Invalid arguments".to_owned(),
    }
}
