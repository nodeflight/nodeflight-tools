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

//! Projects as the compiler sees them.

use std::sync::OnceLock;

use nf_core::compile::{Computed, compile, computed, scenario};
use nf_core::diagnostic::Diagnostic;
use nf_core::model::{LoadedProject, LoadedScenario};
use nf_core::netlist::SourceFile;

use super::path;
use super::snapshot::Snapshot;

/// Results of the compiler for a project.
pub struct Analysis {
    /// `None` when a file has an error that hides the project.
    project: Option<LoadedProject>,
    diagnostics: Vec<Diagnostic>,
    computed: OnceLock<Computed>,
}

impl Analysis {
    /// Loads and compiles the project as `nfutil check` does.
    pub fn read(snapshot: &Snapshot, path: &str) -> Self {
        let directory = path::parent(path).unwrap_or("/");
        let (project, mut diagnostics) = match snapshot.document(path) {
            Ok(document) => {
                let file = SourceFile {
                    name: path::name(path).to_owned(),
                    bytes: document.bytes().to_vec(),
                };
                match LoadedProject::load(file, &snapshot.tree(directory)) {
                    Ok(project) => {
                        let diagnostics = match compile(&project) {
                            Ok(compiled) => compiled.diagnostics,
                            Err(diagnostics) => diagnostics,
                        };
                        (Some(project), diagnostics)
                    }
                    Err(diagnostics) => (None, diagnostics),
                }
            }
            Err(_) => (None, Vec::new()),
        };
        for diagnostic in &mut diagnostics {
            diagnostic.path = path::join(directory, &diagnostic.path);
        }
        Self {
            project,
            diagnostics,
            computed: OnceLock::new(),
        }
    }

    /// Returns the diagnostics of the project, with absolute paths.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Returns what no file of the project stores; `None` when the project
    /// cannot be loaded.
    pub fn computed(&self) -> Option<&Computed> {
        let project = self.project.as_ref()?;
        Some(self.computed.get_or_init(|| computed(project)))
    }
}

/// Loads and resolves a scenario as `nfutil check` does. Returns the
/// diagnostics with absolute paths.
pub fn scenario_diagnostics(snapshot: &Snapshot, path: &str) -> Vec<Diagnostic> {
    let directory = path::parent(path).unwrap_or("/");
    let Ok(document) = snapshot.document(path) else {
        return Vec::new();
    };
    let file = SourceFile {
        name: path::name(path).to_owned(),
        bytes: document.bytes().to_vec(),
    };
    let loaded = LoadedScenario::load(file, &snapshot.tree(directory));
    let resolved = loaded.and_then(|loaded| scenario::resolve(&loaded).map(drop));
    let mut diagnostics = resolved.err().unwrap_or_default();
    for diagnostic in &mut diagnostics {
        diagnostic.path = path::join(directory, &diagnostic.path);
    }
    diagnostics
}
