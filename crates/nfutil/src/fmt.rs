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

//! `nfutil fmt`.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use nf_core::catalog::INDEX_FILE;
use nf_core::diagnostic::{self, Diagnostic, at_start};
use nf_core::format::{self, FileKind, Format};
use nf_core::model;
use nf_core::netlist::SourceFile;

use crate::check::print_text;
use crate::cli::FmtArgs;
use crate::input;
use crate::{Failure, Status};

/// Formats every file and prints the errors of those that have any.
pub fn run(arguments: &FmtArgs) -> Result<Status, Failure> {
    let mut diagnostics = Vec::new();
    let mut result = Ok(());
    for path in find(&arguments.paths)? {
        match format_file(&path, arguments.check) {
            Ok(errors) => diagnostics.extend(errors),
            Err(failure) => {
                // The errors of the files before it are still of use.
                result = Err(failure);
                break;
            }
        }
    }
    diagnostic::sort(&mut diagnostics);
    print_text(&diagnostics)?;
    result?;
    Ok(if diagnostics.is_empty() {
        Status::Success
    } else {
        Status::Findings
    })
}

/// Formats one file. Returns its errors, or with `is_check` the difference
/// from the canonical form.
fn format_file(path: &Path, is_check: bool) -> Result<Vec<Diagnostic>, Failure> {
    let file = match input::read(path) {
        Ok(file) => file,
        Err(error) => return Ok(vec![error]),
    };
    let is_stdin = input::is_stdin(path);
    let format = if is_stdin {
        model::format_of(&file)
    } else {
        match FileKind::of_path(&file.name) {
            Some(FileKind::Kdl(format)) if format != Format::Manifest => Ok(format),
            Some(_) => Err(vec![format::unsupported_suffix(&file.name)]),
            None => Err(vec![format::unknown_suffix(&file.name)]),
        }
    };
    let text = match format {
        Ok(Format::Manifest) => {
            let headline = format!("Unsupported format {}", Format::Manifest.node());
            return Ok(vec![at_start(file.name, "format error", headline)]);
        }
        Ok(format) => model::canonical(&file, format),
        Err(errors) => Err(errors),
    };
    let text = match text {
        Ok(text) => text,
        Err(errors) => return Ok(errors),
    };
    if is_check {
        return Ok(difference(&file, &text).into_iter().collect());
    }
    if is_stdin {
        io::stdout().write_all(text.as_bytes())?;
    } else if text.as_bytes() != file.bytes {
        replace(path, &text).map_err(|error| Failure::Write(path.to_owned(), error))?;
    }
    Ok(Vec::new())
}

/// Reports the first line of a file that differs from its canonical form.
fn difference(file: &SourceFile, canonical: &str) -> Option<Diagnostic> {
    if file.bytes == canonical.as_bytes() {
        return None;
    }
    let pairs = file.bytes.iter().zip(canonical.as_bytes());
    let common = pairs.take_while(|(a, b)| a == b);
    let newlines = common.filter(|(byte, _)| **byte == b'\n').count();
    let headline = "Expected canonical form".to_owned();
    let mut result = at_start(file.name.clone(), "format error", headline);
    result.position.line += newlines;
    Some(result)
}

/// Replaces the content of a file. Other programs see the old or the new
/// content, never a part. A symbolic link stays one.
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    let path = fs::canonicalize(path)?;
    let permissions = fs::metadata(&path)?.permissions();
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    // No suffix of a format, so that a search never finds the file.
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    let mut options = OpenOptions::new();
    let mut file = options.write(true).create_new(true).open(&temporary)?;
    let write = || {
        // First the permissions: the content of a private file stays private.
        file.set_permissions(permissions)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, &path)
    };
    let result = write();
    if result.is_err() {
        // The first error is the one to report.
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Returns the files that `paths` name or contain, each once.
fn find(paths: &[PathBuf]) -> Result<Vec<PathBuf>, Failure> {
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    for path in paths {
        let mut files = Vec::new();
        if !input::is_stdin(path) && path.is_dir() {
            search(path, &mut files)?;
        } else {
            files.push(path.clone());
        }
        for file in files {
            // A path that does not exist is an error of its own later.
            let identity = fs::canonicalize(&file).unwrap_or_else(|_| file.clone());
            if seen.insert(identity) {
                result.push(file);
            }
        }
    }
    Ok(result)
}

/// Adds the files below `directory` that the command formats. Leaves out
/// hidden directories, symbolic links and catalogs, whose files are copies of
/// those of a firmware build.
fn search(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), Failure> {
    if directory.join(INDEX_FILE).is_file() {
        return Ok(());
    }
    let unreadable = |_: io::Error| Failure::Input(directory.to_owned());
    for entry in fs::read_dir(directory).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let kind = entry.file_type().map_err(unreadable)?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if kind.is_dir() && !name.starts_with('.') {
            search(&entry.path(), files)?;
        } else if kind.is_file()
            && let Some(FileKind::Kdl(format)) = FileKind::of_path(&name)
            && format != Format::Manifest
        {
            files.push(entry.path());
        }
    }
    Ok(())
}
