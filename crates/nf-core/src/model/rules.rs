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

use super::simulation::{Pauses, is_finite_swing, whole_microseconds};
use super::{
    Access, ArgumentValue, At, BlockKind, BoolLimit, BoolWaveform, Digest, File, FloatLimit,
    FloatWaveform, Graph, Level, Library, Limit, Lock, Name, Named, NumericParam, Param, ParamKind,
    Project, ProjectPath, Real, RecordedChannel, Scenario, ScenarioSchedule, Source, SourceFile,
    Waveform, WireReference,
};
use crate::catalog::{Bounds, Number};
use crate::diagnostic::Diagnostic;
use crate::format::{self, FileKind, Format};
use crate::netlist::{MAX_QUEUED_FILES, MAX_STAGE_NAME_BYTES};
use crate::reader::{AI, GRAPH, LIBRARY, NAME, PATH, RANGE, REFERENCE, STAGE};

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

    for block in &graph.blocks {
        let shown = block.shown.iter();
        for (span, name) in duplicates(shown.map(|name| (name.span, name.value.as_str()))) {
            errors.push(file.error(span, NAME, format!("Duplicate show {name}")));
        }
    }
    labels(file, errors);
    open(file, errors);
    let mut unknown = |span, kind: &str, name: &dyn std::fmt::Display| {
        errors.push(file.error(span, REFERENCE, format!("Unknown {kind} {name}")));
    };
    // The label of a tag has the errors of its source.
    let is_known = |from: &WireReference| graph.label_of(from).is_some() || has_source(graph, from);
    for port in &graph.outports {
        if let Some(from) = port.from.as_ref().filter(|from| !is_known(&from.value)) {
            unknown(from.span, "source", &from.value);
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

/// Returns whether a graph has the inport or the block that a wire names.
fn has_source(graph: &Graph, from: &WireReference) -> bool {
    match from {
        WireReference::Inport(inport) => graph.inports.get(inport).is_some(),
        WireReference::Output { block, .. } => graph.blocks.get(block).is_some(),
    }
}

/// Reports the outports and the inputs without a source. What reads such an outport in
/// another graph has no error of its own.
fn open(file: &File<Graph>, errors: &mut Vec<Diagnostic>) {
    let graph = file.content();
    let mut missing = |span, headline| errors.push(file.error(span, GRAPH, headline));
    for port in graph.outports.iter().filter(|port| port.from.is_none()) {
        let headline = format!("Missing source of outport {}", port.name.value);
        missing(port.name.span, headline);
    }
    for block in &graph.blocks {
        let inputs = block.inputs.iter();
        for input in inputs.filter(|input| input.source == Source::Open) {
            let (input, block) = (&input.name, &block.name.value);
            let headline = format!("Missing source of input {} of {block}", input.value);
            missing(input.span, headline);
        }
    }
}

/// Checks the names and the sources of the labels. An error of a label is reported
/// there alone, however many inputs read it.
fn labels(file: &File<Graph>, errors: &mut Vec<Diagnostic>) {
    let graph = file.content();
    let read = graph.read_references();
    let read: BTreeSet<&str> = read
        .filter_map(|from| graph.label_of(&from.value))
        .map(Named::name)
        .collect();
    for label in &graph.labels {
        let name = &label.name;
        let mut error = |span, code, headline| errors.push(file.error(span, code, headline));
        if graph.blocks.get(&name.value).is_some() {
            let headline = format!("Duplicate label {}, also block", name.value);
            error(name.span, NAME, headline);
        }
        let Some(source) = &label.source else {
            if read.contains(label.name()) {
                let headline = format!("Missing source of label {}", name.value);
                error(name.span, GRAPH, headline);
            }
            continue;
        };
        let from = &source.from;
        let is_known = has_source(graph, &from.value);
        let names_label = match &from.value {
            WireReference::Inport(_) => false,
            WireReference::Output { block, .. } => {
                graph.label_of(&from.value).is_some()
                    || !is_known && graph.labels.get(block).is_some()
            }
        };
        if names_label {
            let headline = format!(
                "Invalid source {} of label {}, names label",
                from.value, name.value
            );
            error(from.span, GRAPH, headline);
        } else if !is_known {
            let headline = format!("Unknown source {}", from.value);
            error(from.span, REFERENCE, headline);
        } else if let Some(first) = graph.label_from(&from.value)
            && first.name() != label.name()
        {
            let headline = format!(
                "Duplicate label {} of {}, has label {}",
                name.value,
                from.value,
                first.name()
            );
            error(name.span, GRAPH, headline);
        }
    }
}

/// Checks the limits and the default of a param, compared by `value`.
fn range<T: std::fmt::Display, Q, N: Number>(
    file: &File<Graph>,
    param: &Param,
    number: &NumericParam<T, Q>,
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

/// Suffix of a record.
const RECORD_SUFFIX: &str = "nfrec";

/// Checks that the paths of a scenario name files of the right kind. Returns
/// whether all do.
pub(super) fn scenario_suffixes(file: &File<Scenario>, errors: &mut Vec<Diagnostic>) -> bool {
    let scenario = file.content();
    let count = errors.len();
    let project = [&scenario.project].into_iter();
    suffixes(file, project, Format::Project, errors);
    let graphs = scenario.graphs.iter().map(|graph| &graph.path);
    suffixes(file, graphs, Format::Graph, errors);
    for stimulus in &scenario.stimuli {
        if let Waveform::Playback(RecordedChannel { path, .. }) = &stimulus.waveform
            && format::suffix(&path.value) != Some(RECORD_SUFFIX)
        {
            let headline = format!("Expected suffix .{RECORD_SUFFIX}, found {}", path.value);
            errors.push(file.error(path.span, PATH, headline));
        }
    }
    errors.len() == count
}

/// Checks the rules of a scenario file.
pub(super) fn scenario(file: &File<Scenario>, errors: &mut Vec<Diagnostic>) {
    scenario_suffixes(file, errors);
    let scenario = file.content();
    let graphs = scenario.graphs.iter().map(|graph| &graph.path);
    duplicate_files(file, graphs, errors);
    let cut = scenario
        .cut
        .iter()
        .map(|name| (name.span, name.value.as_str()));
    let records = scenario.records.iter();
    let records = records.map(|signal| (signal.span, signal.value.as_str()));
    for (kind, items) in [("cut", duplicates(cut)), ("record", duplicates(records))] {
        for (span, name) in items {
            errors.push(file.error(span, NAME, format!("Duplicate {kind} {name}")));
        }
    }
    let mut rules = ScenarioRules { file, errors };
    for schedule in &scenario.schedules {
        rules.pauses(schedule);
    }
    for stimulus in &scenario.stimuli {
        rules.waveform(&stimulus.waveform);
    }
    for check in &scenario.checks {
        for limit in &check.limits {
            rules.limit(&check.signal.value, limit);
        }
    }
}

struct ScenarioRules<'a> {
    file: &'a File<Scenario>,
    errors: &'a mut Vec<Diagnostic>,
}

impl ScenarioRules<'_> {
    fn error(&mut self, item: &At<Real>, headline: String) {
        self.errors
            .push(self.file.error(item.span, RANGE, headline));
    }

    /// Checks a time that needs a sample after it, or one at it.
    fn start(&mut self, key: &str, time: &At<Real>) {
        let duration = &self.file.content().duration.value;
        if time.value.exact() >= duration.exact() {
            let headline = format!(
                "Invalid value {} of {key}, expected below duration {duration}",
                time.value
            );
            self.error(time, headline);
        }
    }

    /// Checks the end of a window that starts at the time `start`.
    fn window(&mut self, key: &str, start: &At<Real>, until: &At<Real>) {
        self.start(key, start);
        let duration = &self.file.content().duration.value;
        let end = until.value.exact();
        let expected = if end <= start.value.exact() {
            format!("above {key} {}", start.value)
        } else if end > duration.exact() {
            format!("at most duration {duration}")
        } else {
            return;
        };
        let headline = format!(
            "Invalid value {} of until, expected {expected}",
            until.value
        );
        self.error(until, headline);
    }

    /// Checks the pauses of a schedule: each is a window in whole microseconds, and
    /// no two overlap.
    fn pauses(&mut self, schedule: &ScenarioSchedule) {
        let mut pauses = Pauses::default();
        for pause in &schedule.pauses {
            self.window("after", &pause.after, &pause.until);
            for (key, time) in [("after", &pause.after), ("until", &pause.until)] {
                if whole_microseconds(time.value.exact()).is_none() {
                    let value = &time.value;
                    let headline =
                        format!("Invalid value {value} of {key}, expected whole microseconds");
                    self.error(time, headline);
                }
            }
            if let Some(time) = pause.time()
                && let Err(other) = pauses.insert(time)
            {
                let name = &schedule.name.value;
                let headline = format!("Invalid pause {time} of {name}, overlaps {other}");
                let error = self.file.error(pause.node.span, RANGE, headline);
                self.errors.push(error);
            }
        }
    }

    /// Checks that the extremes of a sine are finite.
    fn swing(&mut self, amplitude: &At<Real>, offset: &At<Real>) {
        if !is_finite_swing(amplitude.value.exact(), offset.value.exact()) {
            let headline = format!(
                "Invalid amplitude {} at offset {}, expected finite float",
                amplitude.value, offset.value
            );
            self.error(amplitude, headline);
        }
    }

    /// Checks the times of changes: each needs a sample after it, or one at it,
    /// and comes after the one before.
    fn changes(&mut self, node: &str, times: &[At<Real>]) {
        for time in times {
            self.start(node, time);
        }
        for pair in times.windows(2) {
            let [earlier, time] = pair else { continue };
            if time.value.exact() <= earlier.value.exact() {
                let headline = format!(
                    "Invalid value {} of {node}, expected above {}",
                    time.value, earlier.value
                );
                self.error(time, headline);
            }
        }
    }

    /// Checks the time of a limit, whose end may be left out.
    fn time(&mut self, after: &At<Real>, until: Option<&At<Real>>) {
        match until {
            Some(until) => self.window("after", after, until),
            None => self.start("after", after),
        }
    }

    fn waveform(&mut self, waveform: &Waveform) {
        match waveform {
            Waveform::Float(waveform) => match waveform {
                FloatWaveform::Constant(_) => {}
                FloatWaveform::Step { at, .. } => self.start("at", at),
                FloatWaveform::Ramp { at, until, .. } => self.window("at", at, until),
                FloatWaveform::Sine {
                    amplitude, offset, ..
                }
                | FloatWaveform::Chirp {
                    amplitude, offset, ..
                } => self.swing(amplitude, offset),
            },
            Waveform::Bool(waveform) => match waveform {
                BoolWaveform::Constant(_) => {}
                BoolWaveform::Switch { times, .. } => self.changes("switch", times),
            },
            Waveform::Playback(RecordedChannel { start, .. }) => self.start("start", start),
        }
    }

    fn limit(&mut self, signal: &str, limit: &Limit) {
        match limit {
            Limit::Float(limit) => self.float_limit(signal, limit),
            Limit::Bool(BoolLimit::Holds { after, until, .. }) => {
                self.time(after, until.as_ref());
            }
            Limit::Bool(BoolLimit::Changes { times, .. }) => self.changes("changes", times),
        }
    }

    fn float_limit(&mut self, signal: &str, limit: &FloatLimit) {
        match limit {
            FloatLimit::Range {
                bounds,
                after,
                until,
            } => {
                if let (Some(min), Some(max)) = (bounds.min(), bounds.max())
                    && min.value.exact() > max.value.exact()
                {
                    let headline =
                        format!("Invalid range {} to {} of {signal}", min.value, max.value);
                    self.error(min, headline);
                }
                self.time(after, until.as_ref());
            }
            FloatLimit::Settle { after, .. } => self.start("after", after),
            FloatLimit::Overshoot {
                from, to, after, ..
            } => {
                if from.value.exact() == to.value.exact() {
                    let headline = format!("Invalid value {} of to, equal to from", to.value);
                    self.error(to, headline);
                }
                self.start("after", after);
            }
        }
    }
}
