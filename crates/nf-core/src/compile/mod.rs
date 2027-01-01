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

//! Compiler: a project to the netlists and the manifest of its output.
//!
//! [`compile`] is a function of the loaded project alone: it reads no file,
//! no environment and no clock. The steps, one per module:
//!
//! 1. `device`: checks the `/int` netlists of the catalog.
//! 2. `hardware`: peripherals.
//! 3. `graphs`, `resolve`: the graphs of the project and its libraries, each
//!    resolved and checked once.
//! 4. `flatten`: instances of the graphs as a flat list of blocks (`design`),
//!    whose arguments refer to schedules, peripherals, blocks and params.
//! 5. `variables`: values of the params.
//! 6. `source`, `hardware`, `stages`, `vectors`, `quantity`: rules across the blocks.
//! 7. `order`, `timing`, `heartbeat`, `recorders`: execution order, delays, rate
//!    transitions, which schedules prove to another one that they run, and the data that
//!    recorders write.
//! 8. `write`, `manifest`: text and digests. The result is checked as the
//!    loader of the device checks it.
//!
//! The steps up to the sixth collect their errors; the others need a project
//! without any.

mod allocation;
mod analysis;
pub mod bench;
mod design;
mod device;
mod flatten;
mod graphs;
mod hardware;
mod heartbeat;
mod loops;
mod manifest;
mod order;
mod quantity;
mod ranges;
mod recorders;
mod resolve;
pub mod scenario;
mod signals;
mod source;
mod stages;
mod timing;
mod value;
mod variables;
mod vectors;
mod wiring;
mod write;

use crate::catalog::Catalog;
use crate::diagnostic::{self, Diagnostic, Severity};
use crate::model::LoadedProject;
use crate::reader::{INTERNAL, NAME};
pub use allocation::{
    AllocatedPeripheral, Allocation, Availability, Claim, Clash, Conflict, Party, PeripheralOwner,
    PeripheralParts, PeripheralUse, SlotResource, demand,
};
pub use analysis::{
    Computed, InputName, Instance, Placement, Transfer, computed, execution_order, param_quantities,
};
use design::Draft;
use device::{Definition, Internal, OutputPaths};
use flatten::Flat;
use graphs::Graphs;
use hardware::Peripherals;
pub use ranges::Span;
pub use recorders::{Pause, Recorder, RecorderSum, Recording, Speed};
use resolve::Unit;
pub use signals::{Signal, Signals, signals};
use stages::Stages;
pub use wiring::{Difference, Mismatch, WireTarget, Wiring};

/// Name of the compiler in its output.
pub const TOOL: &str = "nfbuild";
/// Version of the compiler in its output, the one of the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Name of the manifest, the last file of the output.
pub const MANIFEST_FILE: &str = "main.nfman";

/// Output of a project without errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiled {
    /// Netlists in the order of loading, then the manifest.
    pub files: Vec<OutputFile>,
    /// Warnings and infos, sorted for output.
    pub diagnostics: Vec<Diagnostic>,
}

/// File of the output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputFile {
    /// Without directory.
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Compiles a project, or returns its diagnostics, of which at least one is an
/// error. Both lists are sorted for output.
///
/// Checks every rule of the third phase, the locks of the project file
/// included.
pub fn compile(project: &LoadedProject) -> Result<Compiled, Vec<Diagnostic>> {
    let mut diagnostics = Vec::new();
    let files = output(project, &mut diagnostics);
    diagnostic::sort(&mut diagnostics);
    match files {
        Some(files) if !has_errors(&diagnostics) => Ok(Compiled { files, diagnostics }),
        _ => Err(diagnostics),
    }
}

fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics.iter().any(|d| d.severity == Severity::Error)
}

