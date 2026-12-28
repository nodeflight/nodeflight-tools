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

//! `nfutil render`.

mod project;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use nf_core::Shown;
use nf_core::catalog::Catalog;
use nf_core::catalog::symbol::ParamLinks;
use nf_core::diagnostic::{self, Diagnostic, Severity};
use nf_core::format::{self, FileKind, Format};
use nf_core::model::{self, Block, BlockKind, Graph};
use nf_core::netlist::SourceFile;
use nf_layout::{Annotations, GraphDiagram, Interface, render_svg};

use crate::catalog;
use crate::check::print_text;
use crate::cli::RenderArgs;
use crate::input;
use crate::replace::replace;
use crate::{Failure, Status};

/// Drawing with the errors of its input.
struct Drawing {
    /// `None` when the graph itself cannot be read.
    svg: Option<String>,
    errors: Vec<Diagnostic>,
}

/// Draws one graph. An input with errors is drawn as far as it is known.
pub fn run(arguments: &RenderArgs) -> Result<Status, Failure> {
    let path = &arguments.file;
    let kind = if input::is_stdin(path) {
        Some(FileKind::Kdl(Format::Graph))
    } else {
        FileKind::of_path(&path.display().to_string())
    };
    let reference = arguments.graph.as_deref();
    let directory = arguments.catalog.as_deref();
    let drawing = match (kind, reference) {
        (Some(FileKind::Kdl(Format::Project)), _) => {
            if directory.is_some() {
                let headline =
                    "Invalid argument `--catalog` with project file, expected graph file";
                return Err(Failure::Usage(headline.to_owned()));
            }
            project::draw(path, reference)?
        }
        (Some(FileKind::Kdl(Format::Graph)), None) => {
            let catalog = directory.map(catalog::read_directory).transpose()?;
            match input::read(path) {
                Ok(file) => draw_file(&file, catalog),
                Err(error) => Drawing::failed(vec![error]),
            }
        }
        (Some(FileKind::Kdl(Format::Graph)), Some(_)) => {
            let headline = "Invalid argument `--graph` with graph file, expected project file";
            return Err(Failure::Usage(headline.to_owned()));
        }
        (Some(_), _) => Drawing::failed(vec![format::unsupported_suffix(
            &path.display().to_string(),
        )]),
        (None, _) => Drawing::failed(vec![format::unknown_suffix(&path.display().to_string())]),
    };
    if let Some(svg) = &drawing.svg {
        match &arguments.out {
            Some(path) => write(path, svg)?,
            None => io::stdout().write_all(svg.as_bytes())?,
        }
    }
    print_text(&drawing.errors)?;
    Ok(if drawing.svg.is_some() && drawing.errors.is_empty() {
        Status::Success
    } else {
        Status::Findings
    })
}

impl Drawing {
    fn new(svg: Option<String>, mut errors: Vec<Diagnostic>) -> Self {
        errors.retain(|diagnostic| diagnostic.severity == Severity::Error);
        diagnostic::sort(&mut errors);
        errors.dedup();
        Self { svg, errors }
    }

    fn failed(errors: Vec<Diagnostic>) -> Self {
        Self::new(None, errors)
    }
}

/// Draws a graph file without its project, so without the graphs that it
/// instantiates. Without a catalog, or with one that has errors, its modules are
/// unknown as well.
fn draw_file(file: &SourceFile, catalog: Option<Result<Catalog, Vec<Diagnostic>>>) -> Drawing {
    let (catalog, mut errors) = match catalog {
        Some(Ok(catalog)) => (Some(catalog), Vec::new()),
        Some(Err(errors)) => (None, errors),
        None => (None, Vec::new()),
    };
    let graph = match Graph::parse(file) {
        Ok(graph) => graph,
        Err(own) => {
            errors.extend(own);
            return Drawing::failed(errors);
        }
    };
    errors.extend(model::check(file, Format::Graph));
    let diagram = GraphDiagram::new(&graph, |block| {
        let described = catalog.as_ref().and_then(|catalog| module(catalog, block));
        described.unwrap_or(Interface::Unknown(&graph))
    });
    let svg = render_svg(&diagram, &Annotations::default());
    Drawing::new(Some(svg), errors)
}

/// Returns the module of a block with its symbol; `None` for one that the catalog
/// does not have, and for an instance of a graph.
fn module<'a>(catalog: &'a Catalog, block: &Block) -> Option<Interface<'a>> {
    let BlockKind::Module(name) = &block.kind else {
        return None;
    };
    let module = catalog.modules()?.get(&name.value)?;
    let symbol = catalog.symbol(&module.name, ParamLinks::of_block(block, module));
    Some(Interface::Module(module, symbol))
}

/// Writes a drawing. Replaces an empty file or another SVG document, and no
/// other content.
fn write(path: &Path, svg: &str) -> Result<(), Failure> {
    let failure = |error| Failure::Write(path.to_owned(), error);
    // A broken link is no missing file.
    if fs::symlink_metadata(path).is_ok() {
        let is_replaced = path.is_file() && {
            let old = fs::read(path).map_err(|_| Failure::Input(path.to_owned()))?;
            old.is_empty() || old.starts_with(b"<svg")
        };
        if !is_replaced {
            let path = path.display().to_string();
            let headline = format!("Expected SVG file or no file at {}", Shown(&path));
            return Err(Failure::Target(headline));
        }
        let write = |file: &mut File| file.write_all(svg.as_bytes());
        return replace(path, write).map_err(failure);
    }
    let mut options = OpenOptions::new();
    let mut file = options
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(failure)?;
    let written = file.write_all(svg.as_bytes());
    written.and_then(|()| file.sync_all()).map_err(|error| {
        // The first error is the one to report.
        let _ = fs::remove_file(path);
        failure(error)
    })
}
