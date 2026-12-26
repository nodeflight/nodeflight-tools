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

use std::fmt::Display;
use std::io::{self, Write};
use std::path::Path;

use nf_core::LineIndex;
use nf_core::diagnostic::{self, Diagnostic};
use nf_core::diff::{self, GraphDiff};
use nf_core::format::{self, FileKind, Format};
use nf_core::model::{Graph, Hardware, Library, Manifest, Project, Variables};
use nf_core::netlist::{Content, Netlist, SourceFile};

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

/// Values of the old and the new version.
type Versions<T> = [T; 2];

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
    let report = match FileKind::of_path(path) {
        // The files that it names have changes of their own.
        Some(FileKind::Kdl(Format::Project)) => parse(&files, Project::parse)
            .map(|[old, new]| Report::of(&diff::project(old.as_ref(), new.as_ref()))),
        Some(kind) => compare(kind, [Path::new(path); 2], files, Layout::Listed),
        None => Ok(Report::default()),
    };
    report.map(|report| report.lines).unwrap_or_default()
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
    let format = match kind {
        FileKind::Netlist => {
            let [old, new] = parse(&files, netlist)?;
            return Ok(Report::of(&diff::netlist(old.as_ref(), new.as_ref())));
        }
        FileKind::Kdl(format) => format,
    };
    Ok(match format {
        Format::Project => {
            let projects = parse(&files, Project::parse)?;
            project::compare(paths, projects, layout)?
        }
        Format::Library => {
            let [old, new] = parse(&files, Library::parse)?;
            Report::of(&diff::library(old.as_ref(), new.as_ref()))
        }
        Format::Graph => {
            let [old, new] = parse(&files, Graph::parse)?;
            Report::of_graph(&diff::graph(old.as_ref(), new.as_ref()), layout)
        }
        Format::Hardware => {
            let [old, new] = parse(&files, Hardware::parse)?;
            Report::of(&diff::hardware(old.as_ref(), new.as_ref()))
        }
        Format::Variables => {
            let versions = parse(&files, Variables::parse)?;
            let [old, new] = versions.each_ref().map(Vec::from_iter);
            Report::of(&diff::variables(&old, &new))
        }
        Format::Manifest => {
            let [old, new] = parse(&files, Manifest::parse)?;
            Report::of(&diff::manifest(old.as_ref(), new.as_ref()))
        }
        // `common_kind` accepts no other format.
        _ => Report::default(),
    })
}

/// Parses the versions that have a file. Returns the errors of both.
fn parse<T>(
    files: &Versions<Option<SourceFile>>,
    parse: fn(&SourceFile) -> Result<T, Vec<Diagnostic>>,
) -> Result<Versions<Option<T>>, Vec<Diagnostic>> {
    join(
        files
            .each_ref()
            .map(|file| file.as_ref().map(parse).transpose()),
    )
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

/// Parses a netlist and checks each line by itself.
fn netlist(file: &SourceFile) -> Result<Netlist, Vec<Diagnostic>> {
    let netlist = Netlist::parse(file.bytes.as_slice());
    let faults = netlist.lines().iter().filter_map(|line| line.fault.clone());
    let instructions = netlist.lines().iter().filter(|line| line.fault.is_none());
    let instructions = instructions.filter_map(|line| match &line.content {
        Content::Statement(statement) => statement.instruction().err(),
        Content::Blank | Content::Comment(_) => None,
    });
    let index = LineIndex::new(&file.bytes);
    let faults = faults.chain(instructions);
    let errors: Vec<_> = faults
        .map(|fault| fault.to_diagnostic(&file.name, &index))
        .collect();
    if errors.is_empty() {
        Ok(netlist)
    } else {
        Err(errors)
    }
}

impl Report {
    /// Lists changes of the meaning.
    fn of(changes: &[impl Display]) -> Self {
        Self {
            lines: changes.iter().map(ToString::to_string).collect(),
            is_changed: !changes.is_empty(),
            infos: Vec::new(),
        }
    }

    fn of_graph(graph: &GraphDiff<'_>, layout: Layout) -> Self {
        let lines = graph.changes.iter().map(|change| {
            let marker = if graph.is_interface(change) {
                "interface "
            } else {
                ""
            };
            format!("{marker}{change}")
        });
        let mut report = Self {
            lines: lines.collect(),
            is_changed: !graph.changes.is_empty(),
            infos: Vec::new(),
        };
        match layout {
            _ if graph.layout.is_empty() => {}
            Layout::Listed => {
                let lines = graph.layout.iter();
                report.lines.extend(lines.map(|c| format!("layout {c}")));
            }
            Layout::Summary => report.lines.push(if report.is_changed {
                "layout: also changed".to_owned()
            } else {
                "layout: only layout changed".to_owned()
            }),
        }
        report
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
