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

//! Firmware build on this computer that is newer than the catalog of the project.

use std::path::{Path, PathBuf};

use nf_app::Snapshot;
use nf_core::catalog::NewerDescriptions;
use nf_core::diagnostic::{Diagnostic, Severity};
use nf_core::netlist::Directory;

/// Names of a part in the finding. The others are counted.
const MAX_NAMES: usize = 10;

/// Build with newer descriptions than the catalog of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerBuild {
    descriptions: NewerDescriptions,
    /// Catalog of the build.
    source: PathBuf,
    /// Catalog of the project.
    catalog: PathBuf,
}

impl NewerBuild {
    /// Looks in the output directory `builds` of the firmware for a build of the deployment of
    /// the project in `directory`.
    pub fn find(builds: &Path, directory: &Path, project: &Snapshot) -> Option<Self> {
        let path = &project.project().project().content().catalog.path.value;
        let catalog = directory.join(path.as_str());
        let mut source = PathBuf::new();
        let descriptions = NewerDescriptions::find(&Directory(catalog.clone()), |deployment| {
            source = builds.join(deployment.as_str()).join("catalog");
            Directory(source.clone())
        })?;
        Some(Self {
            descriptions,
            source,
            catalog,
        })
    }

    /// Returns the finding at the catalog of the project.
    pub fn diagnostic(&self, project: &Snapshot) -> Diagnostic {
        let file = project.project().project();
        let place = file.content().catalog.node.span;
        let headline = self.descriptions.headline();
        file.diagnostic(place, Severity::Info, "catalog info", headline)
    }

    /// Returns a line for each part that differs.
    pub fn differences(&self) -> Vec<String> {
        let parts = self.descriptions.differences();
        let lines = parts.map(|(part, names)| {
            let shown: Vec<&str> = names.iter().take(MAX_NAMES).map(String::as_str).collect();
            let more = match names.len() - shown.len() {
                0 => String::new(),
                more => format!(" and {more} more"),
            };
            format!("Other {}: {}{more}", part.as_str(), shown.join(", "))
        });
        lines.collect()
    }

    /// Returns the command that imports the catalog of the build.
    pub fn command(&self) -> String {
        let [source, catalog] = [&self.source, &self.catalog].map(|path| argument(path));
        format!("nfutil catalog import {source} {catalog}")
    }
}

/// Returns a path as a word of a command line.
fn argument(path: &Path) -> String {
    let path = path.display().to_string();
    let is_plain = |c: char| c.is_alphanumeric() || "/._-+:\\".contains(c);
    if path.chars().all(is_plain) {
        path
    } else if cfg!(windows) {
        format!("\"{path}\"")
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}
