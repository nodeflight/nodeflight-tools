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

//! Files of a new project.

use std::path::Path;

use nf_core::diagnostic::Diagnostic;
use nf_core::model::{
    At, CatalogEntry, DevicePath, Graph, Hardware, Items, LoadedProject, Name, Output, Place,
    Project, ProjectPath, SourceFile, Variables,
};

use super::Files;

/// Longest name of a stage, which has the name of the project.
pub const MAX_STAGE_BYTES: usize = 31;
/// Directory of the catalog in the project.
const CATALOG: &str = "catalog";
/// Path of the top graph.
const TOP: &str = "system.nfgraph";
const VARIABLES: &str = "variables.nfvars";
/// Directory of the netlist on the device.
const OUTPUT: &str = "/ext/nf";

/// Returns whether the compiler accepts the name for the stage of a project.
pub fn is_stage_name(name: &Name) -> bool {
    let is_reserved = ["main", "vars"]
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved));
    name.len() <= MAX_STAGE_BYTES && !is_reserved
}

/// Converts `text` into the name of a project, unless [`is_stage_name`] refuses it.
pub fn parse_name(text: &str) -> Option<Name> {
    Name::new(text).filter(is_stage_name)
}

/// Returns the condition of [`parse_name`] as the end of a message.
pub fn name_rule() -> String {
    format!("identifier of at most {MAX_STAGE_BYTES} bytes other than main and vars")
}

/// Returns the files of a project, with a copy of the files of `catalog`.
pub fn files(project_name: &Name, graph: &Graph, hardware: &Hardware, catalog: &Files) -> Files {
    let texts = texts(project_name, graph, hardware).into_iter();
    let texts = texts.map(|(path, text)| (path, text.into_bytes()));
    let catalog = catalog.iter();
    let catalog = catalog.map(|(path, bytes)| (format!("{CATALOG}/{path}"), bytes.clone()));
    texts.chain(catalog).collect()
}

/// Loads a project from its files in memory.
pub fn load(project_name: &Name, files: &Files) -> Result<LoadedProject, Vec<Diagnostic>> {
    let path = project_path(project_name);
    let bytes = files[&path].clone();
    LoadedProject::load(SourceFile { name: path, bytes }, files)
}

/// Changes the paths of errors into those that the files have in `directory`.
pub fn locate_errors(
    directory: &Path,
    errors: Vec<Diagnostic>,
) -> impl Iterator<Item = Diagnostic> {
    errors.into_iter().map(|error| Diagnostic {
        path: directory.join(&error.path).display().to_string(),
        ..error
    })
}

/// Returns the project file.
fn project(name: &Name) -> Project {
    Project {
        name: name.clone().into(),
        doc: None,
        catalog: CatalogEntry {
            node: Place::default(),
            path: path(CATALOG),
        },
        top: path(TOP),
        hardware: Some(path(&hardware_path(name))),
        variables: vec![path(VARIABLES)],
        libraries: Items::default(),
        graphs: Items::default(),
        output: Output {
            directory: DevicePath::new(OUTPUT).expect("path is valid").into(),
            stages: Items::default(),
        },
        ai: None,
    }
}

fn path(text: &str) -> At<ProjectPath> {
    ProjectPath::new(text).expect("path is valid").into()
}

fn hardware_path(name: &Name) -> String {
    format!("{name}.nfhw")
}

/// Returns path and text of every file except those of the catalog.
fn texts(project_name: &Name, graph: &Graph, hardware: &Hardware) -> Vec<(String, String)> {
    // The declarations have the values.
    let variables = Variables {
        values: Items::default(),
    };
    vec![
        (project_path(project_name), project(project_name).to_text()),
        (TOP.to_owned(), graph.to_text()),
        (hardware_path(project_name), hardware.to_text()),
        (VARIABLES.to_owned(), variables.to_text()),
    ]
}

/// Returns the path of the project file.
pub fn project_path(name: &Name) -> String {
    format!("{name}.nfproj")
}
