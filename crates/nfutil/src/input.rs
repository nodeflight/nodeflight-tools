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

//! Start files and directories of a load, and the name of a new project.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;

use nf_app::create::project::name_rule;
use nf_core::diagnostic::{Detail, Diagnostic, Severity};
use nf_core::netlist::{Directory, PathMap, SourceFile};
use nf_core::{Position, Shown};

use crate::Failure;
use crate::cli::Map;

/// Reads the file that the command line names, or stdin for `-`.
pub fn read(path: &Path) -> Result<SourceFile, Diagnostic> {
    let name = path.display().to_string();
    let bytes = if is_stdin(path) {
        let mut bytes = Vec::new();
        io::stdin().read_to_end(&mut bytes).map(|_| bytes)
    } else {
        fs::read(path)
    };
    match bytes {
        Ok(bytes) => Ok(SourceFile { name, bytes }),
        Err(_) => Err(unreadable(name)),
    }
}

/// Opens the file that the command line names, or stdin for `-`.
pub fn open(path: &Path) -> Result<Box<dyn BufRead>, Diagnostic> {
    if is_stdin(path) {
        return Ok(Box::new(io::stdin().lock()));
    }
    match File::open(path) {
        Ok(file) => Ok(Box::new(BufReader::new(file))),
        Err(_) => Err(unreadable(path.display().to_string())),
    }
}

/// Returns the error for an input that cannot be read.
pub fn unreadable(name: String) -> Diagnostic {
    Diagnostic {
        position: Position { line: 1, column: 1 },
        severity: Severity::Error,
        code: "io error",
        headline: format!("Cannot read {name}"),
        path: name,
        detail: Detail::None,
    }
}

/// Returns whether `path` stands for stdin.
pub fn is_stdin(path: &Path) -> bool {
    path == Path::new("-")
}

/// Maps the directories of the command line. The last map of a directory
/// counts.
pub fn path_map(maps: &[Map]) -> Result<PathMap<'static>, Failure> {
    let mut result = PathMap::default();
    for map in maps {
        // Without this check, every file of the directory would be missing.
        if !map.local.is_dir() {
            return Err(Failure::Input(map.local.clone()));
        }
        result.insert(map.device.clone(), Directory(map.local.clone()));
    }
    Ok(result)
}

/// Returns the error for a `--name` that a project cannot have.
pub fn invalid_name(text: &str) -> Failure {
    let headline = format!(
        "Invalid value {} of --name, expected {}",
        Shown(text),
        name_rule()
    );
    Failure::Usage(headline)
}
