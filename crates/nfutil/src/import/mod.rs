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

//! `nfutil import`.

mod names;
mod order;
mod project;
mod read;

use std::collections::BTreeMap;
use std::path::Path;

use nf_core::Shown;
use nf_core::catalog::Export;
use nf_core::compile::{compile, execution_order, param_quantities};
use nf_core::diagnostic::{self, Detail, Diagnostic, Severity};
use nf_core::format::{FileKind, unknown_suffix, unsupported_suffix};
use nf_core::model::{Block, BlockKind, Graph, LoadedProject, Name, SourceFile};
use nf_core::netlist::{self, DeviceDirectory, Instruction, Load, Loaded, PathMap};
use nf_layout::Interface;

use crate::catalog_import::{self, Copy, Source};
use crate::check::print_text;
use crate::cli::ImportArgs;
use crate::tree::{self, Files};
use crate::{Failure, Status, input};
use project::ItemNames;
use read::Content;

/// Longest name of a stage, which has the name of the project.
const MAX_STAGE_BYTES: usize = 31;
/// Error of a check that the firmware does not have.
const QUANTITY: &str = "quantity error";

/// Creates the project, unless the netlist has errors.
pub fn run(arguments: &ImportArgs) -> Result<Status, Failure> {
    tree::check_free(&arguments.out)?;
    let name = arguments.name.as_deref().map(given_name).transpose()?;
    let mut map = input::path_map(&arguments.maps.maps)?;
    let internal = DeviceDirectory::internal();
    if map.contains(&internal) {
        let headline = "Unexpected --map /int, the catalog has its files".to_owned();
        return Err(Failure::Usage(headline));
    }
    let source = match catalog_import::read(&arguments.catalog)? {
        Ok(source) => source,
        Err(errors) => return findings(errors),
    };
    let files = Copy {
        directory: arguments.catalog.clone(),
        files: source.files.clone(),
    };
    map.insert(internal, files.internal());

    let start = match read_start(&arguments.file) {
        Ok(start) => start,
        Err(error) => return findings(vec![error]),
    };
    let (loaded, mut diagnostics) = match load(start, &map, &source.export) {
        Ok(loaded) => loaded,
        Err(errors) => return findings(errors),
    };
    let content = match read::read(&loaded, &source.export) {
        Ok(content) => content,
        Err(errors) => return findings(errors),
    };
    let name = match name {
        Some(name) => name,
        None => stage_name(&content, &arguments.file, &mut diagnostics)?,
    };
    match build(&content, &name, &source, &arguments.out, &mut diagnostics) {
        Some(files) => {
            // Written before the diagnostics, which name its files.
            tree::create(&arguments.out, &files)?;
            findings(diagnostics)
        }
        None => findings(diagnostics),
    }
}

/// Prints diagnostics. The result says whether one is an error.
fn findings(mut diagnostics: Vec<Diagnostic>) -> Result<Status, Failure> {
    diagnostic::sort(&mut diagnostics);
    print_text(&diagnostics)?;
    let has_error = diagnostics.iter().any(|d| d.severity == Severity::Error);
    Ok(if has_error {
        Status::Findings
    } else {
        Status::Success
    })
}

fn read_start(path: &Path) -> Result<SourceFile, Diagnostic> {
    let file = input::read(path)?;
    match FileKind::of_path(&file.name) {
        Some(FileKind::Netlist) => Ok(file),
        _ if input::is_stdin(path) => Ok(file),
        Some(_) => Err(unsupported_suffix(&file.name)),
        None => Err(unknown_suffix(&file.name)),
    }
}

/// Loads the netlist and checks it with the catalog. A file that is not found
/// is an error. Returns the warnings of a netlist without errors as well.
fn load(
    start: SourceFile,
    map: &PathMap<'_>,
    catalog: &Export,
) -> Result<(Loaded, Vec<Diagnostic>), Vec<Diagnostic>> {
    let loaded = match netlist::load(start.clone(), map) {
        Load::Complete(loaded) => loaded,
        Load::Stopped { loaded, path } => return Err(vec![missing(&loaded, &path)]),
        Load::Failed(errors) => return Err(errors),
    };
    let catalog = nf_core::catalog::Catalog::Export(Box::new(catalog.clone()));
    let found = netlist::check(start, map, Some(&catalog));
    if found.iter().any(|d| d.severity == Severity::Error) {
        Err(found)
    } else {
        Ok((loaded, found))
    }
}

/// Builds the error of the first `inc` line with `path`.
fn missing(loaded: &Loaded, path: &str) -> Diagnostic {
    let headline = format!("Cannot read {}", Shown(path));
    for file in loaded.files() {
        let lines = nf_core::LineIndex::new(file.netlist.source());
        for statement in file.netlist.statements() {
            if let Ok(Instruction::Inc { path: word }) = statement.instruction()
                && word.value == path
            {
                return Diagnostic {
                    path: file.name.clone(),
                    position: lines.position(word.span.start),
                    severity: Severity::Error,
                    code: "io error",
                    headline,
                    detail: Detail::None,
                };
            }
        }
    }
    let start = loaded.files().first();
    let start = start.map_or_else(String::new, |file| file.name.clone());
    diagnostic::at_start(start, "io error", headline)
}

