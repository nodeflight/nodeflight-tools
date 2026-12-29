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

//! `nfutil`: tools for NodeFlight netlists and project files.

mod catalog;
mod catalog_import;
mod check;
mod cli;
mod diff;
mod digest;
mod edit;
mod fmt;
mod import;
mod input;
mod lock;
mod new;
mod query;
mod record;
mod render;
mod replace;
mod tree;
mod workspace;

use std::fmt::{Display, Formatter, Result as FmtResult};
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use nf_app::create::CreateError;
use nf_core::Shown;
use nf_core::diagnostic::Diagnostic;

use cli::{CatalogCommand, Cli, Command};

/// Result of a command that did its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Success,
    /// The input has errors or warnings, or two versions differ.
    Findings,
}

/// Reason why a command did not do its work.
#[derive(Debug)]
enum Failure {
    /// The arguments do not fit the files that they name.
    Usage(String),
    /// A path of the command line cannot be read.
    Input(PathBuf),
    /// Files to compare have errors: at least one, sorted.
    Files(Vec<Diagnostic>),
    /// A directory to write into holds something else.
    Target(String),
    Output(io::Error),
    /// A file cannot be replaced.
    Write(PathBuf, io::Error),
    /// The files of a project cannot be written, or a name of the command line
    /// is not in the project.
    Project(nf_app::Error),
    /// A catalog cannot be read, or a directory cannot take new files.
    Create(CreateError),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Output(error)
    }
}

impl From<CreateError> for Failure {
    fn from(error: CreateError) -> Self {
        Self::Create(error)
    }
}

impl Display for Failure {
    fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Usage(headline) => write!(f, "[usage error]: {headline}"),
            Self::Files(diagnostics) => {
                let lines: Vec<_> = diagnostics.iter().map(Diagnostic::to_string).collect();
                f.write_str(&lines.join("\n"))
            }
            Self::Target(headline) => write!(f, "[output error]: {headline}"),
            Self::Input(path) => {
                let path = path.display().to_string();
                write!(f, "[io error]: Cannot read {}", Shown(&path))
            }
            Self::Write(path, error) => {
                let path = path.display().to_string();
                write!(f, "[io error]: Cannot write {}: {error}", Shown(&path))
            }
            Self::Project(error) => error.fmt(f),
            Self::Create(error) => error.fmt(f),
            Self::Output(error) => write!(f, "[io error]: Cannot write output: {error}"),
        }
    }
}

fn main() -> ExitCode {
    let command = match Cli::try_parse() {
        Ok(cli) => cli.command,
        Err(error) => return cli::report(&error),
    };
    let result = match &command {
        Command::Catalog(CatalogCommand::Import(arguments)) => catalog_import::run(arguments),
        Command::Check(arguments) => check::run(arguments),
        Command::Diff(arguments) => diff::run(arguments),
        Command::Digest(arguments) => digest::run(arguments),
        Command::Edit(arguments) => edit::run(arguments),
        Command::Fmt(arguments) => fmt::run(arguments),
        Command::Import(arguments) => import::run(arguments),
        Command::Lock(arguments) => lock::run(arguments),
        Command::New(arguments) => new::run(arguments),
        Command::Query(arguments) => query::run(arguments),
        Command::Record(command) => record::run(command),
        Command::Render(arguments) => render::run(arguments),
    };
    match result {
        Ok(Status::Success) => ExitCode::SUCCESS,
        Ok(Status::Findings) => ExitCode::from(1),
        Err(failure) => {
            // Without a working stderr, the exit code is all that is left.
            let _ = writeln!(io::stderr(), "{failure}");
            ExitCode::from(2)
        }
    }
}
