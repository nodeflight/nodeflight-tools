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

//! Comparison of two versions of a file of any kind, as lines of text.

use super::{GraphDiff, Versions, graph, hardware, library, manifest, netlist, project, variables};
use crate::LineIndex;
use crate::diagnostic::Diagnostic;
use crate::format::{FileKind, Format};
use crate::model::{Graph, Hardware, Library, Manifest, Project, Variables};
use crate::netlist::{Content, Netlist, SourceFile};

/// Changes between two versions of a file, each as one line of text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDiff {
    /// Changes of the meaning.
    pub meaning: Vec<String>,
    /// Changes of the layout of a graph.
    pub layout: Vec<String>,
}

impl FileDiff {
    /// Returns the lines of all changes. Those of the layout start with
    /// `layout`.
    pub fn lines(self) -> Vec<String> {
        let layout = self.layout.into_iter();
        let mut lines = self.meaning;
        lines.extend(layout.map(|change| format!("layout {change}")));
        lines
    }

    fn of(changes: &[impl ToString]) -> Self {
        Self {
            meaning: changes.iter().map(ToString::to_string).collect(),
            layout: Vec::new(),
        }
    }
}

impl From<&GraphDiff<'_>> for FileDiff {
    fn from(graph: &GraphDiff<'_>) -> Self {
        let changes = graph.changes.iter().map(|change| {
            let marker = if graph.is_interface(change) {
                "interface "
            } else {
                ""
            };
            format!("{marker}{change}")
        });
        Self {
            meaning: changes.collect(),
            layout: graph.layout.iter().map(ToString::to_string).collect(),
        }
    }
}

/// Compares two versions of a file, without the files that it names. A kind
/// that has no comparison gives no change. Fails with the errors of both
/// versions, of each node or line by itself.
pub fn file(
    kind: FileKind,
    files: Versions<Option<&SourceFile>>,
) -> Result<FileDiff, Vec<Diagnostic>> {
    let format = match kind {
        FileKind::Netlist => {
            let [old, new] = parse(files, read_netlist)?;
            return Ok(FileDiff::of(&netlist(old.as_ref(), new.as_ref())));
        }
        FileKind::Kdl(format) => format,
    };
    Ok(match format {
        Format::Project => {
            let [old, new] = parse(files, Project::parse)?;
            FileDiff::of(&project(old.as_ref(), new.as_ref()))
        }
        Format::Library => {
            let [old, new] = parse(files, Library::parse)?;
            FileDiff::of(&library(old.as_ref(), new.as_ref()))
        }
        Format::Graph => {
            let mut versions = parse(files, Graph::parse)?;
            // A label has no meaning apart from its wires.
            versions
                .iter_mut()
                .flatten()
                .for_each(Graph::connect_labels);
            let [old, new] = versions;
            FileDiff::from(&graph(old.as_ref(), new.as_ref()))
        }
        Format::Hardware => {
            let [old, new] = parse(files, Hardware::parse)?;
            FileDiff::of(&hardware(old.as_ref(), new.as_ref()))
        }
        Format::Variables => {
            let versions = parse(files, Variables::parse)?;
            let [old, new] = versions.each_ref().map(Vec::from_iter);
            FileDiff::of(&variables(&old, &new))
        }
        Format::Manifest => {
            let [old, new] = parse(files, Manifest::parse)?;
            FileDiff::of(&manifest(old.as_ref(), new.as_ref()))
        }
        _ => FileDiff::default(),
    })
}

/// Parses the versions that have a file.
fn parse<T>(
    files: Versions<Option<&SourceFile>>,
    parse: fn(&SourceFile) -> Result<T, Vec<Diagnostic>>,
) -> Result<Versions<Option<T>>, Vec<Diagnostic>> {
    match files.map(|file| file.map(parse).transpose()) {
        [Ok(old), Ok(new)] => Ok([old, new]),
        results => {
            let errors = results.into_iter().filter_map(Result::err);
            Err(errors.flatten().collect())
        }
    }
}

/// Parses a netlist and checks each line by itself.
fn read_netlist(file: &SourceFile) -> Result<Netlist, Vec<Diagnostic>> {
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
