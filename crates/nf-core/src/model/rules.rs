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

//! Rules across the nodes of one file, of the third phase of the checks.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nf_kdl::Shown;

use super::{
    Access, ArgumentValue, At, BlockKind, Digest, File, Graph, Level, Library, Lock, Name,
    NumericParam, Param, ParamKind, Project, ProjectPath, Real, Source, SourceFile, WireReference,
};
use crate::catalog::{Bounds, Number};
use crate::diagnostic::Diagnostic;
use crate::format::{FileKind, Format};
use crate::netlist::{MAX_QUEUED_FILES, MAX_STAGE_NAME_BYTES};
use crate::reader::{AI, LIBRARY, PATH, RANGE, REFERENCE, STAGE};

/// Stages of a netlist: the `inc` queue also takes the defaults of the board
/// and the values of the params.
const MAX_STAGES: usize = MAX_QUEUED_FILES - 2;

/// Netlist files beside the stages, without suffix.
const RESERVED_STAGES: [&str; 2] = ["main", "vars"];

/// Checks the rules of a project file.
pub(super) fn project(file: &File<Project>, errors: &mut Vec<Diagnostic>) {
    project_suffixes(file, errors);
    let project = file.content();
    let graphs = project.graphs.iter().map(|graph| &graph.path);
    duplicate_files(file, [&project.top].into_iter().chain(graphs), errors);
    duplicate_files(file, project.variables.iter(), errors);
    stages(file, errors);
    let Some(ai) = &project.ai else { return };
    for lock in &ai.locks {
        let path = &lock.path;
        if ai.access(&path.value) == Access::Edit {
            let headline = format!("Invalid lock of {}, level edit", path.value);
            errors.push(file.error(path.span, AI, headline));
        }
    }
}

/// Checks the paths of the `ai` node of a project file and the digests of its
/// locks against the input files of the project.
pub(super) fn access(
    file: &File<Project>,
    inputs: &BTreeMap<ProjectPath, Arc<SourceFile>>,
    errors: &mut Vec<Diagnostic>,
) {
    let Some(ai) = &file.content().ai else { return };
    let mut error = |path: &At<ProjectPath>, headline| {
        errors.push(file.error(path.span, AI, headline));
    };
    for Level { path, .. } in &ai.levels {
        if !inputs.keys().any(|input| input.is_within(&path.value)) {
            error(path, format!("Unknown path {}", path.value));
        }
    }
    for Lock { path, sha256 } in &ai.locks {
        let name = &path.value;
        match inputs.get(name) {
            None => error(path, format!("Unknown path {name}")),
            // The file cannot contain its own digest.
            Some(_) if *name == file.path() => {
                error(path, format!("Invalid lock of {name}, project file"));
            }
            Some(input) if Digest::of(&input.bytes) != sha256.value => {
                error(path, format!("Changed file {name}, differs from lock"));
            }
            Some(_) => {}
        }
    }
}

/// Checks that the paths of a project file name files of the right kind.
/// Returns whether all do.
pub(super) fn project_suffixes(file: &File<Project>, errors: &mut Vec<Diagnostic>) -> bool {
    let project = file.content();
    let graphs = project.graphs.iter().map(|graph| &graph.path);
    let graphs = [&project.top].into_iter().chain(graphs);
    let results = [
        suffixes(file, graphs, Format::Graph, errors),
        suffixes(file, project.hardware.iter(), Format::Hardware, errors),
        suffixes(file, project.variables.iter(), Format::Variables, errors),
    ];
    results == [true; 3]
}

/// Checks the rules of a library file.
pub(super) fn library(file: &File<Library>, errors: &mut Vec<Diagnostic>) {
    library_suffixes(file, errors);
    let library = file.content();
    duplicate_files(file, library.graphs.iter().map(|graph| &graph.path), errors);
    if let Some(own) = library.libraries.get(&library.name.value) {
        let headline = format!("Invalid library {}, names itself", own.name.value);
        errors.push(file.error(own.name.span, LIBRARY, headline));
    }
}

/// Checks that the paths of a library file name graphs. Returns whether all
/// do.
pub(super) fn library_suffixes(file: &File<Library>, errors: &mut Vec<Diagnostic>) -> bool {
    let graphs = file.content().graphs.iter().map(|graph| &graph.path);
    suffixes(file, graphs, Format::Graph, errors)
}

fn suffixes<'p, T, P: AsRef<str> + 'p>(
    file: &File<T>,
    paths: impl Iterator<Item = &'p At<P>>,
    format: Format,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    let count = errors.len();
    for path in paths {
        let text = path.value.as_ref();
        if FileKind::of_path(text) != Some(FileKind::Kdl(format)) {
            let headline = format!("Expected suffix .{}, found {text}", format.suffix());
            errors.push(file.error(path.span, PATH, headline));
        }
    }
    errors.len() == count
}

/// Reports every path that an earlier node of the file has.
fn duplicate_files<'p, T, P: AsRef<str> + 'p>(
    file: &File<T>,
    paths: impl Iterator<Item = &'p At<P>>,
    errors: &mut Vec<Diagnostic>,
) {
    let paths = paths.map(|path| (path.span, path.value.as_ref()));
    for (span, path) in duplicates(paths) {
        errors.push(file.error(span, PATH, format!("Duplicate file {path}")));
    }
}

