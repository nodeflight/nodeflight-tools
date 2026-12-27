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

//! Drawing of a graph of a project.

use std::path::Path;

use nf_app::query::project::Declaration;
use nf_app::{Origin, Workspace};
use nf_core::Shown;
use nf_core::model::LoadedProject;
use nf_core::netlist::Directory;

use super::Drawing;
use crate::Failure;

/// Draws the graph `reference` of a project, by default the top graph.
pub(super) fn draw(path: &Path, reference: Option<&str>) -> Result<Drawing, Failure> {
    let directory = Directory(path.parent().unwrap_or(Path::new("")).to_owned());
    let name = path.file_name().unwrap_or_default().display().to_string();
    let Ok(workspace) = Workspace::open(directory, &name) else {
        // This error has the path of the command line.
        let errors = LoadedProject::open(path).err();
        return Ok(Drawing::failed(errors.unwrap_or_default()));
    };
    let mut errors = workspace.diagnostics();
    let view = workspace.view(Origin::User);
    let query = view.query().map_err(Failure::Project)?;
    let Some(project) = query.project().declaration else {
        return Ok(Drawing::failed(errors));
    };
    if let Some(reference) = reference
        && !is_listed(&project, reference)
    {
        let headline = format!("Unknown graph {} of {}", Shown(reference), Shown(&name));
        return Err(Failure::Usage(headline));
    }
    Ok(match query.drawing(reference) {
        Ok(svg) => Drawing::new(Some(svg), errors),
        Err(_) => {
            // The errors of the project are those of its first faulty phase. A
            // missing file is one of them.
            let own = query.graph_errors(reference).unwrap_or_default();
            errors.extend(own.iter().cloned());
            Drawing::failed(errors)
        }
    })
}

/// Returns whether the project or a library that it knows lists a graph.
fn is_listed(project: &Declaration, reference: &str) -> bool {
    let libraries = project.library.iter();
    let libraries = libraries.filter_map(|library| library.content.as_ref());
    let mut graphs = project
        .graph
        .iter()
        .chain(libraries.flat_map(|content| &content.graph));
    graphs.any(|graph| graph.name == reference)
}