/// Checks the argument of `--name`.
fn given_name(text: &str) -> Result<Name, Failure> {
    let name = Name::new(text).filter(is_stage_name);
    name.ok_or_else(|| {
        let headline = format!(
            "Invalid value {} of --name, expected identifier of at most {MAX_STAGE_BYTES} bytes other than main and vars",
            Shown(text)
        );
        Failure::Usage(headline)
    })
}

/// Returns whether the compiler accepts the name for the stage of a project.
fn is_stage_name(name: &Name) -> bool {
    let is_reserved = ["main", "vars"]
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved));
    name.len() <= MAX_STAGE_BYTES && !is_reserved
}

/// Names the project after its stage, or after the file when no stage has
/// blocks.
fn stage_name(
    content: &Content<'_>,
    file: &Path,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Name, Failure> {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let wanted = content.stage.as_ref().map_or(&*stem, |stage| &stage.value);
    let name = names::identifier(wanted, MAX_STAGE_BYTES);
    if !is_stage_name(&name) {
        let headline = format!("Missing --name, cannot name project {name}");
        return Err(Failure::Usage(headline));
    }
    if let Some(stage) = &content.stage
        && stage.value != name.as_str()
    {
        diagnostics.push(renamed("stage", stage, &name));
    }
    Ok(name)
}

fn renamed(kind: &str, item: &read::Item<String>, name: &Name) -> Diagnostic {
    let headline = format!("Renamed {kind} {} to {name}", Shown(&item.value));
    read::diagnostic(&item.place, Severity::Info, "name info", headline)
}

/// Returns the files of the project, or `None` when it has an error other than
/// one of its quantities. Adds the errors, and what the import changes, to
/// `diagnostics`.
fn build(
    content: &Content<'_>,
    name: &Name,
    source: &Source,
    out: &Path,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Files> {
    let names = ItemNames::new(content, &source.export);
    for (kind, item, name) in names.changed(content) {
        diagnostics.push(renamed(kind, item, name));
    }
    for tag in &content.replaced {
        let headline = format!(
            "Dropped peripheral {}, replaced before use",
            Shown(&tag.value)
        );
        diagnostics.push(read::diagnostic(
            &tag.place,
            Severity::Info,
            "import info",
            headline,
        ));
    }
    let hardware = project::hardware(content, &names, &source.export);

    let catalog = &source.files;
    let files = |graph: &Graph| -> Files {
        let texts = project::texts(name, graph, &hardware).into_iter();
        let texts = texts.map(|(path, text)| (path, text.into_bytes()));
        let catalog = catalog.iter();
        let catalog =
            catalog.map(|(path, bytes)| (format!("{}/{path}", project::CATALOG), bytes.clone()));
        texts.chain(catalog).collect()
    };
    let mut fail = |errors: Vec<Diagnostic>| {
        diagnostics.extend(errors.into_iter().map(|error| Diagnostic {
            path: out.join(&error.path).display().to_string(),
            ..error
        }));
    };
    let load = |files: &Files| {
        let path = project::project_path(name);
        let bytes = files[&path].clone();
        LoadedProject::load(SourceFile { name: path, bytes }, files)
    };

    // The compiler finds the quantities in a project that has none yet.
    let draft = project::graph(content, &names, &BTreeMap::new());
    let quantities = match load(&files(&draft)) {
        Ok(draft) => param_quantities(&draft),
        Err(errors) => {
            fail(errors);
            return None;
        }
    };
    let graph = project::graph(content, &names, &quantities);
    let graph = nf_layout::place(&graph, |block| interface(&graph, block, &source.export));
    let files = files(&graph);
    let project = match load(&files) {
        Ok(project) => project,
        Err(errors) => {
            fail(errors);
            return None;
        }
    };
    if let Err(mut errors) = compile(&project) {
        errors.retain(|d| d.severity == Severity::Error);
        let is_written = errors.iter().all(|error| error.code == QUANTITY);
        fail(errors);
        if !is_written {
            return None;
        }
    }
    let block_names: Vec<&str> = names.blocks.iter().map(Name::as_str).collect();
    let indices: BTreeMap<&str, usize> = block_names.iter().copied().zip(0..).collect();
    if let Some(order) = execution_order(&project) {
        let order: Vec<usize> = order.iter().map(|name| indices[name.as_str()]).collect();
        diagnostics.extend(order::compare(content, &order, &block_names));
    }
    Some(files)
}

fn interface<'a>(graph: &'a Graph, block: &Block, catalog: &'a Export) -> Interface<'a> {
    let module = match &block.kind {
        BlockKind::Module(name) => catalog.modules.get(&name.value),
        BlockKind::Graph { .. } => None,
    };
    module.map_or(Interface::Unknown(graph), |module| {
        Interface::Module(module, catalog.symbol_of(block))
    })
}
