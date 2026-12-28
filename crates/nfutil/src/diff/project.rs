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

//! Comparison of two projects with the files that they name.

use std::path::Path;

use nf_core::catalog::Listing;
use nf_core::diagnostic::{Diagnostic, Severity, at_start};
use nf_core::diff::{self, FileDiff, Versions};
use nf_core::format::{FileKind, Format};
use nf_core::model::{
    Graph, Hardware, Items, Library, Named, Project, ProjectPath, SourceFile, Variables,
};
use nf_core::netlist::{Directory, Files};

use super::{Layout, Report, join};

/// Reads the files that a project names.
struct Side {
    /// Path of the project file.
    project: String,
    directory: Directory,
    /// Files that cannot be read, by project path.
    unreadable: Vec<String>,
}

/// Compares two project files, then the files that both name in the same
/// role: top graph, hardware, variables, and the graphs and libraries of the
/// same name. A role with a file that cannot be read is left out with an
/// info.
pub(super) fn compare(
    paths: Versions<&Path>,
    projects: Versions<Option<Project>>,
    layout: Layout,
) -> Result<Report, Vec<Diagnostic>> {
    let [old, new] = projects.each_ref().map(Option::as_ref);
    let mut report = Report::of(&diff::project(old, new));
    let (Some(old), Some(new)) = (old, new) else {
        return Ok(report);
    };
    let mut sides = paths.map(Side::new);
    let mut errors = Vec::new();
    let mut add = |role: &str, result: Result<Option<Report>, _>| match result {
        Ok(Some(file)) => report.add(role, file),
        Ok(None) => {}
        Err(found) => errors.extend(found),
    };

    let tops = [&old.top.value, &new.top.value];
    add("top", graph(&mut sides, tops, layout));
    if let (Some(old), Some(new)) = (&old.hardware, &new.hardware) {
        let files = read_both(&mut sides, [&old.value, &new.value], Hardware::parse);
        let compared = files.map(|files| {
            files.map(|[old, new]| Report::of(&diff::hardware(Some(&old), Some(&new))))
        });
        add("hardware", compared);
    }
    if !old.variables.is_empty() && !new.variables.is_empty() {
        add("variables", variables(&mut sides, [old, new]));
    }
    for [old, new] in common(&old.graphs, &new.graphs) {
        let paths = [&old.path.value, &new.path.value];
        let role = format!("graph {}", old.name());
        add(&role, graph(&mut sides, paths, layout));
    }
    for [old, new] in common(&old.libraries, &new.libraries) {
        let directories = [&old.path.value, &new.path.value];
        let role = format!("library {}", old.name());
        let [old_path, new_path] = [0, 1].map(|index| sides[index].library(directories[index]));
        let (Some(old_path), Some(new_path)) = (old_path, new_path) else {
            continue;
        };
        let files = read_both(&mut sides, [&old_path, &new_path], Library::parse);
        let libraries = match files {
            Ok(Some(libraries)) => libraries,
            Ok(None) => continue,
            Err(found) => {
                add(&role, Err(found));
                continue;
            }
        };
        let [old, new] = &libraries;
        let changes = diff::library(Some(old), Some(new));
        add(&role, Ok(Some(Report::of(&changes))));
        for [old, new] in common(&old.graphs, &new.graphs) {
            let role = format!("{role} graph {}", old.name());
            let paths = [
                directories[0].join(&old.path.value),
                directories[1].join(&new.path.value),
            ];
            add(&role, graph(&mut sides, paths.each_ref(), layout));
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }
    report
        .infos
        .extend(sides.into_iter().filter_map(Side::info));
    Ok(report)
}

/// Returns the items of the names that both versions have, sorted by name.
fn common<'a, T: Named>(old: &'a Items<T>, new: &'a Items<T>) -> Vec<Versions<&'a T>> {
    let mut pairs: Vec<_> = old
        .iter()
        .filter_map(|item| Some([item, new.get(item.name())?]))
        .collect();
    pairs.sort_by_key(|[item, _]| item.name());
    pairs
}

fn graph(
    sides: &mut Versions<Side>,
    paths: Versions<&ProjectPath>,
    layout: Layout,
) -> Result<Option<Report>, Vec<Diagnostic>> {
    let files = read_both(sides, paths, Graph::parse)?;
    Ok(files.map(|mut versions| {
        // A label has no meaning apart from its wires.
        versions.iter_mut().for_each(Graph::connect_labels);
        let [old, new] = versions;
        let changes = diff::graph(Some(&old), Some(&new));
        Report::of_file(FileDiff::from(&changes), layout)
    }))
}

/// Compares the values that apply after every variables file.
fn variables(
    sides: &mut Versions<Side>,
    projects: Versions<&Project>,
) -> Result<Option<Report>, Vec<Diagnostic>> {
    let mut read = |index: usize| {
        let paths = projects[index].variables.iter();
        let files: Vec<_> = paths.map(|path| sides[index].read(&path.value)).collect();
        files.into_iter().collect::<Option<Vec<_>>>()
    };
    let (Some(old), Some(new)) = (read(0), read(1)) else {
        return Ok(None);
    };
    let [old, new] = join([old, new].map(|files| {
        let mut errors = Vec::new();
        let mut parsed = Vec::new();
        for file in &files {
            match Variables::parse(file) {
                Ok(file) => parsed.push(file),
                Err(found) => errors.extend(found),
            }
        }
        if errors.is_empty() {
            Ok(parsed)
        } else {
            Err(errors)
        }
    }))?;
    let changes = diff::variables(&Vec::from_iter(&old), &Vec::from_iter(&new));
    Ok(Some(Report::of(&changes)))
}

/// Reads one file of each version; `None` when one cannot be read.
fn read_both<T>(
    sides: &mut Versions<Side>,
    paths: Versions<&ProjectPath>,
    parse: fn(&SourceFile) -> Result<T, Vec<Diagnostic>>,
) -> Result<Option<Versions<T>>, Vec<Diagnostic>> {
    let [old, new] = [0, 1].map(|index| sides[index].read(paths[index]));
    let (Some(old), Some(new)) = (old, new) else {
        return Ok(None);
    };
    join([parse(&old), parse(&new)]).map(Some)
}

impl Side {
    fn new(path: &Path) -> Self {
        let directory = path.parent().unwrap_or(Path::new(""));
        Self {
            project: path.display().to_string(),
            directory: Directory(directory.to_owned()),
            unreadable: Vec::new(),
        }
    }

    fn read(&mut self, path: &ProjectPath) -> Option<SourceFile> {
        match self.directory.read(path) {
            Ok(bytes) => Some(SourceFile {
                name: self.directory.name(path),
                bytes,
            }),
            Err(_) => {
                self.unreadable.push(path.to_string());
                None
            }
        }
    }

    /// Returns the path of the `.nflib` file of a library; `None` when the
    /// directory does not have exactly one.
    fn library(&mut self, directory: &ProjectPath) -> Option<ProjectPath> {
        let mut names = self.directory.list(directory).unwrap_or_default();
        names.retain(|name| FileKind::of_path(name) == Some(FileKind::Kdl(Format::Library)));
        let path = match &names[..] {
            [name] => ProjectPath::new(&format!("{directory}/{name}")),
            _ => None,
        };
        if path.is_none() {
            self.unreadable.push(directory.to_string());
        }
        path
    }

    /// Reports the files that cannot be read, in one info for all.
    fn info(mut self) -> Option<Diagnostic> {
        self.unreadable.sort();
        self.unreadable.dedup();
        let paths = self.unreadable.join(", ");
        let headline = format!("Cannot read {paths}: not compared");
        let info = Diagnostic {
            severity: Severity::Info,
            ..at_start(self.project, "diff info", headline)
        };
        (!self.unreadable.is_empty()).then_some(info)
    }
}
