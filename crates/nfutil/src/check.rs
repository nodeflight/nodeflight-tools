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

//! `nfutil check`.

use std::io::{self, Write};
use std::path::Path;

use nf_core::compile::{compile, scenario};
use nf_core::diagnostic::{self, Diagnostic};
use nf_core::format::{self, FileKind, Format};
use nf_core::model::{self, LoadedProject, LoadedScenario};
use nf_core::netlist;
use serde_json::{Value, json};

use crate::catalog;
use crate::cli::{self, CheckArgs};
use crate::input;
use crate::{Failure, Status};

/// Checks every file and prints the diagnostics of all of them.
pub fn run(arguments: &CheckArgs) -> Result<Status, Failure> {
    let map = input::path_map(&arguments.maps.maps)?;
    let mut diagnostics = Vec::new();
    // The checks that need no catalog run also when it has errors.
    let catalog = catalog::read(&arguments.catalog)?.unwrap_or_else(|errors| {
        diagnostics.extend(errors);
        None
    });
    if let Some(catalog) = &catalog {
        diagnostics.extend_from_slice(catalog.symbol_findings());
    }
    for path in &arguments.files {
        let file = match input::read(path) {
            Ok(file) => file,
            Err(diagnostic) => {
                diagnostics.push(diagnostic);
                continue;
            }
        };
        let kind = if input::is_stdin(path) {
            Some(FileKind::Netlist)
        } else {
            FileKind::of_path(&file.name)
        };
        match kind {
            Some(FileKind::Netlist) => {
                diagnostics.extend(netlist::check(file, &map, catalog.as_ref()));
            }
            Some(FileKind::Kdl(Format::Project)) => diagnostics.extend(check_project(path)),
            Some(FileKind::Kdl(Format::Scenario)) => diagnostics.extend(check_scenario(path)),
            Some(FileKind::Kdl(
                Format::Modules
                | Format::Units
                | Format::Peripherals
                | Format::Chip
                | Format::Board,
            )) => diagnostics.push(format::unsupported_suffix(&file.name)),
            Some(FileKind::Kdl(format)) => diagnostics.extend(model::check(&file, format)),
            None => diagnostics.push(format::unknown_suffix(&file.name)),
        }
    }
    // A file that several start files include gives its diagnostics each time.
    diagnostic::sort(&mut diagnostics);
    match arguments.format {
        cli::Format::Text => print_text(&diagnostics)?,
        cli::Format::Json => {
            let list: Vec<Value> = diagnostics.iter().map(to_json).collect();
            writeln!(io::stdout(), "{}", Value::from(list))?;
        }
    }
    Ok(if diagnostics.iter().any(Diagnostic::fails_check) {
        Status::Findings
    } else {
        Status::Success
    })
}

/// Compiles a project and drops the output. The paths of the diagnostics are
/// relative to the directory of the project file.
fn check_project(path: &Path) -> Vec<Diagnostic> {
    match LoadedProject::open(path).and_then(|project| compile(&project)) {
        Ok(compiled) => compiled.diagnostics,
        Err(diagnostics) => diagnostics,
    }
}

/// Resolves the names of a scenario in its project. The paths of the diagnostics
/// are relative to the directory of the scenario file.
fn check_scenario(path: &Path) -> Vec<Diagnostic> {
    let loaded = LoadedScenario::open(path);
    loaded
        .and_then(|loaded| scenario::resolve(&loaded).map(drop))
        .err()
        .unwrap_or_default()
}

/// Prints diagnostics on stderr, one per line.
pub fn print_text(diagnostics: &[Diagnostic]) -> io::Result<()> {
    let text: String = diagnostics.iter().map(|d| format!("{d}\n")).collect();
    io::stderr().write_all(text.as_bytes())
}

fn to_json(diagnostic: &Diagnostic) -> Value {
    json!({
        "path": diagnostic.path,
        "line": diagnostic.position.line,
        "column": diagnostic.position.column,
        "severity": diagnostic.severity.as_str(),
        "code": diagnostic.code,
        "headline": diagnostic.headline,
    })
}
