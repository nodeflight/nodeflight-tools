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

//! Scenarios that a rename leaves out.

use std::collections::BTreeSet;

use nf_core::format::Format;

use super::document::Document;
use super::path;
use super::project::{Scope, first_text};
use super::snapshot::Snapshot;
use super::symbol::Local;

/// Returns whether a rename must not change a document: a scenario with a
/// syntax error, which can hide a part of the uses.
pub fn is_left_out(document: &Document) -> bool {
    document.format() == Some(Format::Scenario) && !document.has_valid_syntax()
}

/// Returns the scenarios among `files` that a rename of `local` leaves out and
/// that can use it: relative to the directory of their project, or the file
/// name when the project is not known.
pub fn left_out(snapshot: &Snapshot, files: &[String], local: &Local) -> Vec<String> {
    let scopes = snapshot.scopes_of(&local.scope);
    let projects = scopes.iter().filter_map(Scope::project);
    let projects: BTreeSet<&str> = projects.map(|project| project.path.as_str()).collect();
    let scenarios = files.iter().filter_map(|file| {
        let document = snapshot.document(file).ok()?;
        if !is_left_out(&document) || !has_word(&document, &local.name) {
            return None;
        }
        let Some(project) = project_of(&document) else {
            return Some(path::name(file).to_owned());
        };
        let directory = path::parent(&project).unwrap_or("/");
        let is_known = projects.contains(project.as_str());
        is_known.then(|| path::relative(directory, file))
    });
    scenarios.collect()
}

/// Returns the path of the project file that a scenario names; `None` when the
/// node is missing or has an error.
fn project_of(scenario: &Document) -> Option<String> {
    let mut nodes = scenario.nodes().iter();
    let node = nodes.find(|node| node.name().value.as_str() == "project")?;
    let directory = path::parent(scenario.path()).unwrap_or("/");
    Some(path::join(directory, &first_text(node)?))
}

fn has_word(document: &Document, name: &str) -> bool {
    // The text can have bytes that are not UTF-8.
    let text = String::from_utf8_lossy(document.bytes());
    let mut words = text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    words.any(|word| word == name)
}
