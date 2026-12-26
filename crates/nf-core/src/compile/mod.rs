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
//! 2. `hardware`, `variables`: peripherals, params with their values.
//! 3. `resolve`: the graph as a flat list of blocks (`design`), whose
//!    arguments refer to schedules, peripherals, blocks and params.
//! 4. `source`, `hardware`, `quantity`: rules across the blocks.
//! 5. `order`, `timing`: execution order, delays and rate transitions.
//! 6. `write`, `manifest`: text and digests. The result is checked as the
//!    loader of the device checks it.
//!
//! The steps up to the fourth collect their errors; the others need a project
//! without any.

mod analysis;
mod design;
mod device;
mod hardware;
mod loops;
mod manifest;
mod order;
mod quantity;
mod resolve;
mod source;
mod timing;
mod value;
mod variables;
mod write;

use crate::catalog::Catalog;
use crate::diagnostic::{self, Diagnostic, Severity};
use crate::model::{LoadedProject, Name};
use crate::reader::{COMPILE, INTERNAL, STAGE};
pub use analysis::{Computed, Placement, computed, execution_order, param_quantities};
use design::Draft;
use device::{Definition, Internal, OutputPaths};
use hardware::Peripherals;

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
/// Checks every rule of the third phase that applies to a project with one
/// stage and without instances of graphs. Instances, `stage` nodes and locks
/// are errors.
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
    let internal = Internal::read(project.catalog());
    let content = project.project().content();
    let stage = &content.name.value;
    let paths = paths(project, stage);

    diagnostics.extend(project.check());
    unsupported(project, diagnostics);
    internal.check(project, &paths, &catalog, diagnostics);
    // Only a project without `stage` nodes names its stage after itself.
    if content.output.stages.is_empty() && internal.definition(Definition::Stage, stage).is_some() {
        let headline = format!("Duplicate stage {stage}");
        let place = content.name.span;
        diagnostics.push(project.project().error(place, STAGE, headline));
    }
    resolve::name_clashes(project, &internal, diagnostics);
    let (peripherals, draft) = draft(project, &internal, diagnostics);
    source::check(project, &draft, diagnostics);
    peripherals.check_use(&draft, &internal, diagnostics);
    quantity::check(project, &draft, diagnostics);
    if has_errors(diagnostics) {
        return None;
    }

    peripherals.report_unused(&draft, diagnostics);
    let Some(design) = draft.complete() else {
        diagnostics.push(internal_error(project, "argument without value"));
        return None;
    };
    let execution = order::order(&design);
    let timing = timing::Timing::new(&design, &execution);
    timing.report(diagnostics);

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
    let stage = write::Stage {
        name: stage,
        design: &design,
        peripherals: &peripherals,
        execution: &execution,
        timing: &timing,
    };
    let texts = [
        write::main(&context, &includes),
        write::vars(&context, &design),
        stage.write(&context),
    ];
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
    let manifest = manifest::write(project, &internal, &netlists, &catalog);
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

/// Resolves the peripherals, the params and the blocks of a project.
fn draft<'p>(
    project: &'p LoadedProject,
    internal: &Internal<'p>,
    diagnostics: &mut Vec<Diagnostic>,
) -> (Peripherals<'p>, Draft<'p>) {
    let peripherals = Peripherals::read(project, internal, diagnostics);
    let params = variables::params(project, diagnostics);
    let draft = resolve::resolve(project, params, &peripherals, diagnostics);
    (peripherals, draft)
}

/// Returns the paths of the netlists on the device.
fn paths(project: &LoadedProject, stage: &Name) -> OutputPaths {
    let directory = &project.project().content().output.directory.value;
    let names = ["main", "vars", stage.as_str()];
    OutputPaths(
        names
            .map(|name| format!("{directory}/{name}.nfnet"))
            .to_vec(),
    )
}

/// Reports the nodes of the project file that the compiler does not support.
fn unsupported(project: &LoadedProject, diagnostics: &mut Vec<Diagnostic>) {
    let file = project.project();
    for stage in &file.content().output.stages {
        let headline = format!("Unsupported stage {}", stage.name.value);
        diagnostics.push(file.error(stage.name.span, COMPILE, headline));
    }
    for lock in file.content().ai.iter().flat_map(|ai| &ai.locks) {
        let headline = format!("Unsupported lock of {}", lock.path.value);
        diagnostics.push(file.error(lock.path.span, COMPILE, headline));
    }
}

/// Builds the error of output that the compiler must not write. It is a
/// mistake of the compiler, not of the project.
fn internal_error(project: &LoadedProject, finding: &str) -> Diagnostic {
    let file = project.project();
    let headline = format!("Invalid netlist, {finding}");
    file.error(file.header().span, INTERNAL, headline)
}
