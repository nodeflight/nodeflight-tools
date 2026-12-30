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

//! `nfutil edit`.

use std::collections::BTreeMap;
use std::io::{self, Write};

use nf_app::{Basis, Origin, ScenarioState, ScenarioUse, Workspace, command};
use nf_core::Shown;
use nf_core::netlist::Directory;

use crate::check::print_text;
use crate::cli::EditArgs;
use crate::diff;
use crate::input;
use crate::workspace;
use crate::{Failure, Status};

/// Applies a batch, prints the changed files and the diagnostics of the
/// project after it, and saves.
pub fn run(arguments: &EditArgs) -> Result<Status, Failure> {
    // The project comes first, so that a change of its files while the
    // commands arrive on stdin is noticed.
    let mut workspace = match workspace::open(&arguments.project) {
        Ok(workspace) => workspace,
        Err(error) => return Ok(workspace::refuse(&error)?),
    };
    let commands = match input::read(&arguments.commands) {
        Ok(file) => file.bytes,
        Err(error) => return Ok(workspace::refuse(&error.to_string())?),
    };
    let Ok(commands) = String::from_utf8(commands) else {
        return Ok(workspace::refuse(
            "[json error]: Invalid text, expected UTF-8",
        )?);
    };
    let commands = match command::from_json(&commands) {
        Ok(commands) => commands,
        Err(error) => return Ok(workspace::refuse(&error.to_string())?),
    };
    let mut old = arguments
        .dry_run
        .then(|| contents(&workspace))
        .transpose()?;
    let revisions = arguments.revisions.iter().cloned().collect();
    let basis = Basis::Partial(&revisions);
    let applied = match workspace.apply_from(Origin::User, "Edit", &commands, basis) {
        Ok(applied) => applied,
        Err(error) => return Ok(workspace::refuse(&error.to_string())?),
    };

    let mut text = String::new();
    if let Some(old) = &mut old {
        let mut new = contents(&workspace)?;
        for path in &applied.files {
            let path = path.as_str();
            text.push_str(&format!("{path}\n"));
            for change in diff::changes(path, old.remove(path), new.remove(path)) {
                text.push_str(&format!("  {change}\n"));
            }
        }
    } else {
        for path in workspace.save(Origin::User).map_err(Failure::Project)? {
            text.push_str(&format!("{path}\n"));
        }
    }
    io::stdout().write_all(text.as_bytes())?;
    print_scenarios(&applied.scenarios(workspace.storage()))?;
    let diagnostics = workspace.diagnostics();
    print_text(&diagnostics)?;
    Ok(workspace::status(&diagnostics))
}

/// Prints a warning for each scenario that has the old name of a renamed item.
fn print_scenarios(scenarios: &[ScenarioUse]) -> io::Result<()> {
    let mut text = String::new();
    for ScenarioUse { path, state } in scenarios {
        let path = Shown(path);
        let headline = match state {
            ScenarioState::Outdated => format!("Old name in scenario {path}, not changed"),
            ScenarioState::Unchecked => {
                format!("Cannot check scenario {path}, possibly old name")
            }
        };
        text.push_str(&format!("[rename warning]: {headline}\n"));
    }
    io::stderr().write_all(text.as_bytes())
}

/// Returns the present contents of the files by path.
fn contents(workspace: &Workspace<Directory>) -> Result<BTreeMap<String, Vec<u8>>, Failure> {
    let view = workspace.view(Origin::User).map_err(Failure::Project)?;
    let files = view.files().into_iter();
    let contents = files.filter_map(|file| {
        let bytes = view.read(&file.path).ok()?.to_vec();
        Some((file.path, bytes))
    });
    Ok(contents.collect())
}
