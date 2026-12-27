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

//! `nfutil diff`.

mod project;

use std::io::{self, Write};
use std::path::Path;

use nf_core::diagnostic::{self, Diagnostic};
use nf_core::diff::{self, FileDiff, Versions};
use nf_core::format::{self, FileKind, Format};
use nf_core::model::Project;
use nf_core::netlist::SourceFile;

use crate::check::print_text;
use crate::cli::DiffArgs;
use crate::input;
use crate::{Failure, Status};

/// Path that git passes for a version without a file.
const NO_FILE: &str = "/dev/null";

/// Lines to print.
#[derive(Debug, Default)]
struct Report {
    lines: Vec<String>,
    /// Whether a line reports a change of the meaning.
    is_changed: bool,
    /// Files that are left out.
    infos: Vec<Diagnostic>,
}

/// Amount of text about the layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// One line per graph.
    Summary,
    /// One line per change.
    Listed,
}

/// Compares two versions of a file and prints the changes.
pub fn run(arguments: &DiffArgs) -> Result<Status, Failure> {
    let paths = [&arguments.old, &arguments.new].map(|path| path.as_path());
    let layout = if arguments.layout {
        Layout::Listed
    } else {
        Layout::Summary
    };
    let present = paths.map(|path| (path != Path::new(NO_FILE)).then_some(path));
    let Some(kind) = common_kind(present)? else {
        return Ok(Status::Success);
    };
    let [old, new] = present.map(|path| path.map(input::read).transpose());
    let files = join([
        old.map_err(|error| vec![error]),
        new.map_err(|error| vec![error]),
    ]);
    let report = files.and_then(|files| compare(kind, paths, files, layout));
    let mut report = report.map_err(errors)?;
    let text: String = report
        .lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect();
    io::stdout().write_all(text.as_bytes())?;
    diagnostic::sort(&mut report.infos);
    print_text(&report.infos)?;
    Ok(if report.is_changed {
        Status::Findings
    } else {
        Status::Success
    })
}

/// Returns the changes of one file of a project, those of the layout included,
/// one per line. The versions have no errors, and one path.
pub fn changes(path: &str, old: Option<Vec<u8>>, new: Option<Vec<u8>>) -> Vec<String> {
    let source = |bytes| SourceFile {
        name: path.to_owned(),
        bytes,
    };
    let files = [old, new].map(|bytes| bytes.map(source));
    // The files that a project names have changes of their own.
    let changes = FileKind::of_path(path)
        .and_then(|kind| diff::file(kind, files.each_ref().map(Option::as_ref)).ok());
    changes.map(FileDiff::lines).unwrap_or_default()
}

/// Returns the kind of the files, which their suffixes give; `None` when
/// neither version has a file.
fn common_kind(paths: Versions<Option<&Path>>) -> Result<Option<FileKind>, Failure> {
    let mut kinds = Vec::new();
    let mut diagnostics = Vec::new();
    for path in paths.into_iter().flatten() {
        let name = path.display().to_string();
        match FileKind::of_path(&name) {
            Some(kind) if is_supported(kind) => kinds.push(kind),
            Some(_) => diagnostics.push(format::unsupported_suffix(&name)),
            None => diagnostics.push(format::unknown_suffix(&name)),
        }
    }
    if !diagnostics.is_empty() {
        return Err(errors(diagnostics));
    }
    match kinds[..] {
        [old, new] if old != new => {
            let (old, new) = (old.suffix(), new.suffix());
            let headline = format!("Expected files of one format, found .{old} and .{new}");
            Err(Failure::Usage(headline))
        }
        _ => Ok(kinds.first().copied()),
    }
}

fn is_supported(kind: FileKind) -> bool {
    matches!(
        kind,
        FileKind::Netlist
            | FileKind::Kdl(
                Format::Project
                    | Format::Library
                    | Format::Graph
                    | Format::Hardware
                    | Format::Variables
                    | Format::Manifest
            )
    )
}

fn errors(mut diagnostics: Vec<Diagnostic>) -> Failure {
    diagnostic::sort(&mut diagnostics);
    Failure::Files(diagnostics)
}

fn compare(
    kind: FileKind,
    paths: Versions<&Path>,
    files: Versions<Option<SourceFile>>,
    layout: Layout,
) -> Result<Report, Vec<Diagnostic>> {
    if kind == FileKind::Kdl(Format::Project) {
        let projects = files.map(|file| file.as_ref().map(Project::parse).transpose());
        return project::compare(paths, join(projects)?, layout);
    }
    let files = files.each_ref().map(Option::as_ref);
    Ok(Report::of_file(diff::file(kind, files)?, layout))
}

/// Returns both values, or the errors of both.
fn join<T>(results: Versions<Result<T, Vec<Diagnostic>>>) -> Result<Versions<T>, Vec<Diagnostic>> {
    match results {
        [Ok(old), Ok(new)] => Ok([old, new]),
        results => Err(results
            .into_iter()
            .filter_map(Result::err)
            .flatten()
            .collect()),
    }
}

impl Report {
    /// Lists changes of the meaning.
    fn of(changes: &[impl ToString]) -> Self {
        Self {
            lines: changes.iter().map(ToString::to_string).collect(),
            is_changed: !changes.is_empty(),
            infos: Vec::new(),
        }
    }

    fn of_file(changes: FileDiff, layout: Layout) -> Self {
        let is_changed = !changes.meaning.is_empty();
        let lines = match layout {
            Layout::Listed => changes.lines(),
            Layout::Summary => {
                let mut lines = changes.meaning;
                if !changes.layout.is_empty() {
                    let line = if is_changed {
                        "layout: also changed"
                    } else {
                        "layout: only layout changed"
                    };
                    lines.push(line.to_owned());
                }
                lines
            }
        };
        Self {
            lines,
            is_changed,
            infos: Vec::new(),
        }
    }

    /// Adds the lines of a file of a project, each after the role of the file.
    fn add(&mut self, role: &str, file: Self) {
        let lines = file.lines.into_iter();
        self.lines
            .extend(lines.map(|line| format!("{role}: {line}")));
        self.is_changed |= file.is_changed;
        self.infos.extend(file.infos);
    }
}