/// Returns the files of the output. Every `None` comes with an error in
/// `diagnostics`.
fn output(project: &LoadedProject, diagnostics: &mut Vec<Diagnostic>) -> Option<Vec<OutputFile>> {
    let catalog = Catalog::Export(Box::new(project.catalog().clone()));
    let units = &project.catalog().units;
    let stages = Stages::read(project);
    let paths = paths(project, &stages);

    diagnostics.extend(project.check());
    diagnostics.extend_from_slice(project.catalog().symbol_findings());
    let resolution = Resolution::read(project, diagnostics);
    let internal = &resolution.internal;
    internal.check(project, &paths, &catalog, diagnostics);
    stages.check_names(project, internal, diagnostics);
    if resolution.graphs.is_oversized(Graphs::TOP) {
        // The checks below would miss the blocks of the top graph.
        return None;
    }
    let flat = resolution.flat(project, diagnostics);
    name_clashes(&flat.draft, internal, diagnostics);
    source::check(project, &flat.draft, diagnostics);
    let allocation = Allocation::read(project, internal, &resolution.peripherals);
    hardware::check_use(project, &allocation, diagnostics);
    stages.check_order(project, &flat, diagnostics);
    vectors::check(&flat.draft, diagnostics);
    // Of a graph without instances, the project has no other flat netlist.
    let unused = resolution.graphs.unused();
    let error = quantity::check(&flat, units).or_else(|| {
        let mut errors = unused.filter_map(|graph| {
            // Its names are not those of the project, whatever their length.
            let units_of = &resolution.units;
            let flat = flatten::flatten(&resolution.graphs, units_of, graph, &mut Vec::new());
            quantity::check(&flat, units)
        });
        errors.next()
    });
    diagnostics.extend(error);
    if has_errors(diagnostics) {
        return None;
    }

    let peripherals = &resolution.peripherals;
    hardware::report_unused(project, &allocation, diagnostics);
    let Some(design) = flat.draft.complete() else {
        diagnostics.push(internal_error(project, "argument without value"));
        return None;
    };
    let executions = order::order(&design, &stages, &project.order);
    let timing = timing::Timing::new(&design, &executions);
    timing.report(diagnostics);
    ranges::Ranges::new(&design, &executions, &timing).report(diagnostics);
    heartbeat::report(&design, diagnostics);
    recorders::report(project, &design, diagnostics);

    let context = write::Context {
        project: project.project(),
        format: project.catalog().index.format.to_string(),
    };
    let includes: Vec<&str> = internal
        .has_defaults()
        .then_some(device::DEFAULTS)
        .into_iter()
        .chain(paths.0.iter().skip(1).map(String::as_str))
        .collect();
    let mut texts = vec![
        write::main(&context, &includes),
        write::vars(&context, &design),
    ];
    for ((id, name), execution) in stages.iter().zip(&executions) {
        let stage = write::Stage {
            id,
            name,
            stages: &stages,
            design: &design,
            peripherals,
            execution,
            timing: &timing,
        };
        texts.push(stage.write(&context));
    }
    let mut netlists = Vec::new();
    for (path, text) in paths.0.iter().zip(texts) {
        match text {
            Ok(text) => netlists.push((path.clone(), text.into_bytes())),
            Err(errors) => diagnostics.extend(errors),
        }
    }
    if has_errors(diagnostics) {
        return None;
    }
    let manifest = manifest::write(project, internal, &netlists, &catalog);
    let manifest = match manifest {
        Ok(manifest) => manifest,
        Err(findings) => {
            let errors = findings.iter().map(|text| internal_error(project, text));
            diagnostics.extend(errors);
            return None;
        }
    };
    let mut files: Vec<OutputFile> = netlists
        .into_iter()
        .map(|(path, bytes)| OutputFile {
            name: path.rsplit('/').next().unwrap_or_default().to_owned(),
            bytes,
        })
        .collect();
    files.push(OutputFile {
        name: MANIFEST_FILE.to_owned(),
        bytes: manifest.into_bytes(),
    });
    Some(files)
}

/// Resolved graphs of a project with what they refer to.
struct Resolution<'p> {
    internal: Internal<'p>,
    peripherals: Peripherals<'p>,
    graphs: Graphs<'p>,
    units: Vec<Unit<'p>>,
}

impl<'p> Resolution<'p> {
    fn read(project: &'p LoadedProject, diagnostics: &mut Vec<Diagnostic>) -> Self {
        let internal = Internal::read(project.catalog());
        let peripherals = Peripherals::read(project, &internal, diagnostics);
        let graphs = Graphs::read(project, diagnostics);
        let units = resolve::resolve(&graphs, project.catalog(), &peripherals, diagnostics);
        Self {
            internal,
            peripherals,
            graphs,
            units,
        }
    }

    /// Instantiates the top graph, whose params get their values.
    fn flat(&self, project: &LoadedProject, diagnostics: &mut Vec<Diagnostic>) -> Flat<'_, 'p> {
        let mut flat = flatten::flatten(&self.graphs, &self.units, Graphs::TOP, diagnostics);
        variables::apply(project, &mut flat, diagnostics);
        flat
    }
}

/// Reports the names of schedules, params and blocks that the `/int` files of
/// the catalog define.
fn name_clashes(draft: &Draft<'_>, internal: &Internal<'_>, diagnostics: &mut Vec<Diagnostic>) {
    let schedules = draft.schedules.iter().map(|schedule| {
        let name = &schedule.name.value;
        (
            Definition::Schedule,
            "schedule",
            name.as_str(),
            schedule.graph,
            schedule.name,
        )
    });
    let params = draft.params.iter().map(|param| {
        let name = param.name.as_str();
        (
            Definition::Param,
            "param",
            name,
            param.origin.graph,
            &param.item.name,
        )
    });
    let blocks = draft.blocks.iter().map(|block| {
        let name = block.name.as_str();
        (
            Definition::Block,
            "block",
            name,
            block.origin.graph,
            &block.item.name,
        )
    });
    for (kind, node, name, graph, item) in schedules.chain(params).chain(blocks) {
        if let Some(path) = internal.definition(kind, name) {
            let headline = format!("Duplicate {node} {name}, also {path}");
            diagnostics.push(graph.error(item.span, NAME, headline));
        }
    }
}

/// Returns the paths of the netlists on the device.
fn paths(project: &LoadedProject, stages: &Stages<'_>) -> OutputPaths {
    let directory = &project.project().content().output.directory.value;
    let stages = stages.iter().map(|(_, name)| name.value.as_str());
    let names = ["main", "vars"].into_iter().chain(stages);
    let paths = names.map(|name| format!("{directory}/{name}.nfnet"));
    OutputPaths(paths.collect())
}

/// Builds the error of output that the compiler must not write. It is a
/// mistake of the compiler, not of the project.
fn internal_error(project: &LoadedProject, finding: &str) -> Diagnostic {
    let file = project.project();
    let headline = format!("Invalid netlist, {finding}");
    file.error(file.header().span, INTERNAL, headline)
}
