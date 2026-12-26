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

//! Project of a command that works on an open project.

use std::io::{self, Write};
use std::path::Path;

use nf_app::Workspace;
use nf_core::diagnostic::{Diagnostic, Severity};
use nf_core::format::{self, FileKind, Format};
use nf_core::netlist::Directory;

use crate::Status;

/// Opens a project, or returns the text of the error.
pub fn open(path: &Path) -> Result<Workspace<Directory>, String> {
    let shown = path.display().to_string();
    match FileKind::of_path(&shown) {
        Some(FileKind::Kdl(Format::Project)) => {}
        Some(_) => return Err(format::unsupported_suffix(&shown).to_string()),
        None => return Err(format::unknown_suffix(&shown).to_string()),
    }
    let directory = Directory(path.parent().unwrap_or(Path::new("")).to_owned());
    // A path with a suffix has a name.
    let name = path.file_name().unwrap_or_default().display().to_string();
    Workspace::open(directory, &name).map_err(|error| error.to_string())
}

/// Prints the reason why the input is at fault.
pub fn refuse(reason: &str) -> io::Result<Status> {
    writeln!(io::stderr(), "{reason}")?;
    Ok(Status::Findings)
}

/// Returns the status of a command whose project has the diagnostics.
pub fn status(diagnostics: &[Diagnostic]) -> Status {
    let is_error = |d: &Diagnostic| d.severity == Severity::Error;
    if diagnostics.iter().any(is_error) {
        Status::Findings
    } else {
        Status::Success
    }
}
