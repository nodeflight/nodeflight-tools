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

//! `nfbuild`: compiles a NodeFlight project to netlists and a manifest.
//!
//! The output depends on the contents of the project file and the files that
//! it names, and on nothing else. The compiler is [`nf_core::compile`]; this
//! program reads the arguments and the project, and writes the output.

mod arguments;

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use nf_core::Shown;
use nf_core::compile::{Compiled, TOOL, VERSION, compile};
use nf_core::diagnostic::{Diagnostic, at_start};
use nf_core::format::{FileKind, Format, unknown_suffix, unsupported_suffix};
use nf_core::model::LoadedProject;
use nf_core::output::OutputDirectory;

use arguments::{Command, USAGE};

/// Reason why no output is written.
enum Failure {
    /// The input has errors.
    Input(Vec<Diagnostic>),
    /// Usage error, or the output cannot be written: the text of the error.
    Run(String),
}

fn main() -> ExitCode {
    let command = match arguments::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(headline) => {
            print_error(&format!("[usage error]: {headline}\n{USAGE}\n"));
            return ExitCode::from(2);
        }
    };
    let result = match command {
        Command::Help => print(&format!("{USAGE}\n\n{}\n", arguments::HELP)),
        Command::Version => print(&format!("{TOOL} {VERSION}\n")),
        Command::Build { project, out } => build(&project, &out),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Input(diagnostics)) => {
            print_diagnostics(&diagnostics);
            ExitCode::from(1)
        }
        Err(Failure::Run(error)) => {
            print_error(&format!("{error}\n"));
            ExitCode::from(2)
        }
    }
}

/// Compiles the project file at `project` into the directory `out`.
fn build(project: &Path, out: &Path) -> Result<(), Failure> {
    let directory = OutputDirectory::check(out).map_err(Failure::Run)?;
    let compiled = compile_file(project).map_err(Failure::Input)?;
    print_diagnostics(&compiled.diagnostics);
    // The manifest is the last file.
    directory.write(&compiled.files).map_err(Failure::Run)
}

fn compile_file(path: &Path) -> Result<Compiled, Vec<Diagnostic>> {
    let name = path.display().to_string();
    match FileKind::of_path(&name) {
        Some(FileKind::Kdl(Format::Project)) => compile(&LoadedProject::open(path)?),
        // A missing file has this error whatever its name is.
        _ if !path.is_file() => {
            let headline = format!("Cannot read {}", Shown(&name));
            Err(vec![at_start(name, "io error", headline)])
        }
        Some(_) => Err(vec![unsupported_suffix(&name)]),
        None => Err(vec![unknown_suffix(&name)]),
    }
}

fn print(text: &str) -> Result<(), Failure> {
    let result = io::stdout().write_all(text.as_bytes());
    result.map_err(|error| Failure::Run(format!("[io error]: Cannot write output: {error}")))
}

/// Prints diagnostics on stderr, one per line.
fn print_diagnostics(diagnostics: &[Diagnostic]) {
    let lines: String = diagnostics.iter().map(|d| format!("{d}\n")).collect();
    print_error(&lines);
}

fn print_error(text: &str) {
    // Without a working stderr, the exit code is all that is left.
    let _ = io::stderr().write_all(text.as_bytes());
}