type Span = Option<nf_kdl::Span>;

/// Returns the items whose text an earlier one in the file has.
fn duplicates<'t>(items: impl Iterator<Item = (Span, &'t str)>) -> Vec<(Span, &'t str)> {
    let mut items: Vec<_> = items.collect();
    items.sort_by_key(|(span, _)| span.map(|span| span.start));
    let mut seen = BTreeSet::new();
    items.retain(|(_, text)| !seen.insert(*text));
    items
}

fn stages(file: &File<Project>, errors: &mut Vec<Diagnostic>) {
    let project = file.content();
    let stages = project.output.stages.as_slice();
    let mut error = |span, headline| errors.push(file.error(span, STAGE, headline));

    let names: Vec<&At<Name>> = if stages.is_empty() {
        vec![&project.name]
    } else {
        stages.iter().map(|stage| &stage.name).collect()
    };
    let mut seen = BTreeSet::new();
    for name in names {
        // The name of a file on a FAT file system.
        let folded = name.value.to_ascii_lowercase();
        if folded.len() > MAX_STAGE_NAME_BYTES || RESERVED_STAGES.contains(&folded.as_str()) {
            error(name.span, format!("Invalid stage name {}", name.value));
        }
        if !seen.insert(folded) {
            error(name.span, format!("Duplicate stage {}", name.value));
        }
    }
    if let Some(stage) = stages.get(MAX_STAGES) {
        let count = stages.len();
        let headline = format!("Expected at most {MAX_STAGES} stages, found {count}");
        error(stage.node.span, headline);
    }
    for (index, stage) in stages.iter().enumerate() {
        match (index, &stage.include) {
            (0, Some(include)) => {
                error(
                    include.node.span,
                    "Invalid include in first stage".to_owned(),
                );
            }
            (1.., None) => {
                let headline = format!("Missing include in stage {}", stage.name.value);
                error(stage.node.span, headline);
            }
            _ => {}
        }
    }
    let includes = stages.iter().filter_map(|stage| stage.include.as_ref());
    let blocks = includes.flat_map(|include| &include.blocks);
    for (span, name) in duplicates(blocks.map(|block| (block.span, block.value.as_str()))) {
        error(span, format!("Duplicate block {name}"));
    }
}

/// Checks the rules of a graph file: ranges of params, and references that
/// neither the catalog nor another graph can resolve.
pub(super) fn graph(file: &File<Graph>, errors: &mut Vec<Diagnostic>) {
    let graph = file.content();
    for param in &graph.params {
        match &param.kind {
            ParamKind::Float(number) => {
                range(file, param, number, number.bounds(), Real::get, errors);
            }
            ParamKind::Int(number) => {
                range(file, param, number, number.bounds(), |value| *value, errors);
            }
            ParamKind::Bool { .. } => {}
        }
    }

    let mut unknown = |span, kind: &str, name: &dyn std::fmt::Display| {
        errors.push(file.error(span, REFERENCE, format!("Unknown {kind} {name}")));
    };
    let is_known = |source: &WireReference| match source {
        WireReference::Inport(inport) => graph.inports.get(inport).is_some(),
        WireReference::Output { block, .. } => graph.blocks.get(block).is_some(),
    };
    for port in &graph.outports {
        if !is_known(&port.from.value) {
            unknown(port.from.span, "source", &port.from.value);
        }
    }
    for block in &graph.blocks {
        for input in &block.inputs {
            match &input.source {
                Source::Wire { from, .. } if !is_known(&from.value) => {
                    unknown(from.span, "source", &from.value);
                }
                Source::Param(param) if graph.params.get(&param.value).is_none() => {
                    unknown(param.span, "parameter", &param.value);
                }
                _ => {}
            }
        }
        let BlockKind::Graph { bindings, .. } = &block.kind else {
            continue;
        };
        for binding in bindings {
            if graph.params.get(&binding.from.value).is_none() {
                unknown(binding.from.span, "parameter", &binding.from.value);
            }
        }
        // Every argument of an instance names a schedule.
        for argument in &block.arguments {
            if let ArgumentValue::Text(name) = &argument.value.value
                && graph.schedules.get(name).is_none()
            {
                unknown(argument.value.span, "schedule", &Shown(name));
            }
        }
    }
}

/// Checks the limits and the default of a param, compared by `value`.
fn range<T: std::fmt::Display, N: Number>(
    file: &File<Graph>,
    param: &Param,
    number: &NumericParam<T>,
    bounds: Bounds<N>,
    value: impl Fn(&T) -> N,
    errors: &mut Vec<Diagnostic>,
) {
    let name = &param.name.value;
    let Some(limits) = &number.limits else { return };
    let default = &number.default;
    if bounds.is_empty() {
        let headline = format!("Invalid range {bounds} of {name}");
        errors.push(file.error(limits.min.span, RANGE, headline));
    } else if !bounds.contains(value(&default.value)) {
        let headline = format!("Invalid value {} of {name}, range {bounds}", default.value);
        errors.push(file.error(default.span, RANGE, headline));
    }
}
